use std::path::{Path, PathBuf};

use crate::bytecode::module::BytecodeModule;
use crate::frontend::diagnostic::Diagnostic;
use crate::frontend::source_text::SourceSpan;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectFileKind {
    Module,
    Class,
    Form,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectFile {
    pub logical_name: String,
    pub path: PathBuf,
    pub kind: ProjectFileKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectStartup {
    SubMain(String),
    Form(String),
    Other(String),
}

impl ProjectStartup {
    pub fn entry_point(&self) -> String {
        match self {
            Self::SubMain(name) | Self::Form(name) | Self::Other(name) => name.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectReference {
    pub raw: String,
    pub guid: Option<String>,
    pub version: Option<String>,
    pub path: Option<PathBuf>,
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectComponent {
    pub raw: String,
    pub guid: Option<String>,
    pub version: Option<String>,
    pub path: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectResource {
    pub kind: String,
    pub path: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormResourceRef {
    pub relative_path: String,
    pub offset: u32,
    pub span: SourceSpan,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrxEncoding {
    LengthPrefixedU32,
    LengthPrefixedU16,
    RawTail,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrxEntry {
    pub offset: u32,
    pub encoding: FrxEncoding,
    pub payload: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrxResourceFile {
    pub path: PathBuf,
    pub data: Vec<u8>,
    pub entries: Vec<FrxEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormProperty {
    pub name: String,
    pub value: FormPropertyValue,
    pub span: SourceSpan,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FormPropertyValue {
    Scalar(String),
    ResourceRef(FormResourceRef),
    Block(Vec<FormProperty>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormObject {
    pub type_name: String,
    pub name: String,
    pub properties: Vec<FormProperty>,
    pub children: Vec<FormObject>,
    pub span: SourceSpan,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectForm {
    pub logical_name: String,
    pub path: PathBuf,
    pub designer_root: FormObject,
    pub preamble_lines: Vec<String>,
    pub attribute_lines: Vec<String>,
    pub code_behind: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectDefinition {
    pub root_dir: PathBuf,
    pub startup: ProjectStartup,
    pub files: Vec<ProjectFile>,
    pub forms: Vec<ProjectForm>,
    pub frx_files: Vec<FrxResourceFile>,
    pub references: Vec<ProjectReference>,
    pub components: Vec<ProjectComponent>,
    pub resources: Vec<ProjectResource>,
    pub settings: Vec<(String, String)>,
}

impl ProjectDefinition {
    pub fn single_module(path: &Path) -> Self {
        let logical_name = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("Main")
            .to_string();
        Self {
            root_dir: path
                .parent()
                .unwrap_or_else(|| Path::new("."))
                .to_path_buf(),
            startup: ProjectStartup::SubMain("Main".to_string()),
            files: vec![ProjectFile {
                logical_name,
                path: path.to_path_buf(),
                kind: ProjectFileKind::Module,
            }],
            forms: Vec::new(),
            frx_files: Vec::new(),
            references: Vec::new(),
            components: Vec::new(),
            resources: Vec::new(),
            settings: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProjectDiagnostic {
    pub path: Option<PathBuf>,
    pub diagnostic: Diagnostic,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProjectCompileResult {
    pub definition: ProjectDefinition,
    pub entry_point: String,
    pub module: BytecodeModule,
    pub diagnostics: Vec<ProjectDiagnostic>,
}
