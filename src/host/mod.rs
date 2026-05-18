mod frm;
mod frx;
mod project;
mod vbp;

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::rc::Weak;

use crate::bytecode::module::BytecodeModule;
use crate::excel::host::ExcelAutomationHost;
use crate::frontend::ast::{
    ArrayBound, CallArg, CaseBlock, ClassDecl, ClassMember, ConstDecl, EnumDecl, EnumMember, EventDecl,
    Expr, Module, ModuleMember, ModuleOption, Parameter, ProcedureDecl, Stmt, TypeDecl, TypeField,
    TypeName, VarDecl,
};
use crate::frontend::conditional::{ConditionalCompileOptions, preprocess_conditionals};
use crate::frontend::diagnostic::Diagnostic;
use crate::frontend::source_text::{SourceLocation, SourceSpan};
use crate::lowering::lower_module;
use crate::parse_module_with_options;
use crate::runtime::automation::{AutomationHost, AutomationRegistry, default_automation_host};
use crate::runtime::object::{
    HostObjectInstance, HostObjectKind, HostProperty, ObjectInstance, ObjectRef,
};
use crate::runtime::reference_cell::ReferenceCell;
use crate::runtime::value::Value;
use crate::semantic::binder::bind_module;
use crate::semantic::scope::normalize_name;
use crate::semantic::symbols::{AutomationGlobalInfo, ComTypeInfo};
use crate::vm::{ExecutionResult, Vm};
pub use frm::parse_frm_document;
pub use frx::{form_resource_references, load_form_frx_files};
use project::ProjectStartup as StartupKind;
pub use project::{
    FormObject, FormProperty, FormPropertyValue, FormResourceRef, FrxEncoding, FrxEntry,
    FrxResourceFile, ProjectCompileResult, ProjectDefinition, ProjectDiagnostic, ProjectFile,
    ProjectFileKind, ProjectFileKind as HostProjectFileKind, ProjectForm, ProjectStartup,
};
pub use vbp::parse_vbp_project;

pub type HostResult<T> = Result<T, HostError>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostError {
    message: String,
}

impl HostError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl std::fmt::Display for HostError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for HostError {}

#[derive(Debug, Clone)]
pub struct HostRuntime {
    pub automation_host: Rc<dyn AutomationHost>,
}

impl Default for HostRuntime {
    fn default() -> Self {
        Self {
            automation_host: default_automation_host(),
        }
    }
}

impl HostRuntime {
    pub fn new(automation_host: Rc<dyn AutomationHost>) -> Self {
        Self { automation_host }
    }

    pub fn with_excel_host() -> Self {
        Self::new(Rc::new(OverlayAutomationHost {
            overlay: ExcelAutomationHost::rc(),
            base: default_automation_host(),
        }))
    }
}

#[derive(Debug, Clone)]
pub struct HostSession {
    compiled: ProjectCompileResult,
    automation_host: Rc<dyn AutomationHost>,
}

impl HostSession {
    pub fn compile(
        path: &Path,
        options: &ConditionalCompileOptions,
        runtime: &HostRuntime,
    ) -> HostResult<Self> {
        let compiled = compile_input_path_in_runtime(path, options, runtime)?;
        if !compiled.diagnostics.is_empty() {
            return Err(HostError::new("compilation failed"));
        }
        let automation_host = overlay_form_runtime(
            runtime.automation_host.clone(),
            &compiled.definition,
            &compiled.module,
        );
        Ok(Self {
            compiled,
            automation_host,
        })
    }

    pub fn compile_in_excel_runtime(
        path: &Path,
        options: &ConditionalCompileOptions,
    ) -> HostResult<Self> {
        Self::compile(path, options, &HostRuntime::with_excel_host())
    }

    pub fn compiled(&self) -> &ProjectCompileResult {
        &self.compiled
    }

    pub fn run(&self) -> HostResult<ExecutionResult> {
        let vm = Vm;
        match &self.compiled.definition.startup {
            StartupKind::SubMain(_) | StartupKind::Other(_) => vm
                .execute_module_with_output_in_host(
                    &self.compiled.module,
                    &self.compiled.entry_point,
                    self.automation_host.clone(),
                )
                .map_err(|error| HostError::new(format!("runtime error: {error}"))),
            StartupKind::Form(name) => run_startup_form_lifecycle(
                &vm,
                &self.compiled.module,
                self.automation_host.clone(),
                name,
            )
            .map_err(|error| HostError::new(format!("runtime error: {error}"))),
        }
    }

    pub fn trigger_event(
        &self,
        form_name: &str,
        target_name: Option<&str>,
        event_name: &str,
        index: Option<i64>,
    ) -> HostResult<ExecutionResult> {
        let vm = Vm;
        let form = self
            .automation_host
            .global_object(form_name)
            .map_err(|error| HostError::new(format!("runtime error: {error}")))?
            .ok_or_else(|| HostError::new(format!("host form `{form_name}` was not available")))?;
        trigger_host_event(
            &vm,
            &self.compiled.module,
            self.automation_host.clone(),
            &form,
            target_name,
            event_name,
            index,
        )
        .map_err(|error| HostError::new(format!("runtime error: {error}")))
    }
}

pub fn compile_input_path(path: &Path) -> HostResult<ProjectCompileResult> {
    compile_input_path_with_options(path, &ConditionalCompileOptions::default())
}

pub fn compile_input_path_with_options(
    path: &Path,
    options: &ConditionalCompileOptions,
) -> HostResult<ProjectCompileResult> {
    compile_input_path_with_com_types(path, options, HashMap::new())
}

pub fn run_input_path(path: &Path) -> HostResult<ExecutionResult> {
    run_input_path_with_options(path, &ConditionalCompileOptions::default())
}

pub fn compile_input_path_in_runtime(
    path: &Path,
    options: &ConditionalCompileOptions,
    runtime: &HostRuntime,
) -> HostResult<ProjectCompileResult> {
    let com_types = runtime
        .automation_host
        .known_type_infos()
        .into_iter()
        .map(|info| (normalize_name(&info.name), info))
        .collect();
    let automation_globals = runtime
        .automation_host
        .known_globals()
        .into_iter()
        .map(|info| (normalize_name(&info.name), info))
        .collect();
    compile_input_path_with_com_context(path, options, com_types, automation_globals)
}

pub fn run_input_path_with_options(
    path: &Path,
    options: &ConditionalCompileOptions,
) -> HostResult<ExecutionResult> {
    run_input_path_in_runtime(path, options, &HostRuntime::default())
}

pub fn run_input_path_in_runtime(
    path: &Path,
    options: &ConditionalCompileOptions,
    runtime: &HostRuntime,
) -> HostResult<ExecutionResult> {
    let compiled = compile_input_path_in_runtime(path, options, runtime)?;
    if !compiled.diagnostics.is_empty() {
        return Err(HostError::new("compilation failed"));
    }

    let vm = Vm;
    let automation_host = overlay_form_runtime(
        runtime.automation_host.clone(),
        &compiled.definition,
        &compiled.module,
    );
    match &compiled.definition.startup {
        StartupKind::SubMain(_) | StartupKind::Other(_) => vm
            .execute_module_with_output_in_host(
                &compiled.module,
                &compiled.entry_point,
                automation_host,
            )
            .map_err(|error| HostError::new(format!("runtime error: {error}"))),
        StartupKind::Form(name) => {
            run_startup_form_lifecycle(&vm, &compiled.module, automation_host, name)
                .map_err(|error| HostError::new(format!("runtime error: {error}")))
        }
    }
}

pub fn compile_input_path_in_excel_runtime(
    path: &Path,
    options: &ConditionalCompileOptions,
) -> HostResult<ProjectCompileResult> {
    compile_input_path_in_runtime(path, options, &HostRuntime::with_excel_host())
}

pub fn run_input_path_in_excel_runtime(
    path: &Path,
    options: &ConditionalCompileOptions,
) -> HostResult<ExecutionResult> {
    run_input_path_in_runtime(path, options, &HostRuntime::with_excel_host())
}

pub fn compile_input_path_in_excel_runtime_default(
    path: &Path,
) -> HostResult<ProjectCompileResult> {
    compile_input_path_in_excel_runtime(path, &ConditionalCompileOptions::default())
}

pub fn run_input_path_in_excel_runtime_default(path: &Path) -> HostResult<ExecutionResult> {
    run_input_path_in_excel_runtime(path, &ConditionalCompileOptions::default())
}

fn compile_input_path_with_com_types(
    path: &Path,
    options: &ConditionalCompileOptions,
    com_types: HashMap<String, ComTypeInfo>,
) -> HostResult<ProjectCompileResult> {
    compile_input_path_with_com_context(path, options, com_types, HashMap::new())
}

fn compile_input_path_with_com_context(
    path: &Path,
    options: &ConditionalCompileOptions,
    com_types: HashMap<String, ComTypeInfo>,
    automation_globals: HashMap<String, AutomationGlobalInfo>,
) -> HostResult<ProjectCompileResult> {
    match extension(path).as_deref() {
        Some("vbp") => compile_vbp_path(path, options, com_types, automation_globals),
        Some("bas") => compile_single_module_path(path, options, com_types, automation_globals),
        Some("frm") => compile_single_form_path(path, options, com_types, automation_globals),
        Some(other) => Err(HostError::new(format!(
            "unsupported input `{}` with extension `.{other}`",
            path.display()
        ))),
        None => Err(HostError::new(format!(
            "unsupported input `{}` without a file extension",
            path.display()
        ))),
    }
}

fn compile_single_module_path(
    path: &Path,
    options: &ConditionalCompileOptions,
    com_types: HashMap<String, ComTypeInfo>,
    automation_globals: HashMap<String, AutomationGlobalInfo>,
) -> HostResult<ProjectCompileResult> {
    let source = fs::read_to_string(path)
        .map_err(|error| HostError::new(format!("failed to read `{}`: {error}", path.display())))?;
    let mut diagnostics = Vec::new();
    let prepared = prepare_standard_module_source(&source);
    let parsed = parse_module_with_options(&prepared.text, options);
    diagnostics.extend(
        parsed
            .diagnostics
            .into_iter()
            .map(|diagnostic| translate_diagnostic_lines(diagnostic, &prepared.line_map))
            .map(|diagnostic| ProjectDiagnostic {
                path: Some(path.to_path_buf()),
                diagnostic,
            }),
    );

    if !diagnostics.is_empty() {
        return Ok(ProjectCompileResult {
            definition: ProjectDefinition::single_module(path),
            entry_point: "Main".to_string(),
            module: empty_bytecode_module(),
            diagnostics,
        });
    }

    compile_merged_module(
        ProjectDefinition::single_module(path),
        parsed.module,
        Vec::new(),
        Some(path.to_path_buf()),
        HashMap::from([(path.to_path_buf(), prepared.line_map)]),
        diagnostics,
        com_types,
        automation_globals,
    )
}

fn compile_single_form_path(
    path: &Path,
    options: &ConditionalCompileOptions,
    com_types: HashMap<String, ComTypeInfo>,
    automation_globals: HashMap<String, AutomationGlobalInfo>,
) -> HostResult<ProjectCompileResult> {
    let source = fs::read_to_string(path)
        .map_err(|error| HostError::new(format!("failed to read `{}`: {error}", path.display())))?;
    let logical_name = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("Form")
        .to_string();
    let parsed_form = frm::parse_frm_document(path, &logical_name, &source);
    let mut diagnostics: Vec<ProjectDiagnostic> = parsed_form
        .diagnostics
        .into_iter()
        .map(|diagnostic| ProjectDiagnostic {
            path: Some(path.to_path_buf()),
            diagnostic,
        })
        .collect();
    let definition = ProjectDefinition {
        root_dir: path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf(),
        startup: ProjectStartup::SubMain("Main".to_string()),
        files: vec![ProjectFile {
            logical_name: logical_name.clone(),
            path: path.to_path_buf(),
            kind: ProjectFileKind::Form,
        }],
        forms: parsed_form.form.iter().cloned().collect(),
        frx_files: Vec::new(),
        references: Vec::new(),
        components: Vec::new(),
        resources: Vec::new(),
        settings: Vec::new(),
    };

    if !diagnostics.is_empty() {
        return Ok(ProjectCompileResult {
            definition,
            entry_point: "Main".to_string(),
            module: empty_bytecode_module(),
            diagnostics,
        });
    }

    let frx_files = frx::load_form_frx_files(&definition.forms, &mut diagnostics);
    let mut definition = definition;
    definition.frx_files = frx_files;
    diagnostics.extend(designer_model_diagnostics(&definition.forms));
    if !diagnostics.is_empty() {
        return Ok(ProjectCompileResult {
            definition,
            entry_point: "Main".to_string(),
            module: empty_bytecode_module(),
            diagnostics,
        });
    }

    let prepared = prepare_form_compile_source(
        parsed_form
            .form
            .as_ref()
            .expect("form document should exist without diagnostics"),
        &source,
    );
    let parsed = parse_module_with_options(&prepared.text, options);
    diagnostics.extend(
        parsed
            .diagnostics
            .into_iter()
            .map(|diagnostic| translate_diagnostic_lines(diagnostic, &prepared.line_map))
            .map(|diagnostic| ProjectDiagnostic {
                path: Some(path.to_path_buf()),
                diagnostic,
            }),
    );
    if !diagnostics.is_empty() {
        return Ok(ProjectCompileResult {
            definition,
            entry_point: "Main".to_string(),
            module: empty_bytecode_module(),
            diagnostics,
        });
    }

    compile_merged_module(
        definition,
        parsed.module,
        Vec::new(),
        Some(path.to_path_buf()),
        HashMap::from([(path.to_path_buf(), prepared.line_map)]),
        diagnostics,
        com_types,
        automation_globals,
    )
}

fn compile_vbp_path(
    path: &Path,
    options: &ConditionalCompileOptions,
    com_types: HashMap<String, ComTypeInfo>,
    automation_globals: HashMap<String, AutomationGlobalInfo>,
) -> HostResult<ProjectCompileResult> {
    let source = fs::read_to_string(path)
        .map_err(|error| HostError::new(format!("failed to read `{}`: {error}", path.display())))?;
    let root_dir = path.parent().unwrap_or_else(|| Path::new("."));
    let mut definition = parse_vbp_project(&source, root_dir)?;
    let mut diagnostics = project_host_diagnostics(&definition, Some(path.to_path_buf()));
    let loaded = load_and_merge_project_modules(&definition, &mut diagnostics, options)?;
    definition.forms = loaded.forms;
    definition.frx_files = loaded.frx_files;
    diagnostics.extend(designer_model_diagnostics(&definition.forms));
    if let StartupKind::Form(name) = &definition.startup {
        if !definition.forms.iter().any(|form| {
            form.logical_name.eq_ignore_ascii_case(name)
                || form.designer_root.name.eq_ignore_ascii_case(name)
        }) {
            diagnostics.push(ProjectDiagnostic {
                path: Some(path.to_path_buf()),
                diagnostic: Diagnostic::error(
                    format!(
                        "startup form `{name}` is declared by the project, but no matching `.frm` file was loaded"
                    ),
                    builtin_span(),
                ),
            });
        }
    }
    compile_merged_module(
        definition,
        loaded.module,
        loaded.member_paths,
        Some(path.to_path_buf()),
        loaded.line_maps,
        diagnostics,
        com_types,
        automation_globals,
    )
}

struct ProjectLoadResult {
    module: Module,
    member_paths: Vec<PathBuf>,
    forms: Vec<ProjectForm>,
    frx_files: Vec<FrxResourceFile>,
    line_maps: HashMap<PathBuf, Vec<Option<usize>>>,
}

#[derive(Debug, Clone)]
pub(crate) struct PreparedSource {
    pub text: String,
    pub line_map: Vec<Option<usize>>,
}

fn load_and_merge_project_modules(
    definition: &ProjectDefinition,
    diagnostics: &mut Vec<ProjectDiagnostic>,
    options: &ConditionalCompileOptions,
) -> HostResult<ProjectLoadResult> {
    let mut module_options = Vec::new();
    let mut members = Vec::new();
    let mut member_paths = Vec::new();
    let mut forms = Vec::new();
    let mut line_maps = HashMap::new();
    let mut merged_offset_base = 0usize;

    for file in &definition.files {
        let source = fs::read_to_string(&file.path).map_err(|error| {
            HostError::new(format!("failed to read `{}`: {error}", file.path.display()))
        })?;
        let prepared = if matches!(file.kind, ProjectFileKind::Form) {
            let parsed_form =
                frm::parse_frm_document(&file.path, file.logical_name.as_str(), &source);
            diagnostics.extend(parsed_form.diagnostics.into_iter().map(|diagnostic| {
                ProjectDiagnostic {
                    path: Some(file.path.clone()),
                    diagnostic,
                }
            }));
            let Some(form) = parsed_form.form else {
                continue;
            };
            let prepared = prepare_form_compile_source(&form, &source);
            forms.push(form);
            prepared
        } else {
            prepare_source_for_compile(file, &source, options)
        };
        line_maps.insert(file.path.clone(), prepared.line_map.clone());
        let mut parsed = parse_module_with_options(&prepared.text, options);
        diagnostics.extend(
            parsed
                .diagnostics
                .into_iter()
                .map(|diagnostic| translate_diagnostic_lines(diagnostic, &prepared.line_map))
                .map(|diagnostic| ProjectDiagnostic {
                    path: Some(file.path.clone()),
                    diagnostic,
                }),
        );
        shift_module_offsets(&mut parsed.module, merged_offset_base);
        merged_offset_base += prepared.text.len() + 1;
        module_options.extend(parsed.module.options);
        let member_count = parsed.module.members.len();
        members.extend(parsed.module.members);
        member_paths.extend(std::iter::repeat_n(file.path.clone(), member_count));
    }

    let frx_files = frx::load_form_frx_files(&forms, diagnostics);

    Ok(ProjectLoadResult {
        module: Module {
            options: module_options,
            members,
        },
        member_paths,
        forms,
        frx_files,
        line_maps,
    })
}

fn compile_merged_module(
    definition: ProjectDefinition,
    merged: Module,
    member_paths: Vec<PathBuf>,
    fallback_path: Option<PathBuf>,
    line_maps: HashMap<PathBuf, Vec<Option<usize>>>,
    mut diagnostics: Vec<ProjectDiagnostic>,
    com_types: HashMap<String, ComTypeInfo>,
    mut automation_globals: HashMap<String, AutomationGlobalInfo>,
) -> HostResult<ProjectCompileResult> {
    let entry_point = definition.startup.entry_point();
    for form in &definition.forms {
        automation_globals
            .entry(normalize_name(&form.designer_root.name))
            .or_insert_with(|| AutomationGlobalInfo {
                name: form.designer_root.name.clone(),
                object_class: String::new(),
            });
    }
    for (name, object_class) in [("Forms", ""), ("App", ""), ("Screen", "")] {
        automation_globals
            .entry(normalize_name(name))
            .or_insert_with(|| AutomationGlobalInfo {
                name: name.to_string(),
                object_class: object_class.to_string(),
            });
    }
    if diagnostics.is_empty() {
        let bound = if com_types.is_empty() && automation_globals.is_empty() {
            bind_module(&merged)
        } else {
            crate::semantic::binder::bind_module_with_com_context(
                &merged,
                com_types,
                automation_globals,
            )
        };
        diagnostics.extend(bound.diagnostics.into_iter().map(|diagnostic| {
            let path = find_diagnostic_source(&diagnostic, &merged.members, &member_paths)
                .or_else(|| fallback_path.clone());
            let diagnostic = path
                .as_ref()
                .and_then(|path| line_maps.get(path))
                .map_or(diagnostic.clone(), |line_map| {
                    translate_diagnostic_lines(diagnostic, line_map)
                });
            ProjectDiagnostic { path, diagnostic }
        }));

        if diagnostics.is_empty() {
            let lowered = lower_module(&bound.module);
            diagnostics.extend(lowered.diagnostics.into_iter().map(|diagnostic| {
                let path = find_diagnostic_source(&diagnostic, &merged.members, &member_paths)
                    .or_else(|| fallback_path.clone());
                let diagnostic = path
                    .as_ref()
                    .and_then(|path| line_maps.get(path))
                    .map_or(diagnostic.clone(), |line_map| {
                        translate_diagnostic_lines(diagnostic, line_map)
                    });
                ProjectDiagnostic { path, diagnostic }
            }));

            if diagnostics.is_empty() {
                return Ok(ProjectCompileResult {
                    definition,
                    entry_point,
                    module: lowered.module,
                    diagnostics,
                });
            }
        }
    }

    Ok(ProjectCompileResult {
        definition,
        entry_point,
        module: empty_bytecode_module(),
        diagnostics,
    })
}

pub(crate) fn prepare_source(file: &ProjectFile, source: &str) -> String {
    prepare_source_for_compile(file, source, &ConditionalCompileOptions::default()).text
}

pub(crate) fn prepare_source_for_compile(
    file: &ProjectFile,
    source: &str,
    options: &ConditionalCompileOptions,
) -> PreparedSource {
    match file.kind {
        ProjectFileKind::Module => prepare_standard_module_source(source),
        ProjectFileKind::Class => prepare_class_source(file.logical_name.as_str(), source, options),
        ProjectFileKind::Form => prepare_standard_module_source(source),
    }
}

pub(crate) fn prepare_form_source(form: &ProjectForm) -> String {
    let mut source = String::new();
    for attribute in &form.attribute_lines {
        source.push_str(attribute);
        source.push('\n');
    }
    for control_name in collect_form_control_names(&form.designer_root) {
        source.push_str(&format!("Dim {control_name} As Object\n"));
    }
    if !form.code_behind.is_empty() {
        source.push_str(&form.code_behind);
        if !form.code_behind.ends_with('\n') {
            source.push('\n');
        }
    }
    wrap_class_module(form.designer_root.name.as_str(), &source)
}

pub(crate) fn wrap_class_module(class_name: &str, source: &str) -> String {
    prepare_class_source(class_name, source, &ConditionalCompileOptions::default()).text
}

fn prepare_form_compile_source(form: &ProjectForm, original_source: &str) -> PreparedSource {
    let original_lines: Vec<String> = original_source.lines().map(str::to_string).collect();
    let mut source_lines: Vec<(String, Option<usize>)> = Vec::new();
    for attribute in &form.attribute_lines {
        let original_line = original_lines
            .iter()
            .position(|line| line.trim() == attribute.trim())
            .map(|index| index + 1);
        source_lines.push((attribute.clone(), original_line));
    }
    for control_name in collect_form_control_names(&form.designer_root) {
        source_lines.push((format!("Dim {control_name} As Object"), None));
    }
    if !form.code_behind.is_empty() {
        let code_start = original_lines
            .iter()
            .enumerate()
            .rev()
            .find_map(|(index, line)| line.trim_start().starts_with("Attribute ").then_some(index + 1))
            .unwrap_or(0);
        for (index, line) in form.code_behind.lines().enumerate() {
            source_lines.push((line.to_string(), Some(code_start + index + 1)));
        }
    }
    wrap_class_source_lines(form.designer_root.name.as_str(), source_lines)
}

fn prepare_standard_module_source(source: &str) -> PreparedSource {
    let text = source
        .lines()
        .map(|line| {
            if line.trim_start().starts_with("Attribute ") {
                String::new()
            } else {
                line.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    PreparedSource {
        line_map: identity_line_map(&text),
        text,
    }
}

fn prepare_class_source(
    class_name: &str,
    source: &str,
    options: &ConditionalCompileOptions,
) -> PreparedSource {
    let preprocessed = preprocess_conditionals(source, options);
    let namespaced_source =
        namespace_private_class_symbols(class_name, &preprocessed.processed_text);
    let source_lines = namespaced_source
        .lines()
        .enumerate()
        .map(|(index, line)| (line.to_string(), Some(index + 1)))
        .collect::<Vec<_>>();
    wrap_class_source_lines(class_name, source_lines)
}

fn wrap_class_source_lines(
    class_name: &str,
    source_lines: Vec<(String, Option<usize>)>,
) -> PreparedSource {
    let mut module_lines = Vec::new();
    let mut body_lines = Vec::new();
    let mut in_procedure = false;
    let mut hoisted_block_end: Option<&'static str> = None;
    let mut index = 0usize;
    while index < source_lines.len() {
        let (line, original_line) = &source_lines[index];
        if !keep_class_source_line(&line) {
            index += 1;
            continue;
        }
        let trimmed = line.trim();

        if !in_procedure {
            if let Some(expected_end) = hoisted_block_end {
                module_lines.push((line.clone(), *original_line));
                if trimmed.eq_ignore_ascii_case(expected_end) {
                    hoisted_block_end = None;
                }
                index += 1;
                continue;
            }

            if trimmed.to_ascii_uppercase().starts_with("#IF ")
                && conditional_block_is_hoistable(&source_lines, index)
            {
                let mut depth = 0usize;
                loop {
                    let (conditional_line, conditional_original_line) = &source_lines[index];
                    let conditional_trimmed = conditional_line.trim();
                    module_lines.push((conditional_line.clone(), *conditional_original_line));
                    if conditional_trimmed.to_ascii_uppercase().starts_with("#IF ") {
                        depth += 1;
                    } else if conditional_trimmed.eq_ignore_ascii_case("#End If") {
                        depth = depth.saturating_sub(1);
                        if depth == 0 {
                            index += 1;
                            break;
                        }
                    }
                    index += 1;
                }
                continue;
            }

            if is_module_option_line(trimmed) || is_hoisted_class_line(trimmed) {
                module_lines.push((line.clone(), *original_line));
                if starts_hoisted_type_or_enum(trimmed) {
                    hoisted_block_end = hoisted_block_terminator(trimmed);
                }
                index += 1;
                continue;
            }
        }

        if starts_with_procedure_declaration(trimmed) {
            in_procedure = true;
        }

        body_lines.push((line.clone(), *original_line));

        if in_procedure && is_end_procedure_line(trimmed) {
            in_procedure = false;
        }
        index += 1;
    }

    let mut wrapped = String::new();
    let mut line_map = Vec::new();
    for (module_line, original_line) in module_lines {
        wrapped.push_str(&module_line);
        wrapped.push('\n');
        line_map.push(original_line);
    }
    wrapped.push_str(&format!("Class {class_name}\n"));
    line_map.push(None);
    for (body_line, original_line) in body_lines {
        wrapped.push_str(&body_line);
        wrapped.push('\n');
        line_map.push(original_line);
    }
    wrapped.push_str("End Class\n");
    line_map.push(None);
    PreparedSource {
        text: wrapped,
        line_map,
    }
}

pub(crate) fn keep_class_source_line(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return true;
    }

    !trimmed.starts_with("VERSION ")
        && !trimmed.eq_ignore_ascii_case("BEGIN")
        && !trimmed.eq_ignore_ascii_case("END")
        && !trimmed.starts_with("Attribute ")
        && !trimmed.contains("MultiUse =")
        && !trimmed.contains("Persistable =")
        && !trimmed.contains("DataBindingBehavior =")
        && !trimmed.contains("DataSourceBehavior =")
        && !trimmed.contains("MTSTransactionMode =")
}

pub(crate) fn is_module_option_line(trimmed: &str) -> bool {
    let upper = trimmed.to_ascii_uppercase();
    upper.starts_with("OPTION ")
}

pub(crate) fn is_hoisted_class_line(trimmed: &str) -> bool {
    let upper = trimmed.to_ascii_uppercase();
    upper.starts_with("#CONST ")
        || upper.starts_with("CONST ")
        || upper.starts_with("PRIVATE CONST ")
        || upper.starts_with("PUBLIC CONST ")
        || upper.starts_with("DECLARE ")
        || upper.starts_with("PRIVATE DECLARE ")
        || upper.starts_with("PUBLIC DECLARE ")
        || upper.starts_with("ENUM ")
        || upper.starts_with("PRIVATE ENUM ")
        || upper.starts_with("PUBLIC ENUM ")
        || upper.starts_with("TYPE ")
        || upper.starts_with("PRIVATE TYPE ")
        || upper.starts_with("PUBLIC TYPE ")
}

fn conditional_block_is_hoistable(
    source_lines: &[(String, Option<usize>)],
    start_index: usize,
) -> bool {
    let mut depth = 0usize;
    let mut saw_content = false;
    let mut hoisted_block_end: Option<&'static str> = None;
    for (line, _) in source_lines.iter().skip(start_index) {
        let trimmed = line.trim();
        let upper = trimmed.to_ascii_uppercase();
        if upper.starts_with("#IF ") {
            depth += 1;
            continue;
        }
        if trimmed.eq_ignore_ascii_case("#Else") || upper.starts_with("#ELSEIF ") {
            continue;
        }
        if trimmed.eq_ignore_ascii_case("#End If") {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return saw_content;
            }
            continue;
        }
        if let Some(expected_end) = hoisted_block_end {
            if trimmed.eq_ignore_ascii_case(expected_end) {
                hoisted_block_end = None;
            }
            continue;
        }
        if trimmed.is_empty() || trimmed.starts_with('\'') {
            continue;
        }
        saw_content = true;
        if !is_hoisted_class_line(trimmed) {
            return false;
        }
        if starts_hoisted_type_or_enum(trimmed) {
            hoisted_block_end = hoisted_block_terminator(trimmed);
        }
    }
    false
}

fn namespace_private_class_symbols(class_name: &str, source: &str) -> String {
    let renames = collect_private_class_symbol_renames(class_name, source);
    if renames.is_empty() {
        return source.to_string();
    }

    source
        .lines()
        .map(|line| rewrite_identifiers(line, &renames))
        .collect::<Vec<_>>()
        .join("\n")
}

fn collect_private_class_symbol_renames(class_name: &str, source: &str) -> Vec<(String, String)> {
    let mut renames = Vec::new();
    let mut block_end: Option<&'static str> = None;
    for line in source.lines() {
        let trimmed = line.trim();
        if let Some(expected_end) = block_end {
            if trimmed.eq_ignore_ascii_case(expected_end) {
                block_end = None;
            }
            continue;
        }
        let upper = trimmed.to_ascii_uppercase();
        let prefix = if upper.starts_with("PRIVATE TYPE ") {
            Some("Private Type ")
        } else if upper.starts_with("PRIVATE ENUM ") {
            Some("Private Enum ")
        } else if upper.starts_with("PRIVATE DECLARE PTRSAFE FUNCTION ") {
            Some("Private Declare PtrSafe Function ")
        } else if upper.starts_with("PRIVATE DECLARE FUNCTION ") {
            Some("Private Declare Function ")
        } else if upper.starts_with("PRIVATE DECLARE PTRSAFE SUB ") {
            Some("Private Declare PtrSafe Sub ")
        } else if upper.starts_with("PRIVATE DECLARE SUB ") {
            Some("Private Declare Sub ")
        } else {
            None
        };
        if let Some(prefix) = prefix {
            let remainder = &trimmed[prefix.len()..];
            let name: String = remainder
                .chars()
                .take_while(|ch| ch.is_ascii_alphanumeric() || *ch == '_')
                .collect();
            if !name.is_empty() {
                renames.push((name.clone(), format!("{class_name}_{name}")));
                block_end = hoisted_block_terminator(trimmed);
            }
        }
    }
    renames
}

fn rewrite_identifiers(line: &str, renames: &[(String, String)]) -> String {
    let mut result = line.to_string();
    for (old_name, new_name) in renames {
        result = replace_identifier(&result, old_name, new_name);
    }
    result
}

fn replace_identifier(text: &str, old_name: &str, new_name: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let old_chars: Vec<char> = old_name.chars().collect();
    let mut result = String::with_capacity(text.len());
    let mut index = 0usize;
    while index < chars.len() {
        let previous = index.checked_sub(1).and_then(|i| chars.get(i)).copied();
        let next = chars.get(index + old_chars.len()).copied();
        if index + old_chars.len() <= chars.len()
            && chars[index..index + old_chars.len()]
                .iter()
                .zip(old_chars.iter())
                .all(|(left, right)| left.eq_ignore_ascii_case(right))
            && is_identifier_boundary(previous)
            && is_identifier_boundary(next)
        {
            result.push_str(new_name);
            index += old_chars.len();
        } else {
            result.push(chars[index]);
            index += 1;
        }
    }
    result
}

fn is_identifier_boundary(ch: Option<char>) -> bool {
    ch.is_none_or(|ch| !(ch.is_ascii_alphanumeric() || ch == '_' || ch == '$'))
}

pub(crate) fn starts_hoisted_type_or_enum(trimmed: &str) -> bool {
    let upper = trimmed.to_ascii_uppercase();
    upper.starts_with("ENUM ")
        || upper.starts_with("PRIVATE ENUM ")
        || upper.starts_with("PUBLIC ENUM ")
        || upper.starts_with("TYPE ")
        || upper.starts_with("PRIVATE TYPE ")
        || upper.starts_with("PUBLIC TYPE ")
}

pub(crate) fn hoisted_block_terminator(trimmed: &str) -> Option<&'static str> {
    let upper = trimmed.to_ascii_uppercase();
    if upper.contains("ENUM ") {
        Some("End Enum")
    } else if upper.contains("TYPE ") {
        Some("End Type")
    } else {
        None
    }
}

pub(crate) fn starts_with_procedure_declaration(trimmed: &str) -> bool {
    let upper = trimmed.to_ascii_uppercase();
    upper.starts_with("SUB ")
        || upper.starts_with("FUNCTION ")
        || upper.starts_with("PROPERTY ")
        || upper.starts_with("PRIVATE SUB ")
        || upper.starts_with("PRIVATE FUNCTION ")
        || upper.starts_with("PRIVATE PROPERTY ")
        || upper.starts_with("PUBLIC SUB ")
        || upper.starts_with("PUBLIC FUNCTION ")
        || upper.starts_with("PUBLIC PROPERTY ")
        || upper.starts_with("FRIEND SUB ")
        || upper.starts_with("FRIEND FUNCTION ")
        || upper.starts_with("FRIEND PROPERTY ")
        || upper.starts_with("STATIC SUB ")
        || upper.starts_with("STATIC FUNCTION ")
        || upper.starts_with("STATIC PROPERTY ")
}

pub(crate) fn is_end_procedure_line(trimmed: &str) -> bool {
    trimmed.eq_ignore_ascii_case("End Sub")
        || trimmed.eq_ignore_ascii_case("End Function")
        || trimmed.eq_ignore_ascii_case("End Property")
}

fn empty_bytecode_module() -> BytecodeModule {
    BytecodeModule {
        version: 1,
        constants: Vec::new(),
        classes: Vec::new(),
        user_types: Vec::new(),
        module_slots: Vec::new(),
        procedures: Vec::new(),
    }
}

fn identity_line_map(text: &str) -> Vec<Option<usize>> {
    (1..=line_count(text)).map(Some).collect()
}

fn line_count(text: &str) -> usize {
    text.bytes().filter(|byte| *byte == b'\n').count() + 1
}

fn translate_diagnostic_lines(diagnostic: Diagnostic, line_map: &[Option<usize>]) -> Diagnostic {
    let span = translate_span_lines(line_map, diagnostic.span).unwrap_or(diagnostic.span);
    Diagnostic {
        severity: diagnostic.severity,
        message: diagnostic.message,
        span,
        suggestion: diagnostic.suggestion,
    }
}

fn shift_module_offsets(module: &mut Module, offset_delta: usize) {
    if offset_delta == 0 {
        return;
    }
    for option in &mut module.options {
        shift_module_option_offsets(option, offset_delta);
    }
    for member in &mut module.members {
        shift_module_member_offsets(member, offset_delta);
    }
}

fn shift_module_option_offsets(option: &mut ModuleOption, offset_delta: usize) {
    match option {
        ModuleOption::Explicit(span)
        | ModuleOption::Base(_, span)
        | ModuleOption::Compare(_, span) => shift_span_offsets(span, offset_delta),
    }
}

fn shift_module_member_offsets(member: &mut ModuleMember, offset_delta: usize) {
    match member {
        ModuleMember::Procedure(decl) => shift_procedure_decl_offsets(decl, offset_delta),
        ModuleMember::Class(decl) => shift_class_decl_offsets(decl, offset_delta),
        ModuleMember::Const(decl) => shift_const_decl_offsets(decl, offset_delta),
        ModuleMember::Enum(decl) => shift_enum_decl_offsets(decl, offset_delta),
        ModuleMember::Type(decl) => shift_type_decl_offsets(decl, offset_delta),
        ModuleMember::Var(decl) => shift_var_decl_offsets(decl, offset_delta),
    }
}

fn shift_const_decl_offsets(decl: &mut ConstDecl, offset_delta: usize) {
    shift_span_offsets(&mut decl.span, offset_delta);
    if let Some(type_name) = &mut decl.type_name {
        shift_type_name_offsets(type_name, offset_delta);
    }
    shift_expr_offsets(&mut decl.value, offset_delta);
}

fn shift_enum_decl_offsets(decl: &mut EnumDecl, offset_delta: usize) {
    shift_span_offsets(&mut decl.span, offset_delta);
    for member in &mut decl.members {
        shift_enum_member_offsets(member, offset_delta);
    }
}

fn shift_enum_member_offsets(member: &mut EnumMember, offset_delta: usize) {
    shift_span_offsets(&mut member.span, offset_delta);
    if let Some(value) = &mut member.value {
        shift_expr_offsets(value, offset_delta);
    }
}

fn shift_type_decl_offsets(decl: &mut TypeDecl, offset_delta: usize) {
    shift_span_offsets(&mut decl.span, offset_delta);
    for field in &mut decl.fields {
        shift_type_field_offsets(field, offset_delta);
    }
}

fn shift_type_field_offsets(field: &mut TypeField, offset_delta: usize) {
    shift_span_offsets(&mut field.span, offset_delta);
    if let Some(bounds) = &mut field.array_bounds {
        for bound in bounds {
            shift_array_bound_offsets(bound, offset_delta);
        }
    }
    if let Some(type_name) = &mut field.type_name {
        shift_type_name_offsets(type_name, offset_delta);
    }
}

fn shift_class_decl_offsets(decl: &mut ClassDecl, offset_delta: usize) {
    shift_span_offsets(&mut decl.span, offset_delta);
    for event in &mut decl.events {
        shift_event_decl_offsets(event, offset_delta);
    }
    for member in &mut decl.members {
        match member {
            ClassMember::Field(field) => shift_var_decl_offsets(field, offset_delta),
            ClassMember::Procedure(procedure) => shift_procedure_decl_offsets(procedure, offset_delta),
        }
    }
}

fn shift_event_decl_offsets(decl: &mut EventDecl, offset_delta: usize) {
    shift_span_offsets(&mut decl.span, offset_delta);
    for param in &mut decl.params {
        shift_parameter_offsets(param, offset_delta);
    }
}

fn shift_procedure_decl_offsets(decl: &mut ProcedureDecl, offset_delta: usize) {
    shift_span_offsets(&mut decl.span, offset_delta);
    for param in &mut decl.params {
        shift_parameter_offsets(param, offset_delta);
    }
    if let Some(type_name) = &mut decl.return_type {
        shift_type_name_offsets(type_name, offset_delta);
    }
    if let Some(external) = &mut decl.external {
        shift_span_offsets(&mut external.span, offset_delta);
    }
    for stmt in &mut decl.body {
        shift_stmt_offsets(stmt, offset_delta);
    }
}

fn shift_parameter_offsets(param: &mut Parameter, offset_delta: usize) {
    shift_span_offsets(&mut param.span, offset_delta);
    if let Some(type_name) = &mut param.type_name {
        shift_type_name_offsets(type_name, offset_delta);
    }
    if let Some(default_value) = &mut param.default_value {
        shift_expr_offsets(default_value, offset_delta);
    }
}

fn shift_type_name_offsets(type_name: &mut TypeName, offset_delta: usize) {
    shift_span_offsets(&mut type_name.span, offset_delta);
}

fn shift_var_decl_offsets(decl: &mut VarDecl, offset_delta: usize) {
    shift_span_offsets(&mut decl.span, offset_delta);
    if let Some(bounds) = &mut decl.array_bounds {
        for bound in bounds {
            shift_array_bound_offsets(bound, offset_delta);
        }
    }
    if let Some(type_name) = &mut decl.type_name {
        shift_type_name_offsets(type_name, offset_delta);
    }
}

fn shift_array_bound_offsets(bound: &mut ArrayBound, offset_delta: usize) {
    shift_span_offsets(&mut bound.span, offset_delta);
    if let Some(lower) = &mut bound.lower {
        shift_expr_offsets(lower, offset_delta);
    }
    shift_expr_offsets(&mut bound.upper, offset_delta);
}

fn shift_stmt_offsets(stmt: &mut Stmt, offset_delta: usize) {
    match stmt {
        Stmt::Label { span, .. }
        | Stmt::VarDeclGroup { span, .. }
        | Stmt::OnErrorResumeNext { span }
        | Stmt::OnErrorGoto0 { span }
        | Stmt::OnErrorGotoLabel { span, .. }
        | Stmt::OnGoto { span, .. }
        | Stmt::GoTo { span, .. }
        | Stmt::GoSub { span, .. }
        | Stmt::Return { span }
        | Stmt::Resume { span }
        | Stmt::ResumeNext { span }
        | Stmt::ResumeLabel { span, .. }
        | Stmt::Exit { span, .. } => shift_span_offsets(span, offset_delta),
        Stmt::Const(decl) => shift_const_decl_offsets(decl, offset_delta),
        Stmt::VarDecl(decl) => shift_var_decl_offsets(decl, offset_delta),
        Stmt::ReDim {
            target,
            bounds,
            type_name,
            span,
            ..
        } => {
            shift_span_offsets(span, offset_delta);
            shift_expr_offsets(target, offset_delta);
            for bound in bounds {
                shift_array_bound_offsets(bound, offset_delta);
            }
            if let Some(type_name) = type_name {
                shift_type_name_offsets(type_name, offset_delta);
            }
        }
        Stmt::Erase { target, span } => {
            shift_span_offsets(span, offset_delta);
            shift_expr_offsets(target, offset_delta);
        }
        Stmt::SetAssignment { target, value, span } | Stmt::Assignment { target, value, span } => {
            shift_span_offsets(span, offset_delta);
            shift_expr_offsets(target, offset_delta);
            shift_expr_offsets(value, offset_delta);
        }
        Stmt::Call { callee, args, span } => {
            shift_span_offsets(span, offset_delta);
            shift_expr_offsets(callee, offset_delta);
            for arg in args {
                shift_call_arg_offsets(arg, offset_delta);
            }
        }
        Stmt::If {
            condition,
            then_body,
            else_body,
            span,
        } => {
            shift_span_offsets(span, offset_delta);
            shift_expr_offsets(condition, offset_delta);
            for stmt in then_body {
                shift_stmt_offsets(stmt, offset_delta);
            }
            for stmt in else_body {
                shift_stmt_offsets(stmt, offset_delta);
            }
        }
        Stmt::SelectCase {
            selector,
            cases,
            else_body,
            span,
        } => {
            shift_span_offsets(span, offset_delta);
            shift_expr_offsets(selector, offset_delta);
            for case in cases {
                shift_case_block_offsets(case, offset_delta);
            }
            for stmt in else_body {
                shift_stmt_offsets(stmt, offset_delta);
            }
        }
        Stmt::For {
            start,
            end,
            step,
            body,
            span,
            ..
        } => {
            shift_span_offsets(span, offset_delta);
            shift_expr_offsets(start, offset_delta);
            shift_expr_offsets(end, offset_delta);
            if let Some(step) = step {
                shift_expr_offsets(step, offset_delta);
            }
            for stmt in body {
                shift_stmt_offsets(stmt, offset_delta);
            }
        }
        Stmt::ForEach {
            collection,
            body,
            span,
            ..
        } => {
            shift_span_offsets(span, offset_delta);
            shift_expr_offsets(collection, offset_delta);
            for stmt in body {
                shift_stmt_offsets(stmt, offset_delta);
            }
        }
        Stmt::While {
            condition,
            body,
            span,
        } => {
            shift_span_offsets(span, offset_delta);
            shift_expr_offsets(condition, offset_delta);
            for stmt in body {
                shift_stmt_offsets(stmt, offset_delta);
            }
        }
        Stmt::DoLoop {
            condition,
            body,
            span,
            ..
        } => {
            shift_span_offsets(span, offset_delta);
            if let Some(condition) = condition {
                shift_expr_offsets(condition, offset_delta);
            }
            for stmt in body {
                shift_stmt_offsets(stmt, offset_delta);
            }
        }
        Stmt::With { target, body, span } => {
            shift_span_offsets(span, offset_delta);
            shift_expr_offsets(target, offset_delta);
            for stmt in body {
                shift_stmt_offsets(stmt, offset_delta);
            }
        }
        Stmt::RaiseEvent { args, span, .. } => {
            shift_span_offsets(span, offset_delta);
            for arg in args {
                shift_call_arg_offsets(arg, offset_delta);
            }
        }
    }
}

fn shift_case_block_offsets(case: &mut CaseBlock, offset_delta: usize) {
    shift_span_offsets(&mut case.span, offset_delta);
    for value in &mut case.values {
        shift_expr_offsets(value, offset_delta);
    }
    for stmt in &mut case.body {
        shift_stmt_offsets(stmt, offset_delta);
    }
}

fn shift_call_arg_offsets(arg: &mut CallArg, offset_delta: usize) {
    shift_span_offsets(&mut arg.span, offset_delta);
    shift_expr_offsets(&mut arg.value, offset_delta);
}

fn shift_expr_offsets(expr: &mut Expr, offset_delta: usize) {
    match expr {
        Expr::Identifier { span, .. }
        | Expr::IntegerLiteral { span, .. }
        | Expr::FloatLiteral { span, .. }
        | Expr::StringLiteral { span, .. }
        | Expr::BooleanLiteral { span, .. }
        | Expr::NewObject { span, .. }
        | Expr::AddressOf { span, .. } => shift_span_offsets(span, offset_delta),
        Expr::TypeOfIs { expr, span, .. } => {
            shift_span_offsets(span, offset_delta);
            shift_expr_offsets(expr, offset_delta);
        }
        Expr::MemberAccess { target, span, .. } => {
            shift_span_offsets(span, offset_delta);
            shift_expr_offsets(target, offset_delta);
        }
        Expr::Invocation { target, args, span } => {
            shift_span_offsets(span, offset_delta);
            shift_expr_offsets(target, offset_delta);
            for arg in args {
                shift_call_arg_offsets(arg, offset_delta);
            }
        }
        Expr::Unary { expr, span, .. } => {
            shift_span_offsets(span, offset_delta);
            shift_expr_offsets(expr, offset_delta);
        }
        Expr::Binary {
            left,
            right,
            span,
            ..
        } => {
            shift_span_offsets(span, offset_delta);
            shift_expr_offsets(left, offset_delta);
            shift_expr_offsets(right, offset_delta);
        }
    }
}

fn shift_span_offsets(span: &mut SourceSpan, offset_delta: usize) {
    span.start.offset += offset_delta;
    span.end.offset += offset_delta;
}

fn translate_span_lines(line_map: &[Option<usize>], span: SourceSpan) -> Option<SourceSpan> {
    let start_line = line_map
        .get(span.start.line.saturating_sub(1))
        .copied()
        .flatten()?;
    let end_line = line_map
        .get(span.end.line.saturating_sub(1))
        .copied()
        .flatten()?;
    Some(SourceSpan {
        start: SourceLocation {
            offset: span.start.offset,
            line: start_line,
            column: span.start.column,
        },
        end: SourceLocation {
            offset: span.end.offset,
            line: end_line,
            column: span.end.column,
        },
    })
}

fn extension(path: &Path) -> Option<String> {
    path.extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| extension.to_ascii_lowercase())
}

fn project_host_diagnostics(
    definition: &ProjectDefinition,
    project_path: Option<PathBuf>,
) -> Vec<ProjectDiagnostic> {
    let mut diagnostics = Vec::new();

    match &definition.startup {
        StartupKind::SubMain(_) => {}
        StartupKind::Form(_) => {}
        StartupKind::Other(name) => diagnostics.push(ProjectDiagnostic {
            path: project_path.clone(),
            diagnostic: Diagnostic::error(
                format!(
                    "startup object `{name}` is preserved in the project model, but this host currently executes only `Sub Main` startups"
                ),
                builtin_span(),
            ),
        }),
    }

    for reference in &definition.references {
        if let Some(path) = &reference.path {
            if !path.exists() {
                diagnostics.push(ProjectDiagnostic {
                    path: Some(path.clone()),
                    diagnostic: Diagnostic::error(
                        format!(
                            "project reference `{}` could not be resolved at `{}`",
                            reference.raw,
                            path.display()
                        ),
                        builtin_span(),
                    ),
                });
            }
        }
    }

    for component in &definition.components {
        if let Some(path) = &component.path {
            if !path.exists() {
                diagnostics.push(ProjectDiagnostic {
                    path: Some(path.clone()),
                    diagnostic: Diagnostic::error(
                        format!(
                            "project component `{}` could not be resolved at `{}`",
                            component.raw,
                            path.display()
                        ),
                        builtin_span(),
                    ),
                });
            }
        } else {
            diagnostics.push(ProjectDiagnostic {
                path: project_path.clone(),
                diagnostic: Diagnostic::error(
                    format!(
                        "project component `{}` does not provide a loadable path",
                        component.raw
                    ),
                    builtin_span(),
                ),
            });
        }
    }

    for resource in &definition.resources {
        if !resource.path.exists() {
            diagnostics.push(ProjectDiagnostic {
                path: Some(resource.path.clone()),
                diagnostic: Diagnostic::error(
                    format!(
                        "project resource `{}` ({}) could not be resolved",
                        resource.path.display(),
                        resource.kind
                    ),
                    builtin_span(),
                ),
            });
        }
    }

    diagnostics
}

fn designer_model_diagnostics(forms: &[ProjectForm]) -> Vec<ProjectDiagnostic> {
    let mut diagnostics = Vec::new();
    for form in forms {
        collect_designer_object_diagnostics(&form.path, &form.designer_root, &mut diagnostics);
    }
    diagnostics
}

fn collect_designer_object_diagnostics(
    path: &Path,
    object: &FormObject,
    diagnostics: &mut Vec<ProjectDiagnostic>,
) {
    if host_kind_from_type(&object.type_name) == HostObjectKind::Unknown {
        diagnostics.push(ProjectDiagnostic {
            path: Some(path.to_path_buf()),
            diagnostic: Diagnostic::error(
                format!("unsupported designer object type `{}`", object.type_name),
                object.span,
            ),
        });
    }

    for property in &object.properties {
        if matches!(&property.value, FormPropertyValue::Block(_))
            && !property.name.eq_ignore_ascii_case("Font")
        {
            diagnostics.push(ProjectDiagnostic {
                path: Some(path.to_path_buf()),
                diagnostic: Diagnostic::error(
                    format!("unsupported designer property block `{}`", property.name),
                    property.span,
                ),
            });
        }
    }

    for child in &object.children {
        collect_designer_object_diagnostics(path, child, diagnostics);
    }
}

fn builtin_span() -> SourceSpan {
    use crate::frontend::source_text::SourceLocation;
    SourceSpan {
        start: SourceLocation {
            offset: 0,
            line: 1,
            column: 1,
        },
        end: SourceLocation {
            offset: 0,
            line: 1,
            column: 1,
        },
    }
}

pub(crate) fn collect_form_control_names(root: &FormObject) -> Vec<String> {
    let mut names = Vec::new();
    collect_form_control_names_into(root, &mut names);
    let mut unique: Vec<String> = Vec::new();
    for name in names {
        if !unique
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(&name))
        {
            unique.push(name);
        }
    }
    unique
}

fn collect_form_control_names_into(object: &FormObject, names: &mut Vec<String>) {
    for child in &object.children {
        names.push(child.name.clone());
        collect_form_control_names_into(child, names);
    }
}

#[derive(Debug)]
struct OverlayAutomationHost {
    overlay: Rc<dyn AutomationHost>,
    base: Rc<dyn AutomationHost>,
}

impl AutomationHost for OverlayAutomationHost {
    fn create_object(
        &self,
        prog_id: &str,
        remote_server: Option<&str>,
    ) -> crate::vm::VmResult<Option<ObjectRef>> {
        if let Some(object) = self.overlay.create_object(prog_id, remote_server)? {
            return Ok(Some(object));
        }
        self.base.create_object(prog_id, remote_server)
    }

    fn get_object(
        &self,
        path_name: Option<&str>,
        class_name: Option<&str>,
    ) -> crate::vm::VmResult<Option<ObjectRef>> {
        if let Some(object) = self.overlay.get_object(path_name, class_name)? {
            return Ok(Some(object));
        }
        self.base.get_object(path_name, class_name)
    }

    fn global_object(&self, name: &str) -> crate::vm::VmResult<Option<ObjectRef>> {
        if let Some(object) = self.overlay.global_object(name)? {
            return Ok(Some(object));
        }
        self.base.global_object(name)
    }

    fn known_type_infos(&self) -> Vec<ComTypeInfo> {
        let mut infos = self.base.known_type_infos();
        infos.extend(self.overlay.known_type_infos());
        infos
    }

    fn known_globals(&self) -> Vec<AutomationGlobalInfo> {
        let mut globals = self.base.known_globals();
        globals.extend(self.overlay.known_globals());
        globals
    }
}

fn overlay_form_runtime(
    base: Rc<dyn AutomationHost>,
    definition: &ProjectDefinition,
    module: &BytecodeModule,
) -> Rc<dyn AutomationHost> {
    if definition.forms.is_empty() {
        return base;
    }

    let mut registry = AutomationRegistry::new();
    let mut runtime_forms = Vec::new();
    for form in &definition.forms {
        let runtime_form = build_runtime_form(form, module, &definition.frx_files);
        let global_name = form.designer_root.name.clone();
        runtime_forms.push(runtime_form.clone());
        registry.register_global(global_name, move || Ok(runtime_form.clone()));
    }
    register_host_globals(&mut registry, definition, &runtime_forms);

    Rc::new(OverlayAutomationHost {
        overlay: Rc::new(registry),
        base,
    })
}

fn run_startup_form_lifecycle(
    vm: &Vm,
    module: &BytecodeModule,
    automation_host: Rc<dyn AutomationHost>,
    startup_form_name: &str,
) -> crate::vm::VmResult<ExecutionResult> {
    let form = automation_host
        .global_object(startup_form_name)?
        .ok_or_else(|| {
            crate::vm::VmError::runtime(format!(
                "startup form `{startup_form_name}` was not available from the host runtime"
            ))
        })?;

    let mut output = Vec::new();
    set_host_visibility(&form, false)?;
    invoke_form_lifecycle_hook(
        vm,
        module,
        automation_host.clone(),
        &form,
        "Form_Load",
        &mut output,
    )?;
    set_host_visibility(&form, true)?;
    invoke_form_lifecycle_hook(
        vm,
        module,
        automation_host.clone(),
        &form,
        "Form_Activate",
        &mut output,
    )?;
    invoke_form_lifecycle_hook(
        vm,
        module,
        automation_host.clone(),
        &form,
        "Form_Unload",
        &mut output,
    )?;
    set_host_visibility(&form, false)?;
    invoke_form_lifecycle_hook(
        vm,
        module,
        automation_host,
        &form,
        "Form_Terminate",
        &mut output,
    )?;

    Ok(ExecutionResult {
        return_value: None,
        output,
    })
}

fn invoke_form_lifecycle_hook(
    vm: &Vm,
    module: &BytecodeModule,
    automation_host: Rc<dyn AutomationHost>,
    form: &ObjectRef,
    hook_name: &str,
    output: &mut Vec<String>,
) -> crate::vm::VmResult<()> {
    if !vm.object_has_member(module, form, hook_name) {
        return Ok(());
    }
    let result = vm.invoke_object_member_with_output_in_host(
        module,
        form,
        hook_name,
        Vec::new(),
        automation_host,
    )?;
    output.extend(result.output);
    Ok(())
}

fn set_host_visibility(form: &ObjectRef, visible: bool) -> crate::vm::VmResult<()> {
    let mut borrowed = form.borrow_mut();
    let host = borrowed.host_mut()?;
    if let Some(property) = host
        .properties
        .iter_mut()
        .find(|property| property.name.eq_ignore_ascii_case("Visible"))
    {
        property.cell.set(Value::Boolean(visible));
    }
    Ok(())
}

fn register_host_globals(
    registry: &mut AutomationRegistry,
    definition: &ProjectDefinition,
    runtime_forms: &[ObjectRef],
) {
    let forms_collection = build_object_collection(runtime_forms);
    let forms_for_global = forms_collection.clone();
    registry.register_global_typed("Forms", "Collection", move || Ok(forms_for_global.clone()));

    let active_form = runtime_forms.first().cloned();
    let screen = build_host_global_object(
        HostObjectKind::Screen,
        "VB.Screen",
        "Screen",
        vec![
            HostProperty {
                name: "Forms".to_string(),
                cell: ReferenceCell::new(Value::Object(Some(forms_collection.clone()))),
            },
            HostProperty {
                name: "ActiveForm".to_string(),
                cell: ReferenceCell::new(Value::Object(active_form)),
            },
        ],
    );
    let screen_for_global = screen.clone();
    registry.register_global_typed("Screen", "VB.Screen", move || Ok(screen_for_global.clone()));

    let title = project_setting(definition, "Title")
        .map(|value| value.trim_matches('"').to_string())
        .unwrap_or_else(|| {
            definition
                .root_dir
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("VBProject")
                .to_string()
        });
    let app = build_host_global_object(
        HostObjectKind::App,
        "VB.App",
        "App",
        vec![
            HostProperty {
                name: "Title".to_string(),
                cell: ReferenceCell::new(Value::String(title.clone().into())),
            },
            HostProperty {
                name: "Path".to_string(),
                cell: ReferenceCell::new(Value::String(Rc::from(
                    &*definition.root_dir.to_string_lossy(),
                ))),
            },
            HostProperty {
                name: "EXEName".to_string(),
                cell: ReferenceCell::new(Value::String(title.into())),
            },
            HostProperty {
                name: "Major".to_string(),
                cell: ReferenceCell::new(Value::Long(project_setting_long(definition, "MajorVer"))),
            },
            HostProperty {
                name: "Minor".to_string(),
                cell: ReferenceCell::new(Value::Long(project_setting_long(definition, "MinorVer"))),
            },
            HostProperty {
                name: "Revision".to_string(),
                cell: ReferenceCell::new(Value::Long(project_setting_long(
                    definition,
                    "RevisionVer",
                ))),
            },
            HostProperty {
                name: "PrevInstance".to_string(),
                cell: ReferenceCell::new(Value::Boolean(false)),
            },
        ],
    );
    let app_for_global = app.clone();
    registry.register_global_typed("App", "VB.App", move || Ok(app_for_global.clone()));
}

fn build_object_collection(items: &[ObjectRef]) -> ObjectRef {
    let collection = Rc::new(RefCell::new(ObjectInstance::new_collection()));
    {
        let mut borrowed = collection.borrow_mut();
        let storage = borrowed.collection_mut().expect("collection");
        for item in items {
            let _ = storage.add(Value::Object(Some(item.clone())), None, None, None);
        }
    }
    collection
}

fn build_host_global_object(
    kind: HostObjectKind,
    type_name: &str,
    name: &str,
    properties: Vec<HostProperty>,
) -> ObjectRef {
    Rc::new(RefCell::new(ObjectInstance::new_host(HostObjectInstance {
        kind,
        type_name: type_name.to_string(),
        name: name.to_string(),
        properties,
        children: Vec::new(),
        controls: None,
        menus: None,
        parent: None,
        native_handle: None,
    })))
}

fn project_setting<'a>(definition: &'a ProjectDefinition, key: &str) -> Option<&'a str> {
    definition
        .settings
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(key))
        .map(|(_, value)| value.as_str())
}

fn project_setting_long(definition: &ProjectDefinition, key: &str) -> i64 {
    project_setting(definition, key)
        .and_then(|value| value.trim_matches('"').parse::<i64>().ok())
        .unwrap_or(0)
}

fn trigger_host_event(
    vm: &Vm,
    module: &BytecodeModule,
    automation_host: Rc<dyn AutomationHost>,
    form: &ObjectRef,
    target_name: Option<&str>,
    event_name: &str,
    index: Option<i64>,
) -> crate::vm::VmResult<ExecutionResult> {
    let target = resolve_event_target(vm, module, form, target_name, index)?;
    let (handler_name, args) = host_event_handler(&target, event_name);
    if !vm.object_has_member(module, form, &handler_name) {
        return Ok(ExecutionResult {
            return_value: None,
            output: Vec::new(),
        });
    }
    vm.invoke_object_member_with_output_in_host(module, form, &handler_name, args, automation_host)
}

fn resolve_event_target(
    vm: &Vm,
    module: &BytecodeModule,
    form: &ObjectRef,
    target_name: Option<&str>,
    index: Option<i64>,
) -> crate::vm::VmResult<ObjectRef> {
    let Some(target_name) = target_name else {
        return Ok(form.clone());
    };
    let target = match vm.get_object_member(module, form, target_name) {
        Ok(value) => extract_object_ref(value)?,
        Err(_) => find_host_descendant_by_name(form, target_name).ok_or_else(|| {
            crate::vm::VmError::runtime(format!(
                "member `{target_name}` not found on host object `VB.Form`"
            ))
        })?,
    };
    let is_control_array = target
        .borrow()
        .host()
        .map(|host| host.kind == HostObjectKind::ControlArray)
        .unwrap_or(false);
    if is_control_array {
        let selector = Value::Long(index.ok_or_else(|| {
            crate::vm::VmError::runtime(format!(
                "control array `{target_name}` requires an index when triggering events"
            ))
        })?);
        return extract_object_ref(
            vm.invoke_default_object_member(module, &target, vec![selector])?
                .ok_or_else(|| {
                    crate::vm::VmError::runtime("control array lookup returned no object")
                })?,
        );
    }
    Ok(target)
}

fn find_host_descendant_by_name(root: &ObjectRef, target_name: &str) -> Option<ObjectRef> {
    let children = root.borrow().host().ok()?.children.clone();
    for child in children {
        let child_name = child.borrow().host().ok()?.name.clone();
        if child_name.eq_ignore_ascii_case(target_name) {
            return Some(child.clone());
        }
        if let Some(found) = find_host_descendant_by_name(&child, target_name) {
            return Some(found);
        }
    }
    None
}

fn extract_object_ref(value: Value) -> crate::vm::VmResult<ObjectRef> {
    match value {
        Value::Object(Some(object)) => Ok(object),
        Value::Variant(crate::runtime::value::VariantValue::Object(Some(object))) => Ok(object),
        _ => Err(crate::vm::VmError::runtime(
            "expected host event target to resolve to an object",
        )),
    }
}

fn host_event_handler(target: &ObjectRef, event_name: &str) -> (String, Vec<Value>) {
    let borrowed = target.borrow();
    let host = borrowed.host().expect("host object");
    if host.kind == HostObjectKind::Form {
        return (format!("Form_{event_name}"), Vec::new());
    }
    let mut args = Vec::new();
    if host_has_control_array_siblings(target) {
        if let Some(index) = host_index_property(target) {
            args.push(Value::Long(index));
        }
    }
    (format!("{}_{}", host.name, event_name), args)
}

fn host_has_control_array_siblings(target: &ObjectRef) -> bool {
    let target_borrowed = target.borrow();
    let Ok(host) = target_borrowed.host() else {
        return false;
    };
    let Some(parent) = host.parent.as_ref().and_then(|parent| parent.upgrade()) else {
        return false;
    };
    let parent_borrowed = parent.borrow();
    let Ok(parent_host) = parent_borrowed.host() else {
        return false;
    };
    parent_host
        .children
        .iter()
        .filter_map(|child| {
            child
                .borrow()
                .host()
                .ok()
                .map(|child_host| child_host.name.clone())
        })
        .filter(|name| name.eq_ignore_ascii_case(&host.name))
        .count()
        > 1
}

fn build_runtime_form(
    form: &ProjectForm,
    module: &BytecodeModule,
    frx_files: &[FrxResourceFile],
) -> ObjectRef {
    build_runtime_form_object(&form.designer_root, module, frx_files, None)
}

fn build_runtime_form_object(
    designer: &FormObject,
    module: &BytecodeModule,
    frx_files: &[FrxResourceFile],
    parent: Option<Weak<RefCell<ObjectInstance>>>,
) -> ObjectRef {
    let object = Rc::new(RefCell::new(ObjectInstance::new_host(HostObjectInstance {
        kind: host_kind_from_type(&designer.type_name),
        type_name: designer.type_name.clone(),
        name: designer.name.clone(),
        properties: host_properties_for_object(designer, frx_files),
        children: Vec::new(),
        controls: None,
        menus: None,
        parent,
        native_handle: None,
    })));

    let children = designer
        .children
        .iter()
        .map(|child| {
            build_runtime_form_object(child, module, frx_files, Some(Rc::downgrade(&object)))
        })
        .collect::<Vec<_>>();

    let controls = build_controls_collection(&children, false);
    let menus = build_controls_collection(&children, true);
    let control_arrays = build_control_arrays(&children, Some(Rc::downgrade(&object)));
    {
        let mut borrowed = object.borrow_mut();
        let host = borrowed.host_mut().expect("host object");
        host.children = children.clone();
        host.controls = Some(controls);
        host.menus = Some(menus);
        for control_array in control_arrays {
            let name = control_array
                .borrow()
                .host()
                .expect("host object")
                .name
                .clone();
            host.properties.push(HostProperty {
                name,
                cell: ReferenceCell::new(Value::Object(Some(control_array))),
            });
        }
    }

    if let Some(class) = module
        .classes
        .iter()
        .find(|class| class.name.eq_ignore_ascii_case(&designer.name))
    {
        let backing = Rc::new(RefCell::new(ObjectInstance::new(module, class)));
        initialize_form_control_fields(module, &class.name, &backing, &object);
        object
            .borrow_mut()
            .host_mut()
            .expect("host object")
            .properties
            .push(HostProperty {
                name: "__backing".to_string(),
                cell: ReferenceCell::new(Value::Object(Some(backing))),
            });
    }

    object
}

fn build_controls_collection(children: &[ObjectRef], menus_only: bool) -> ObjectRef {
    let controls = Rc::new(RefCell::new(ObjectInstance::new_collection()));
    {
        let mut borrowed = controls.borrow_mut();
        let collection = borrowed.collection_mut().expect("collection");
        for child in children {
            let is_menu = child
                .borrow()
                .host()
                .map(|host| host.kind == HostObjectKind::Menu)
                .unwrap_or(false);
            if menus_only != is_menu {
                continue;
            }
            let _ = collection.add(Value::Object(Some(child.clone())), None, None, None);
        }
    }
    controls
}

fn initialize_form_control_fields(
    module: &BytecodeModule,
    class_name: &str,
    backing: &ObjectRef,
    host_object: &ObjectRef,
) {
    let Some(class) = module
        .classes
        .iter()
        .find(|class| class.name.eq_ignore_ascii_case(class_name))
    else {
        return;
    };
    for (child_name, child_value) in named_form_members(host_object) {
        if let Some((index, _)) = class
            .fields
            .iter()
            .enumerate()
            .find(|(_, field)| field.name.eq_ignore_ascii_case(&child_name))
        {
            if let Ok(cell) = backing.borrow().field(index) {
                cell.set(Value::Object(Some(child_value)));
            }
        }
    }
}

fn named_form_members(host_object: &ObjectRef) -> Vec<(String, ObjectRef)> {
    let mut members = Vec::new();
    let children = host_object
        .borrow()
        .host()
        .expect("host object")
        .children
        .clone();
    let groups = grouped_named_children(&children);
    for property in host_object
        .borrow()
        .host()
        .expect("host object")
        .properties
        .iter()
    {
        if let Value::Object(Some(object)) = property.cell.get() {
            if object
                .borrow()
                .host()
                .ok()
                .is_some_and(|host| host.kind == HostObjectKind::ControlArray)
            {
                members.push((property.name.clone(), object));
            }
        }
    }
    for child in &children {
        let borrowed = child.borrow();
        let Ok(host) = borrowed.host() else {
            continue;
        };
        if matches!(host.kind, HostObjectKind::Menu) {
            continue;
        }
        let normalized_name = normalize_name(&host.name);
        if groups
            .get(&normalized_name)
            .is_some_and(|group| group.len() > 1)
        {
            continue;
        }
        members.push((host.name.clone(), child.clone()));
    }
    members
}

fn build_control_arrays(
    children: &[ObjectRef],
    parent: Option<Weak<RefCell<ObjectInstance>>>,
) -> Vec<ObjectRef> {
    grouped_named_children(children)
        .into_values()
        .filter(|group| group.len() > 1)
        .filter_map(|group| {
            let name = group.first().and_then(|child| {
                let borrowed = child.borrow();
                borrowed.host().ok().map(|host| host.name.clone())
            })?;
            build_control_array(&name, group, parent.clone())
        })
        .collect()
}

fn grouped_named_children(children: &[ObjectRef]) -> HashMap<String, Vec<ObjectRef>> {
    let mut groups: HashMap<String, Vec<ObjectRef>> = HashMap::new();
    for child in children {
        let borrowed = child.borrow();
        let Ok(host) = borrowed.host() else {
            continue;
        };
        if matches!(host.kind, HostObjectKind::Menu) {
            continue;
        }
        groups
            .entry(normalize_name(&host.name))
            .or_default()
            .push(child.clone());
    }
    for group in groups.values_mut() {
        group.sort_by_key(|child| host_index_property(child).unwrap_or(i64::MAX));
    }
    groups
}

fn build_control_array(
    name: &str,
    members: Vec<ObjectRef>,
    parent: Option<Weak<RefCell<ObjectInstance>>>,
) -> Option<ObjectRef> {
    if members.len() < 2 {
        return None;
    }
    Some(Rc::new(RefCell::new(ObjectInstance::new_host(
        HostObjectInstance {
            kind: HostObjectKind::ControlArray,
            type_name: "VB.ControlArray".to_string(),
            name: name.to_string(),
            properties: vec![HostProperty {
                name: "Name".to_string(),
                cell: ReferenceCell::new(Value::String(Rc::from(name))),
            }],
            children: members,
            controls: None,
            menus: None,
            parent,
            native_handle: None,
        },
    ))))
}

fn host_index_property(object: &ObjectRef) -> Option<i64> {
    let value = object
        .borrow()
        .host()
        .ok()?
        .properties
        .iter()
        .find(|property| property.name.eq_ignore_ascii_case("Index"))?
        .cell
        .get();
    match value {
        Value::Integer(index) => Some(i64::from(index)),
        Value::Long(index) => Some(index),
        _ => None,
    }
}

fn host_properties_for_object(
    object: &FormObject,
    frx_files: &[FrxResourceFile],
) -> Vec<HostProperty> {
    let mut properties = vec![
        HostProperty {
            name: "Name".to_string(),
            cell: ReferenceCell::new(Value::String(object.name.clone().into())),
        },
        HostProperty {
            name: "Visible".to_string(),
            cell: ReferenceCell::new(Value::Boolean(true)),
        },
        HostProperty {
            name: "Enabled".to_string(),
            cell: ReferenceCell::new(Value::Boolean(true)),
        },
    ];

    for property in &object.properties {
        for (property_name, value) in host_property_values(property, frx_files) {
            if let Some(existing) = properties
                .iter_mut()
                .find(|existing| existing.name.eq_ignore_ascii_case(&property_name))
            {
                existing.cell.set(value);
            } else {
                properties.push(HostProperty {
                    name: property_name,
                    cell: ReferenceCell::new(value),
                });
            }
        }
    }

    properties
}

fn host_property_values(
    property: &FormProperty,
    frx_files: &[FrxResourceFile],
) -> Vec<(String, Value)> {
    match &property.value {
        FormPropertyValue::Scalar(text) => {
            vec![(
                property.name.trim().to_string(),
                parse_host_scalar_value(text),
            )]
        }
        FormPropertyValue::ResourceRef(reference) => {
            let mut values = vec![(
                property.name.trim().to_string(),
                Value::String(
                    format!("{}:{:04X}", reference.relative_path, reference.offset).into(),
                ),
            )];
            if let Some(payload) = frx_payload_for(reference, frx_files) {
                values.push((
                    format!("{}Bytes", property.name.trim()),
                    Value::Long(payload.len() as i64),
                ));
            }
            values
        }
        FormPropertyValue::Block(entries) => {
            if property.name.eq_ignore_ascii_case("Font") {
                let mut values = Vec::new();
                for entry in entries {
                    let value = match &entry.value {
                        FormPropertyValue::Scalar(text) => parse_host_scalar_value(text),
                        _ => continue,
                    };
                    let key = match normalize_name(&entry.name).as_str() {
                        "name" => "FontName",
                        "size" => "FontSize",
                        "bold" => "FontBold",
                        "italic" => "FontItalic",
                        "underline" => "FontUnderline",
                        "weight" => "FontWeight",
                        _ => continue,
                    };
                    values.push((key.to_string(), value));
                }
                values
            } else {
                Vec::new()
            }
        }
    }
}

fn frx_payload_for<'a>(
    reference: &FormResourceRef,
    frx_files: &'a [FrxResourceFile],
) -> Option<&'a [u8]> {
    frx_files
        .iter()
        .find(|file| {
            file.path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.eq_ignore_ascii_case(&reference.relative_path))
        })
        .and_then(|file| {
            file.entries
                .iter()
                .find(|entry| entry.offset == reference.offset)
                .map(|entry| entry.payload.as_slice())
        })
}

fn parse_host_scalar_value(text: &str) -> Value {
    let trimmed = text.trim();
    if trimmed.eq_ignore_ascii_case("true") {
        return Value::Boolean(true);
    }
    if trimmed.eq_ignore_ascii_case("false") {
        return Value::Boolean(false);
    }
    if let Some(unquoted) = trimmed
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
    {
        return Value::String(unquoted.replace("\"\"", "\"").into());
    }
    if let Ok(value) = trimmed.parse::<i64>() {
        return Value::Long(value);
    }
    Value::String(Rc::from(trimmed))
}

fn host_kind_from_type(type_name: &str) -> HostObjectKind {
    match normalize_name(type_name).as_str() {
        "vb.form" => HostObjectKind::Form,
        "vb.menu" => HostObjectKind::Menu,
        "vb.commandbutton" => HostObjectKind::CommandButton,
        "vb.textbox" => HostObjectKind::TextBox,
        "vb.label" => HostObjectKind::Label,
        "vb.frame" => HostObjectKind::Frame,
        "vb.checkbox" => HostObjectKind::CheckBox,
        "vb.optionbutton" => HostObjectKind::OptionButton,
        "vb.timer" => HostObjectKind::Timer,
        "vb.listbox" => HostObjectKind::ListBox,
        "vb.combobox" => HostObjectKind::ComboBox,
        "vb.image" => HostObjectKind::Image,
        "vb.picturebox" => HostObjectKind::PictureBox,
        _ => HostObjectKind::Unknown,
    }
}

/// Returns the source span of a top-level [`ModuleMember`].
fn module_member_span(member: &ModuleMember) -> SourceSpan {
    match member {
        ModuleMember::Procedure(decl) => decl.span,
        ModuleMember::Class(decl) => decl.span,
        ModuleMember::Const(decl) => decl.span,
        ModuleMember::Enum(decl) => decl.span,
        ModuleMember::Type(decl) => decl.span,
        ModuleMember::Var(decl) => decl.span,
    }
}

/// Given a binder or lowering diagnostic, find the source file it belongs to by
/// matching its span against the merged module members. `member_paths` is
/// parallel to `members` and records which file each member was parsed from.
///
/// When the member_paths list is empty (single-file compilation), this returns
/// `None` so the caller can fall back to the default path.
fn find_diagnostic_source(
    diagnostic: &Diagnostic,
    members: &[ModuleMember],
    member_paths: &[PathBuf],
) -> Option<PathBuf> {
    if member_paths.is_empty() {
        return None;
    }
    let diag_start = diagnostic.span.start.offset;
    let diag_end = diagnostic.span.end.offset;
    members
        .iter()
        .zip(member_paths)
        .filter(|(member, _)| {
            let span = module_member_span(member);
            span.start.offset <= diag_start && diag_end <= span.end.offset
        })
        .min_by_key(|(member, _)| {
            let span = module_member_span(member);
            span.end.offset - span.start.offset
        })
        .map(|(_, path)| path.clone())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::rc::Rc;
    use std::time::{SystemTime, UNIX_EPOCH};

    use crate::frontend::ast::{ParamMode, ProcedureKind};
    use crate::frontend::conditional::{ConditionalCompileOptions, ConditionalValue};
    use crate::host::{
        HostRuntime, HostSession, compile_input_path, compile_input_path_in_runtime,
        compile_input_path_with_options, run_input_path, run_input_path_in_runtime,
    };
    use crate::runtime::automation::AutomationRegistry;
    use crate::runtime::com_adapter_contract::{
        AutomationValue, ComAdapterContract, ComDispatchMember, ComEventInvocation,
        ComInvocationKind,
    };
    use crate::semantic::symbols::{
        ComMemberInfo, ComTypeInfo, ConstantValueSymbol, ParameterSymbol,
    };
    use crate::semantic::types::TypeSymbol;
    use crate::vm::VmResult;
    use std::collections::HashMap;

    fn temp_project_dir(name: &str) -> PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("vba_host_{name}_{stamp}"))
    }

    #[test]
    fn parses_and_runs_code_only_vbp_project() {
        let root = temp_project_dir("code_only_project");
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("project.vbp"),
            "Type=Exe\nStartup=\"Sub Main\"\nModule=Main; main.bas\nClass=Greeter; greeter.cls\n",
        )
        .unwrap();
        fs::write(
            root.join("main.bas"),
            "Sub Main()\nDim greeter As Greeter\nSet greeter = New Greeter\nDebug.Print greeter.Message\nEnd Sub\n",
        )
        .unwrap();
        fs::write(
            root.join("greeter.cls"),
            "VERSION 1.0 CLASS\nBEGIN\n  MultiUse = -1\nEND\nAttribute VB_Name = \"Greeter\"\nProperty Get Message() As String\nMessage = \"hello\"\nEnd Property\n",
        )
        .unwrap();

        let compiled = compile_input_path(&root.join("project.vbp")).unwrap();
        assert!(
            compiled.diagnostics.is_empty(),
            "{:#?}",
            compiled.diagnostics
        );
        assert_eq!(compiled.entry_point, "Main");
        let result = run_input_path(&root.join("project.vbp")).unwrap();
        assert_eq!(result.output, vec!["hello".to_string()]);

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn reports_parse_diagnostics_with_source_paths() {
        let root = temp_project_dir("parse_diagnostics");
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("project.vbp"),
            "Type=Exe\nModule=Main; main.bas\n",
        )
        .unwrap();
        fs::write(root.join("main.bas"), "Sub Main(\nEnd Sub\n").unwrap();

        let compiled = compile_input_path(&root.join("project.vbp")).unwrap();
        assert!(!compiled.diagnostics.is_empty());
        assert_eq!(
            compiled.diagnostics[0].path.as_deref(),
            Some(root.join("main.bas").as_path())
        );

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn preserves_original_line_numbers_for_standard_module_diagnostics() {
        let root = temp_project_dir("line_numbers_standard_module");
        fs::create_dir_all(&root).unwrap();
        let path = root.join("main.bas");
        fs::write(
            &path,
            "Attribute VB_Name = \"Main\"\n' leading comment\nSub Main()\nDim value As MissingType\nEnd Sub\n",
        )
        .unwrap();

        let compiled = compile_input_path(&path).unwrap();
        assert_eq!(compiled.diagnostics.len(), 1, "{:#?}", compiled.diagnostics);
        let diagnostic = &compiled.diagnostics[0].diagnostic;
        assert!(diagnostic.message.contains("unknown type `MissingType`"));
        assert_eq!(diagnostic.span.start.line, 4);

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn preserves_original_line_numbers_for_class_module_diagnostics() {
        let root = temp_project_dir("line_numbers_class_module");
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("project.vbp"),
            "Type=Exe\nModule=Main; main.bas\nClass=Greeter; greeter.cls\n",
        )
        .unwrap();
        fs::write(root.join("main.bas"), "Sub Main()\nEnd Sub\n").unwrap();
        fs::write(
            root.join("greeter.cls"),
            "VERSION 1.0 CLASS\nBEGIN\n  MultiUse = -1\nEND\nAttribute VB_Name = \"Greeter\"\n' leading comment\nPrivate value As MissingType\n",
        )
        .unwrap();

        let compiled = compile_input_path(&root.join("project.vbp")).unwrap();
        let diagnostic = compiled
            .diagnostics
            .iter()
            .find(|diagnostic| diagnostic.path.as_ref() == Some(&root.join("greeter.cls")))
            .expect("expected class diagnostic");
        assert!(
            diagnostic.diagnostic.message.contains("unknown type `MissingType`"),
            "{:#?}",
            compiled.diagnostics
        );
        assert_eq!(diagnostic.diagnostic.span.start.line, 7);

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn preserves_later_line_numbers_after_line_continuations() {
        let root = temp_project_dir("line_numbers_continuations");
        fs::create_dir_all(&root).unwrap();
        let path = root.join("main.bas");
        fs::write(
            &path,
            "Sub Main()\nDim x As Long\nx = 1 + _\n    2\nDim y As MissingType\nEnd Sub\n",
        )
        .unwrap();

        let compiled = compile_input_path(&path).unwrap();
        assert_eq!(compiled.diagnostics.len(), 1, "{:#?}", compiled.diagnostics);
        let diagnostic = &compiled.diagnostics[0].diagnostic;
        assert!(diagnostic.message.contains("unknown type `MissingType`"));
        assert_eq!(diagnostic.span.start.line, 5);

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn prepared_stdlambda_class_source_parses() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("test_libs")
            .join("stdVBA")
            .join("stdLambda.cls");
        let source = fs::read_to_string(path).unwrap();
        let prepared =
            super::prepare_class_source("stdLambda", &source, &ConditionalCompileOptions::default());
        let parsed = crate::frontend::parser::parse_module_with_options(
            &prepared.text,
            &ConditionalCompileOptions::default(),
        );
        let prepared_preview = prepared
            .text
            .lines()
            .take(20)
            .enumerate()
            .map(|(index, line)| format!("{:>4}: {}", index + 1, line))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            parsed.diagnostics.is_empty(),
            "{}\n\n{:#?}",
            prepared_preview,
            parsed.diagnostics
        );
    }

    #[test]
    fn parses_frm_input_instead_of_rejecting_it() {
        let root = temp_project_dir("frm_parse");
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("main.frm"),
            "VERSION 5.00\nBegin VB.Form MainForm\n   Caption         =   \"Demo\"\nEnd\nAttribute VB_Name = \"MainForm\"\nOption Explicit\n",
        )
        .unwrap();

        let compiled = compile_input_path(&root.join("main.frm")).unwrap();
        assert!(
            compiled.diagnostics.is_empty(),
            "{:#?}",
            compiled.diagnostics
        );
        assert_eq!(compiled.definition.forms.len(), 1);
        assert_eq!(compiled.definition.forms[0].designer_root.name, "MainForm");

        let _ = fs::remove_dir_all(root);
    }

    #[derive(Debug)]
    struct GreetingAutomation;

    impl ComAdapterContract for GreetingAutomation {
        fn type_name(&self) -> &str {
            "Demo.Greeter"
        }

        fn resolve_member(&self, dispatch_name: &str) -> VmResult<ComDispatchMember> {
            Ok(ComDispatchMember {
                dispatch_id: match dispatch_name {
                    "Message" => 1,
                    other => panic!("unexpected dispatch name {other}"),
                },
                canonical_name: dispatch_name.to_string(),
            })
        }

        fn invoke(
            &self,
            member: &ComDispatchMember,
            kind: ComInvocationKind,
            _args: Vec<AutomationValue>,
        ) -> VmResult<Option<AutomationValue>> {
            match (member.dispatch_id, kind) {
                (1, ComInvocationKind::PropertyGet) | (1, ComInvocationKind::MethodInvoke) => {
                    Ok(Some(AutomationValue::String(
                        "hello from automation".to_string().into(),
                    )))
                }
                other => panic!("unexpected invocation {other:?}"),
            }
        }

        fn default_member_name(&self) -> Option<&str> {
            Some("Message")
        }
    }

    #[test]
    fn runs_project_with_createobject_through_host_runtime() {
        let root = temp_project_dir("automation_runtime");
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("main.bas"),
            "Sub Main()\nDim greeter As Object\nSet greeter = CreateObject(\"Demo.Greeter\")\nDebug.Print greeter.Message\nEnd Sub\n",
        )
        .unwrap();

        let mut automation = AutomationRegistry::new();
        automation.register_creatable_adapter("Demo.Greeter", || Ok(Rc::new(GreetingAutomation)));
        let runtime = HostRuntime::new(Rc::new(automation));
        let result = run_input_path_in_runtime(
            &root.join("main.bas"),
            &ConditionalCompileOptions::default(),
            &runtime,
        )
        .unwrap();

        assert_eq!(result.output, vec!["hello from automation".to_string()]);

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn compiles_projects_with_custom_conditional_constants() {
        let root = temp_project_dir("conditional_project");
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("project.vbp"),
            "Type=Exe\nModule=Main; main.bas\n",
        )
        .unwrap();
        fs::write(
            root.join("main.bas"),
            "#If FeatureFlag Then\nSub Main()\nDebug.Print \"feature\"\nEnd Sub\n#Else\nSub Main()\nDebug.Print \"fallback\"\nEnd Sub\n#End If\n",
        )
        .unwrap();
        let mut options = ConditionalCompileOptions {
            constants: HashMap::new(),
        };
        options
            .constants
            .insert("featureflag".to_string(), ConditionalValue::Boolean(true));

        let compiled =
            compile_input_path_with_options(&root.join("project.vbp"), &options).unwrap();
        assert!(
            compiled.diagnostics.is_empty(),
            "{:#?}",
            compiled.diagnostics
        );

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn preserves_non_code_vbp_entries_with_specific_host_diagnostics() {
        let root = temp_project_dir("richer_vbp_model");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("stdole2.tlb"), []).unwrap();
        fs::write(root.join("mscomctl.ocx"), []).unwrap();
        fs::write(root.join("app.res"), []).unwrap();
        fs::write(
            root.join("project.vbp"),
            "Type=Exe\nStartup=\"MainForm\"\nModule=Main; main.bas\nForm=main.frm\nReference=*\\G{00020430-0000-0000-C000-000000000046}#2.0#0#stdole2.tlb#OLE Automation\nObject={11111111-1111-1111-1111-111111111111}#1.0#0; mscomctl.ocx\nResFile32=\"app.res\"\n",
        )
        .unwrap();
        fs::write(root.join("main.bas"), "Sub Main()\nEnd Sub\n").unwrap();
        fs::write(
            root.join("main.frm"),
            "VERSION 5.00\nBegin VB.Form MainForm\n   Caption         =   \"Demo\"\nEnd\nAttribute VB_Name = \"MainForm\"\nOption Explicit\n",
        )
        .unwrap();

        let compiled = compile_input_path(&root.join("project.vbp")).unwrap();
        assert_eq!(
            compiled.definition.startup,
            crate::host::ProjectStartup::Form("MainForm".to_string())
        );
        assert_eq!(compiled.definition.files.len(), 2);
        assert_eq!(compiled.definition.forms.len(), 1);
        assert_eq!(compiled.definition.references.len(), 1);
        assert_eq!(compiled.definition.components.len(), 1);
        assert_eq!(compiled.definition.resources.len(), 1);
        assert!(
            compiled.diagnostics.is_empty(),
            "{:#?}",
            compiled.diagnostics
        );
        assert!(
            !compiled
                .diagnostics
                .iter()
                .any(|item| item.diagnostic.message.contains("Host milestone H2"))
        );

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn runs_startup_form_lifecycle_hooks() {
        let root = temp_project_dir("startup_form_lifecycle");
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("project.vbp"),
            "Type=Exe\nStartup=\"MainForm\"\nForm=main.frm\n",
        )
        .unwrap();
        fs::write(
            root.join("main.frm"),
            "VERSION 5.00\nBegin VB.Form MainForm\n   Caption         =   \"Demo\"\nEnd\nAttribute VB_Name = \"MainForm\"\nOption Explicit\nPrivate Sub Form_Load()\nDebug.Print \"load\"\nEnd Sub\nPrivate Sub Form_Activate()\nDebug.Print \"activate\"\nEnd Sub\nPrivate Sub Form_Unload()\nDebug.Print \"unload\"\nEnd Sub\nPrivate Sub Form_Terminate()\nDebug.Print \"terminate\"\nEnd Sub\n",
        )
        .unwrap();

        let compiled = compile_input_path(&root.join("project.vbp")).unwrap();
        assert!(
            compiled.diagnostics.is_empty(),
            "{:#?}",
            compiled.diagnostics
        );

        let result = run_input_path(&root.join("project.vbp")).unwrap();
        assert_eq!(result.return_value, None);
        assert_eq!(
            result.output,
            vec![
                "load".to_string(),
                "activate".to_string(),
                "unload".to_string(),
                "terminate".to_string()
            ]
        );

        let _ = fs::remove_dir_all(root);
    }

    fn greeting_type_info() -> ComTypeInfo {
        ComTypeInfo {
            name: "Demo.Greeter".to_string(),
            members: vec![
                ComMemberInfo {
                    name: "Message".to_string(),
                    dispatch_name: "Message".to_string(),
                    kind: ProcedureKind::PropertyGet,
                    params: vec![],
                    return_type: TypeSymbol::String,
                    return_object_class: None,
                    is_default: false,
                },
                ComMemberInfo {
                    name: "Echo".to_string(),
                    dispatch_name: "Echo".to_string(),
                    kind: ProcedureKind::Function,
                    params: vec![
                        ParameterSymbol {
                            name: "text".to_string(),
                            ty: TypeSymbol::String,
                            mode: ParamMode::ByVal,
                            is_optional: false,
                            is_param_array: false,
                            default_value: None,
                            array_element_type: None,
                            object_class: None,
                            fixed_string_len: None,
                        },
                        ParameterSymbol {
                            name: "suffix".to_string(),
                            ty: TypeSymbol::String,
                            mode: ParamMode::ByVal,
                            is_optional: true,
                            is_param_array: false,
                            default_value: Some(ConstantValueSymbol::String("!".to_string())),
                            array_element_type: None,
                            object_class: None,
                            fixed_string_len: None,
                        },
                    ],
                    return_type: TypeSymbol::String,
                    return_object_class: None,
                    is_default: false,
                },
                ComMemberInfo {
                    name: "Item".to_string(),
                    dispatch_name: "Item".to_string(),
                    kind: ProcedureKind::PropertyGet,
                    params: vec![ParameterSymbol {
                        name: "index".to_string(),
                        ty: TypeSymbol::Long,
                        mode: ParamMode::ByVal,
                        is_optional: false,
                        is_param_array: false,
                        default_value: None,
                        array_element_type: None,
                        object_class: None,
                        fixed_string_len: None,
                    }],
                    return_type: TypeSymbol::String,
                    return_object_class: None,
                    is_default: true,
                },
            ],
        }
    }

    fn notifier_type_info() -> ComTypeInfo {
        ComTypeInfo {
            name: "Demo.Notifier".to_string(),
            members: vec![ComMemberInfo {
                name: "Fire".to_string(),
                dispatch_name: "Fire".to_string(),
                kind: ProcedureKind::Sub,
                params: vec![ParameterSymbol {
                    name: "value".to_string(),
                    ty: TypeSymbol::Long,
                    mode: ParamMode::ByVal,
                    is_optional: false,
                    is_param_array: false,
                    default_value: None,
                    array_element_type: None,
                    object_class: None,
                    fixed_string_len: None,
                }],
                return_type: TypeSymbol::Void,
                return_object_class: None,
                is_default: false,
            }],
        }
    }

    fn excel_application_type_info() -> ComTypeInfo {
        ComTypeInfo {
            name: "Excel.Application".to_string(),
            members: vec![
                ComMemberInfo {
                    name: "Range".to_string(),
                    dispatch_name: "Range".to_string(),
                    kind: ProcedureKind::Function,
                    params: vec![ParameterSymbol {
                        name: "address".to_string(),
                        ty: TypeSymbol::String,
                        mode: ParamMode::ByVal,
                        is_optional: false,
                        is_param_array: false,
                        default_value: None,
                        array_element_type: None,
                        object_class: None,
                        fixed_string_len: None,
                    }],
                    return_type: TypeSymbol::Object,
                    return_object_class: Some("Excel.Range".to_string()),
                    is_default: false,
                },
                ComMemberInfo {
                    name: "Cells".to_string(),
                    dispatch_name: "Cells".to_string(),
                    kind: ProcedureKind::Function,
                    params: vec![
                        ParameterSymbol {
                            name: "row".to_string(),
                            ty: TypeSymbol::Long,
                            mode: ParamMode::ByVal,
                            is_optional: false,
                            is_param_array: false,
                            default_value: None,
                            array_element_type: None,
                            object_class: None,
                            fixed_string_len: None,
                        },
                        ParameterSymbol {
                            name: "column".to_string(),
                            ty: TypeSymbol::Long,
                            mode: ParamMode::ByVal,
                            is_optional: false,
                            is_param_array: false,
                            default_value: None,
                            array_element_type: None,
                            object_class: None,
                            fixed_string_len: None,
                        },
                    ],
                    return_type: TypeSymbol::Object,
                    return_object_class: Some("Excel.Range".to_string()),
                    is_default: false,
                },
            ],
        }
    }

    fn excel_range_type_info() -> ComTypeInfo {
        ComTypeInfo {
            name: "Excel.Range".to_string(),
            members: vec![
                ComMemberInfo {
                    name: "Value".to_string(),
                    dispatch_name: "Value".to_string(),
                    kind: ProcedureKind::PropertyGet,
                    params: vec![],
                    return_type: TypeSymbol::Variant,
                    return_object_class: None,
                    is_default: true,
                },
                ComMemberInfo {
                    name: "Value".to_string(),
                    dispatch_name: "Value".to_string(),
                    kind: ProcedureKind::PropertyLet,
                    params: vec![ParameterSymbol {
                        name: "value".to_string(),
                        ty: TypeSymbol::Variant,
                        mode: ParamMode::ByVal,
                        is_optional: false,
                        is_param_array: false,
                        default_value: None,
                        array_element_type: None,
                        object_class: None,
                        fixed_string_len: None,
                    }],
                    return_type: TypeSymbol::Void,
                    return_object_class: None,
                    is_default: true,
                },
            ],
        }
    }

    #[derive(Debug)]
    struct TypedGreetingAutomation;

    impl ComAdapterContract for TypedGreetingAutomation {
        fn type_name(&self) -> &str {
            "Demo.Greeter"
        }

        fn resolve_member(&self, dispatch_name: &str) -> VmResult<ComDispatchMember> {
            let dispatch_id = match dispatch_name {
                "Message" => 1,
                "Echo" => 2,
                "Item" => 3,
                other => panic!("unexpected dispatch name {other}"),
            };
            Ok(ComDispatchMember {
                dispatch_id,
                canonical_name: dispatch_name.to_string(),
            })
        }

        fn invoke(
            &self,
            member: &ComDispatchMember,
            kind: ComInvocationKind,
            args: Vec<AutomationValue>,
        ) -> VmResult<Option<AutomationValue>> {
            match (member.dispatch_id, kind) {
                (1, ComInvocationKind::PropertyGet) | (1, ComInvocationKind::MethodInvoke) => {
                    Ok(Some(AutomationValue::String(
                        "hello from metadata".to_string().into(),
                    )))
                }
                (2, ComInvocationKind::MethodInvoke) => {
                    assert_eq!(args.len(), 2);
                    let AutomationValue::String(text) = &args[0] else {
                        panic!("expected text arg");
                    };
                    let AutomationValue::String(suffix) = &args[1] else {
                        panic!("expected suffix arg");
                    };
                    Ok(Some(AutomationValue::String(format!("{text}{suffix}"))))
                }
                (3, ComInvocationKind::PropertyGet) | (3, ComInvocationKind::MethodInvoke) => {
                    assert_eq!(args.len(), 1);
                    let AutomationValue::Long(index) = args[0] else {
                        panic!("expected index arg");
                    };
                    Ok(Some(AutomationValue::String(format!("item-{index}"))))
                }
                other => panic!("unexpected invocation {other:?}"),
            }
        }

        fn default_member_name(&self) -> Option<&str> {
            Some("Item")
        }
    }

    #[derive(Debug, Default)]
    struct TypedNotifierAutomation {
        events: std::cell::RefCell<Vec<ComEventInvocation>>,
    }

    #[derive(Debug, Default)]
    struct MockExcelStore {
        values: std::cell::RefCell<HashMap<String, String>>,
    }

    #[derive(Debug)]
    struct MockExcelApplication {
        store: Rc<MockExcelStore>,
    }

    #[derive(Debug)]
    struct MockExcelRange {
        store: Rc<MockExcelStore>,
        key: String,
    }

    impl ComAdapterContract for TypedNotifierAutomation {
        fn type_name(&self) -> &str {
            "Demo.Notifier"
        }

        fn resolve_member(&self, dispatch_name: &str) -> VmResult<ComDispatchMember> {
            Ok(ComDispatchMember {
                dispatch_id: match dispatch_name {
                    "Fire" => 1,
                    other => panic!("unexpected dispatch name {other}"),
                },
                canonical_name: dispatch_name.to_string(),
            })
        }

        fn invoke(
            &self,
            member: &ComDispatchMember,
            kind: ComInvocationKind,
            args: Vec<AutomationValue>,
        ) -> VmResult<Option<AutomationValue>> {
            match (member.dispatch_id, kind) {
                (1, ComInvocationKind::MethodInvoke) => {
                    assert_eq!(args.len(), 1);
                    let AutomationValue::Long(value) = args[0] else {
                        panic!("expected long event payload");
                    };
                    self.events.borrow_mut().push(ComEventInvocation {
                        source_id_override: None,
                        event_name: "Changed".to_string(),
                        args: vec![AutomationValue::Long(value)],
                    });
                    Ok(None)
                }
                other => panic!("unexpected invocation {other:?}"),
            }
        }

        fn supported_events(&self) -> Vec<String> {
            vec!["Changed".to_string()]
        }

        fn take_pending_events(&self) -> VmResult<Vec<ComEventInvocation>> {
            Ok(self.events.borrow_mut().drain(..).collect())
        }
    }

    impl ComAdapterContract for MockExcelApplication {
        fn type_name(&self) -> &str {
            "Excel.Application"
        }

        fn resolve_member(&self, dispatch_name: &str) -> VmResult<ComDispatchMember> {
            Ok(ComDispatchMember {
                dispatch_id: match dispatch_name {
                    "Range" => 1,
                    "Cells" => 2,
                    other => panic!("unexpected dispatch name {other}"),
                },
                canonical_name: dispatch_name.to_string(),
            })
        }

        fn invoke(
            &self,
            member: &ComDispatchMember,
            kind: ComInvocationKind,
            args: Vec<AutomationValue>,
        ) -> VmResult<Option<AutomationValue>> {
            match (member.dispatch_id, kind) {
                (1, ComInvocationKind::MethodInvoke) | (1, ComInvocationKind::PropertyGet) => {
                    let AutomationValue::String(address) = &args[0] else {
                        panic!("expected address");
                    };
                    Ok(Some(AutomationValue::Object(Some(Rc::new(
                        std::cell::RefCell::new(crate::runtime::object::ObjectInstance::new_com(
                            Rc::new(MockExcelRange {
                                store: self.store.clone(),
                                key: address.clone(),
                            }),
                        )),
                    )))))
                }
                (2, ComInvocationKind::MethodInvoke) | (2, ComInvocationKind::PropertyGet) => {
                    let AutomationValue::Long(row) = args[0] else {
                        panic!("expected row");
                    };
                    let AutomationValue::Long(column) = args[1] else {
                        panic!("expected column");
                    };
                    let key = format!("R{row}C{column}");
                    Ok(Some(AutomationValue::Object(Some(Rc::new(
                        std::cell::RefCell::new(crate::runtime::object::ObjectInstance::new_com(
                            Rc::new(MockExcelRange {
                                store: self.store.clone(),
                                key,
                            }),
                        )),
                    )))))
                }
                other => panic!("unexpected invocation {other:?}"),
            }
        }
    }

    impl ComAdapterContract for MockExcelRange {
        fn type_name(&self) -> &str {
            "Excel.Range"
        }

        fn resolve_member(&self, dispatch_name: &str) -> VmResult<ComDispatchMember> {
            Ok(ComDispatchMember {
                dispatch_id: match dispatch_name {
                    "Value" => 1,
                    other => panic!("unexpected dispatch name {other}"),
                },
                canonical_name: dispatch_name.to_string(),
            })
        }

        fn invoke(
            &self,
            member: &ComDispatchMember,
            kind: ComInvocationKind,
            args: Vec<AutomationValue>,
        ) -> VmResult<Option<AutomationValue>> {
            match (member.dispatch_id, kind) {
                (1, ComInvocationKind::PropertyGet) | (1, ComInvocationKind::MethodInvoke) => {
                    let value = self
                        .store
                        .values
                        .borrow()
                        .get(&self.key)
                        .cloned()
                        .unwrap_or_default();
                    Ok(Some(AutomationValue::String(value)))
                }
                (1, ComInvocationKind::PropertyLet) => {
                    let AutomationValue::String(value) = &args[0] else {
                        panic!("expected string value");
                    };
                    self.store
                        .values
                        .borrow_mut()
                        .insert(self.key.clone(), value.clone());
                    Ok(None)
                }
                other => panic!("unexpected invocation {other:?}"),
            }
        }

        fn default_member_name(&self) -> Option<&str> {
            Some("Value")
        }
    }

    #[test]
    fn compiles_with_host_supplied_com_type_info() {
        let root = temp_project_dir("typed_automation_compile");
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("main.bas"),
            "Sub Main()\nDim greeter As Demo.Greeter\nSet greeter = CreateObject(\"Demo.Greeter\")\nDebug.Print greeter.Echo(\"hi\")\nDebug.Print greeter(2)\nEnd Sub\n",
        )
        .unwrap();

        let mut automation = AutomationRegistry::new();
        automation.register_type_info(greeting_type_info());
        automation
            .register_creatable_adapter("Demo.Greeter", || Ok(Rc::new(TypedGreetingAutomation)));
        let runtime = HostRuntime::new(Rc::new(automation));

        let compiled = compile_input_path_in_runtime(
            &root.join("main.bas"),
            &ConditionalCompileOptions::default(),
            &runtime,
        )
        .unwrap();

        assert!(
            compiled.diagnostics.is_empty(),
            "{:#?}",
            compiled.diagnostics
        );

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn runs_typed_com_members_through_metadata_aware_binding() {
        let root = temp_project_dir("typed_automation_runtime");
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("main.bas"),
            "Sub Main()\nDim greeter As Demo.Greeter\nSet greeter = CreateObject(\"Demo.Greeter\")\nDebug.Print greeter.Message\nDebug.Print greeter.Echo(\"hi\")\nDebug.Print greeter(2)\nEnd Sub\n",
        )
        .unwrap();

        let mut automation = AutomationRegistry::new();
        automation.register_type_info(greeting_type_info());
        automation
            .register_creatable_adapter("Demo.Greeter", || Ok(Rc::new(TypedGreetingAutomation)));
        let runtime = HostRuntime::new(Rc::new(automation));
        let result = run_input_path_in_runtime(
            &root.join("main.bas"),
            &ConditionalCompileOptions::default(),
            &runtime,
        )
        .unwrap();

        assert_eq!(
            result.output,
            vec![
                "hello from metadata".to_string(),
                "hi!".to_string(),
                "item-2".to_string(),
            ]
        );

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn routes_com_events_into_withevents_handlers() {
        let root = temp_project_dir("typed_automation_events");
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("main.bas"),
            "Dim WithEvents watcher As Demo.Notifier\nDim observed As Long\nPrivate Sub watcher_Changed(ByVal value As Long)\nobserved = value\nEnd Sub\nFunction Main() As Long\nSet watcher = CreateObject(\"Demo.Notifier\")\nwatcher.Fire 9\nMain = observed\nEnd Function\n",
        )
        .unwrap();

        let mut automation = AutomationRegistry::new();
        automation.register_type_info(notifier_type_info());
        automation.register_creatable_adapter("Demo.Notifier", || {
            Ok(Rc::new(TypedNotifierAutomation::default()))
        });
        let runtime = HostRuntime::new(Rc::new(automation));
        assert_eq!(runtime.automation_host.known_type_infos().len(), 1);
        assert_eq!(
            runtime.automation_host.known_type_infos()[0].name,
            "Demo.Notifier"
        );
        let compiled = compile_input_path_in_runtime(
            &root.join("main.bas"),
            &ConditionalCompileOptions::default(),
            &runtime,
        )
        .unwrap();
        assert!(
            compiled.diagnostics.is_empty(),
            "{:#?}",
            compiled.diagnostics
        );
        let result = run_input_path_in_runtime(
            &root.join("main.bas"),
            &ConditionalCompileOptions::default(),
            &runtime,
        )
        .unwrap();

        assert_eq!(result.return_value, Some(crate::Value::Long(9)));

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn supports_application_root_and_office_style_range_access() {
        let root = temp_project_dir("office_automation_globals");
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("main.bas"),
            "Function Main() As String\nApplication.Range(\"A1\").Value = \"hello\"\nApplication.Cells(1, 2).Value = \"world\"\nMain = CStr(Application.Range(\"A1\").Value) & \":\" & CStr(Application.Cells(1, 2).Value)\nEnd Function\n",
        )
        .unwrap();

        let store = Rc::new(MockExcelStore::default());
        let mut automation = AutomationRegistry::new();
        automation.register_type_info(excel_application_type_info());
        automation.register_type_info(excel_range_type_info());
        let store_for_factory = store.clone();
        automation.register_global_typed_adapter("Application", "Excel.Application", move || {
            Ok(Rc::new(MockExcelApplication {
                store: store_for_factory.clone(),
            }))
        });
        let runtime = HostRuntime::new(Rc::new(automation));
        let result = run_input_path_in_runtime(
            &root.join("main.bas"),
            &ConditionalCompileOptions::default(),
            &runtime,
        )
        .unwrap();

        assert_eq!(
            result.return_value,
            Some(crate::Value::String("hello:world".to_string().into()))
        );

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn parses_single_frm_into_structured_host_model() {
        let root = temp_project_dir("single_frm_parse");
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("form1.frm"),
            "VERSION 5.00\nBegin VB.Form Form1\n   Caption         =   \"Demo\"\n   ClientHeight    =   3000\n   Begin VB.CommandButton cmdOk\n      Caption         =   \"OK\"\n   End\nEnd\nAttribute VB_Name = \"Form1\"\nOption Explicit\nPrivate ready As Boolean\n",
        )
        .unwrap();

        let compiled = compile_input_path(&root.join("form1.frm")).unwrap();
        assert!(
            compiled.diagnostics.is_empty(),
            "{:#?}",
            compiled.diagnostics
        );
        assert_eq!(compiled.definition.forms.len(), 1);
        let form = &compiled.definition.forms[0];
        assert_eq!(form.designer_root.type_name, "VB.Form");
        assert_eq!(form.designer_root.name, "Form1");
        assert_eq!(form.designer_root.children.len(), 1);
        assert!(form.code_behind.contains("Private ready As Boolean"));

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn loads_frx_sidecar_for_single_frm() {
        let root = temp_project_dir("single_frm_with_frx");
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("form1.frm"),
            "VERSION 5.00\nBegin VB.Form Form1\n   Icon            =   \"form1.frx\":0000\nEnd\nAttribute VB_Name = \"Form1\"\nOption Explicit\n",
        )
        .unwrap();
        fs::write(root.join("form1.frx"), [3u8, 0, 0, 0, 1, 2, 3]).unwrap();

        let compiled = compile_input_path(&root.join("form1.frm")).unwrap();
        assert!(
            compiled.diagnostics.is_empty(),
            "{:#?}",
            compiled.diagnostics
        );
        assert_eq!(compiled.definition.frx_files.len(), 1);
        assert_eq!(compiled.definition.frx_files[0].entries.len(), 1);
        assert_eq!(
            compiled.definition.frx_files[0].entries[0].payload,
            vec![1, 2, 3]
        );

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn reports_missing_frx_sidecar_as_host_diagnostic() {
        let root = temp_project_dir("single_frm_missing_frx");
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("form1.frm"),
            "VERSION 5.00\nBegin VB.Form Form1\n   Icon            =   \"form1.frx\":0000\nEnd\nAttribute VB_Name = \"Form1\"\nOption Explicit\n",
        )
        .unwrap();

        let compiled = compile_input_path(&root.join("form1.frm")).unwrap();
        assert!(compiled.diagnostics.iter().any(|item| {
            item.diagnostic
                .message
                .contains("failed to read `.frx` resource")
        }));

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn loads_frm_files_in_vbp_without_h2_placeholder_diagnostics() {
        let root = temp_project_dir("vbp_with_frm_parse");
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("project.vbp"),
            "Type=Exe\nStartup=\"Sub Main\"\nModule=Main; main.bas\nForm=form1.frm\n",
        )
        .unwrap();
        fs::write(
            root.join("main.bas"),
            "Function Main() As Long\nMain = 1\nEnd Function\n",
        )
        .unwrap();
        fs::write(
            root.join("form1.frm"),
            "VERSION 5.00\nBegin VB.Form Form1\n   Caption         =   \"Demo\"\nEnd\nAttribute VB_Name = \"Form1\"\nOption Explicit\nPrivate Sub Form_Load()\nEnd Sub\n",
        )
        .unwrap();

        let compiled = compile_input_path(&root.join("project.vbp")).unwrap();
        assert!(
            compiled.diagnostics.is_empty(),
            "{:#?}",
            compiled.diagnostics
        );
        assert_eq!(compiled.definition.forms.len(), 1);
        assert_eq!(compiled.definition.forms[0].designer_root.name, "Form1");

        let result = run_input_path(&root.join("project.vbp")).unwrap();
        assert_eq!(result.return_value, Some(crate::Value::Long(1)));

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn exposes_form_and_control_runtime_objects_to_vb_code() {
        let root = temp_project_dir("vbp_form_runtime_objects");
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("project.vbp"),
            "Type=Exe\nStartup=\"Sub Main\"\nModule=Main; main.bas\nForm=form1.frm\n",
        )
        .unwrap();
        fs::write(
            root.join("main.bas"),
            "Function Main() As String\nMain = CStr(Form1.Caption) & \":\" & CStr(Form1.cmdOk.Caption) & \":\" & CStr(Form1.Controls.Count)\nEnd Function\n",
        )
        .unwrap();
        fs::write(
            root.join("form1.frm"),
            "VERSION 5.00\nBegin VB.Form Form1\n   Caption         =   \"Demo\"\n   Begin VB.CommandButton cmdOk\n      Caption         =   \"OK\"\n   End\nEnd\nAttribute VB_Name = \"Form1\"\nOption Explicit\n",
        )
        .unwrap();

        let result = run_input_path(&root.join("project.vbp")).unwrap();
        assert_eq!(
            result.return_value,
            Some(crate::Value::String("Demo:OK:1".to_string().into()))
        );

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn form_runtime_objects_expose_parent_and_visibility_state() {
        let root = temp_project_dir("vbp_form_runtime_parent");
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("project.vbp"),
            "Type=Exe\nStartup=\"Sub Main\"\nModule=Main; main.bas\nForm=form1.frm\n",
        )
        .unwrap();
        fs::write(
            root.join("main.bas"),
            "Function Main() As String\nForm1.Visible = False\nMain = CStr(Form1.cmdOk.Parent.Name) & \":\" & CStr(Form1.Visible)\nEnd Function\n",
        )
        .unwrap();
        fs::write(
            root.join("form1.frm"),
            "VERSION 5.00\nBegin VB.Form Form1\n   Begin VB.CommandButton cmdOk\n      Visible         =   0\n   End\nEnd\nAttribute VB_Name = \"Form1\"\nOption Explicit\n",
        )
        .unwrap();

        let result = run_input_path(&root.join("project.vbp")).unwrap();
        assert_eq!(
            result.return_value,
            Some(crate::Value::String("Form1:False".to_string().into()))
        );

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn applies_designer_properties_and_exposes_menu_runtime_state() {
        let root = temp_project_dir("vbp_form_designer_properties");
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("project.vbp"),
            "Type=Exe\nStartup=\"Sub Main\"\nModule=Main; main.bas\nForm=form1.frm\n",
        )
        .unwrap();
        fs::write(
            root.join("main.bas"),
            "Function Main() As String\nMain = CStr(Form1.Menus.Count) & \":\" & CStr(Form1.Controls.Count) & \":\" & CStr(Form1.mnuFile.Caption) & \":\" & CStr(Form1.mnuFile.mnuOpen.Caption) & \":\" & CStr(Form1.cmdOk.FontName) & \":\" & CStr(Form1.IconBytes)\nEnd Function\n",
        )
        .unwrap();
        fs::write(
            root.join("form1.frm"),
            "VERSION 5.00\nBegin VB.Form Form1\n   Icon            =   \"form1.frx\":0000\n   Begin VB.CommandButton cmdOk\n      Caption         =   \"OK\"\n      BeginProperty Font\n         Name            =   \"Tahoma\"\n      EndProperty\n   End\n   Begin VB.Menu mnuFile\n      Caption         =   \"&File\"\n      Begin VB.Menu mnuOpen\n         Caption         =   \"&Open\"\n      End\n   End\nEnd\nAttribute VB_Name = \"Form1\"\nOption Explicit\n",
        )
        .unwrap();
        fs::write(root.join("form1.frx"), [3u8, 0, 0, 0, 1, 2, 3]).unwrap();

        let result = run_input_path(&root.join("project.vbp")).unwrap();
        assert_eq!(
            result.return_value,
            Some(crate::Value::String(
                "1:1:&File:&Open:Tahoma:3".to_string().into()
            ))
        );

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn supports_control_array_access_and_host_event_routing() {
        let root = temp_project_dir("vbp_control_array_events");
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("project.vbp"),
            "Type=Exe\nStartup=\"Sub Main\"\nModule=Main; main.bas\nForm=form1.frm\n",
        )
        .unwrap();
        fs::write(
            root.join("main.bas"),
            "Function Main() As String\nMain = CStr(Form1.cmdItem(1).Caption) & \":\" & CStr(Form1.cmdItem.Count)\nEnd Function\n",
        )
        .unwrap();
        fs::write(
            root.join("form1.frm"),
            "VERSION 5.00\nBegin VB.Form Form1\n   Begin VB.CommandButton cmdItem\n      Caption         =   \"Zero\"\n      Index           =   0\n   End\n   Begin VB.CommandButton cmdItem\n      Caption         =   \"One\"\n      Index           =   1\n   End\n   Begin VB.TextBox txtName\n      Text            =   \"demo\"\n   End\n   Begin VB.Menu mnuFile\n      Caption         =   \"&File\"\n      Begin VB.Menu mnuOpen\n         Caption         =   \"&Open\"\n      End\n   End\nEnd\nAttribute VB_Name = \"Form1\"\nOption Explicit\nPrivate Sub cmdItem_Click(Index As Integer)\nDebug.Print \"click:\" & CStr(Index)\nEnd Sub\nPrivate Sub txtName_Change()\nDebug.Print \"change\"\nEnd Sub\nPrivate Sub mnuOpen_Click()\nDebug.Print \"menu\"\nEnd Sub\n",
        )
        .unwrap();

        let result = run_input_path(&root.join("project.vbp")).unwrap();
        assert_eq!(
            result.return_value,
            Some(crate::Value::String("One:2".to_string().into()))
        );

        let session = HostSession::compile(
            &root.join("project.vbp"),
            &ConditionalCompileOptions::default(),
            &HostRuntime::default(),
        )
        .unwrap();
        assert_eq!(
            session
                .trigger_event("Form1", Some("cmdItem"), "Click", Some(1))
                .unwrap()
                .output,
            vec!["click:1".to_string()]
        );
        assert_eq!(
            session
                .trigger_event("Form1", Some("txtName"), "Change", None)
                .unwrap()
                .output,
            vec!["change".to_string()]
        );
        assert_eq!(
            session
                .trigger_event("Form1", Some("mnuOpen"), "Click", None)
                .unwrap()
                .output,
            vec!["menu".to_string()]
        );

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn exposes_app_forms_and_screen_host_globals() {
        let root = temp_project_dir("vbp_host_globals");
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("project.vbp"),
            "Type=Exe\nTitle=\"HostHarness\"\nStartup=\"Sub Main\"\nModule=Main; main.bas\nForm=form1.frm\nForm=form2.frm\n",
        )
        .unwrap();
        fs::write(
            root.join("main.bas"),
            "Function Main() As String\nMain = CStr(Forms.Count) & \":\" & CStr(Screen.Forms.Count) & \":\" & App.EXEName & \":\" & Form2.Caption\nEnd Function\n",
        )
        .unwrap();
        fs::write(
            root.join("form1.frm"),
            "VERSION 5.00\nBegin VB.Form Form1\n   Caption         =   \"First\"\nEnd\nAttribute VB_Name = \"Form1\"\nOption Explicit\n",
        )
        .unwrap();
        fs::write(
            root.join("form2.frm"),
            "VERSION 5.00\nBegin VB.Form Form2\n   Caption         =   \"Second\"\nEnd\nAttribute VB_Name = \"Form2\"\nOption Explicit\n",
        )
        .unwrap();

        let result = run_input_path(&root.join("project.vbp")).unwrap();
        assert_eq!(
            result.return_value,
            Some(crate::Value::String(
                "2:2:HostHarness:Second".to_string().into()
            ))
        );

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn reports_missing_component_paths_with_explicit_host_diagnostic() {
        let root = temp_project_dir("vbp_missing_component");
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("project.vbp"),
            "Type=Exe\nStartup=\"Sub Main\"\nModule=Main; main.bas\nObject={11111111-1111-1111-1111-111111111111}#1.0#0; missing.ocx\n",
        )
        .unwrap();
        fs::write(root.join("main.bas"), "Sub Main()\nEnd Sub\n").unwrap();

        let compiled = compile_input_path(&root.join("project.vbp")).unwrap();
        assert!(compiled.diagnostics.iter().any(|item| {
            item.diagnostic.message.contains("project component")
                && item.diagnostic.message.contains("could not be resolved")
        }));

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn reports_unsupported_designer_property_blocks() {
        let root = temp_project_dir("frm_unsupported_designer_block");
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("form1.frm"),
            "VERSION 5.00\nBegin VB.Form Form1\n   BeginProperty MousePointer\n      Name            =   \"Arrow\"\n   EndProperty\nEnd\nAttribute VB_Name = \"Form1\"\nOption Explicit\n",
        )
        .unwrap();

        let compiled = compile_input_path(&root.join("form1.frm")).unwrap();
        assert!(compiled.diagnostics.iter().any(|item| {
            item.diagnostic
                .message
                .contains("unsupported designer property block `MousePointer`")
        }));

        let _ = fs::remove_dir_all(root);
    }

}
