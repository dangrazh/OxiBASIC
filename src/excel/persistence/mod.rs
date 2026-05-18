use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs::File;
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};

use roxmltree::Document;
use zip::CompressionMethod;
use zip::read::ZipArchive;
use zip::write::{FileOptions, ZipWriter};

use crate::excel::address::{index_to_column_label, parse_cell_address};
use crate::excel::model::{
    CellValue, RangeRef, SelectionState, WorkbookModel, WorksheetCollection, WorksheetModel,
};

const RELS_CONTENT_TYPE: &str = "application/vnd.openxmlformats-package.relationships+xml";
const XML_CONTENT_TYPE: &str = "application/xml";
const XLSX_WORKBOOK_CONTENT_TYPE: &str =
    "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml";
const XLSM_WORKBOOK_CONTENT_TYPE: &str = "application/vnd.ms-excel.sheet.macroEnabled.main+xml";
const WORKSHEET_CONTENT_TYPE: &str =
    "application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml";
const OFFICE_DOCUMENT_REL_TYPE: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument";
const WORKSHEET_REL_TYPE: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WorkbookFileFormat {
    Xlsx,
    Xlsm,
}

impl WorkbookFileFormat {
    fn from_path(path: &Path) -> Result<Self, ExcelPersistenceError> {
        match path
            .extension()
            .and_then(|extension| extension.to_str())
            .map(|extension| extension.to_ascii_lowercase())
            .as_deref()
        {
            Some("xlsx") => Ok(Self::Xlsx),
            Some("xlsm") => Ok(Self::Xlsm),
            Some(other) => Err(ExcelPersistenceError::UnsupportedFormat(other.to_string())),
            None => Err(ExcelPersistenceError::UnsupportedFormat(
                "missing file extension".to_string(),
            )),
        }
    }

    fn workbook_content_type(self) -> &'static str {
        match self {
            Self::Xlsx => XLSX_WORKBOOK_CONTENT_TYPE,
            Self::Xlsm => XLSM_WORKBOOK_CONTENT_TYPE,
        }
    }
}

#[derive(Debug)]
pub enum ExcelPersistenceError {
    Io(std::io::Error),
    Zip(zip::result::ZipError),
    Xml(roxmltree::Error),
    UnsupportedFormat(String),
    InvalidPackage(String),
}

impl fmt::Display for ExcelPersistenceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(err) => write!(f, "{err}"),
            Self::Zip(err) => write!(f, "{err}"),
            Self::Xml(err) => write!(f, "{err}"),
            Self::UnsupportedFormat(format) => {
                write!(f, "unsupported Excel workbook format: {format}")
            }
            Self::InvalidPackage(message) => write!(f, "{message}"),
        }
    }
}

impl std::error::Error for ExcelPersistenceError {}

impl From<std::io::Error> for ExcelPersistenceError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}

impl From<zip::result::ZipError> for ExcelPersistenceError {
    fn from(value: zip::result::ZipError) -> Self {
        Self::Zip(value)
    }
}

impl From<roxmltree::Error> for ExcelPersistenceError {
    fn from(value: roxmltree::Error) -> Self {
        Self::Xml(value)
    }
}

#[derive(Debug, Clone)]
struct RelationshipInfo {
    id: String,
    rel_type: String,
    target: String,
    target_mode: Option<String>,
}

#[derive(Debug, Clone)]
struct ContentTypeDefault {
    extension: String,
    content_type: String,
}

#[derive(Debug, Clone)]
struct ContentTypeOverride {
    part_name: String,
    content_type: String,
}

#[derive(Debug, Clone)]
struct TemplatePackage {
    preserved_entries: Vec<(String, Vec<u8>)>,
    default_types: Vec<ContentTypeDefault>,
    override_types: Vec<ContentTypeOverride>,
    root_relationships: Vec<RelationshipInfo>,
    workbook_relationships: Vec<RelationshipInfo>,
}

pub fn load_workbook_from_path(path: &Path) -> Result<WorkbookModel, ExcelPersistenceError> {
    let _format = WorkbookFileFormat::from_path(path)?;
    let file = File::open(path)?;
    let mut archive = ZipArchive::new(file)?;
    let root_relationships = parse_relationships(&read_zip_string(&mut archive, "_rels/.rels")?)?;
    let workbook_target = root_relationships
        .iter()
        .find(|relationship| relationship.rel_type == OFFICE_DOCUMENT_REL_TYPE)
        .map(|relationship| relationship.target.clone())
        .unwrap_or_else(|| "xl/workbook.xml".to_string());
    let workbook_path = normalize_zip_path("", &workbook_target);
    let workbook_xml = read_zip_string(&mut archive, &workbook_path)?;
    let workbook_relationships_path = relationship_part_path(&workbook_path);
    let workbook_relationships = if has_zip_entry(&mut archive, &workbook_relationships_path) {
        parse_relationships(&read_zip_string(
            &mut archive,
            &workbook_relationships_path,
        )?)?
    } else {
        Vec::new()
    };
    let shared_strings_path = zip_entry_if_present(&mut archive, "xl/sharedStrings.xml")?;
    let shared_strings = match shared_strings_path {
        Some(entry) => parse_shared_strings(&read_zip_string(&mut archive, &entry)?)?,
        None => Vec::new(),
    };

    let workbook_document = Document::parse(&workbook_xml)?;
    let workbook_dir = parent_zip_dir(&workbook_path);
    let mut worksheets = Vec::new();
    for sheet in workbook_document
        .descendants()
        .filter(|node| node.is_element() && node.tag_name().name() == "sheet")
    {
        let name = attribute_local(&sheet, "name").ok_or_else(|| {
            ExcelPersistenceError::InvalidPackage("sheet entry was missing a name".to_string())
        })?;
        let rel_id = attribute_local(&sheet, "id").ok_or_else(|| {
            ExcelPersistenceError::InvalidPackage(
                "sheet entry was missing a relationship id".to_string(),
            )
        })?;
        let relationship = workbook_relationships
            .iter()
            .find(|relationship| {
                relationship.id == rel_id && relationship.rel_type == WORKSHEET_REL_TYPE
            })
            .ok_or_else(|| {
                ExcelPersistenceError::InvalidPackage(format!(
                    "worksheet relationship `{rel_id}` was not found"
                ))
            })?;
        let sheet_path = normalize_zip_path(&workbook_dir, &relationship.target);
        let worksheet_xml = read_zip_string(&mut archive, &sheet_path)?;
        worksheets.push(parse_worksheet(&name, &worksheet_xml, &shared_strings)?);
    }

    if worksheets.is_empty() {
        return Err(ExcelPersistenceError::InvalidPackage(
            "workbook did not contain any worksheets".to_string(),
        ));
    }

    let name = path
        .file_name()
        .and_then(|file_name| file_name.to_str())
        .filter(|file_name| !file_name.is_empty())
        .unwrap_or("Workbook.xlsx")
        .to_string();
    Ok(WorkbookModel {
        name,
        path: Some(path.to_string_lossy().into_owned()),
        saved: true,
        worksheets: WorksheetCollection::from_vec(worksheets),
        active_sheet_index: Some(0),
        selection: Some(SelectionState::new(0, RangeRef::single_cell(1, 1))),
    })
}

pub fn save_workbook_to_path(
    workbook: &WorkbookModel,
    target_path: &Path,
    template_source: Option<&Path>,
) -> Result<(), ExcelPersistenceError> {
    let format = WorkbookFileFormat::from_path(target_path)?;
    let template = match format {
        WorkbookFileFormat::Xlsx => None,
        WorkbookFileFormat::Xlsm => {
            let source = template_source.ok_or_else(|| {
                ExcelPersistenceError::InvalidPackage(
                    "saving .xlsm requires an existing .xlsm template workbook source".to_string(),
                )
            })?;
            if WorkbookFileFormat::from_path(source)? != WorkbookFileFormat::Xlsm {
                return Err(ExcelPersistenceError::InvalidPackage(
                    "saving .xlsm requires an .xlsm template workbook source".to_string(),
                ));
            }
            Some(load_template_package(source)?)
        }
    };

    let file = File::create(target_path)?;
    let mut writer = ZipWriter::new(file);
    write_package(&mut writer, workbook, format, template.as_ref())?;
    writer.finish()?;
    Ok(())
}

fn load_template_package(path: &Path) -> Result<TemplatePackage, ExcelPersistenceError> {
    let file = File::open(path)?;
    let mut archive = ZipArchive::new(file)?;
    let root_relationships = parse_relationships(&read_zip_string(&mut archive, "_rels/.rels")?)?;
    let workbook_relationships = if has_zip_entry(&mut archive, "xl/_rels/workbook.xml.rels") {
        parse_relationships(&read_zip_string(
            &mut archive,
            "xl/_rels/workbook.xml.rels",
        )?)?
    } else {
        Vec::new()
    };
    let (defaults, overrides) =
        parse_content_types(&read_zip_string(&mut archive, "[Content_Types].xml")?)?;

    let mut preserved_entries = Vec::new();
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index)?;
        let name = entry.name().replace('\\', "/");
        if should_regenerate_entry(&name) {
            continue;
        }
        let mut data = Vec::new();
        entry.read_to_end(&mut data)?;
        preserved_entries.push((name, data));
    }

    Ok(TemplatePackage {
        preserved_entries,
        default_types: defaults,
        override_types: overrides,
        root_relationships: root_relationships
            .into_iter()
            .filter(|relationship| relationship.rel_type != OFFICE_DOCUMENT_REL_TYPE)
            .collect(),
        workbook_relationships: workbook_relationships
            .into_iter()
            .filter(|relationship| relationship.rel_type != WORKSHEET_REL_TYPE)
            .collect(),
    })
}

fn write_package<W: Write + Seek>(
    writer: &mut ZipWriter<W>,
    workbook: &WorkbookModel,
    format: WorkbookFileFormat,
    template: Option<&TemplatePackage>,
) -> Result<(), ExcelPersistenceError> {
    let options = FileOptions::default().compression_method(CompressionMethod::Deflated);
    let mut written = BTreeSet::new();

    let content_types = build_content_types_xml(workbook, format, template);
    write_zip_entry(
        writer,
        &mut written,
        "[Content_Types].xml",
        content_types.as_bytes(),
        options,
    )?;
    let root_relationships = build_root_relationships_xml(template);
    write_zip_entry(
        writer,
        &mut written,
        "_rels/.rels",
        root_relationships.as_bytes(),
        options,
    )?;
    let workbook_xml = build_workbook_xml(workbook);
    write_zip_entry(
        writer,
        &mut written,
        "xl/workbook.xml",
        workbook_xml.as_bytes(),
        options,
    )?;
    let workbook_relationships = build_workbook_relationships_xml(workbook, template);
    write_zip_entry(
        writer,
        &mut written,
        "xl/_rels/workbook.xml.rels",
        workbook_relationships.as_bytes(),
        options,
    )?;

    for (index, worksheet) in workbook.worksheets.iter().enumerate() {
        let worksheet_xml = build_worksheet_xml(worksheet)?;
        write_zip_entry(
            writer,
            &mut written,
            &format!("xl/worksheets/sheet{}.xml", index + 1),
            worksheet_xml.as_bytes(),
            options,
        )?;
    }

    if let Some(template) = template {
        for (name, data) in &template.preserved_entries {
            if written.contains(name) {
                continue;
            }
            write_zip_entry(writer, &mut written, name, data, options)?;
        }
    }

    Ok(())
}

fn write_zip_entry<W: Write + Seek>(
    writer: &mut ZipWriter<W>,
    written: &mut BTreeSet<String>,
    name: &str,
    data: &[u8],
    options: FileOptions,
) -> Result<(), ExcelPersistenceError> {
    writer.start_file(name, options)?;
    writer.write_all(data)?;
    written.insert(name.to_string());
    Ok(())
}

fn build_content_types_xml(
    workbook: &WorkbookModel,
    format: WorkbookFileFormat,
    template: Option<&TemplatePackage>,
) -> String {
    let mut defaults = BTreeMap::from([
        ("rels".to_string(), RELS_CONTENT_TYPE.to_string()),
        ("xml".to_string(), XML_CONTENT_TYPE.to_string()),
    ]);
    let mut overrides = BTreeMap::new();
    overrides.insert(
        "/xl/workbook.xml".to_string(),
        format.workbook_content_type().to_string(),
    );
    for (index, _) in workbook.worksheets.iter().enumerate() {
        overrides.insert(
            format!("/xl/worksheets/sheet{}.xml", index + 1),
            WORKSHEET_CONTENT_TYPE.to_string(),
        );
    }

    if let Some(template) = template {
        for default in &template.default_types {
            defaults
                .entry(default.extension.clone())
                .or_insert_with(|| default.content_type.clone());
        }
        for override_type in &template.override_types {
            if override_type.part_name == "/xl/workbook.xml"
                || override_type.part_name.starts_with("/xl/worksheets/")
            {
                continue;
            }
            overrides
                .entry(override_type.part_name.clone())
                .or_insert_with(|| override_type.content_type.clone());
        }
    }

    let mut xml = String::from(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#);
    xml.push_str(r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">"#);
    for (extension, content_type) in defaults {
        xml.push_str(&format!(
            r#"<Default Extension="{}" ContentType="{}"/>"#,
            escape_xml_attr(&extension),
            escape_xml_attr(&content_type)
        ));
    }
    for (part_name, content_type) in overrides {
        xml.push_str(&format!(
            r#"<Override PartName="{}" ContentType="{}"/>"#,
            escape_xml_attr(&part_name),
            escape_xml_attr(&content_type)
        ));
    }
    xml.push_str("</Types>");
    xml
}

fn build_root_relationships_xml(template: Option<&TemplatePackage>) -> String {
    let mut xml = String::from(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#);
    xml.push_str(
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
    );
    xml.push_str(&format!(
        r#"<Relationship Id="rId1" Type="{}" Target="xl/workbook.xml"/>"#,
        OFFICE_DOCUMENT_REL_TYPE
    ));
    if let Some(template) = template {
        for (index, relationship) in template.root_relationships.iter().enumerate() {
            xml.push_str(&relationship_xml(index + 2, relationship));
        }
    }
    xml.push_str("</Relationships>");
    xml
}

fn build_workbook_xml(workbook: &WorkbookModel) -> String {
    let mut xml = String::from(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#);
    xml.push_str(r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets>"#);
    for (index, worksheet) in workbook.worksheets.iter().enumerate() {
        xml.push_str(&format!(
            r#"<sheet name="{}" sheetId="{}" r:id="rId{}"/>"#,
            escape_xml_attr(&worksheet.name),
            index + 1,
            index + 1
        ));
    }
    xml.push_str("</sheets></workbook>");
    xml
}

fn build_workbook_relationships_xml(
    workbook: &WorkbookModel,
    template: Option<&TemplatePackage>,
) -> String {
    let mut xml = String::from(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#);
    xml.push_str(
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
    );
    for (index, _) in workbook.worksheets.iter().enumerate() {
        xml.push_str(&format!(
            r#"<Relationship Id="rId{}" Type="{}" Target="worksheets/sheet{}.xml"/>"#,
            index + 1,
            WORKSHEET_REL_TYPE,
            index + 1
        ));
    }
    if let Some(template) = template {
        for (index, relationship) in template.workbook_relationships.iter().enumerate() {
            xml.push_str(&relationship_xml(
                workbook.worksheets.count() + index + 1,
                relationship,
            ));
        }
    }
    xml.push_str("</Relationships>");
    xml
}

fn build_worksheet_xml(worksheet: &WorksheetModel) -> Result<String, ExcelPersistenceError> {
    let mut by_row: BTreeMap<i64, Vec<(i64, CellValue)>> = BTreeMap::new();
    for ((row, column), value) in worksheet.used_cells() {
        by_row
            .entry(*row)
            .or_default()
            .push((*column, value.clone()));
    }

    let mut xml = String::from(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#);
    xml.push_str(
        r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>"#,
    );
    for (row, cells) in by_row {
        xml.push_str(&format!(r#"<row r="{row}">"#));
        let mut cells = cells;
        cells.sort_by_key(|(column, _)| *column);
        for (column, value) in cells {
            xml.push_str(&cell_xml(row, column, &value)?);
        }
        xml.push_str("</row>");
    }
    xml.push_str("</sheetData></worksheet>");
    Ok(xml)
}

fn cell_xml(row: i64, column: i64, value: &CellValue) -> Result<String, ExcelPersistenceError> {
    let reference = format!(
        "{}{row}",
        index_to_column_label(column).map_err(|err| {
            ExcelPersistenceError::InvalidPackage(format!(
                "failed to format worksheet column index {column}: {err}"
            ))
        })?
    );
    Ok(match value {
        CellValue::Empty => String::new(),
        CellValue::String(value) => format!(
            r#"<c r="{}" t="inlineStr"><is><t>{}</t></is></c>"#,
            reference,
            escape_xml_text(value)
        ),
        CellValue::Number(value) => {
            format!(r#"<c r="{reference}"><v>{}</v></c>"#, format_number(*value))
        }
        CellValue::Boolean(value) => format!(
            r#"<c r="{reference}" t="b"><v>{}</v></c>"#,
            if *value { 1 } else { 0 }
        ),
        CellValue::Error(value) => format!(
            r#"<c r="{reference}" t="e"><v>{}</v></c>"#,
            escape_xml_text(error_code_to_literal(*value))
        ),
        CellValue::Date(value) => {
            format!(r#"<c r="{reference}"><v>{}</v></c>"#, format_number(*value))
        }
    })
}

fn parse_shared_strings(xml: &str) -> Result<Vec<String>, ExcelPersistenceError> {
    let document = Document::parse(xml)?;
    Ok(document
        .descendants()
        .filter(|node| node.is_element() && node.tag_name().name() == "si")
        .map(node_text_content)
        .collect())
}

fn parse_worksheet(
    name: &str,
    xml: &str,
    shared_strings: &[String],
) -> Result<WorksheetModel, ExcelPersistenceError> {
    let document = Document::parse(xml)?;
    let mut worksheet = WorksheetModel::new(name);
    for cell in document
        .descendants()
        .filter(|node| node.is_element() && node.tag_name().name() == "c")
    {
        let reference = attribute_local(&cell, "r").ok_or_else(|| {
            ExcelPersistenceError::InvalidPackage(
                "worksheet cell was missing a reference".to_string(),
            )
        })?;
        let address = parse_cell_address(&reference).map_err(|err| {
            ExcelPersistenceError::InvalidPackage(format!(
                "worksheet cell reference `{reference}` was invalid: {err}"
            ))
        })?;
        let value = parse_cell_value(&cell, shared_strings)?;
        if value != CellValue::Empty {
            worksheet.set_cell(address.row, address.column, value);
        }
    }
    Ok(worksheet)
}

fn parse_cell_value(
    cell: &roxmltree::Node<'_, '_>,
    shared_strings: &[String],
) -> Result<CellValue, ExcelPersistenceError> {
    if let Some(formula) = cell
        .children()
        .find(|child| child.is_element() && child.tag_name().name() == "f")
    {
        return Ok(CellValue::String(format!(
            "={}",
            node_text_content(formula)
        )));
    }

    let cell_type = attribute_local(cell, "t");
    let value_text = cell
        .children()
        .find(|child| child.is_element() && child.tag_name().name() == "v")
        .map(node_text_content);

    Ok(match cell_type.as_deref() {
        Some("s") => {
            let index: usize = value_text.as_deref().unwrap_or("0").parse().map_err(|_| {
                ExcelPersistenceError::InvalidPackage(
                    "shared string index was not numeric".to_string(),
                )
            })?;
            CellValue::String(shared_strings.get(index).cloned().ok_or_else(|| {
                ExcelPersistenceError::InvalidPackage(format!(
                    "shared string index {index} was out of range"
                ))
            })?)
        }
        Some("inlineStr") => CellValue::String(
            cell.children()
                .find(|child| child.is_element() && child.tag_name().name() == "is")
                .map(node_text_content)
                .unwrap_or_default(),
        ),
        Some("str") | Some("d") => CellValue::String(value_text.unwrap_or_default()),
        Some("b") => CellValue::Boolean(value_text.as_deref() == Some("1")),
        Some("e") => CellValue::Error(error_literal_to_code(value_text.as_deref().unwrap_or(""))),
        _ => match value_text {
            Some(value_text) => CellValue::Number(value_text.parse().map_err(|_| {
                ExcelPersistenceError::InvalidPackage(format!(
                    "numeric cell value `{value_text}` could not be parsed"
                ))
            })?),
            None => CellValue::Empty,
        },
    })
}

fn parse_relationships(xml: &str) -> Result<Vec<RelationshipInfo>, ExcelPersistenceError> {
    let document = Document::parse(xml)?;
    Ok(document
        .descendants()
        .filter(|node| node.is_element() && node.tag_name().name() == "Relationship")
        .map(|node| RelationshipInfo {
            id: attribute_local(&node, "Id").unwrap_or_default(),
            rel_type: attribute_local(&node, "Type").unwrap_or_default(),
            target: attribute_local(&node, "Target").unwrap_or_default(),
            target_mode: attribute_local(&node, "TargetMode"),
        })
        .collect())
}

fn parse_content_types(
    xml: &str,
) -> Result<(Vec<ContentTypeDefault>, Vec<ContentTypeOverride>), ExcelPersistenceError> {
    let document = Document::parse(xml)?;
    let defaults = document
        .descendants()
        .filter(|node| node.is_element() && node.tag_name().name() == "Default")
        .map(|node| ContentTypeDefault {
            extension: attribute_local(&node, "Extension").unwrap_or_default(),
            content_type: attribute_local(&node, "ContentType").unwrap_or_default(),
        })
        .collect();
    let overrides = document
        .descendants()
        .filter(|node| node.is_element() && node.tag_name().name() == "Override")
        .map(|node| ContentTypeOverride {
            part_name: attribute_local(&node, "PartName").unwrap_or_default(),
            content_type: attribute_local(&node, "ContentType").unwrap_or_default(),
        })
        .collect();
    Ok((defaults, overrides))
}

fn relationship_xml(id: usize, relationship: &RelationshipInfo) -> String {
    let target_mode = relationship
        .target_mode
        .as_ref()
        .map(|target_mode| format!(r#" TargetMode="{}""#, escape_xml_attr(target_mode)))
        .unwrap_or_default();
    format!(
        r#"<Relationship Id="rId{id}" Type="{}" Target="{}"{} />"#,
        escape_xml_attr(&relationship.rel_type),
        escape_xml_attr(&relationship.target),
        target_mode
    )
}

fn should_regenerate_entry(name: &str) -> bool {
    matches!(
        name,
        "[Content_Types].xml" | "_rels/.rels" | "xl/workbook.xml" | "xl/_rels/workbook.xml.rels"
    ) || name.starts_with("xl/worksheets/")
}

fn read_zip_string<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
    path: &str,
) -> Result<String, ExcelPersistenceError> {
    let mut file = archive.by_name(path)?;
    let mut text = String::new();
    file.read_to_string(&mut text)?;
    Ok(text)
}

fn has_zip_entry<R: Read + Seek>(archive: &mut ZipArchive<R>, path: &str) -> bool {
    archive.by_name(path).is_ok()
}

fn zip_entry_if_present<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
    path: &str,
) -> Result<Option<String>, ExcelPersistenceError> {
    Ok(if has_zip_entry(archive, path) {
        Some(path.to_string())
    } else {
        None
    })
}

fn normalize_zip_path(base_dir: &str, target: &str) -> String {
    let target = target.replace('\\', "/");
    if let Some(stripped) = target.strip_prefix('/') {
        return stripped.to_string();
    }

    let mut path = PathBuf::new();
    if !base_dir.is_empty() {
        path.push(base_dir);
    }
    path.push(target);
    path.to_string_lossy().replace('\\', "/")
}

fn parent_zip_dir(path: &str) -> String {
    Path::new(path)
        .parent()
        .map(|parent| parent.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default()
}

fn relationship_part_path(path: &str) -> String {
    let file_name = Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("workbook.xml");
    let parent = parent_zip_dir(path);
    if parent.is_empty() {
        format!("_rels/{file_name}.rels")
    } else {
        format!("{parent}/_rels/{file_name}.rels")
    }
}

fn attribute_local(node: &roxmltree::Node<'_, '_>, local_name: &str) -> Option<String> {
    node.attributes().find_map(|attribute| {
        let name = attribute.name();
        if name == local_name || name.rsplit(':').next() == Some(local_name) {
            Some(attribute.value().to_string())
        } else {
            None
        }
    })
}

fn node_text_content(node: roxmltree::Node<'_, '_>) -> String {
    node.descendants()
        .filter(|descendant| descendant.is_text())
        .filter_map(|descendant| descendant.text())
        .collect::<String>()
}

fn escape_xml_text(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn escape_xml_attr(value: &str) -> String {
    escape_xml_text(value)
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn format_number(value: f64) -> String {
    let mut formatted = value.to_string();
    if formatted.contains('E') {
        formatted = formatted.replace('E', "e");
    }
    formatted
}

fn error_literal_to_code(value: &str) -> i32 {
    match value {
        "#NULL!" => 2000,
        "#DIV/0!" => 2007,
        "#VALUE!" => 2015,
        "#REF!" => 2023,
        "#NAME?" => 2029,
        "#NUM!" => 2036,
        "#N/A" => 2042,
        "#GETTING_DATA" => 2043,
        _ => 2015,
    }
}

fn error_code_to_literal(value: i32) -> &'static str {
    match value {
        2000 => "#NULL!",
        2007 => "#DIV/0!",
        2015 => "#VALUE!",
        2023 => "#REF!",
        2029 => "#NAME?",
        2036 => "#NUM!",
        2042 => "#N/A",
        2043 => "#GETTING_DATA",
        _ => "#VALUE!",
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::fs::File;
    use std::io::Write;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    use zip::CompressionMethod;
    use zip::read::ZipArchive;
    use zip::write::{FileOptions, ZipWriter};

    use crate::excel::model::WorksheetCollection;

    use super::{
        CellValue, ExcelPersistenceError, WorkbookFileFormat, WorkbookModel, WorksheetModel,
        build_content_types_xml, build_root_relationships_xml, build_workbook_relationships_xml,
        build_workbook_xml, build_worksheet_xml, load_workbook_from_path, save_workbook_to_path,
    };

    #[test]
    fn xlsx_roundtrip_preserves_sheet_names_and_scalar_values() {
        let root = temp_excel_dir("xlsx_roundtrip");
        let path = root.join("roundtrip.xlsx");
        let workbook = sample_workbook("roundtrip.xlsx");

        save_workbook_to_path(&workbook, &path, None).unwrap();
        let loaded = load_workbook_from_path(&path).unwrap();

        assert_eq!(loaded.name, "roundtrip.xlsx");
        assert_eq!(loaded.worksheets.count(), 2);
        assert_eq!(loaded.worksheets.get(0).unwrap().name, "Summary");
        assert_eq!(
            loaded.worksheets.get(0).unwrap().cell(1, 1),
            CellValue::String("Name".to_string())
        );
        assert_eq!(
            loaded.worksheets.get(0).unwrap().cell(2, 2),
            CellValue::Number(12.0)
        );
        assert_eq!(
            loaded.worksheets.get(1).unwrap().cell(3, 1),
            CellValue::Boolean(true)
        );

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn formulas_are_loaded_as_text_values() {
        let root = temp_excel_dir("xlsx_formula_text");
        let path = root.join("formula.xlsx");
        write_fixture_package(&path, WorkbookFileFormat::Xlsx, true).unwrap();

        let loaded = load_workbook_from_path(&path).unwrap();
        assert_eq!(
            loaded.worksheets.get(0).unwrap().cell(2, 3),
            CellValue::String("=SUM(B2:B2)".to_string())
        );

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn xlsm_save_requires_macro_template_source() {
        let root = temp_excel_dir("xlsm_requires_template");
        let path = root.join("book.xlsm");
        let err = save_workbook_to_path(&sample_workbook("book.xlsm"), &path, None).unwrap_err();
        assert!(matches!(err, ExcelPersistenceError::InvalidPackage(_)));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn xlsm_roundtrip_preserves_unmodeled_package_entries() {
        let root = temp_excel_dir("xlsm_roundtrip");
        let path = root.join("macro.xlsm");
        write_fixture_package(&path, WorkbookFileFormat::Xlsm, false).unwrap();

        let mut loaded = load_workbook_from_path(&path).unwrap();
        loaded.worksheets.get_mut(0).unwrap().set_cell(
            4,
            1,
            CellValue::String("Persisted".to_string()),
        );
        save_workbook_to_path(&loaded, &path, loaded.path.as_deref().map(Path::new)).unwrap();

        let file = File::open(&path).unwrap();
        let mut archive = ZipArchive::new(file).unwrap();
        assert!(archive.by_name("xl/vbaProject.bin").is_ok());

        let reloaded = load_workbook_from_path(&path).unwrap();
        assert_eq!(
            reloaded.worksheets.get(0).unwrap().cell(4, 1),
            CellValue::String("Persisted".to_string())
        );

        let _ = fs::remove_dir_all(root);
    }

    fn sample_workbook(name: &str) -> WorkbookModel {
        let mut summary = WorksheetModel::new("Summary");
        summary.set_cell(1, 1, CellValue::String("Name".to_string()));
        summary.set_cell(1, 2, CellValue::String("Qty".to_string()));
        summary.set_cell(2, 1, CellValue::String("Widget".to_string()));
        summary.set_cell(2, 2, CellValue::Number(12.0));

        let mut flags = WorksheetModel::new("Flags");
        flags.set_cell(3, 1, CellValue::Boolean(true));

        WorkbookModel {
            name: name.to_string(),
            path: None,
            saved: false,
            worksheets: WorksheetCollection::from_vec(vec![summary, flags]),
            active_sheet_index: Some(0),
            selection: Some(crate::excel::model::SelectionState::new(
                0,
                crate::excel::model::RangeRef::single_cell(1, 1),
            )),
        }
    }

    fn write_fixture_package(
        path: &Path,
        format: WorkbookFileFormat,
        include_formula: bool,
    ) -> Result<(), ExcelPersistenceError> {
        let workbook = sample_workbook(match format {
            WorkbookFileFormat::Xlsx => "fixture.xlsx",
            WorkbookFileFormat::Xlsm => "fixture.xlsm",
        });
        let file = File::create(path)?;
        let mut writer = ZipWriter::new(file);
        let options = FileOptions::default().compression_method(CompressionMethod::Deflated);

        writer.start_file("[Content_Types].xml", options)?;
        writer.write_all(
            build_content_types_xml(&workbook, format, None)
                .replace(
                    "</Types>",
                    if format == WorkbookFileFormat::Xlsm {
                        r#"<Default Extension="bin" ContentType="application/vnd.ms-office.vbaProject"/><Override PartName="/xl/vbaProject.bin" ContentType="application/vnd.ms-office.vbaProject"/></Types>"#
                    } else {
                        "</Types>"
                    },
                )
                .as_bytes(),
        )?;

        writer.start_file("_rels/.rels", options)?;
        writer.write_all(build_root_relationships_xml(None).as_bytes())?;
        writer.start_file("xl/workbook.xml", options)?;
        writer.write_all(build_workbook_xml(&workbook).as_bytes())?;
        writer.start_file("xl/_rels/workbook.xml.rels", options)?;
        let rels = build_workbook_relationships_xml(&workbook, None).replace(
            "</Relationships>",
            if format == WorkbookFileFormat::Xlsm {
                r#"<Relationship Id="rId99" Type="http://schemas.microsoft.com/office/2006/relationships/vbaProject" Target="vbaProject.bin"/></Relationships>"#
            } else {
                "</Relationships>"
            },
        );
        writer.write_all(rels.as_bytes())?;

        for (index, worksheet) in workbook.worksheets.iter().enumerate() {
            writer.start_file(format!("xl/worksheets/sheet{}.xml", index + 1), options)?;
            let mut xml = build_worksheet_xml(worksheet)?;
            if include_formula && index == 0 {
                xml = xml.replace(
                    "</sheetData>",
                    r#"<row r="2"><c r="C2"><f>SUM(B2:B2)</f><v>12</v></c></row></sheetData>"#,
                );
            }
            writer.write_all(xml.as_bytes())?;
        }

        if format == WorkbookFileFormat::Xlsm {
            writer.start_file("xl/vbaProject.bin", options)?;
            writer.write_all(&[1_u8, 2, 3, 4])?;
        }

        writer.finish()?;
        Ok(())
    }

    fn temp_excel_dir(label: &str) -> PathBuf {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let mut dir = std::env::temp_dir();
        dir.push(format!(
            "vba_excel_persistence_{label}_{}_{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }
}
