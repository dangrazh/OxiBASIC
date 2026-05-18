use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::excel::host::ExcelAutomationHost;
use crate::frontend::ast::{
    AccessModifier, ArrayBound, BinaryOp, CallArg, CaseBlock, ClassDecl, ClassMember, ConstDecl,
    EnumDecl, EnumMember, EventDecl, Expr, Literal, Module, ModuleMember, ParamMode, Parameter,
    ProcedureDecl, ProcedureKind, Stmt, TypeDecl, TypeName, UnaryOp, VarDecl, VarStorage,
};
use crate::frontend::conditional::ConditionalCompileOptions;
use crate::frontend::diagnostic::Diagnostic;
use crate::frontend::lexer::lex;
use crate::frontend::source_text::{SourceLocation, SourceSpan};
use crate::frontend::token::{Token, TokenKind};
use crate::host::{self, ProjectDefinition, ProjectFileKind};
use crate::parse_module_with_options;
use crate::runtime::automation::AutomationHost;
use crate::runtime::automation::default_automation_host;
use crate::semantic::binder::bind_module_with_com_context;
use crate::semantic::library::{intrinsic_info, standalone_intrinsics};
use crate::semantic::scope::normalize_name;
use crate::semantic::symbols::{AutomationGlobalInfo, ComMemberInfo, ComTypeInfo, ParameterSymbol};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SymbolKindInfo {
    Module,
    Class,
    Procedure,
    Property,
    Constant,
    Enum,
    EnumMember,
    Type,
    Field,
    Variable,
    Parameter,
    Event,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SymbolDefinition {
    pub name: String,
    pub kind: SymbolKindInfo,
    pub detail: String,
    pub range: SourceSpan,
    pub selection_range: SourceSpan,
    pub container_name: Option<String>,
    pub declared_type: Option<String>,
    pub externally_visible: bool,
    pub source_path: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentSymbolInfo {
    pub definition: SymbolDefinition,
    pub children: Vec<DocumentSymbolInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HoverInfo {
    pub range: SourceSpan,
    pub detail: String,
    pub documentation: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletionItem {
    pub label: String,
    pub kind: SymbolKindInfo,
    pub detail: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreparedDocumentKind {
    Module,
    SyntheticClass,
    SyntheticFormClass,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ResolvedReference {
    span: SourceSpan,
    target_index: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PreparedDocument {
    text: String,
    original_lines: Vec<String>,
    line_map: Vec<Option<usize>>,
    kind: PreparedDocumentKind,
    synthetic_container_name: Option<String>,
    source_path: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnalyzedDocument {
    pub diagnostics: Vec<Diagnostic>,
    pub symbols: Vec<DocumentSymbolInfo>,
    declarations: Vec<SymbolDefinition>,
    references: Vec<ResolvedReference>,
    source_path: Option<PathBuf>,
}

impl AnalyzedDocument {
    pub fn empty() -> Self {
        Self {
            diagnostics: Vec::new(),
            symbols: Vec::new(),
            declarations: Vec::new(),
            references: Vec::new(),
            source_path: None,
        }
    }

    pub fn completions_for_class(&self, class_name: &str) -> Vec<CompletionItem> {
        self.declarations
            .iter()
            .filter(|decl| {
                decl.externally_visible
                    && decl
                        .container_name
                        .as_ref()
                        .is_some_and(|c| c.eq_ignore_ascii_case(class_name))
            })
            .map(|decl| CompletionItem {
                label: decl.name.clone(),
                kind: decl.kind.clone(),
                detail: decl.detail.clone(),
            })
            .collect()
    }

    pub fn completions_for_variable_at(&self, line: usize, column: usize) -> Vec<CompletionItem> {
        let decl = self
            .declarations
            .iter()
            .find(|d| span_contains(d.selection_range, line, column))
            .or_else(|| {
                self.references
                    .iter()
                    .find(|r| span_contains(r.span, line, column))
                    .and_then(|r| self.declarations.get(r.target_index))
            });
        if let Some(decl) = decl {
            if let Some(class_name) = &decl.declared_type {
                return self.completions_for_class(class_name);
            }
        }
        Vec::new()
    }

    /// Fallback for dot-completion when position-based lookup fails (e.g. the
    /// user just typed `obj.` and the incomplete expression was not resolved as
    /// a reference).  Searches declarations by name and returns members of the
    /// variable's declared class type.
    pub fn completions_for_named_identifier(&self, name: &str) -> Vec<CompletionItem> {
        let key = normalize_name(name);
        if let Some(class_decl) = self
            .declarations
            .iter()
            .find(|d| {
                normalize_name(&d.name) == key
                    && matches!(d.kind, SymbolKindInfo::Class | SymbolKindInfo::Module)
            })
        {
            return self.completions_for_class(&class_decl.name);
        }
        self.declarations
            .iter()
            .filter(|d| normalize_name(&d.name) == key && d.declared_type.is_some())
            .min_by_key(|decl| completion_receiver_rank(decl))
            .and_then(|d| d.declared_type.as_ref())
            .map(|class_name| self.completions_for_class(class_name))
            .unwrap_or_default()
    }

    pub fn all_visible_completions(&self) -> Vec<CompletionItem> {
        self.declarations
            .iter()
            .filter(|decl| decl.externally_visible && decl.container_name.is_none())
            .map(|decl| CompletionItem {
                label: decl.name.clone(),
                kind: decl.kind.clone(),
                detail: decl.detail.clone(),
            })
            .collect()
    }

    pub fn definition_at(&self, line: usize, column: usize) -> Option<&SymbolDefinition> {
        self.symbol_at(line, column)
            .map(|(_, definition)| definition)
    }

    pub fn hover_at(&self, line: usize, column: usize) -> Option<HoverInfo> {
        self.symbol_at(line, column).map(|(range, definition)| {
            let (detail, documentation) = match definition.detail.split_once("\n\n") {
                Some((sig, doc)) => (sig.to_string(), Some(doc.to_string())),
                None => (definition.detail.clone(), None),
            };
            HoverInfo {
                range,
                detail,
                documentation,
            }
        })
    }

    fn symbol_at(&self, line: usize, column: usize) -> Option<(SourceSpan, &SymbolDefinition)> {
        if let Some(definition) = self
            .declarations
            .iter()
            .filter(|definition| definition.source_path == self.source_path)
            .find(|definition| span_contains(definition.selection_range, line, column))
        {
            return Some((definition.selection_range, definition));
        }

        let reference = self
            .references
            .iter()
            .find(|reference| span_contains(reference.span, line, column))?;
        let definition = self.declarations.get(reference.target_index)?;
        Some((reference.span, definition))
    }
}

pub fn analyze_document(path: Option<&Path>, text: &str) -> AnalyzedDocument {
    let prepared = prepare_document(path, text);
    let parsed = parse_module_with_options(
        &prepared.text,
        &crate::frontend::conditional::ConditionalCompileOptions::default(),
    );
    let (com_types, automation_globals) = default_lsp_host_context();
    let bound = bind_module_with_com_context(
        &parsed.module,
        com_types.clone(),
        automation_globals.clone(),
    );

    let diagnostics = parsed
        .diagnostics
        .into_iter()
        .chain(bound.diagnostics)
        .filter_map(|diagnostic| {
            translate_span(&prepared.line_map, diagnostic.span).map(|span| Diagnostic {
                severity: diagnostic.severity,
                message: diagnostic.message,
                span,
                suggestion: diagnostic.suggestion,
            })
        })
        .collect::<Vec<_>>();

    let tokens = lex(&prepared.text).tokens;
    let mut builder = AnalysisBuilder::new(&prepared, &parsed.module, &tokens);
    builder.build();

        AnalyzedDocument {
            diagnostics,
            symbols: builder.symbol_tree,
            declarations: builder.declarations,
            references: builder.references,
            source_path: prepared.source_path.clone(),
        }
}

pub struct ProjectContext {
    pub definition: ProjectDefinition,
    merged_module: Module,
    member_paths: Vec<std::path::PathBuf>,
    merged_diagnostics: Vec<Diagnostic>,
    file_prepared: HashMap<std::path::PathBuf, PreparedDocument>,
    file_source_lines: HashMap<std::path::PathBuf, Vec<String>>,
    automation_globals: HashMap<String, AutomationGlobalInfo>,
    com_types: HashMap<String, ComTypeInfo>,
}

pub fn build_project_context(
    definition: ProjectDefinition,
    file_texts: &HashMap<std::path::PathBuf, String>,
) -> ProjectContext {
    let options = ConditionalCompileOptions::default();
    let mut module_options = Vec::new();
    let mut members = Vec::new();
    let mut member_paths = Vec::new();
    let mut file_prepared = HashMap::new();
    let mut file_source_lines = HashMap::new();
    let mut parse_diagnostics = Vec::new();
    let mut merged_offset_base = 0usize;

    for file in &definition.files {
        let Some(source) = file_texts.get(&file.path) else {
            continue;
        };

        let prepared_text = if matches!(file.kind, ProjectFileKind::Form) {
            let parsed_form =
                host::parse_frm_document(&file.path, file.logical_name.as_str(), source);
            if let Some(form) = &parsed_form.form {
                host::prepare_form_source(form)
            } else {
                host::prepare_source(file, source)
            }
        } else {
            host::prepare_source(file, source)
        };

        let prepared_doc = prepare_document(Some(&file.path), source);
        file_prepared.insert(file.path.clone(), prepared_doc);
        file_source_lines.insert(
            file.path.clone(),
            source.lines().map(str::to_string).collect(),
        );

        let mut parsed = parse_module_with_options(&prepared_text, &options);
        parse_diagnostics.extend(
            parsed
                .diagnostics
                .into_iter()
                .map(|diagnostic| shift_diagnostic_offsets(diagnostic, merged_offset_base)),
        );
        shift_module_offsets(&mut parsed.module, merged_offset_base);
        merged_offset_base += prepared_text.len() + 1;
        let member_count = parsed.module.members.len();
        module_options.extend(parsed.module.options);
        members.extend(parsed.module.members);
        member_paths.extend(std::iter::repeat_n(file.path.clone(), member_count));
    }

    let merged_module = Module {
        options: module_options,
        members,
    };

    let (com_types, mut automation_globals) = default_lsp_host_context();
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

    let bound = bind_module_with_com_context(
        &merged_module,
        com_types.clone(),
        automation_globals.clone(),
    );

    let mut merged_diagnostics = parse_diagnostics;
    merged_diagnostics.extend(bound.diagnostics);

    ProjectContext {
        definition,
        merged_module,
        member_paths,
        merged_diagnostics,
        file_prepared,
        file_source_lines,
        automation_globals,
        com_types,
    }
}

pub fn analyze_document_in_project(
    path: &Path,
    text: &str,
    project: &ProjectContext,
) -> AnalyzedDocument {
    let prepared = project
        .file_prepared
        .get(path)
        .cloned()
        .unwrap_or_else(|| prepare_document(Some(path), text));

    let parsed = parse_module_with_options(&prepared.text, &ConditionalCompileOptions::default());

    let file_diagnostics: Vec<Diagnostic> = project
        .merged_diagnostics
        .iter()
        .filter(|diagnostic| {
            let diag_start = diagnostic.span.start.offset;
            let diag_end = diagnostic.span.end.offset;
            project
                .merged_module
                .members
                .iter()
                .zip(&project.member_paths)
                .any(|(member, member_path)| {
                    member_path == path && {
                        let span = module_member_span(member);
                        span.start.offset <= diag_start && diag_end <= span.end.offset
                    }
                })
        })
        .filter_map(|diagnostic| {
            translate_span(&prepared.line_map, diagnostic.span).map(|span| Diagnostic {
                severity: diagnostic.severity,
                message: diagnostic.message.clone(),
                span,
                suggestion: diagnostic.suggestion.clone(),
            })
        })
        .collect();

    let tokens = lex(&prepared.text).tokens;
    let mut builder = AnalysisBuilder::new(&prepared, &parsed.module, &tokens);
    builder.build_with_project(project);

    AnalyzedDocument {
        diagnostics: file_diagnostics,
        symbols: builder.symbol_tree,
        declarations: builder.declarations,
        references: builder.references,
        source_path: prepared.source_path.clone(),
    }
}

fn module_member_span(member: &ModuleMember) -> SourceSpan {
    match member {
        ModuleMember::Procedure(p) => p.span,
        ModuleMember::Class(c) => c.span,
        ModuleMember::Const(c) => c.span,
        ModuleMember::Enum(e) => e.span,
        ModuleMember::Type(t) => t.span,
        ModuleMember::Var(v) => v.span,
    }
}

fn shift_diagnostic_offsets(mut diagnostic: Diagnostic, offset_delta: usize) -> Diagnostic {
    shift_span_offsets(&mut diagnostic.span, offset_delta);
    diagnostic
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

fn shift_module_option_offsets(option: &mut crate::frontend::ast::ModuleOption, offset_delta: usize) {
    match option {
        crate::frontend::ast::ModuleOption::Explicit(span)
        | crate::frontend::ast::ModuleOption::Base(_, span)
        | crate::frontend::ast::ModuleOption::Compare(_, span) => {
            shift_span_offsets(span, offset_delta)
        }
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

fn shift_type_field_offsets(field: &mut crate::frontend::ast::TypeField, offset_delta: usize) {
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
        Stmt::SetAssignment { target, value, span }
        | Stmt::Assignment { target, value, span } => {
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

fn completion_receiver_rank(definition: &SymbolDefinition) -> (u8, u8) {
    let scope_rank = if definition.container_name.is_none() { 0 } else { 1 };
    let kind_rank = match definition.kind {
        SymbolKindInfo::Variable | SymbolKindInfo::Parameter => 0,
        SymbolKindInfo::Field => 1,
        SymbolKindInfo::Property => 2,
        SymbolKindInfo::Procedure => 3,
        _ => 4,
    };
    (scope_rank, kind_rank)
}

struct AnalysisBuilder<'a> {
    prepared: &'a PreparedDocument,
    module: &'a Module,
    tokens: &'a [Token],
    declarations: Vec<SymbolDefinition>,
    symbol_tree: Vec<DocumentSymbolInfo>,
    references: Vec<ResolvedReference>,
    module_scope: HashMap<String, usize>,
    class_scopes: HashMap<String, ClassScope>,
}

#[derive(Debug, Clone, Default)]
struct ClassScope {
    fields: HashMap<String, usize>,
    members: HashMap<String, usize>,
    events: HashMap<String, usize>,
}

#[derive(Debug, Clone, Default)]
struct ProcedureScope {
    names: HashMap<String, usize>,
}

impl ProcedureScope {
    fn insert(&mut self, name: &str, declaration_index: usize) {
        self.names
            .entry(normalize_name(name))
            .or_insert(declaration_index);
    }

    fn lookup(&self, name: &str) -> Option<usize> {
        self.names.get(&normalize_name(name)).copied()
    }
}

impl<'a> AnalysisBuilder<'a> {
    fn new(prepared: &'a PreparedDocument, module: &'a Module, tokens: &'a [Token]) -> Self {
        Self {
            prepared,
            module,
            tokens,
            declarations: Vec::new(),
            symbol_tree: Vec::new(),
            references: Vec::new(),
            module_scope: HashMap::new(),
            class_scopes: HashMap::new(),
        }
    }

    fn build(&mut self) {
        let (com_types, automation_globals) = default_lsp_host_context();
        self.build_with_host(&automation_globals, &com_types);
    }

    fn build_with_host(
        &mut self,
        automation_globals: &HashMap<String, AutomationGlobalInfo>,
        com_types: &HashMap<String, ComTypeInfo>,
    ) {
        self.seed_intrinsic_declarations();
        self.seed_builtin_object_declarations();
        self.seed_host_object_declarations(automation_globals, com_types);
        self.collect_top_level_declarations();
        self.symbol_tree = self.build_symbol_tree();
        self.collect_references();
    }

    fn build_with_project(&mut self, project: &ProjectContext) {
        self.seed_intrinsic_declarations();
        self.seed_builtin_object_declarations();
        self.seed_host_object_declarations(&project.automation_globals, &project.com_types);
        self.collect_top_level_declarations();
        self.symbol_tree = self.build_symbol_tree();
        self.seed_project_symbols(project);
        self.collect_references();
    }

    /// Registers all standalone built-in VBA functions as declarations so that
    /// hover, go-to-definition, and completion work for intrinsic calls.
    ///
    /// Each intrinsic is added twice:
    /// 1. With no `container_name` — appears in module scope for bare-name hover
    ///    and in `all_visible_completions()`.
    /// 2. With `container_name = "VBA"` — enables `VBA.` prefix completion via
    ///    `completions_for_class("VBA")` and member-access hover resolution.
    ///
    /// A synthetic "VBA" namespace entry is also added so that `VBA.Xxx` member
    /// access can resolve the class to look up members in.
    fn seed_intrinsic_declarations(&mut self) {
        let dummy_span = SourceSpan {
            start: SourceLocation {
                offset: 0,
                line: 0,
                column: 0,
            },
            end: SourceLocation {
                offset: 0,
                line: 0,
                column: 0,
            },
        };

        let mut vba_scope = ClassScope::default();

        for &intrinsic in standalone_intrinsics() {
            let info = intrinsic_info(intrinsic);
            let detail = format!("{}\n\n{}", info.signature, info.description);

            // 1. Module-scope entry (bare-name hover + general completions)
            let module_def = SymbolDefinition {
                name: info.name.to_string(),
                kind: SymbolKindInfo::Procedure,
                detail: detail.clone(),
                range: dummy_span,
                selection_range: dummy_span,
                container_name: None,
                declared_type: None,
                externally_visible: true,
                source_path: None,
            };
            let module_index = self.push_declaration(module_def);
            self.module_scope
                .entry(normalize_name(info.name))
                .or_insert(module_index);

            // 2. VBA-namespaced entry (VBA.xxx completion + member-access hover)
            let vba_def = SymbolDefinition {
                name: info.name.to_string(),
                kind: SymbolKindInfo::Procedure,
                detail,
                range: dummy_span,
                selection_range: dummy_span,
                container_name: Some("VBA".to_string()),
                declared_type: None,
                externally_visible: true,
                source_path: None,
            };
            let vba_index = self.push_declaration(vba_def);
            vba_scope
                .members
                .entry(normalize_name(info.name))
                .or_insert(vba_index);
        }

        // Synthetic "VBA" namespace declaration so `VBA.Xxx` resolves
        let vba_ns = SymbolDefinition {
            name: "VBA".to_string(),
            kind: SymbolKindInfo::Module,
            detail: "VBA namespace".to_string(),
            range: dummy_span,
            selection_range: dummy_span,
            container_name: None,
            declared_type: Some("VBA".to_string()),
            externally_visible: false,
            source_path: None,
        };
        let vba_ns_index = self.push_declaration(vba_ns);
        self.module_scope
            .entry(normalize_name("VBA"))
            .or_insert(vba_ns_index);

        self.class_scopes
            .entry(normalize_name("VBA"))
            .or_insert(vba_scope);
    }

    fn seed_builtin_object_declarations(&mut self) {
        let dummy_span = SourceSpan {
            start: SourceLocation {
                offset: 0,
                line: 0,
                column: 0,
            },
            end: SourceLocation {
                offset: 0,
                line: 0,
                column: 0,
            },
        };

        if !self.module_scope.contains_key(&normalize_name("Debug")) {
            let debug_def = SymbolDefinition {
                name: "Debug".to_string(),
                kind: SymbolKindInfo::Variable,
                detail: "Built-in Debug object".to_string(),
                range: dummy_span,
                selection_range: dummy_span,
                container_name: None,
                declared_type: Some("Debug".to_string()),
                externally_visible: true,
                source_path: None,
            };
            let debug_index = self.push_declaration(debug_def);
            self.module_scope
                .insert(normalize_name("Debug"), debug_index);
        }

        let mut debug_scope = ClassScope::default();
        for (name, detail) in [
            (
                "Print",
                "Sub Debug.Print(OutputList)\n\nPrints text to the Immediate window.",
            ),
            (
                "Assert",
                "Sub Debug.Assert(Expression)\n\nStops execution and reports captured values when the expression is False.",
            ),
        ] {
            let definition = SymbolDefinition {
                name: name.to_string(),
                kind: SymbolKindInfo::Procedure,
                detail: detail.to_string(),
                range: dummy_span,
                selection_range: dummy_span,
                container_name: Some("Debug".to_string()),
                declared_type: None,
                externally_visible: true,
                source_path: None,
            };
            let index = self.push_declaration(definition);
            debug_scope.members.insert(normalize_name(name), index);
        }

        self.class_scopes
            .entry(normalize_name("Debug"))
            .or_insert(debug_scope);

        if !self.module_scope.contains_key(&normalize_name("Collection")) {
            let collection_def = SymbolDefinition {
                name: "Collection".to_string(),
                kind: SymbolKindInfo::Class,
                detail: "Built-in Collection object".to_string(),
                range: dummy_span,
                selection_range: dummy_span,
                container_name: None,
                declared_type: Some("Collection".to_string()),
                externally_visible: false,
                source_path: None,
            };
            let collection_index = self.push_declaration(collection_def);
            self.module_scope
                .insert(normalize_name("Collection"), collection_index);
        }

        let mut collection_scope = ClassScope::default();
        for (name, detail, kind, declared_type) in [
            (
                "Add",
                "Sub Collection.Add(Item, [Key As String], [Before], [After])\n\nAdds a member to a Collection object.",
                SymbolKindInfo::Procedure,
                None,
            ),
            (
                "Count",
                "Property Collection.Count As Long\n\nReturns the number of objects in a Collection.",
                SymbolKindInfo::Property,
                None,
            ),
            (
                "Item",
                "Function Collection.Item(Index) As Variant\n\nReturns a specific member of a Collection by index or key.",
                SymbolKindInfo::Procedure,
                None,
            ),
            (
                "_NewEnum",
                "Property Collection._NewEnum As IEnumVARIANT\n\nReturns an enumerator for Collection iteration.",
                SymbolKindInfo::Property,
                Some("IEnumVARIANT".to_string()),
            ),
            (
                "Remove",
                "Sub Collection.Remove(Index)\n\nRemoves a member from a Collection object.",
                SymbolKindInfo::Procedure,
                None,
            ),
        ] {
            let definition = SymbolDefinition {
                name: name.to_string(),
                kind,
                detail: detail.to_string(),
                range: dummy_span,
                selection_range: dummy_span,
                container_name: Some("Collection".to_string()),
                declared_type,
                externally_visible: true,
                source_path: None,
            };
            let index = self.push_declaration(definition);
            collection_scope.members.insert(normalize_name(name), index);
        }

        self.class_scopes
            .entry(normalize_name("Collection"))
            .or_insert(collection_scope);
    }

    fn seed_host_object_declarations(
        &mut self,
        automation_globals: &HashMap<String, AutomationGlobalInfo>,
        com_types: &HashMap<String, ComTypeInfo>,
    ) {
        let dummy_span = SourceSpan {
            start: SourceLocation {
                offset: 0,
                line: 0,
                column: 0,
            },
            end: SourceLocation {
                offset: 0,
                line: 0,
                column: 0,
            },
        };

        for global in automation_globals.values() {
            let key = normalize_name(&global.name);
            if self.module_scope.contains_key(&key) {
                continue;
            }
            let declared_type =
                (!global.object_class.trim().is_empty()).then(|| global.object_class.clone());
            let detail = match &declared_type {
                Some(class_name) => format!("Host global {} As {}", global.name, class_name),
                None => format!("Host global {}", global.name),
            };
            let definition = SymbolDefinition {
                name: global.name.clone(),
                kind: SymbolKindInfo::Variable,
                detail,
                range: dummy_span,
                selection_range: dummy_span,
                container_name: None,
                declared_type,
                externally_visible: true,
                source_path: None,
            };
            let index = self.push_declaration(definition);
            self.module_scope.insert(key, index);
        }

        for com_type in com_types.values() {
            let class_key = normalize_name(&com_type.name);
            let existing_members = self
                .class_scopes
                .get(&class_key)
                .map(|scope| scope.members.clone())
                .unwrap_or_default();
            let mut staged_members = Vec::new();
            for member in &com_type.members {
                let member_key = normalize_name(&member.name);
                if existing_members.contains_key(&member_key)
                    || staged_members
                        .iter()
                        .any(|(key, _): &(String, usize)| key == &member_key)
                {
                    continue;
                }
                let definition = SymbolDefinition {
                    name: member.name.clone(),
                    kind: com_member_symbol_kind(member),
                    detail: format_com_member_signature(com_type, member),
                    range: dummy_span,
                    selection_range: dummy_span,
                    container_name: Some(com_type.name.clone()),
                    declared_type: member.return_object_class.clone(),
                    externally_visible: true,
                    source_path: None,
                };
                let index = self.push_declaration(definition);
                staged_members.push((member_key, index));
            }
            let scope = self.class_scopes.entry(class_key).or_default();
            for (member_key, index) in staged_members {
                scope.members.insert(member_key, index);
            }
        }
    }

    fn seed_project_symbols(&mut self, project: &ProjectContext) {
        let dummy_span = SourceSpan {
            start: SourceLocation {
                offset: 0,
                line: 0,
                column: 0,
            },
            end: SourceLocation {
                offset: 0,
                line: 0,
                column: 0,
            },
        };

        for file in &project.definition.files {
            if file.kind != ProjectFileKind::Module {
                continue;
            }

            let key = normalize_name(&file.logical_name);
            if self.module_scope.contains_key(&key) {
                continue;
            }

            let def = SymbolDefinition {
                name: file.logical_name.clone(),
                kind: SymbolKindInfo::Module,
                detail: format!("Module {}", file.logical_name),
                range: dummy_span,
                selection_range: dummy_span,
                container_name: None,
                declared_type: Some(file.logical_name.clone()),
                externally_visible: true,
                source_path: Some(file.path.clone()),
            };
            let index = self.push_declaration(def);
            self.module_scope.insert(key, index);
            self.class_scopes.entry(normalize_name(&file.logical_name)).or_default();
        }

        for (member_index, member) in project.merged_module.members.iter().enumerate() {
            let file = project
                .member_paths
                .get(member_index)
                .and_then(|member_path| {
                    project
                        .definition
                        .files
                        .iter()
                        .find(|file| &file.path == member_path)
                });
            let source_lines = project
                .member_paths
                .get(member_index)
                .and_then(|p| project.file_source_lines.get(p));

            match member {
                ModuleMember::Class(class) => {
                    let class_key = normalize_name(&class.name);
                    if self.class_scopes.contains_key(&class_key) {
                        continue;
                    }

                    let class_def = self.project_symbol_definition(
                        project,
                        file,
                        class.name.clone(),
                        SymbolKindInfo::Class,
                        format!("Class {}", class.name),
                        class.span,
                        None,
                        None,
                        true,
                    );
                    let class_index = self.push_declaration(class_def);
                    self.module_scope
                        .entry(class_key.clone())
                        .or_insert(class_index);

                    let mut scope = ClassScope::default();

                    for event in &class.events {
                        let def = self.project_symbol_definition(
                            project,
                            file,
                            event.name.clone(),
                            SymbolKindInfo::Event,
                            format_event_signature(event),
                            event.span,
                            Some(class.name.clone()),
                            None,
                            true,
                        );
                        let index = self.push_declaration(def);
                        scope.events.insert(normalize_name(&event.name), index);
                    }

                    for class_member in &class.members {
                        match class_member {
                            ClassMember::Field(field) => {
                                let declared_type =
                                    field.type_name.as_ref().map(|t| t.name.clone());
                                let visible = matches!(field.access, Some(AccessModifier::Public));
                                let def = self.project_symbol_definition(
                                    project,
                                    file,
                                    field.name.clone(),
                                    SymbolKindInfo::Field,
                                    format_var_signature(field),
                                    field.span,
                                    Some(class.name.clone()),
                                    declared_type,
                                    visible,
                                );
                                let index = self.push_declaration(def);
                                scope.fields.insert(normalize_name(&field.name), index);
                            }
                            ClassMember::Procedure(procedure) => {
                                let kind = match procedure.kind {
                                    ProcedureKind::Sub | ProcedureKind::Function => {
                                        SymbolKindInfo::Procedure
                                    }
                                    _ => SymbolKindInfo::Property,
                                };
                                let declared_type = match procedure.kind {
                                    ProcedureKind::Function | ProcedureKind::PropertyGet => {
                                        procedure.return_type.as_ref().map(|t| t.name.clone())
                                    }
                                    _ => None,
                                };
                                let visible =
                                    !matches!(procedure.access, Some(AccessModifier::Private));
                                let detail =
                                    procedure_detail_with_comments(procedure, source_lines);
                                let def = self.project_symbol_definition(
                                    project,
                                    file,
                                    procedure.name.clone(),
                                    kind,
                                    detail,
                                    procedure.span,
                                    Some(class.name.clone()),
                                    declared_type,
                                    visible,
                                );
                                let index = self.push_declaration(def);
                                scope.members.insert(normalize_name(&procedure.name), index);
                            }
                        }
                    }

                    self.class_scopes.insert(class_key, scope);
                }
                ModuleMember::Procedure(procedure) => {
                    let key = normalize_name(&procedure.name);
                    if self.module_scope.contains_key(&key) {
                        continue;
                    }
                    let kind = match procedure.kind {
                        ProcedureKind::Sub | ProcedureKind::Function => SymbolKindInfo::Procedure,
                        _ => SymbolKindInfo::Property,
                    };
                    let visible = !matches!(procedure.access, Some(AccessModifier::Private));
                    let def = self.project_symbol_definition(
                        project,
                        file,
                        procedure.name.clone(),
                        kind.clone(),
                        format_procedure_signature(procedure),
                        procedure.span,
                        None,
                        None,
                        visible,
                    );
                    let index = self.push_declaration(def);
                    self.module_scope.insert(key, index);

                    if let Some(file) = file.filter(|file| file.kind == ProjectFileKind::Module) {
                        self.seed_project_module_member(
                            &file.logical_name,
                            SymbolDefinition {
                                name: procedure.name.clone(),
                                kind,
                                detail: format_procedure_signature(procedure),
                                range: dummy_span,
                                selection_range: dummy_span,
                                container_name: Some(file.logical_name.clone()),
                                declared_type: None,
                                externally_visible: visible,
                                source_path: Some(file.path.clone()),
                            },
                        );
                    }
                }
                ModuleMember::Const(decl) => {
                    let key = normalize_name(&decl.name);
                    if self.module_scope.contains_key(&key) {
                        continue;
                    }
                    let visible = matches!(decl.access, Some(AccessModifier::Public));
                    let def = self.project_symbol_definition(
                        project,
                        file,
                        decl.name.clone(),
                        SymbolKindInfo::Constant,
                        format_const_signature(decl),
                        decl.span,
                        None,
                        None,
                        visible,
                    );
                    let index = self.push_declaration(def);
                    self.module_scope.insert(key, index);

                    if let Some(file) = file.filter(|file| file.kind == ProjectFileKind::Module) {
                        self.seed_project_module_member(
                            &file.logical_name,
                            SymbolDefinition {
                                name: decl.name.clone(),
                                kind: SymbolKindInfo::Constant,
                                detail: format_const_signature(decl),
                                range: dummy_span,
                                selection_range: dummy_span,
                                container_name: Some(file.logical_name.clone()),
                                declared_type: None,
                                externally_visible: visible,
                                source_path: Some(file.path.clone()),
                            },
                        );
                    }
                }
                ModuleMember::Enum(decl) => {
                    let key = normalize_name(&decl.name);
                    if self.module_scope.contains_key(&key) {
                        continue;
                    }
                    let visible = !matches!(decl.access, Some(AccessModifier::Private));
                    let def = self.project_symbol_definition(
                        project,
                        file,
                        decl.name.clone(),
                        SymbolKindInfo::Enum,
                        format!("Enum {}", decl.name),
                        decl.span,
                        None,
                        None,
                        visible,
                    );
                    let index = self.push_declaration(def);
                    self.module_scope.insert(key, index);

                    for em in &decl.members {
                        let em_key = normalize_name(&em.name);
                        if self.module_scope.contains_key(&em_key) {
                            continue;
                        }
                        let def = self.project_symbol_definition(
                            project,
                            file,
                            em.name.clone(),
                            SymbolKindInfo::EnumMember,
                            format!("{} member {}", decl.name, em.name),
                            em.span,
                            Some(decl.name.clone()),
                            None,
                            visible,
                        );
                        let index = self.push_declaration(def);
                        self.module_scope.insert(em_key, index);
                        self.module_scope
                            .insert(normalize_name(&format!("{}.{}", decl.name, em.name)), index);

                        if let Some(file) = file.filter(|file| file.kind == ProjectFileKind::Module)
                        {
                            self.seed_project_module_member(
                                &file.logical_name,
                                SymbolDefinition {
                                    name: em.name.clone(),
                                    kind: SymbolKindInfo::EnumMember,
                                    detail: format!("{} member {}", decl.name, em.name),
                                    range: dummy_span,
                                    selection_range: dummy_span,
                                    container_name: Some(file.logical_name.clone()),
                                    declared_type: None,
                                    externally_visible: visible,
                                    source_path: Some(file.path.clone()),
                                },
                            );
                        }
                    }
                }
                ModuleMember::Type(decl) => {
                    let key = normalize_name(&decl.name);
                    if self.module_scope.contains_key(&key) {
                        continue;
                    }
                    let def = self.project_symbol_definition(
                        project,
                        file,
                        decl.name.clone(),
                        SymbolKindInfo::Type,
                        format!("Type {}", decl.name),
                        decl.span,
                        None,
                        None,
                        true,
                    );
                    let index = self.push_declaration(def);
                    self.module_scope.insert(key, index);
                }
                ModuleMember::Var(decl) => {
                    let key = normalize_name(&decl.name);
                    if self.module_scope.contains_key(&key) {
                        continue;
                    }
                    let visible = matches!(decl.access, Some(AccessModifier::Public));
                    let declared_type = decl.type_name.as_ref().map(|t| t.name.clone());
                    let def = self.project_symbol_definition(
                        project,
                        file,
                        decl.name.clone(),
                        SymbolKindInfo::Variable,
                        format_var_signature(decl),
                        decl.span,
                        None,
                        declared_type.clone(),
                        visible,
                    );
                    let index = self.push_declaration(def);
                    self.module_scope.insert(key, index);

                    if let Some(file) = file.filter(|file| file.kind == ProjectFileKind::Module) {
                        self.seed_project_module_member(
                            &file.logical_name,
                            SymbolDefinition {
                                name: decl.name.clone(),
                                kind: SymbolKindInfo::Variable,
                                detail: format_var_signature(decl),
                                range: dummy_span,
                                selection_range: dummy_span,
                                container_name: Some(file.logical_name.clone()),
                                declared_type,
                                externally_visible: visible,
                                source_path: Some(file.path.clone()),
                            },
                        );
                    }
                }
            }
        }
    }

    fn seed_project_module_member(&mut self, module_name: &str, definition: SymbolDefinition) {
        let member_key = normalize_name(&definition.name);
        let index = self.push_declaration(definition);
        let scope = self.class_scopes.entry(normalize_name(module_name)).or_default();
        scope.members.entry(member_key).or_insert(index);
    }

    fn project_symbol_definition(
        &self,
        project: &ProjectContext,
        file: Option<&crate::host::ProjectFile>,
        name: String,
        kind: SymbolKindInfo,
        detail: String,
        span: SourceSpan,
        container_name: Option<String>,
        declared_type: Option<String>,
        externally_visible: bool,
    ) -> SymbolDefinition {
        let translated = file
            .and_then(|file| project.file_prepared.get(&file.path))
            .and_then(|prepared| translate_span(&prepared.line_map, span))
            .unwrap_or(span);
        SymbolDefinition {
            name,
            kind,
            detail,
            range: translated,
            selection_range: translated,
            container_name,
            declared_type,
            externally_visible,
            source_path: file.map(|f| f.path.clone()),
        }
    }

    fn collect_top_level_declarations(&mut self) {
        for member in &self.module.members {
            match member {
                ModuleMember::Procedure(procedure) => {
                    let definition = self.procedure_definition(procedure, None);
                    let index = self.push_declaration(definition);
                    self.module_scope
                        .insert(normalize_name(&procedure.name), index);
                }
                ModuleMember::Class(class) => {
                    let class_name = class.name.clone();
                    let class_definition = self.class_definition(class);
                    let class_index = self.push_declaration(class_definition);
                    self.module_scope
                        .insert(normalize_name(&class.name), class_index);

                    let mut scope = ClassScope::default();
                    for event in &class.events {
                        let definition = self.event_definition(event, Some(class_name.clone()));
                        let index = self.push_declaration(definition);
                        scope.events.insert(normalize_name(&event.name), index);
                    }

                    for class_member in &class.members {
                        match class_member {
                            ClassMember::Field(field) => {
                                let definition = self.var_definition(
                                    field,
                                    SymbolKindInfo::Field,
                                    Some(class_name.clone()),
                                );
                                let index = self.push_declaration(definition);
                                scope.fields.insert(normalize_name(&field.name), index);
                            }
                            ClassMember::Procedure(procedure) => {
                                let definition =
                                    self.procedure_definition(procedure, Some(class_name.clone()));
                                let index = self.push_declaration(definition);
                                scope.members.insert(normalize_name(&procedure.name), index);
                            }
                        }
                    }

                    self.class_scopes.insert(normalize_name(&class.name), scope);
                }
                ModuleMember::Const(decl) => {
                    let definition = self.const_definition(decl);
                    let index = self.push_declaration(definition);
                    self.module_scope.insert(normalize_name(&decl.name), index);
                }
                ModuleMember::Enum(decl) => {
                    let definition = self.enum_definition(decl);
                    let enum_index = self.push_declaration(definition);
                    self.module_scope
                        .insert(normalize_name(&decl.name), enum_index);

                    for member in &decl.members {
                        let definition = self.enum_member_definition(member, &decl.name);
                        let index = self.push_declaration(definition);
                        self.module_scope
                            .insert(normalize_name(&member.name), index);
                        self.module_scope.insert(
                            normalize_name(&format!("{}.{}", decl.name, member.name)),
                            index,
                        );
                    }
                }
                ModuleMember::Type(decl) => {
                    let definition = self.type_definition(decl);
                    let index = self.push_declaration(definition);
                    self.module_scope.insert(normalize_name(&decl.name), index);
                }
                ModuleMember::Var(decl) => {
                    let definition = self.var_definition(decl, SymbolKindInfo::Variable, None);
                    let index = self.push_declaration(definition);
                    self.module_scope.insert(normalize_name(&decl.name), index);
                }
            }
        }
    }

    fn build_symbol_tree(&self) -> Vec<DocumentSymbolInfo> {
        let mut symbols = Vec::new();

        for member in &self.module.members {
            match member {
                ModuleMember::Procedure(procedure) => symbols.push(DocumentSymbolInfo {
                    definition: self.find_definition(&procedure.name, procedure.span),
                    children: Vec::new(),
                }),
                ModuleMember::Class(class) => {
                    if self.prepared.synthetic_container_name.as_deref()
                        == Some(class.name.as_str())
                    {
                        symbols.extend(class.events.iter().map(|event| DocumentSymbolInfo {
                            definition: self.find_definition(&event.name, event.span),
                            children: Vec::new(),
                        }));
                        symbols.extend(class.members.iter().map(|member| match member {
                            ClassMember::Field(field) => DocumentSymbolInfo {
                                definition: self.find_definition(&field.name, field.span),
                                children: Vec::new(),
                            },
                            ClassMember::Procedure(procedure) => DocumentSymbolInfo {
                                definition: self.find_definition(&procedure.name, procedure.span),
                                children: Vec::new(),
                            },
                        }));
                        continue;
                    }

                    let mut children = class
                        .events
                        .iter()
                        .map(|event| DocumentSymbolInfo {
                            definition: self.find_definition(&event.name, event.span),
                            children: Vec::new(),
                        })
                        .collect::<Vec<_>>();
                    children.extend(class.members.iter().map(|member| match member {
                        ClassMember::Field(field) => DocumentSymbolInfo {
                            definition: self.find_definition(&field.name, field.span),
                            children: Vec::new(),
                        },
                        ClassMember::Procedure(procedure) => DocumentSymbolInfo {
                            definition: self.find_definition(&procedure.name, procedure.span),
                            children: Vec::new(),
                        },
                    }));

                    symbols.push(DocumentSymbolInfo {
                        definition: self.find_definition(&class.name, class.span),
                        children,
                    });
                }
                ModuleMember::Const(decl) => symbols.push(DocumentSymbolInfo {
                    definition: self.find_definition(&decl.name, decl.span),
                    children: Vec::new(),
                }),
                ModuleMember::Enum(decl) => symbols.push(DocumentSymbolInfo {
                    definition: self.find_definition(&decl.name, decl.span),
                    children: decl
                        .members
                        .iter()
                        .map(|member| DocumentSymbolInfo {
                            definition: self.find_definition(&member.name, member.span),
                            children: Vec::new(),
                        })
                        .collect(),
                }),
                ModuleMember::Type(decl) => symbols.push(DocumentSymbolInfo {
                    definition: self.find_definition(&decl.name, decl.span),
                    children: decl
                        .fields
                        .iter()
                        .map(|field| DocumentSymbolInfo {
                            definition: self.find_definition(&field.name, field.span),
                            children: Vec::new(),
                        })
                        .collect(),
                }),
                ModuleMember::Var(decl) => symbols.push(DocumentSymbolInfo {
                    definition: self.find_definition(&decl.name, decl.span),
                    children: Vec::new(),
                }),
            }
        }

        symbols
    }

    fn collect_references(&mut self) {
        for member in &self.module.members {
            match member {
                ModuleMember::Procedure(procedure) => {
                    self.collect_procedure_references(procedure, None);
                }
                ModuleMember::Class(class) => {
                    for class_member in &class.members {
                        if let ClassMember::Procedure(procedure) = class_member {
                            self.collect_procedure_references(procedure, Some(class));
                        }
                    }
                }
                ModuleMember::Const(_)
                | ModuleMember::Enum(_)
                | ModuleMember::Type(_)
                | ModuleMember::Var(_) => {}
            }
        }
    }

    fn collect_procedure_references(
        &mut self,
        procedure: &ProcedureDecl,
        owner_class: Option<&ClassDecl>,
    ) {
        let mut scope = ProcedureScope::default();
        if matches!(
            procedure.kind,
            ProcedureKind::Function | ProcedureKind::PropertyGet
        ) {
            let declared_type = procedure.return_type.as_ref().map(|t| t.name.clone());
            let definition = self.definition_with_type(
                procedure.name.clone(),
                SymbolKindInfo::Variable,
                format!("{} return value", procedure.name),
                procedure.span,
                procedure.name.as_str(),
                owner_class.map(|class| class.name.clone()),
                declared_type,
            );
            let index = self.push_declaration(definition);
            scope.insert(&procedure.name, index);
        }

        for parameter in &procedure.params {
            let declared_type = parameter.type_name.as_ref().map(|t| t.name.clone());
            let definition = self.definition_with_type(
                parameter.name.clone(),
                SymbolKindInfo::Parameter,
                format_parameter_signature(parameter),
                parameter.span,
                parameter.name.as_str(),
                owner_class.map(|class| class.name.clone()),
                declared_type,
            );
            let index = self.push_declaration(definition);
            scope.insert(&parameter.name, index);
        }

        self.collect_local_declarations(&procedure.body, owner_class, &mut scope);
        self.collect_stmt_references(&procedure.body, owner_class, &scope);
    }

    fn collect_local_declarations(
        &mut self,
        body: &[Stmt],
        owner_class: Option<&ClassDecl>,
        scope: &mut ProcedureScope,
    ) {
        for stmt in body {
            match stmt {
                Stmt::VarDecl(decl) => {
                    if scope.lookup(&decl.name).is_none() {
                        let declared_type = decl.type_name.as_ref().map(|t| t.name.clone());
                        let definition = self.definition_with_type(
                            decl.name.clone(),
                            SymbolKindInfo::Variable,
                            format_var_signature(decl),
                            decl.span,
                            decl.name.as_str(),
                            owner_class.map(|class| class.name.clone()),
                            declared_type,
                        );
                        let index = self.push_declaration(definition);
                        scope.insert(&decl.name, index);
                    }
                }
                Stmt::VarDeclGroup { decls, .. } => {
                    for decl in decls {
                        if scope.lookup(&decl.name).is_none() {
                            let declared_type = decl.type_name.as_ref().map(|t| t.name.clone());
                            let definition = self.definition_with_type(
                                decl.name.clone(),
                                SymbolKindInfo::Variable,
                                format_var_signature(decl),
                                decl.span,
                                decl.name.as_str(),
                                owner_class.map(|class| class.name.clone()),
                                declared_type,
                            );
                            let index = self.push_declaration(definition);
                            scope.insert(&decl.name, index);
                        }
                    }
                }
                Stmt::Const(decl) => {
                    if scope.lookup(&decl.name).is_none() {
                        let definition = self.definition(
                            decl.name.clone(),
                            SymbolKindInfo::Constant,
                            format!("Const {} = ...", decl.name),
                            decl.span,
                            decl.name.as_str(),
                            owner_class.map(|class| class.name.clone()),
                        );
                        let index = self.push_declaration(definition);
                        scope.insert(&decl.name, index);
                    }
                }
                Stmt::For { variable, body, .. } | Stmt::ForEach { variable, body, .. } => {
                    if scope.lookup(variable).is_none() {
                        let definition = self.definition(
                            variable.clone(),
                            SymbolKindInfo::Variable,
                            format!("Dim {variable} As Variant"),
                            stmt_span(stmt),
                            variable.as_str(),
                            owner_class.map(|class| class.name.clone()),
                        );
                        let index = self.push_declaration(definition);
                        scope.insert(variable, index);
                    }
                    self.collect_local_declarations(body, owner_class, scope);
                }
                Stmt::If {
                    then_body,
                    else_body,
                    ..
                } => {
                    self.collect_local_declarations(then_body, owner_class, scope);
                    self.collect_local_declarations(else_body, owner_class, scope);
                }
                Stmt::SelectCase {
                    cases, else_body, ..
                } => {
                    for case in cases {
                        self.collect_local_declarations(&case.body, owner_class, scope);
                    }
                    self.collect_local_declarations(else_body, owner_class, scope);
                }
                Stmt::While { body, .. } | Stmt::DoLoop { body, .. } | Stmt::With { body, .. } => {
                    self.collect_local_declarations(body, owner_class, scope)
                }
                Stmt::OnGoto { .. } => {}
                Stmt::Label { .. }
                | Stmt::ReDim { .. }
                | Stmt::Erase { .. }
                | Stmt::SetAssignment { .. }
                | Stmt::Assignment { .. }
                | Stmt::Call { .. }
                | Stmt::Exit { .. }
                | Stmt::OnErrorResumeNext { .. }
                | Stmt::OnErrorGoto0 { .. }
                | Stmt::OnErrorGotoLabel { .. }
                | Stmt::GoTo { .. }
                | Stmt::GoSub { .. }
                | Stmt::Return { .. }
                | Stmt::Resume { .. }
                | Stmt::ResumeNext { .. }
                | Stmt::ResumeLabel { .. }
                | Stmt::RaiseEvent { .. } => {}
            }
        }
    }

    fn collect_stmt_references(
        &mut self,
        body: &[Stmt],
        owner_class: Option<&ClassDecl>,
        scope: &ProcedureScope,
    ) {
        for stmt in body {
            match stmt {
                Stmt::VarDecl(_) | Stmt::VarDeclGroup { .. } | Stmt::Label { .. } => {}
                Stmt::Const(decl) => {
                    self.collect_expr_references(&decl.value, owner_class, scope);
                }
                Stmt::ReDim { bounds, .. } => {
                    for bound in bounds {
                        self.collect_bound_references(bound, owner_class, scope);
                    }
                }
                Stmt::OnGoto { selector, .. } => {
                    self.collect_expr_references(selector, owner_class, scope);
                }
                Stmt::Erase { target, .. } => {
                    self.collect_expr_references(target, owner_class, scope);
                }
                Stmt::SetAssignment { target, value, .. }
                | Stmt::Assignment { target, value, .. } => {
                    self.collect_expr_references(target, owner_class, scope);
                    self.collect_expr_references(value, owner_class, scope);
                }
                Stmt::Call { callee, args, .. } => {
                    self.collect_expr_references(callee, owner_class, scope);
                    self.collect_args_references(args, owner_class, scope);
                }
                Stmt::If {
                    condition,
                    then_body,
                    else_body,
                    ..
                } => {
                    self.collect_expr_references(condition, owner_class, scope);
                    self.collect_stmt_references(then_body, owner_class, scope);
                    self.collect_stmt_references(else_body, owner_class, scope);
                }
                Stmt::SelectCase {
                    selector,
                    cases,
                    else_body,
                    ..
                } => {
                    self.collect_expr_references(selector, owner_class, scope);
                    for case in cases {
                        self.collect_case_references(case, owner_class, scope);
                    }
                    self.collect_stmt_references(else_body, owner_class, scope);
                }
                Stmt::For {
                    start,
                    end,
                    step,
                    body,
                    ..
                } => {
                    self.collect_expr_references(start, owner_class, scope);
                    self.collect_expr_references(end, owner_class, scope);
                    if let Some(step) = step {
                        self.collect_expr_references(step, owner_class, scope);
                    }
                    self.collect_stmt_references(body, owner_class, scope);
                }
                Stmt::ForEach {
                    collection, body, ..
                } => {
                    self.collect_expr_references(collection, owner_class, scope);
                    self.collect_stmt_references(body, owner_class, scope);
                }
                Stmt::While {
                    condition, body, ..
                } => {
                    self.collect_expr_references(condition, owner_class, scope);
                    self.collect_stmt_references(body, owner_class, scope);
                }
                Stmt::DoLoop {
                    condition, body, ..
                } => {
                    if let Some(condition) = condition {
                        self.collect_expr_references(condition, owner_class, scope);
                    }
                    self.collect_stmt_references(body, owner_class, scope);
                }
                Stmt::With { target, body, .. } => {
                    self.collect_expr_references(target, owner_class, scope);
                    self.collect_stmt_references(body, owner_class, scope);
                }
                Stmt::RaiseEvent { args, .. } => {
                    self.collect_args_references(args, owner_class, scope);
                }
                Stmt::Exit { .. }
                | Stmt::OnErrorResumeNext { .. }
                | Stmt::OnErrorGoto0 { .. }
                | Stmt::OnErrorGotoLabel { .. }
                | Stmt::GoTo { .. }
                | Stmt::GoSub { .. }
                | Stmt::Return { .. }
                | Stmt::Resume { .. }
                | Stmt::ResumeNext { .. }
                | Stmt::ResumeLabel { .. } => {}
            }
        }
    }

    fn collect_case_references(
        &mut self,
        case: &CaseBlock,
        owner_class: Option<&ClassDecl>,
        scope: &ProcedureScope,
    ) {
        for value in &case.values {
            self.collect_expr_references(value, owner_class, scope);
        }
        self.collect_stmt_references(&case.body, owner_class, scope);
    }

    fn collect_bound_references(
        &mut self,
        bound: &ArrayBound,
        owner_class: Option<&ClassDecl>,
        scope: &ProcedureScope,
    ) {
        if let Some(lower) = &bound.lower {
            self.collect_expr_references(lower, owner_class, scope);
        }
        self.collect_expr_references(&bound.upper, owner_class, scope);
    }

    fn collect_args_references(
        &mut self,
        args: &[CallArg],
        owner_class: Option<&ClassDecl>,
        scope: &ProcedureScope,
    ) {
        for arg in args {
            self.collect_expr_references(&arg.value, owner_class, scope);
        }
    }

    fn collect_expr_references(
        &mut self,
        expr: &Expr,
        owner_class: Option<&ClassDecl>,
        scope: &ProcedureScope,
    ) {
        match expr {
            Expr::Identifier { name, span } => {
                if let Some(target_index) =
                    self.resolve_name(name, owner_class.map(|class| class.name.as_str()), scope)
                {
                    if let Some(span) = translate_span(&self.prepared.line_map, *span) {
                        self.references
                            .push(ResolvedReference { span, target_index });
                    }
                }
            }
            Expr::NewObject { class_name, span } => {
                if let Some(target_index) =
                    self.module_scope.get(&normalize_name(class_name)).copied()
                {
                    if let Some(span) = translate_span(&self.prepared.line_map, *span) {
                        self.references
                            .push(ResolvedReference { span, target_index });
                    }
                }
            }
            Expr::AddressOf {
                procedure_name,
                span,
            } => {
                if let Some(target_index) = self.resolve_name(
                    procedure_name,
                    owner_class.map(|class| class.name.as_str()),
                    scope,
                ) {
                    if let Some(span) = translate_span(&self.prepared.line_map, *span) {
                        self.references
                            .push(ResolvedReference { span, target_index });
                    }
                }
            }
            Expr::TypeOfIs { expr, .. } => {
                self.collect_expr_references(expr, owner_class, scope);
            }
            Expr::MemberAccess {
                target,
                member,
                span,
            } => {
                self.collect_expr_references(target, owner_class, scope);
                if let Some(class_name) = self.resolve_expr_class(target, owner_class, scope) {
                    if let Some(class_scope) = self.class_scopes.get(&normalize_name(&class_name)) {
                        let target_index = class_scope
                            .members
                            .get(&normalize_name(member))
                            .or_else(|| class_scope.fields.get(&normalize_name(member)))
                            .or_else(|| class_scope.events.get(&normalize_name(member)))
                            .copied();
                        if let Some(target_index) = target_index {
                            if let Some(member_span) = find_member_span(self.tokens, *span, member)
                            {
                                if let Some(translated) =
                                    translate_span(&self.prepared.line_map, member_span)
                                {
                                    self.references.push(ResolvedReference {
                                        span: translated,
                                        target_index,
                                    });
                                }
                            }
                        }
                    }
                }
            }
            Expr::Invocation { target, args, .. } => {
                self.collect_expr_references(target, owner_class, scope);
                self.collect_args_references(args, owner_class, scope);
            }
            Expr::Unary { expr, .. } => {
                self.collect_expr_references(expr, owner_class, scope);
            }
            Expr::Binary { left, right, .. } => {
                self.collect_expr_references(left, owner_class, scope);
                self.collect_expr_references(right, owner_class, scope);
            }
            Expr::IntegerLiteral { .. }
            | Expr::FloatLiteral { .. }
            | Expr::StringLiteral { .. }
            | Expr::BooleanLiteral { .. } => {}
        }
    }

    fn resolve_expr_class(
        &self,
        expr: &Expr,
        owner_class: Option<&ClassDecl>,
        scope: &ProcedureScope,
    ) -> Option<String> {
        match expr {
            Expr::Identifier { name, .. } => {
                if name.eq_ignore_ascii_case("Me") {
                    return owner_class.map(|c| c.name.clone());
                }
                let index = self.resolve_name(name, owner_class.map(|c| c.name.as_str()), scope)?;
                let decl = self.declarations.get(index)?;
                decl.declared_type.clone().or_else(|| {
                    matches!(decl.kind, SymbolKindInfo::Class | SymbolKindInfo::Module)
                        .then(|| decl.name.clone())
                })
            }
            Expr::NewObject { class_name, .. } => Some(class_name.clone()),
            Expr::MemberAccess { target, member, .. } => {
                let class_name = self.resolve_expr_class(target, owner_class, scope)?;
                let class_scope = self.class_scopes.get(&normalize_name(&class_name))?;
                let index = class_scope
                    .members
                    .get(&normalize_name(member))
                    .or_else(|| class_scope.fields.get(&normalize_name(member)))
                    .copied()?;
                let decl = self.declarations.get(index)?;
                decl.declared_type.clone()
            }
            Expr::Invocation { target, .. } => self.resolve_expr_class(target, owner_class, scope),
            _ => None,
        }
    }

    fn resolve_name(
        &self,
        name: &str,
        owner_class_name: Option<&str>,
        scope: &ProcedureScope,
    ) -> Option<usize> {
        scope
            .lookup(name)
            .or_else(|| {
                owner_class_name.and_then(|class_name| {
                    self.class_scopes
                        .get(&normalize_name(class_name))
                        .and_then(|scope| {
                            scope
                                .fields
                                .get(&normalize_name(name))
                                .or_else(|| scope.members.get(&normalize_name(name)))
                                .or_else(|| scope.events.get(&normalize_name(name)))
                                .copied()
                        })
                })
            })
            .or_else(|| self.module_scope.get(&normalize_name(name)).copied())
    }

    fn push_declaration(&mut self, definition: SymbolDefinition) -> usize {
        self.declarations.push(definition);
        self.declarations.len() - 1
    }

    fn find_definition(&self, name: &str, fallback_span: SourceSpan) -> SymbolDefinition {
        self.declarations
            .iter()
            .find(|definition| definition.name.eq_ignore_ascii_case(name))
            .cloned()
            .unwrap_or_else(|| SymbolDefinition {
                name: name.to_string(),
                kind: SymbolKindInfo::Variable,
                detail: name.to_string(),
                range: translate_span(&self.prepared.line_map, fallback_span)
                    .unwrap_or(fallback_span),
                selection_range: translate_span(&self.prepared.line_map, fallback_span)
                    .unwrap_or(fallback_span),
                container_name: None,
                declared_type: None,
                externally_visible: true,
                source_path: self.prepared.source_path.clone(),
            })
    }

    fn class_definition(&self, class: &ClassDecl) -> SymbolDefinition {
        if self.prepared.synthetic_container_name.as_deref() == Some(class.name.as_str()) {
            let zero = SourceSpan {
                start: SourceLocation {
                    offset: 0,
                    line: 0,
                    column: 0,
                },
                end: SourceLocation {
                    offset: 0,
                    line: 0,
                    column: 0,
                },
            };
            return SymbolDefinition {
                name: class.name.clone(),
                kind: SymbolKindInfo::Class,
                detail: format!("Class {}", class.name),
                range: zero,
                selection_range: zero,
                container_name: None,
                declared_type: None,
                externally_visible: true,
                source_path: self.prepared.source_path.clone(),
            };
        }
        self.definition(
            class.name.clone(),
            SymbolKindInfo::Class,
            format!("Class {}", class.name),
            class.span,
            class.name.as_str(),
            None,
        )
    }

    fn procedure_definition(
        &self,
        procedure: &ProcedureDecl,
        owner_class: Option<String>,
    ) -> SymbolDefinition {
        let kind = match procedure.kind {
            ProcedureKind::Sub | ProcedureKind::Function => SymbolKindInfo::Procedure,
            ProcedureKind::PropertyGet
            | ProcedureKind::PropertyLet
            | ProcedureKind::PropertySet => SymbolKindInfo::Property,
        };
        self.definition(
            procedure.name.clone(),
            kind,
            self.format_procedure_hover_detail(procedure),
            procedure.span,
            procedure.name.as_str(),
            owner_class,
        )
    }

    fn format_procedure_hover_detail(&self, procedure: &ProcedureDecl) -> String {
        let signature = format_procedure_signature(procedure);
        match self.procedure_comment_block(procedure.span) {
            Some(comment) => format!("{signature}\n\n{comment}"),
            None => signature,
        }
    }

    fn procedure_comment_block(&self, span: SourceSpan) -> Option<String> {
        let translated = translate_span(&self.prepared.line_map, span).unwrap_or(span);
        let declaration_line = translated.start.line;
        extract_adjacent_comment_block(&self.prepared.original_lines, declaration_line)
    }

    fn const_definition(&self, decl: &ConstDecl) -> SymbolDefinition {
        self.definition(
            decl.name.clone(),
            SymbolKindInfo::Constant,
            format_const_signature(decl),
            decl.span,
            decl.name.as_str(),
            None,
        )
    }

    fn enum_definition(&self, decl: &EnumDecl) -> SymbolDefinition {
        self.definition(
            decl.name.clone(),
            SymbolKindInfo::Enum,
            format!("Enum {}", decl.name),
            decl.span,
            decl.name.as_str(),
            None,
        )
    }

    fn enum_member_definition(&self, member: &EnumMember, enum_name: &str) -> SymbolDefinition {
        self.definition(
            member.name.clone(),
            SymbolKindInfo::EnumMember,
            format!("{} member {}", enum_name, member.name),
            member.span,
            member.name.as_str(),
            Some(enum_name.to_string()),
        )
    }

    fn type_definition(&self, decl: &TypeDecl) -> SymbolDefinition {
        self.definition(
            decl.name.clone(),
            SymbolKindInfo::Type,
            format!("Type {}", decl.name),
            decl.span,
            decl.name.as_str(),
            None,
        )
    }

    fn event_definition(&self, decl: &EventDecl, owner_class: Option<String>) -> SymbolDefinition {
        self.definition(
            decl.name.clone(),
            SymbolKindInfo::Event,
            format_event_signature(decl),
            decl.span,
            decl.name.as_str(),
            owner_class,
        )
    }

    fn var_definition(
        &self,
        decl: &VarDecl,
        kind: SymbolKindInfo,
        owner_class: Option<String>,
    ) -> SymbolDefinition {
        let declared_type = decl.type_name.as_ref().map(|t| t.name.clone());
        self.definition_with_type(
            decl.name.clone(),
            kind,
            format_var_signature(decl),
            decl.span,
            decl.name.as_str(),
            owner_class,
            declared_type,
        )
    }

    fn definition(
        &self,
        name: String,
        kind: SymbolKindInfo,
        detail: String,
        span: SourceSpan,
        token_name: &str,
        container_name: Option<String>,
    ) -> SymbolDefinition {
        self.definition_with_type(name, kind, detail, span, token_name, container_name, None)
    }

    fn definition_with_type(
        &self,
        name: String,
        kind: SymbolKindInfo,
        detail: String,
        span: SourceSpan,
        token_name: &str,
        container_name: Option<String>,
        declared_type: Option<String>,
    ) -> SymbolDefinition {
        let range = translate_span(&self.prepared.line_map, span).unwrap_or(span);
        let selection_range = find_name_span(self.tokens, span, token_name)
            .and_then(|span| translate_span(&self.prepared.line_map, span))
            .unwrap_or(range);
        SymbolDefinition {
            name,
            kind,
            detail,
            range,
            selection_range,
            container_name,
            declared_type,
            externally_visible: true,
            source_path: self.prepared.source_path.clone(),
        }
    }
}

fn prepare_document(path: Option<&Path>, text: &str) -> PreparedDocument {
    let original_lines = text.lines().map(str::to_string).collect::<Vec<_>>();
    match path {
        Some(path) => match path.extension().and_then(|ext| ext.to_str()) {
            Some(ext) if ext.eq_ignore_ascii_case("frm") => prepare_form_document(Some(path), text),
            Some(ext) if ext.eq_ignore_ascii_case("cls") => {
                prepare_host_prepared_document(path, text, ProjectFileKind::Class, original_lines)
            }
            _ => prepare_host_prepared_document(path, text, ProjectFileKind::Module, original_lines),
        },
        None => PreparedDocument {
            text: text.to_string(),
            original_lines,
            line_map: identity_line_map(text),
            kind: PreparedDocumentKind::Module,
            synthetic_container_name: None,
            source_path: None,
        },
    }
}

fn prepare_host_prepared_document(
    path: &Path,
    text: &str,
    kind: ProjectFileKind,
    original_lines: Vec<String>,
) -> PreparedDocument {
    let logical_name = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("ClassModule")
        .to_string();
    let file = crate::host::ProjectFile {
        logical_name: logical_name.clone(),
        path: path.to_path_buf(),
        kind,
    };
    let prepared = host::prepare_source_for_compile(
        &file,
        text,
        &ConditionalCompileOptions::default(),
    );
    PreparedDocument {
        text: prepared.text,
        original_lines,
        line_map: prepared.line_map,
        kind: if kind == ProjectFileKind::Class {
            PreparedDocumentKind::SyntheticClass
        } else {
            PreparedDocumentKind::Module
        },
        synthetic_container_name: (kind == ProjectFileKind::Class).then_some(logical_name),
        source_path: Some(path.to_path_buf()),
    }
}

fn prepare_form_document(path: Option<&Path>, text: &str) -> PreparedDocument {
    let class_name = path
        .and_then(|path| path.file_stem())
        .and_then(|stem| stem.to_str())
        .unwrap_or("FormModule")
        .to_string();
    let file_path = path.unwrap_or_else(|| Path::new("Form.frm"));
    let parsed_form = host::parse_frm_document(file_path, &class_name, text);
    let original_lines: Vec<String> = text.lines().map(str::to_string).collect();

    if let Some(form) = &parsed_form.form {
        let control_names = host::collect_form_control_names(&form.designer_root);
        let mut output = String::new();
        let mut line_map: Vec<Option<usize>> = Vec::new();

        for attr in &form.attribute_lines {
            let trimmed = attr.trim();
            if let Some(orig_index) = original_lines.iter().position(|l| l.trim() == trimmed) {
                line_map.push(Some(orig_index + 1));
            } else {
                line_map.push(None);
            }
            output.push_str(attr);
            output.push('\n');
        }

        for name in &control_names {
            output.push_str(&format!("Dim {name} As Object\n"));
            line_map.push(None);
        }

        line_map.push(None); // Class line
        output.push_str(&format!("Class {class_name}\n"));

        let code_lines: Vec<&str> = form.code_behind.lines().collect();
        let code_start = original_lines
            .iter()
            .enumerate()
            .rev()
            .find_map(|(index, line)| {
                line.trim_start()
                    .starts_with("Attribute ")
                    .then_some(index + 1)
            })
            .unwrap_or(0);

        for (i, code_line) in code_lines.iter().enumerate() {
            output.push_str(code_line);
            output.push('\n');
            line_map.push(Some(code_start + i + 1));
        }

        line_map.push(None); // End Class line
        output.push_str("End Class\n");

        PreparedDocument {
            text: output,
            original_lines,
            line_map,
            kind: PreparedDocumentKind::SyntheticFormClass,
            synthetic_container_name: Some(class_name),
            source_path: Some(file_path.to_path_buf()),
        }
    } else {
        let lines: Vec<&str> = text.lines().collect();
        let code_start = lines
            .iter()
            .enumerate()
            .rev()
            .find_map(|(index, line)| {
                line.trim_start()
                    .starts_with("Attribute ")
                    .then_some(index + 1)
            })
            .unwrap_or(0);
        let code_lines = lines.iter().copied().skip(code_start).collect::<Vec<_>>();
        let mut line_map = vec![None];
        for index in code_start..lines.len() {
            line_map.push(Some(index + 1));
        }
        line_map.push(None);

        PreparedDocument {
            text: format!("Class {class_name}\n{}\nEnd Class\n", code_lines.join("\n")),
            original_lines,
            line_map,
            kind: PreparedDocumentKind::SyntheticFormClass,
            synthetic_container_name: Some(class_name),
            source_path: Some(file_path.to_path_buf()),
        }
    }
}

fn procedure_detail_with_comments(
    procedure: &ProcedureDecl,
    source_lines: Option<&Vec<String>>,
) -> String {
    let signature = format_procedure_signature(procedure);
    let comment = source_lines.and_then(|lines| {
        let decl_line = find_procedure_line(lines, &procedure.name)?;
        extract_adjacent_comment_block(lines, decl_line)
    });
    match comment {
        Some(comment) => format!("{signature}\n\n{comment}"),
        None => signature,
    }
}

fn find_procedure_line(lines: &[String], proc_name: &str) -> Option<usize> {
    let name_lower = proc_name.to_lowercase();
    for (i, line) in lines.iter().enumerate() {
        let lower = line.trim().to_lowercase();
        for keyword in &[
            "sub ",
            "function ",
            "property get ",
            "property let ",
            "property set ",
        ] {
            if let Some(pos) = lower.find(keyword) {
                let after = &lower[pos + keyword.len()..];
                if after.starts_with(&name_lower) {
                    let rest = &after[name_lower.len()..];
                    if rest.is_empty() || rest.starts_with('(') || rest.starts_with(' ') {
                        return Some(i + 1);
                    }
                }
            }
        }
    }
    None
}

fn identity_line_map(text: &str) -> Vec<Option<usize>> {
    (1..=line_count(text)).map(Some).collect()
}

fn line_count(text: &str) -> usize {
    text.bytes().filter(|byte| *byte == b'\n').count() + 1
}

fn extract_adjacent_comment_block(lines: &[String], declaration_line: usize) -> Option<String> {
    extract_comment_block_above(lines, declaration_line)
        .or_else(|| extract_comment_block_below(lines, declaration_line))
}

fn extract_comment_block_above(lines: &[String], declaration_line: usize) -> Option<String> {
    if declaration_line <= 1 || declaration_line > lines.len() + 1 {
        return None;
    }

    let mut start = declaration_line.saturating_sub(1);
    let mut saw_comment = false;
    while start > 0 {
        let line = &lines[start - 1];
        if is_comment_line(line) {
            saw_comment = true;
            start -= 1;
            continue;
        }
        if line.trim().is_empty() && saw_comment {
            start -= 1;
            continue;
        }
        break;
    }

    if !saw_comment {
        return None;
    }

    let block = &lines[start..declaration_line - 1];
    normalize_comment_block(block)
}

fn extract_comment_block_below(lines: &[String], declaration_line: usize) -> Option<String> {
    if declaration_line >= lines.len() {
        return None;
    }

    let mut end = declaration_line;
    let mut saw_comment = false;
    while end < lines.len() {
        let line = &lines[end];
        if is_comment_line(line) {
            saw_comment = true;
            end += 1;
            continue;
        }
        if line.trim().is_empty() && saw_comment {
            end += 1;
            continue;
        }
        break;
    }

    if !saw_comment {
        return None;
    }

    normalize_comment_block(&lines[declaration_line..end])
}

fn normalize_comment_block(lines: &[String]) -> Option<String> {
    let normalized = lines
        .iter()
        .map(|line| normalize_comment_line(line))
        .collect::<Vec<_>>();
    let first_content = normalized.iter().position(|line| !line.is_empty())?;
    let last_content = normalized.iter().rposition(|line| !line.is_empty())?;
    Some(format_hover_markdown(
        &normalized[first_content..=last_content],
    ))
}

fn normalize_comment_line(line: &str) -> String {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    if let Some(rest) = trimmed.strip_prefix('\'') {
        return rest.trim_start().to_string();
    }

    if let Some(rest) = strip_rem_comment(trimmed) {
        return rest.trim_start().to_string();
    }

    String::new()
}

fn is_comment_line(line: &str) -> bool {
    let trimmed = line.trim_start();
    trimmed.starts_with('\'') || strip_rem_comment(trimmed).is_some()
}

fn strip_rem_comment(line: &str) -> Option<&str> {
    let rest = line
        .strip_prefix("Rem")
        .or_else(|| line.strip_prefix("REM"))?;
    match rest.chars().next() {
        None => Some(""),
        Some(ch) if ch.is_whitespace() => Some(rest),
        _ => None,
    }
}

fn format_hover_markdown(lines: &[String]) -> String {
    let mut output = Vec::new();
    let mut saw_type_parameters = false;
    let mut saw_parameters = false;

    for line in lines {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            if output.last().is_some_and(|line: &String| !line.is_empty()) {
                output.push(String::new());
            }
            continue;
        }

        if let Some(rest) = trimmed
            .strip_prefix("@returns")
            .or_else(|| trimmed.strip_prefix("@return"))
        {
            push_section_header(&mut output, "## Returns");
            push_section_body(&mut output, rest);
            continue;
        }

        if let Some(rest) = trimmed.strip_prefix("@throws") {
            push_section_header(&mut output, "## Throws");
            push_section_body(&mut output, rest);
            continue;
        }

        if let Some(rest) = trimmed.strip_prefix("@constructor") {
            push_section_header(&mut output, "## Constructor");
            push_section_body(&mut output, rest);
            continue;
        }

        if let Some(rest) = trimmed.strip_prefix("@TODO:") {
            push_section_header(&mut output, "## TODO");
            push_section_body(&mut output, rest);
            continue;
        }

        if let Some(rest) = trimmed.strip_prefix("@param") {
            let rest = rest.trim_start();
            if rest.starts_with('<') {
                if !saw_type_parameters {
                    push_section_header(&mut output, "## Type Parameters");
                    saw_type_parameters = true;
                }
            } else if !saw_parameters {
                push_section_header(&mut output, "## Parameters");
                saw_parameters = true;
            }
            push_parameter_line(&mut output, rest);
            continue;
        }

        output.push(trimmed.to_string());
    }

    while output.last().is_some_and(|line| line.is_empty()) {
        output.pop();
    }

    output.join("\n")
}

fn push_section_header(output: &mut Vec<String>, header: &str) {
    if output.last().is_some_and(|line| !line.is_empty()) {
        output.push(String::new());
    }
    if output.last().is_none_or(|line| line != header) {
        output.push(header.to_string());
    }
}

fn push_section_body(output: &mut Vec<String>, body: &str) {
    let body = body.trim();
    if !body.is_empty() {
        output.push(body.to_string());
    }
}

fn push_parameter_line(output: &mut Vec<String>, body: &str) {
    let body = body.trim();
    if body.is_empty() {
        return;
    }
    output.push(format!("- {body}"));
}

fn translate_span(line_map: &[Option<usize>], span: SourceSpan) -> Option<SourceSpan> {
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

fn find_member_span(
    tokens: &[Token],
    enclosing_span: SourceSpan,
    member_name: &str,
) -> Option<SourceSpan> {
    tokens.iter().rev().find_map(|token| {
        (token.kind == TokenKind::Identifier
            && token.text.eq_ignore_ascii_case(member_name)
            && span_contains_span(enclosing_span, token.span))
        .then_some(token.span)
    })
}

fn find_name_span(tokens: &[Token], enclosing_span: SourceSpan, name: &str) -> Option<SourceSpan> {
    tokens.iter().find_map(|token| {
        (token.kind == TokenKind::Identifier
            && token.text.eq_ignore_ascii_case(name)
            && span_contains_span(enclosing_span, token.span))
        .then_some(token.span)
    })
}

fn span_contains(span: SourceSpan, line: usize, column: usize) -> bool {
    (line > span.start.line || (line == span.start.line && column >= span.start.column))
        && (line < span.end.line || (line == span.end.line && column <= span.end.column))
}

fn span_contains_span(outer: SourceSpan, inner: SourceSpan) -> bool {
    outer.start.line <= inner.start.line
        && outer.end.line >= inner.end.line
        && (outer.start.line < inner.start.line || outer.start.column <= inner.start.column)
        && (outer.end.line > inner.end.line || outer.end.column >= inner.end.column)
}

fn format_procedure_signature(procedure: &ProcedureDecl) -> String {
    let head = match procedure.kind {
        ProcedureKind::Sub => "Sub",
        ProcedureKind::Function => "Function",
        ProcedureKind::PropertyGet => "Property Get",
        ProcedureKind::PropertyLet => "Property Let",
        ProcedureKind::PropertySet => "Property Set",
    };
    let params = procedure
        .params
        .iter()
        .map(format_parameter_signature)
        .collect::<Vec<_>>()
        .join(", ");
    let mut signature = format!("{head} {}({params})", procedure.name);
    if let Some(return_type) = &procedure.return_type {
        signature.push_str(" As ");
        signature.push_str(&format_type_name(return_type));
        if procedure.return_is_dynamic_array {
            signature.push_str("()");
        }
    }
    signature
}

fn format_event_signature(event: &EventDecl) -> String {
    let params = event
        .params
        .iter()
        .map(format_parameter_signature)
        .collect::<Vec<_>>()
        .join(", ");
    format!("Event {}({params})", event.name)
}

fn format_parameter_signature(parameter: &Parameter) -> String {
    let mut text = String::new();
    if parameter.is_optional {
        text.push_str("Optional ");
    }
    text.push_str(match parameter.mode {
        ParamMode::ByVal => "ByVal ",
        ParamMode::ByRef => "ByRef ",
    });
    text.push_str(&parameter.name);
    if let Some(type_name) = &parameter.type_name {
        text.push_str(" As ");
        text.push_str(&format_type_name(type_name));
    }
    if let Some(default_value) = &parameter.default_value {
        text.push_str(" = ");
        text.push_str(&format_expr(default_value));
    }
    text
}

fn format_const_signature(decl: &ConstDecl) -> String {
    let mut text = format!("Const {}", decl.name);
    if let Some(type_name) = &decl.type_name {
        text.push_str(" As ");
        text.push_str(&format_type_name(type_name));
    }
    if let Some(literal) = decl.value.as_literal() {
        text.push_str(" = ");
        text.push_str(&format_literal(&literal));
    }
    text
}

fn format_var_signature(decl: &VarDecl) -> String {
    let storage = match decl.storage {
        VarStorage::Normal => "Dim",
        VarStorage::Static => "Static",
    };
    let mut text = storage.to_string();
    if let Some(access) = decl.access {
        text = match access {
            AccessModifier::Public => "Public".to_string(),
            AccessModifier::Private => "Private".to_string(),
            AccessModifier::Friend => "Friend".to_string(),
        };
    }
    if decl.with_events {
        text.push_str(" WithEvents");
    }
    text.push(' ');
    text.push_str(&decl.name);
    if decl.is_dynamic_array {
        text.push_str("()");
    }
    if let Some(type_name) = &decl.type_name {
        text.push_str(" As ");
        text.push_str(&format_type_name(type_name));
    }
    text
}

fn format_type_name(type_name: &TypeName) -> String {
    match type_name.fixed_length {
        Some(length) => format!("{} * {}", type_name.name, length),
        None => type_name.name.clone(),
    }
}

fn format_literal(literal: &Literal) -> String {
    match literal {
        Literal::Integer(value) => value.to_string(),
        Literal::Double(value) => value.clone(),
        Literal::String(value) => format!("\"{value}\""),
        Literal::Boolean(value) => {
            if *value {
                "True".to_string()
            } else {
                "False".to_string()
            }
        }
    }
}

fn format_expr(expr: &Expr) -> String {
    match expr {
        Expr::Identifier { name, .. } => name.clone(),
        Expr::IntegerLiteral { value, .. } => value.to_string(),
        Expr::FloatLiteral { value, .. } => value.clone(),
        Expr::StringLiteral { value, .. } => format!("\"{value}\""),
        Expr::BooleanLiteral { value, .. } => {
            if *value {
                "True".to_string()
            } else {
                "False".to_string()
            }
        }
        Expr::NewObject { class_name, .. } => format!("New {class_name}"),
        Expr::AddressOf { procedure_name, .. } => format!("AddressOf {procedure_name}"),
        Expr::TypeOfIs {
            expr, type_name, ..
        } => format!("TypeOf {} Is {type_name}", format_expr(expr)),
        Expr::MemberAccess { target, member, .. } => format!("{}.{}", format_expr(target), member),
        Expr::Invocation { target, args, .. } => {
            let args = args
                .iter()
                .map(|arg| match &arg.name {
                    Some(name) => format!("{name}:={}", format_expr(&arg.value)),
                    None => format_expr(&arg.value),
                })
                .collect::<Vec<_>>()
                .join(", ");
            format!("{}({args})", format_expr(target))
        }
        Expr::Unary { op, expr, .. } => match op {
            UnaryOp::Negate => format!("-{}", format_expr(expr)),
            UnaryOp::Positive => format!("+{}", format_expr(expr)),
            UnaryOp::Not => format!("Not {}", format_expr(expr)),
        },
        Expr::Binary {
            left, op, right, ..
        } => format!(
            "{} {} {}",
            format_expr(left),
            format_binary_op(*op),
            format_expr(right)
        ),
    }
}

fn format_binary_op(op: BinaryOp) -> &'static str {
    match op {
        BinaryOp::Is => "Is",
        BinaryOp::Concat => "&",
        BinaryOp::Add => "+",
        BinaryOp::Subtract => "-",
        BinaryOp::Multiply => "*",
        BinaryOp::Power => "^",
        BinaryOp::Divide => "/",
        BinaryOp::IntegerDivide => "\\",
        BinaryOp::Modulo => "Mod",
        BinaryOp::And => "And",
        BinaryOp::Or => "Or",
        BinaryOp::Xor => "Xor",
        BinaryOp::Equal => "=",
        BinaryOp::NotEqual => "<>",
        BinaryOp::Like => "Like",
        BinaryOp::Less => "<",
        BinaryOp::LessEqual => "<=",
        BinaryOp::Greater => ">",
        BinaryOp::GreaterEqual => ">=",
    }
}

fn default_lsp_host_context() -> (
    HashMap<String, ComTypeInfo>,
    HashMap<String, AutomationGlobalInfo>,
) {
    let base_host = default_automation_host();
    let excel_host = ExcelAutomationHost::new();
    let com_types = base_host
        .known_type_infos()
        .into_iter()
        .chain(excel_host.known_type_infos())
        .map(|info| (normalize_name(&info.name), info))
        .collect::<HashMap<_, _>>();
    let mut automation_globals = base_host
        .known_globals()
        .into_iter()
        .map(|info| (normalize_name(&info.name), info))
        .collect::<HashMap<_, _>>();
    automation_globals.extend(
        excel_host
            .known_globals()
            .into_iter()
            .map(|info| (normalize_name(&info.name), info)),
    );
    (com_types, automation_globals)
}

fn com_member_symbol_kind(member: &ComMemberInfo) -> SymbolKindInfo {
    match member.kind {
        ProcedureKind::Sub | ProcedureKind::Function => SymbolKindInfo::Procedure,
        ProcedureKind::PropertyGet | ProcedureKind::PropertyLet | ProcedureKind::PropertySet => {
            SymbolKindInfo::Property
        }
    }
}

fn format_com_member_signature(com_type: &ComTypeInfo, member: &ComMemberInfo) -> String {
    let params = member
        .params
        .iter()
        .map(format_com_parameter)
        .collect::<Vec<_>>()
        .join(", ");
    let owner = &com_type.name;
    match member.kind {
        ProcedureKind::Sub => format!("Sub {owner}.{}({params})", member.name),
        ProcedureKind::Function => {
            format!(
                "Function {owner}.{}({params}) As {}",
                member.name,
                type_name_label(member.return_type, member.return_object_class.as_deref())
            )
        }
        ProcedureKind::PropertyGet => {
            format!(
                "Property Get {owner}.{}({params}) As {}",
                member.name,
                type_name_label(member.return_type, member.return_object_class.as_deref())
            )
        }
        ProcedureKind::PropertyLet => format!("Property Let {owner}.{}({params})", member.name),
        ProcedureKind::PropertySet => format!("Property Set {owner}.{}({params})", member.name),
    }
}

fn format_com_parameter(parameter: &ParameterSymbol) -> String {
    let optional = if parameter.is_optional {
        "Optional "
    } else {
        ""
    };
    let mode = match parameter.mode {
        ParamMode::ByVal => "ByVal ",
        ParamMode::ByRef => "ByRef ",
    };
    let ty = type_name_label(parameter.ty, parameter.object_class.as_deref());
    format!("{optional}{mode}{} As {ty}", parameter.name)
}

fn type_name_label(ty: crate::semantic::types::TypeSymbol, object_class: Option<&str>) -> String {
    if ty == crate::semantic::types::TypeSymbol::Object {
        object_class.unwrap_or("Object").to_string()
    } else {
        ty.to_string()
    }
}

fn stmt_span(stmt: &Stmt) -> SourceSpan {
    match stmt {
        Stmt::Label { span, .. }
        | Stmt::Const(ConstDecl { span, .. })
        | Stmt::VarDecl(VarDecl { span, .. })
        | Stmt::VarDeclGroup { span, .. }
        | Stmt::ReDim { span, .. }
        | Stmt::Erase { span, .. }
        | Stmt::SetAssignment { span, .. }
        | Stmt::Assignment { span, .. }
        | Stmt::Call { span, .. }
        | Stmt::If { span, .. }
        | Stmt::SelectCase { span, .. }
        | Stmt::For { span, .. }
        | Stmt::ForEach { span, .. }
        | Stmt::While { span, .. }
        | Stmt::DoLoop { span, .. }
        | Stmt::Exit { span, .. }
        | Stmt::OnErrorResumeNext { span, .. }
        | Stmt::OnErrorGoto0 { span, .. }
        | Stmt::OnErrorGotoLabel { span, .. }
        | Stmt::OnGoto { span, .. }
        | Stmt::GoTo { span, .. }
        | Stmt::GoSub { span, .. }
        | Stmt::Return { span, .. }
        | Stmt::Resume { span, .. }
        | Stmt::ResumeNext { span, .. }
        | Stmt::ResumeLabel { span, .. }
        | Stmt::With { span, .. }
        | Stmt::RaiseEvent { span, .. } => *span,
    }
}

#[cfg(test)]
mod tests {
    use crate::lsp::{
        PreparedDocumentKind, SymbolKindInfo, analyze_document, analyze_document_in_project,
        build_project_context, format_hover_markdown, prepare_document,
    };

    #[test]
    fn indexes_document_symbols_and_definitions() {
        let analysis = analyze_document(
            None,
            "Option Explicit\nFunction Main() As Long\nDim value As Long\nvalue = 1\nMain = value\nEnd Function\n",
        );

        assert!(
            analysis.diagnostics.is_empty(),
            "{:#?}",
            analysis.diagnostics
        );
        assert_eq!(analysis.symbols.len(), 1);
        assert_eq!(
            analysis.symbols[0].definition.kind,
            SymbolKindInfo::Procedure
        );
        let definition = analysis
            .definition_at(5, 9)
            .expect("expected definition for value use");
        assert_eq!(definition.name, "value");
        assert_eq!(definition.kind, SymbolKindInfo::Variable);
        let hover = analysis.hover_at(5, 9).expect("expected hover");
        assert!(hover.detail.contains("Dim value As Long"));
    }

    #[test]
    fn prepares_class_modules_as_synthetic_classes() {
        let prepared = prepare_document(
            Some(std::path::Path::new("Counter.cls")),
            "VERSION 1.0 CLASS\nBEGIN\n  MultiUse = -1\nEND\nAttribute VB_Name = \"Counter\"\nPrivate currentValue As Long\nPublic Function Value() As Long\nValue = currentValue\nEnd Function\n",
        );

        assert_eq!(prepared.kind, PreparedDocumentKind::SyntheticClass);
        assert!(prepared.text.starts_with("Class Counter"));

        let analysis = analyze_document(
            Some(std::path::Path::new("Counter.cls")),
            "VERSION 1.0 CLASS\nBEGIN\n  MultiUse = -1\nEND\nAttribute VB_Name = \"Counter\"\nPrivate currentValue As Long\nPublic Function Value() As Long\nValue = currentValue\nEnd Function\n",
        );
        assert!(
            analysis.diagnostics.is_empty(),
            "{:#?}",
            analysis.diagnostics
        );
        assert!(
            analysis
                .symbols
                .iter()
                .any(|symbol| symbol.definition.name == "currentValue")
        );
        assert!(
            analysis
                .symbols
                .iter()
                .any(|symbol| symbol.definition.name == "Value")
        );
    }

    #[test]
    fn hover_includes_comment_block_above_procedure() {
        let analysis = analyze_document(
            None,
            "' Returns the current value\n' Used by callers in tests\nFunction Main() As Long\nMain = 1\nEnd Function\n",
        );

        let hover = analysis.hover_at(3, 10).expect("expected hover");
        assert!(hover.detail.contains("Function Main() As Long"));
        let doc = hover.documentation.expect("expected documentation");
        assert!(doc.contains("Returns the current value"));
        assert!(doc.contains("Used by callers in tests"));
    }

    #[test]
    fn hover_includes_comment_block_below_procedure() {
        let analysis = analyze_document(
            None,
            "Function Main() As Long\n    ' Returns the current value\n    Rem Used by callers in tests\nMain = 1\nEnd Function\n",
        );

        let hover = analysis.hover_at(1, 10).expect("expected hover");
        assert!(hover.detail.contains("Function Main() As Long"));
        let doc = hover.documentation.expect("expected documentation");
        assert!(doc.contains("Returns the current value"));
        assert!(doc.contains("Used by callers in tests"));
    }

    #[test]
    fn hover_formats_javadoc_style_tags_as_markdown_sections() {
        let doc = format_hover_markdown(&[
            "Summary line".to_string(),
            "@param <T> - element type".to_string(),
            "@param cb - callback".to_string(),
            "@param value - input value".to_string(),
            "@returns result value".to_string(),
            "@throws ErrorState on bad input".to_string(),
            "@constructor".to_string(),
            "@TODO: finish examples".to_string(),
        ]);
        assert!(doc.contains("Summary line"));
        assert!(doc.contains("## Type Parameters"));
        assert!(doc.contains("- <T> - element type"));
        assert!(doc.contains("## Parameters"));
        assert!(doc.contains("- cb - callback"));
        assert!(doc.contains("- value - input value"));
        assert!(doc.contains("## Returns"));
        assert!(doc.contains("result value"));
        assert!(doc.contains("## Throws"));
        assert!(doc.contains("ErrorState on bad input"));
        assert!(doc.contains("## Constructor"));
        assert!(doc.contains("## TODO"));
        assert!(doc.contains("finish examples"));
    }

    #[test]
    fn hover_shows_builtin_function_info() {
        let analysis = analyze_document(
            None,
            "Sub Main()\nDim s As String\ns = Left(\"hello\", 3)\nEnd Sub\n",
        );

        // "Left" starts at column 5 on line 3
        let hover = analysis.hover_at(3, 5).expect("expected hover for Left");
        assert!(
            hover.detail.contains("Function Left("),
            "hover should contain signature, got: {}",
            hover.detail
        );
        let doc = hover
            .documentation
            .expect("hover should contain documentation");
        assert!(
            doc.contains("left side of a string"),
            "hover should contain description, got: {}",
            doc
        );
    }

    #[test]
    fn hover_shows_builtin_via_vba_prefix() {
        let analysis = analyze_document(
            None,
            "Sub Main()\nDim s As String\ns = VBA.Trim(\"hello\")\nEnd Sub\n",
        );

        // "Trim" follows "VBA." on line 3 — locate the member span
        let hover = analysis
            .hover_at(3, 10)
            .expect("expected hover for VBA.Trim");
        assert!(
            hover.detail.contains("Function Trim("),
            "hover should contain Trim signature, got: {}",
            hover.detail
        );
    }

    #[test]
    fn debug_assert_does_not_report_undeclared_identifier() {
        let analysis = analyze_document(
            None,
            "Sub Main()\nDim value As Long\nvalue = 1\nDebug.Assert value = 1\nEnd Sub\n",
        );

        assert!(
            analysis.diagnostics.is_empty(),
            "unexpected diagnostics: {:#?}",
            analysis.diagnostics
        );
    }

    #[test]
    fn hover_shows_builtin_debug_object_info() {
        let analysis = analyze_document(
            None,
            "Sub Main()\nDim x As Object\nSet x = Debug\nEnd Sub\n",
        );

        let hover = analysis.hover_at(3, 9).expect("expected hover for Debug");
        assert_eq!(hover.detail, "Built-in Debug object");
    }

    #[test]
    fn hover_shows_builtin_debug_assert_info() {
        let analysis = analyze_document(
            None,
            "Sub Main()\nDim value As Long\nDebug.Assert value = 1\nEnd Sub\n",
        );

        let hover = analysis
            .hover_at(3, 8)
            .expect("expected hover for Debug.Assert");
        assert!(hover.detail.contains("Sub Debug.Assert("));
        let doc = hover.documentation.expect("expected documentation");
        assert!(doc.contains("captured values"));
    }

    #[test]
    fn hover_shows_builtin_collection_add_info() {
        let analysis = analyze_document(
            None,
            "Sub Main()\nDim items As Collection\nitems.Add 1\nEnd Sub\n",
        );

        let hover = analysis
            .hover_at(3, 7)
            .expect("expected hover for Collection.Add");
        assert!(hover.detail.contains("Sub Collection.Add("));
        let doc = hover.documentation.expect("expected documentation");
        assert!(doc.contains("Adds a member to a Collection object"));
    }

    #[test]
    fn user_defined_procedure_shadows_builtin_hover() {
        // If the user defines their own "Left", hover should show the
        // user-defined signature, not the built-in.
        let analysis = analyze_document(
            None,
            "Function Left(x As Long) As Long\nLeft = x\nEnd Function\nSub Main()\nDim v As Long\nv = Left(42)\nEnd Sub\n",
        );

        let hover = analysis
            .hover_at(6, 5)
            .expect("expected hover for Left call");
        assert!(
            hover
                .detail
                .contains("Function Left(ByRef x As Long) As Long"),
            "hover should show user-defined signature, got: {}",
            hover.detail
        );
    }

    #[test]
    fn completions_include_builtin_functions() {
        let analysis = analyze_document(None, "Sub Main()\nEnd Sub\n");

        let completions = analysis.all_visible_completions();
        let left = completions
            .iter()
            .find(|c| c.label == "Left")
            .expect("Left should appear in completions");
        assert_eq!(left.kind, SymbolKindInfo::Procedure);
        assert!(left.detail.contains("Function Left("));
    }

    #[test]
    fn vba_dot_completions_list_builtin_functions() {
        let analysis = analyze_document(None, "Sub Main()\nEnd Sub\n");

        let completions = analysis.completions_for_class("VBA");
        assert!(!completions.is_empty(), "VBA. should produce completions");
        assert!(
            completions.iter().any(|c| c.label == "Mid"),
            "VBA. completions should include Mid"
        );
        assert!(
            completions.iter().any(|c| c.label == "Len"),
            "VBA. completions should include Len"
        );
        assert!(
            completions.iter().any(|c| c.label == "Now"),
            "VBA. completions should include Now"
        );
    }

    #[test]
    fn debug_dot_completions_list_builtin_members() {
        let analysis = analyze_document(None, "Sub Main()\nEnd Sub\n");

        let completions = analysis.completions_for_class("Debug");
        assert!(
            completions.iter().any(|c| c.label == "Print"),
            "Debug. completions should include Print"
        );
        assert!(
            completions.iter().any(|c| c.label == "Assert"),
            "Debug. completions should include Assert"
        );
    }

    #[test]
    fn completions_include_excel_application_global() {
        let analysis = analyze_document(None, "Sub Main()\nEnd Sub\n");

        let completions = analysis.all_visible_completions();
        let application = completions
            .iter()
            .find(|c| c.label == "Application")
            .expect("Application should appear in completions");
        assert_eq!(application.kind, SymbolKindInfo::Variable);
        assert!(application.detail.contains("Excel.Application"));
    }

    #[test]
    fn application_dot_completions_list_excel_members() {
        let analysis = analyze_document(None, "Sub Main()\nEnd Sub\n");

        let completions = analysis.completions_for_class("Excel.Application");
        assert!(
            completions.iter().any(|c| c.label == "Name"),
            "Application. completions should include Name"
        );
        assert!(
            completions.iter().any(|c| c.label == "Visible"),
            "Application. completions should include Visible"
        );
        assert!(
            completions.iter().any(|c| c.label == "Quit"),
            "Application. completions should include Quit"
        );
    }

    #[test]
    fn typed_excel_application_members_bind_without_diagnostics() {
        let analysis = analyze_document(
            None,
            concat!(
                "Sub Main()\n",
                "Dim app As Excel.Application\n",
                "Set app = CreateObject(\"Excel.Application\")\n",
                "Debug.Print app.ActiveWorkbook.Name\n",
                "Debug.Print app.ActiveSheet.Name\n",
                "End Sub\n",
            ),
        );

        assert!(
            analysis.diagnostics.is_empty(),
            "unexpected diagnostics: {:#?}",
            analysis.diagnostics
        );
    }

    #[test]
    fn typed_excel_collection_chains_bind_without_diagnostics() {
        let analysis = analyze_document(
            None,
            concat!(
                "Sub Main()\n",
                "Dim app As Excel.Application\n",
                "Set app = CreateObject(\"Excel.Application\")\n",
                "Debug.Print app.Workbooks(1).Worksheets(1).Range(\"A1\").Address\n",
                "Debug.Print app.Worksheets(\"Sheet1\").Cells(1, 1).Offset().Resize().Address\n",
                "End Sub\n",
            ),
        );

        assert!(
            analysis.diagnostics.is_empty(),
            "unexpected diagnostics: {:#?}",
            analysis.diagnostics
        );
    }

    #[test]
    fn named_identifier_fallback_resolves_class_members() {
        // Simulates `tData.` where the incomplete expression is not resolved
        // as a reference by position, but the variable name can be looked up
        // from its Dim declaration.
        let analysis = analyze_document(
            None,
            concat!(
                "Class CDataTable\n",
                "Public Function GetRow() As Long\nGetRow = 1\nEnd Function\n",
                "End Class\n",
                "Sub Main()\n",
                "Dim tData As CDataTable\n",
                "End Sub\n",
            ),
        );

        // Position-based lookup likely won't find "tData" on a line where
        // it's not referenced, so this exercises the name-based fallback.
        let completions = analysis.completions_for_named_identifier("tData");
        assert!(
            !completions.is_empty(),
            "name-based lookup should return class members"
        );
        assert!(
            completions.iter().any(|c| c.label == "GetRow"),
            "completions should include GetRow, got: {:?}",
            completions.iter().map(|c| &c.label).collect::<Vec<_>>()
        );
    }

    #[test]
    fn class_name_identifier_fallback_resolves_class_members() {
        let analysis = analyze_document(
            None,
            concat!(
                "Class stdArray\n",
                "Public Function Create() As stdArray\nEnd Function\n",
                "Public Function Join() As String\nEnd Function\n",
                "End Class\n",
                "Sub Main()\n",
                "End Sub\n",
            ),
        );

        let completions = analysis.completions_for_named_identifier("stdArray");
        assert!(
            completions.iter().any(|c| c.label == "Create"),
            "class-name lookup should return class members"
        );
        assert!(
            completions.iter().any(|c| c.label == "Join"),
            "class-name lookup should include other members"
        );
    }

    #[test]
    fn project_module_name_identifier_exposes_module_members() {
        use std::collections::HashMap;
        use std::path::PathBuf;

        use crate::host::{ProjectDefinition, ProjectFile, ProjectFileKind, ProjectStartup};

        let root = PathBuf::from(r"C:\codex\vba\lsp_test_project_modules");
        let main_path = root.join("main.bas");
        let helper_path = root.join("helper.bas");

        let definition = ProjectDefinition {
            root_dir: root.clone(),
            startup: ProjectStartup::SubMain("Main".to_string()),
            files: vec![
                ProjectFile {
                    logical_name: "Main".to_string(),
                    path: main_path.clone(),
                    kind: ProjectFileKind::Module,
                },
                ProjectFile {
                    logical_name: "Helper".to_string(),
                    path: helper_path.clone(),
                    kind: ProjectFileKind::Module,
                },
            ],
            forms: Vec::new(),
            frx_files: Vec::new(),
            references: Vec::new(),
            components: Vec::new(),
            resources: Vec::new(),
            settings: Vec::new(),
        };

        let mut file_texts = HashMap::new();
        file_texts.insert(
            main_path.clone(),
            "Public Sub Main()\n    Helper.\nEnd Sub\n".to_string(),
        );
        file_texts.insert(
            helper_path.clone(),
            "Public Sub DoThing()\nEnd Sub\n".to_string(),
        );

        let project = build_project_context(definition, &file_texts);
        let analysis =
            analyze_document_in_project(&main_path, file_texts[&main_path].as_str(), &project);
        let completions = analysis.completions_for_named_identifier("Helper");

        assert!(
            completions.iter().any(|c| c.label == "DoThing"),
            "module-qualified completion should expose public module procedures, got: {:?}",
            completions.iter().map(|c| &c.label).collect::<Vec<_>>()
        );
    }

    #[test]
    fn stdvba_project_arr_identifier_exposes_stdarray_members() {
        use std::collections::HashMap;
        use std::path::{Path, PathBuf};

        use crate::host::parse_vbp_project;

        let root = PathBuf::from(r"C:\codex\vba\test_libs\stdVBA");
        let vbp_text = include_str!("../../test_libs/stdVBA/stdVBA.vbp");
        let definition = parse_vbp_project(vbp_text, &root).expect("parse stdVBA.vbp");

        let file_texts = definition
            .files
            .iter()
            .map(|file| {
                let text = std::fs::read_to_string(&file.path)
                    .unwrap_or_else(|_| panic!("read {}", file.path.display()));
                (file.path.clone(), text)
            })
            .collect::<HashMap<_, _>>();

        let project = build_project_context(definition, &file_texts);
        let main_path = root.join("main.bas");
        let analysis =
            analyze_document_in_project(&main_path, file_texts[&main_path].as_str(), &project);
        let completions = analysis.completions_for_named_identifier("arr");
        let stdarray_completions = analysis.completions_for_named_identifier("stdArray");

        assert!(
            completions.iter().any(|c| c.label.eq_ignore_ascii_case("Join")),
            "arr completion should expose stdArray.Join, got arr={:?}, stdArray={:?}, diagnostics={:#?}",
            completions.iter().map(|c| &c.label).collect::<Vec<_>>(),
            stdarray_completions
                .iter()
                .map(|c| &c.label)
                .collect::<Vec<_>>(),
            analysis.diagnostics
        );
        assert!(
            completions.iter().any(|c| c.label.eq_ignore_ascii_case("Push")),
            "arr completion should expose stdArray.Push"
        );
        assert!(
            !analysis.diagnostics.iter().any(|d| d.message.contains("unknown type `stdArray`")),
            "stdVBA main should resolve stdArray, diagnostics: {:#?}",
            analysis.diagnostics
        );
        let _ = Path::new("");
    }

    #[test]
    fn stdvba_project_class_hover_resolves_member_reference() {
        use std::collections::HashMap;
        use std::path::PathBuf;

        use crate::host::parse_vbp_project;

        let root = PathBuf::from(r"C:\codex\vba\test_libs\stdVBA");
        let vbp_text = include_str!("../../test_libs/stdVBA/stdVBA.vbp");
        let definition = parse_vbp_project(vbp_text, &root).expect("parse stdVBA.vbp");

        let file_texts = definition
            .files
            .iter()
            .map(|file| {
                let text = std::fs::read_to_string(&file.path)
                    .unwrap_or_else(|_| panic!("read {}", file.path.display()));
                (file.path.clone(), text)
            })
            .collect::<HashMap<_, _>>();

        let project = build_project_context(definition, &file_texts);
        let class_path = root.join("stdArray.cls");
        let analysis =
            analyze_document_in_project(&class_path, file_texts[&class_path].as_str(), &project);

        let hover = analysis
            .hover_at(158, 22)
            .expect("expected hover for Create.Push in stdArray.cls");
        assert!(
            hover.detail.contains("Push"),
            "expected Push hover detail, got: {}",
            hover.detail
        );
    }

    #[test]
    fn stdvba_project_hover_resolves_class_create_member() {
        use std::collections::HashMap;
        use std::path::PathBuf;

        use crate::host::parse_vbp_project;

        let root = PathBuf::from(r"C:\codex\vba\test_libs\stdVBA");
        let vbp_text = include_str!("../../test_libs/stdVBA/stdVBA.vbp");
        let definition = parse_vbp_project(vbp_text, &root).expect("parse stdVBA.vbp");

        let file_texts = definition
            .files
            .iter()
            .map(|file| {
                let text = std::fs::read_to_string(&file.path)
                    .unwrap_or_else(|_| panic!("read {}", file.path.display()));
                (file.path.clone(), text)
            })
            .collect::<HashMap<_, _>>();

        let project = build_project_context(definition, &file_texts);
        let main_path = root.join("main.bas");
        let analysis =
            analyze_document_in_project(&main_path, file_texts[&main_path].as_str(), &project);

        let hover = analysis
            .hover_at(4, 22)
            .expect("expected hover for stdArray.Create");
        assert!(
            hover.detail.contains("Function Create("),
            "expected Create hover detail, got: {}",
            hover.detail
        );
    }

    #[test]
    fn stdvba_project_definition_points_to_stdarray_class_file() {
        use std::collections::HashMap;
        use std::path::PathBuf;

        use crate::host::parse_vbp_project;

        let root = PathBuf::from(r"C:\codex\vba\test_libs\stdVBA");
        let vbp_text = include_str!("../../test_libs/stdVBA/stdVBA.vbp");
        let definition = parse_vbp_project(vbp_text, &root).expect("parse stdVBA.vbp");

        let file_texts = definition
            .files
            .iter()
            .map(|file| {
                let text = std::fs::read_to_string(&file.path)
                    .unwrap_or_else(|_| panic!("read {}", file.path.display()));
                (file.path.clone(), text)
            })
            .collect::<HashMap<_, _>>();

        let project = build_project_context(definition, &file_texts);
        let main_path = root.join("main.bas");
        let analysis =
            analyze_document_in_project(&main_path, file_texts[&main_path].as_str(), &project);

        let definition = analysis
            .definition_at(4, 22)
            .expect("expected definition for stdArray.Create");
        assert_eq!(
            definition
                .source_path
                .as_ref()
                .expect("definition source path")
                .file_name()
                .and_then(|name| name.to_str()),
            Some("stdArray.cls")
        );
        assert_eq!(definition.selection_range.start.line, 148);
        assert!(
            definition.detail.contains("Function Create("),
            "expected Create definition, got: {}",
            definition.detail
        );
    }

    #[test]
    fn project_diagnostics_stay_attached_to_the_correct_file() {
        use std::collections::HashMap;
        use std::path::PathBuf;

        use crate::host::{ProjectDefinition, ProjectFile, ProjectFileKind, ProjectStartup};

        let root = PathBuf::from(r"C:\codex\vba\lsp_test_project");
        let main_path = root.join("main.bas");
        let helper_path = root.join("helper.bas");

        let definition = ProjectDefinition {
            root_dir: root.clone(),
            startup: ProjectStartup::SubMain("Main".to_string()),
            files: vec![
                ProjectFile {
                    logical_name: "Main".to_string(),
                    path: main_path.clone(),
                    kind: ProjectFileKind::Module,
                },
                ProjectFile {
                    logical_name: "Helper".to_string(),
                    path: helper_path.clone(),
                    kind: ProjectFileKind::Module,
                },
            ],
            forms: Vec::new(),
            frx_files: Vec::new(),
            references: Vec::new(),
            components: Vec::new(),
            resources: Vec::new(),
            settings: Vec::new(),
        };

        let mut file_texts = HashMap::new();
        file_texts.insert(main_path.clone(), "Sub Main()\nHelper\nEnd Sub\n".to_string());
        file_texts.insert(
            helper_path.clone(),
            "Sub Helper()\nCall MissingParen(\nEnd Sub\n".to_string(),
        );

        let project = build_project_context(definition, &file_texts);
        let analysis =
            analyze_document_in_project(&helper_path, file_texts[&helper_path].as_str(), &project);

        assert!(
            analysis
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.span.start.line == 2),
            "helper file should keep its own parser diagnostic: {:#?}",
            analysis.diagnostics
        );

        let main_analysis =
            analyze_document_in_project(&main_path, file_texts[&main_path].as_str(), &project);
        assert!(
            !main_analysis
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.span.start.line == 2),
            "main file should not inherit helper diagnostics: {:#?}",
            main_analysis.diagnostics
        );
    }
}
