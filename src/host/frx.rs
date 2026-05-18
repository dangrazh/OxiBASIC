use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::host::ProjectDiagnostic;
use crate::host::project::{
    FormObject, FormProperty, FormPropertyValue, FrxEncoding, FrxEntry, FrxResourceFile,
    ProjectForm,
};

pub fn load_form_frx_files(
    forms: &[ProjectForm],
    diagnostics: &mut Vec<ProjectDiagnostic>,
) -> Vec<FrxResourceFile> {
    let mut references_by_file: BTreeMap<PathBuf, Vec<u32>> = BTreeMap::new();
    for form in forms {
        for (path, offset, span) in form_resource_references(form) {
            references_by_file
                .entry(path)
                .or_default()
                .push_with_no_duplicates(offset, span);
        }
    }

    let mut files = Vec::new();
    for (path, offsets) in references_by_file {
        match fs::read(&path) {
            Ok(data) => {
                let mut entries = Vec::new();
                for offset in offsets {
                    match decode_frx_entry(&data, offset) {
                        Ok(entry) => entries.push(entry),
                        Err(message) => diagnostics.push(ProjectDiagnostic {
                            path: Some(path.clone()),
                            diagnostic: crate::frontend::diagnostic::Diagnostic::error(
                                message,
                                builtin_span(),
                            ),
                        }),
                    }
                }
                files.push(FrxResourceFile {
                    path,
                    data,
                    entries,
                });
            }
            Err(error) => diagnostics.push(ProjectDiagnostic {
                path: Some(path.clone()),
                diagnostic: crate::frontend::diagnostic::Diagnostic::error(
                    format!(
                        "failed to read `.frx` resource `{}`: {error}",
                        path.display()
                    ),
                    builtin_span(),
                ),
            }),
        }
    }

    files
}

pub fn form_resource_references(
    form: &ProjectForm,
) -> Vec<(PathBuf, u32, crate::frontend::source_text::SourceSpan)> {
    let mut refs = Vec::new();
    collect_object_refs(&form.path, &form.designer_root, &mut refs);
    refs
}

fn collect_object_refs(
    form_path: &Path,
    object: &FormObject,
    refs: &mut Vec<(PathBuf, u32, crate::frontend::source_text::SourceSpan)>,
) {
    for property in &object.properties {
        collect_property_refs(form_path, property, refs);
    }
    for child in &object.children {
        collect_object_refs(form_path, child, refs);
    }
}

fn collect_property_refs(
    form_path: &Path,
    property: &FormProperty,
    refs: &mut Vec<(PathBuf, u32, crate::frontend::source_text::SourceSpan)>,
) {
    match &property.value {
        FormPropertyValue::ResourceRef(reference) => {
            let path = resolve_frx_path(form_path, &reference.relative_path);
            refs.push((path, reference.offset, reference.span));
        }
        FormPropertyValue::Block(entries) => {
            for entry in entries {
                collect_property_refs(form_path, entry, refs);
            }
        }
        FormPropertyValue::Scalar(_) => {}
    }
}

fn resolve_frx_path(form_path: &Path, relative_path: &str) -> PathBuf {
    let relative = PathBuf::from(relative_path.replace('\\', "/"));
    if relative.is_absolute() {
        relative
    } else {
        form_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join(relative)
    }
}

fn decode_frx_entry(data: &[u8], offset: u32) -> Result<FrxEntry, String> {
    let offset = offset as usize;
    if offset >= data.len() {
        return Err(format!(
            "`.frx` entry offset {:X} is out of range for file length {}",
            offset,
            data.len()
        ));
    }

    if let Some(entry) = try_decode_u32_length_prefixed(data, offset) {
        return Ok(entry);
    }
    if let Some(entry) = try_decode_u16_length_prefixed(data, offset) {
        return Ok(entry);
    }

    Ok(FrxEntry {
        offset: offset as u32,
        encoding: FrxEncoding::RawTail,
        payload: data[offset..].to_vec(),
    })
}

fn try_decode_u32_length_prefixed(data: &[u8], offset: usize) -> Option<FrxEntry> {
    let len_bytes = data.get(offset..offset + 4)?;
    let len = u32::from_le_bytes(len_bytes.try_into().ok()?) as usize;
    let payload_start = offset + 4;
    let payload_end = payload_start.checked_add(len)?;
    let payload = data.get(payload_start..payload_end)?;
    Some(FrxEntry {
        offset: offset as u32,
        encoding: FrxEncoding::LengthPrefixedU32,
        payload: payload.to_vec(),
    })
}

fn try_decode_u16_length_prefixed(data: &[u8], offset: usize) -> Option<FrxEntry> {
    let len_bytes = data.get(offset..offset + 2)?;
    let len = u16::from_le_bytes(len_bytes.try_into().ok()?) as usize;
    let payload_start = offset + 2;
    let payload_end = payload_start.checked_add(len)?;
    let payload = data.get(payload_start..payload_end)?;
    Some(FrxEntry {
        offset: offset as u32,
        encoding: FrxEncoding::LengthPrefixedU16,
        payload: payload.to_vec(),
    })
}

fn builtin_span() -> crate::frontend::source_text::SourceSpan {
    crate::frontend::source_text::SourceSpan {
        start: crate::frontend::source_text::SourceLocation {
            offset: 0,
            line: 1,
            column: 1,
        },
        end: crate::frontend::source_text::SourceLocation {
            offset: 0,
            line: 1,
            column: 1,
        },
    }
}

trait PushUniqueOffset {
    fn push_with_no_duplicates(
        &mut self,
        offset: u32,
        _span: crate::frontend::source_text::SourceSpan,
    );
}

impl PushUniqueOffset for Vec<u32> {
    fn push_with_no_duplicates(
        &mut self,
        offset: u32,
        _span: crate::frontend::source_text::SourceSpan,
    ) {
        if !self.contains(&offset) {
            self.push(offset);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use crate::host::frm::parse_frm_document;
    use crate::host::frx::load_form_frx_files;
    use crate::host::project::FrxEncoding;

    #[test]
    fn loads_referenced_frx_entries() {
        let root = std::env::temp_dir().join(format!(
            "vba_frx_test_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let frm_path = root.join("form1.frm");
        let frx_path = root.join("form1.frx");
        fs::write(
            &frm_path,
            "VERSION 5.00\nBegin VB.Form Form1\n   Icon = \"form1.frx\":0000\nEnd\n",
        )
        .unwrap();
        fs::write(&frx_path, [3u8, 0, 0, 0, 1, 2, 3]).unwrap();

        let parsed =
            parse_frm_document(&frm_path, "Form1", &fs::read_to_string(&frm_path).unwrap());
        let form = parsed.form.unwrap();
        let mut diagnostics = Vec::new();
        let files = load_form_frx_files(&[form], &mut diagnostics);

        assert!(diagnostics.is_empty(), "{diagnostics:#?}");
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].entries.len(), 1);
        assert_eq!(files[0].entries[0].encoding, FrxEncoding::LengthPrefixedU32);
        assert_eq!(files[0].entries[0].payload, vec![1, 2, 3]);

        let _ = fs::remove_dir_all(root);
    }
}
