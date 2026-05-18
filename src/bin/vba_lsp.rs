use std::collections::HashMap;
use std::fs;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::str::FromStr;

use lsp_types::{
    CompletionItem as LspCompletionItem, CompletionItemKind, CompletionOptions, CompletionParams,
    CompletionResponse, CompletionTriggerKind, Diagnostic as LspDiagnostic, DiagnosticSeverity,
    DidChangeTextDocumentParams, DidCloseTextDocumentParams, DidOpenTextDocumentParams,
    DocumentSymbol, DocumentSymbolOptions, DocumentSymbolParams, DocumentSymbolResponse,
    GotoDefinitionParams, GotoDefinitionResponse, Hover, HoverContents, HoverParams,
    HoverProviderCapability, InitializeParams, InitializeResult, Location, MarkupContent,
    MarkupKind, OneOf, Position, Range, ServerCapabilities, SymbolKind,
    TextDocumentContentChangeEvent, TextDocumentSyncCapability, TextDocumentSyncKind, Uri,
    WorkDoneProgressOptions,
};
use serde::Deserialize;
use serde_json::{Value, json};
use url::Url;
use vba::{
    AnalyzedDocument, DocumentSymbolInfo, ProjectContext, SymbolKindInfo, analyze_document,
    analyze_document_in_project, build_project_context, parse_vbp_project,
};

/// Stack size for the worker thread (8 MB).  See `src/main.rs` for rationale.
const STACK_SIZE: usize = 8 * 1024 * 1024;

fn main() -> io::Result<()> {
    std::thread::Builder::new()
        .stack_size(STACK_SIZE)
        .spawn(run_server)
        .expect("failed to spawn worker thread")
        .join()
        .expect("worker thread panicked")
}

fn run_server() -> io::Result<()> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut server = LspServer::new(stdout.lock());
    let mut reader = stdin.lock();

    while let Some(message) = read_message(&mut reader)? {
        if !server.handle_message(message)? {
            break;
        }
    }

    Ok(())
}

struct LspServer<W: Write> {
    writer: W,
    documents: HashMap<Uri, DocumentState>,
    /// Maps a .vbp path to its loaded project context.
    projects: HashMap<PathBuf, ProjectState>,
    /// Maps a source file path to the .vbp that owns it.
    file_to_project: HashMap<PathBuf, PathBuf>,
    shutdown_requested: bool,
}

struct ProjectState {
    context: ProjectContext,
    file_uris: HashMap<PathBuf, Uri>,
}

#[derive(Debug, Clone)]
struct DocumentState {
    text: String,
    analysis: AnalyzedDocument,
}

#[derive(Debug, Deserialize)]
struct IncomingMessage {
    #[serde(default)]
    id: Option<Value>,
    #[serde(default)]
    method: Option<String>,
    #[serde(default)]
    params: Option<Value>,
}

impl<W: Write> LspServer<W> {
    fn new(writer: W) -> Self {
        Self {
            writer,
            documents: HashMap::new(),
            projects: HashMap::new(),
            file_to_project: HashMap::new(),
            shutdown_requested: false,
        }
    }

    fn handle_message(&mut self, message: String) -> io::Result<bool> {
        let incoming = match serde_json::from_str::<IncomingMessage>(&message) {
            Ok(incoming) => incoming,
            Err(_) => return Ok(true),
        };

        let Some(method) = incoming.method.as_deref() else {
            return Ok(true);
        };

        match method {
            "initialize" => {
                let params = from_params::<InitializeParams>(incoming.params)?;
                let result = self.initialize(params);
                self.send_response(incoming.id, json!(result))?;
            }
            "initialized" => {}
            "shutdown" => {
                self.shutdown_requested = true;
                self.send_response(incoming.id, Value::Null)?;
            }
            "exit" => return Ok(false),
            "textDocument/didOpen" => {
                let params = from_params::<DidOpenTextDocumentParams>(incoming.params)?;
                self.did_open(params)?;
            }
            "textDocument/didChange" => {
                let params = from_params::<DidChangeTextDocumentParams>(incoming.params)?;
                self.did_change(params)?;
            }
            "textDocument/didClose" => {
                let params = from_params::<DidCloseTextDocumentParams>(incoming.params)?;
                self.did_close(params)?;
            }
            "textDocument/documentSymbol" => {
                let params = from_params::<DocumentSymbolParams>(incoming.params)?;
                let result = self.document_symbols(params)?;
                self.send_response(
                    incoming.id,
                    serde_json::to_value(result).unwrap_or(Value::Null),
                )?;
            }
            "textDocument/definition" => {
                let params = from_params::<GotoDefinitionParams>(incoming.params)?;
                let result = self.definition(params)?;
                self.send_response(
                    incoming.id,
                    serde_json::to_value(result).unwrap_or(Value::Null),
                )?;
            }
            "textDocument/hover" => {
                let params = from_params::<HoverParams>(incoming.params)?;
                let result = self.hover(params)?;
                self.send_response(
                    incoming.id,
                    serde_json::to_value(result).unwrap_or(Value::Null),
                )?;
            }
            "textDocument/completion" => {
                let params = from_params::<CompletionParams>(incoming.params)?;
                let result = self.completion(params)?;
                self.send_response(
                    incoming.id,
                    serde_json::to_value(result).unwrap_or(Value::Null),
                )?;
            }
            _ => {
                if incoming.id.is_some() {
                    self.send_response(incoming.id, Value::Null)?;
                }
            }
        }

        Ok(true)
    }

    fn initialize(&self, _params: InitializeParams) -> InitializeResult {
        InitializeResult {
            capabilities: ServerCapabilities {
                text_document_sync: Some(TextDocumentSyncCapability::Kind(
                    TextDocumentSyncKind::FULL,
                )),
                hover_provider: Some(HoverProviderCapability::Simple(true)),
                definition_provider: Some(OneOf::Left(true)),
                completion_provider: Some(CompletionOptions {
                    trigger_characters: Some(vec![".".to_string()]),
                    work_done_progress_options: WorkDoneProgressOptions {
                        work_done_progress: None,
                    },
                    ..CompletionOptions::default()
                }),
                document_symbol_provider: Some(OneOf::Right(DocumentSymbolOptions {
                    work_done_progress_options: Default::default(),
                    label: Some("VB6/VBA".to_string()),
                })),
                ..ServerCapabilities::default()
            },
            server_info: None,
        }
    }

    fn did_open(&mut self, params: DidOpenTextDocumentParams) -> io::Result<()> {
        let uri = params.text_document.uri;
        let text = params.text_document.text;
        self.update_document(uri, text)
    }

    fn did_change(&mut self, params: DidChangeTextDocumentParams) -> io::Result<()> {
        let uri = params.text_document.uri;
        let text = extract_full_text(params.content_changes)
            .or_else(|| {
                self.documents
                    .get(&uri)
                    .map(|document| document.text.clone())
            })
            .unwrap_or_default();
        self.update_document(uri, text)
    }

    fn did_close(&mut self, params: DidCloseTextDocumentParams) -> io::Result<()> {
        self.documents.remove(&params.text_document.uri);
        self.publish_diagnostics(&params.text_document.uri, Vec::new())
    }

    fn document_symbols(
        &mut self,
        params: DocumentSymbolParams,
    ) -> io::Result<Option<DocumentSymbolResponse>> {
        let analysis = self.ensure_document_loaded(&params.text_document.uri)?;
        let symbols = analysis
            .symbols
            .iter()
            .map(document_symbol_to_lsp)
            .collect::<Vec<_>>();
        Ok(Some(DocumentSymbolResponse::Nested(symbols)))
    }

    fn definition(
        &mut self,
        params: GotoDefinitionParams,
    ) -> io::Result<Option<GotoDefinitionResponse>> {
        let uri = params.text_document_position_params.text_document.uri;
        let position = params.text_document_position_params.position;
        let analysis = self.ensure_document_loaded(&uri)?;
        let Some(definition) =
            analysis.definition_at(position.line as usize + 1, position.character as usize + 1)
        else {
            return Ok(None);
        };
        let target_uri = definition
            .source_path
            .as_ref()
            .and_then(|path| Url::from_file_path(path).ok())
            .and_then(|url| Uri::from_str(url.as_str()).ok())
            .unwrap_or(uri);
        Ok(Some(GotoDefinitionResponse::Scalar(Location {
            uri: target_uri,
            range: span_to_range(definition.selection_range),
        })))
    }

    fn hover(&mut self, params: HoverParams) -> io::Result<Option<Hover>> {
        let uri = params.text_document_position_params.text_document.uri;
        let position = params.text_document_position_params.position;
        let analysis = self.ensure_document_loaded(&uri)?;
        let Some(hover) =
            analysis.hover_at(position.line as usize + 1, position.character as usize + 1)
        else {
            return Ok(None);
        };
        let mut value = format!("```vb\n{}\n```", hover.detail);
        if let Some(doc) = &hover.documentation {
            value.push_str("\n\n---\n\n");
            value.push_str(doc);
        }
        Ok(Some(Hover {
            contents: HoverContents::Markup(MarkupContent {
                kind: MarkupKind::Markdown,
                value,
            }),
            range: Some(span_to_range(hover.range)),
        }))
    }

    fn completion(&mut self, params: CompletionParams) -> io::Result<Option<CompletionResponse>> {
        let uri = params.text_document_position.text_document.uri;
        let position = params.text_document_position.position;
        self.ensure_document_loaded(&uri)?;

        let doc_state = self.documents.get(&uri);
        let (doc_text, analysis) = match doc_state {
            Some(state) => (state.text.as_str(), &state.analysis),
            None => return Ok(None),
        };

        let items = completion_items_for_position(
            doc_text,
            analysis,
            position,
            params.context.as_ref(),
        );

        if items.is_empty() {
            return Ok(None);
        }

        let lsp_items = items
            .into_iter()
            .map(|item| LspCompletionItem {
                label: item.label,
                kind: Some(completion_kind(&item.kind)),
                detail: Some(item.detail),
                ..LspCompletionItem::default()
            })
            .collect();

        Ok(Some(CompletionResponse::Array(lsp_items)))
    }

    fn ensure_document_loaded(&mut self, uri: &Uri) -> io::Result<&AnalyzedDocument> {
        if !self.documents.contains_key(uri) {
            let path = file_path_from_uri(uri)?;
            let text = fs::read_to_string(&path)?;
            self.update_document(uri.clone(), text)?;
        }

        Ok(&self
            .documents
            .get(uri)
            .expect("document must be loaded")
            .analysis)
    }

    fn update_document(&mut self, uri: Uri, text: String) -> io::Result<()> {
        let path = file_path_from_uri(&uri).ok();

        if let Some(file_path) = &path {
            let vbp_path = self
                .file_to_project
                .get(file_path)
                .cloned()
                .or_else(|| discover_vbp(file_path));

            if let Some(vbp_path) = vbp_path {
                return self.update_project_document(uri, text, file_path.clone(), vbp_path);
            }
        }

        let analysis = analyze_document(path.as_deref(), &text);
        let diagnostics = analysis
            .diagnostics
            .iter()
            .map(diagnostic_to_lsp)
            .collect::<Vec<_>>();
        self.documents
            .insert(uri.clone(), DocumentState { text, analysis });
        self.publish_diagnostics(&uri, diagnostics)
    }

    fn update_project_document(
        &mut self,
        uri: Uri,
        text: String,
        file_path: PathBuf,
        vbp_path: PathBuf,
    ) -> io::Result<()> {
        let needs_load = !self.projects.contains_key(&vbp_path);
        if needs_load {
            self.load_project(&vbp_path, &file_path, &uri)?;
        }

        if let Some(project) = self.projects.get_mut(&vbp_path) {
            project.file_uris.insert(file_path.clone(), uri.clone());
        }
        self.documents.insert(
            uri,
            DocumentState {
                text,
                analysis: AnalyzedDocument::empty(),
            },
        );

        self.rebuild_project(&vbp_path)
    }

    fn load_project(
        &mut self,
        vbp_path: &Path,
        trigger_path: &Path,
        trigger_uri: &Uri,
    ) -> io::Result<()> {
        let vbp_source = fs::read_to_string(vbp_path).map_err(io::Error::other)?;
        let root_dir = vbp_path.parent().unwrap_or_else(|| Path::new("."));
        let definition = parse_vbp_project(&vbp_source, root_dir)
            .map_err(|e| io::Error::other(e.to_string()))?;

        let mut file_uris = HashMap::new();
        for file in &definition.files {
            self.file_to_project
                .insert(file.path.clone(), vbp_path.to_path_buf());
            if file.path == trigger_path {
                file_uris.insert(file.path.clone(), trigger_uri.clone());
            }
        }

        let file_texts = self.collect_project_file_texts(&definition);
        let context = build_project_context(definition, &file_texts);

        self.projects
            .insert(vbp_path.to_path_buf(), ProjectState { context, file_uris });

        Ok(())
    }

    fn rebuild_project(&mut self, vbp_path: &Path) -> io::Result<()> {
        let Some(project) = self.projects.get(vbp_path) else {
            return Ok(());
        };

        let definition = project.context.definition.clone();
        let file_texts = self.collect_project_file_texts(&definition);
        let context = build_project_context(definition, &file_texts);

        let project = self.projects.get(vbp_path).unwrap();
        let file_uris = project.file_uris.clone();

        for file in &context.definition.files {
            if let Some(file_uri) = file_uris.get(&file.path) {
                let file_text = file_texts.get(&file.path).cloned().unwrap_or_default();
                let analysis = analyze_document_in_project(&file.path, &file_text, &context);
                let diagnostics = analysis
                    .diagnostics
                    .iter()
                    .map(diagnostic_to_lsp)
                    .collect::<Vec<_>>();
                self.documents.insert(
                    file_uri.clone(),
                    DocumentState {
                        text: file_text,
                        analysis,
                    },
                );
                self.publish_diagnostics(file_uri, diagnostics)?;
            }
        }

        self.projects.get_mut(vbp_path).unwrap().context = context;

        Ok(())
    }

    fn collect_project_file_texts(
        &self,
        definition: &vba::ProjectDefinition,
    ) -> HashMap<PathBuf, String> {
        let mut file_texts = HashMap::new();
        for file in &definition.files {
            let from_open_doc = self
                .projects
                .values()
                .find_map(|p| p.file_uris.get(&file.path))
                .and_then(|uri| self.documents.get(uri))
                .map(|doc| doc.text.clone());

            let text =
                from_open_doc.unwrap_or_else(|| fs::read_to_string(&file.path).unwrap_or_default());

            file_texts.insert(file.path.clone(), text);
        }
        file_texts
    }

    fn publish_diagnostics(
        &mut self,
        uri: &Uri,
        diagnostics: Vec<LspDiagnostic>,
    ) -> io::Result<()> {
        self.send_notification(
            "textDocument/publishDiagnostics",
            json!({
                "uri": uri,
                "diagnostics": diagnostics,
            }),
        )
    }

    fn send_response(&mut self, id: Option<Value>, result: Value) -> io::Result<()> {
        if let Some(id) = id {
            self.send_message(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": result,
            }))
        } else {
            Ok(())
        }
    }

    fn send_notification(&mut self, method: &str, params: Value) -> io::Result<()> {
        self.send_message(json!({
            "jsonrpc": "2.0",
            "method": method,
            "params": params,
        }))
    }

    fn send_message(&mut self, value: Value) -> io::Result<()> {
        let body = serde_json::to_vec(&value)?;
        write!(self.writer, "Content-Length: {}\r\n\r\n", body.len())?;
        self.writer.write_all(&body)?;
        self.writer.flush()
    }
}

fn completion_items_for_position(
    doc_text: &str,
    analysis: &AnalyzedDocument,
    position: Position,
    context: Option<&lsp_types::CompletionContext>,
) -> Vec<vba::CompletionItem> {
    let line_text = doc_text.lines().nth(position.line as usize).unwrap_or("");
    let col = std::cmp::min(position.character as usize, line_text.len());
    let before_cursor = &line_text[..col];
    let dot_triggered = completion_triggered_by_dot(context);

    let receiver = if dot_triggered {
        if let Some(before_dot) = before_cursor.strip_suffix('.') {
            extract_trailing_identifier(before_dot)
        } else {
            extract_trailing_identifier(before_cursor)
        }
    } else {
        let stripped =
            before_cursor.trim_end_matches(|c: char| c.is_alphanumeric() || c == '_');
        if !stripped.ends_with('.') {
            return analysis.all_visible_completions();
        }
        extract_trailing_identifier(&stripped[..stripped.len() - 1])
    };

    let Some((ident, ident_start)) = receiver else {
        return if dot_triggered {
            Vec::new()
        } else {
            analysis.all_visible_completions()
        };
    };

    if ident.eq_ignore_ascii_case("VBA") {
        return analysis.completions_for_class("VBA");
    }

    let ident_line = position.line as usize + 1;
    let ident_col = ident_start + 1;
    let items = analysis.completions_for_variable_at(ident_line, ident_col);
    if items.is_empty() {
        analysis.completions_for_named_identifier(ident)
    } else {
        items
    }
}

fn extract_trailing_identifier(text: &str) -> Option<(&str, usize)> {
    let ident_start = text
        .rfind(|c: char| !c.is_alphanumeric() && c != '_')
        .map(|pos| pos + 1)
        .unwrap_or(0);
    let ident = &text[ident_start..];
    if ident.is_empty() {
        return None;
    }
    Some((ident, ident_start))
}

fn completion_triggered_by_dot(context: Option<&lsp_types::CompletionContext>) -> bool {
    context.is_some_and(|ctx| {
        ctx.trigger_kind == CompletionTriggerKind::TRIGGER_CHARACTER
            && ctx.trigger_character.as_deref() == Some(".")
    })
}

fn discover_vbp(file_path: &Path) -> Option<PathBuf> {
    let mut dir = file_path.parent()?;
    loop {
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("vbp"))
                {
                    return Some(path);
                }
            }
        }
        dir = dir.parent()?;
    }
}

fn from_params<T: for<'de> Deserialize<'de>>(params: Option<Value>) -> io::Result<T> {
    serde_json::from_value(params.unwrap_or(Value::Null)).map_err(io::Error::other)
}

fn read_message<R: BufRead>(reader: &mut R) -> io::Result<Option<String>> {
    let mut content_length = None::<usize>;
    let mut line = String::new();

    loop {
        line.clear();
        let bytes = reader.read_line(&mut line)?;
        if bytes == 0 {
            return Ok(None);
        }
        if line == "\r\n" {
            break;
        }
        if let Some(value) = line.strip_prefix("Content-Length:") {
            content_length = value.trim().parse::<usize>().ok();
        }
    }

    let Some(content_length) = content_length else {
        return Ok(None);
    };

    let mut buffer = vec![0; content_length];
    reader.read_exact(&mut buffer)?;
    String::from_utf8(buffer)
        .map(Some)
        .map_err(io::Error::other)
}

fn extract_full_text(changes: Vec<TextDocumentContentChangeEvent>) -> Option<String> {
    changes.into_iter().last().map(|change| change.text)
}

fn file_path_from_uri(uri: &Uri) -> io::Result<PathBuf> {
    Url::parse(uri.as_str())
        .map_err(io::Error::other)?
        .to_file_path()
        .map_err(|_| io::Error::other(format!("unsupported non-file URI `{:?}`", uri)))
}

fn diagnostic_to_lsp(diagnostic: &vba::Diagnostic) -> LspDiagnostic {
    LspDiagnostic {
        range: span_to_range(diagnostic.span),
        severity: Some(match diagnostic.severity {
            vba::Severity::Error => DiagnosticSeverity::ERROR,
            vba::Severity::Warning => DiagnosticSeverity::WARNING,
        }),
        message: diagnostic.message.clone(),
        ..LspDiagnostic::default()
    }
}

#[allow(deprecated)]
fn document_symbol_to_lsp(symbol: &DocumentSymbolInfo) -> DocumentSymbol {
    DocumentSymbol {
        name: symbol.definition.name.clone(),
        detail: Some(symbol.definition.detail.clone()),
        kind: symbol_kind_to_lsp(symbol.definition.kind.clone()),
        tags: None,
        deprecated: None,
        range: span_to_range(symbol.definition.range),
        selection_range: span_to_range(symbol.definition.selection_range),
        children: Some(symbol.children.iter().map(document_symbol_to_lsp).collect()),
    }
}

fn symbol_kind_to_lsp(kind: SymbolKindInfo) -> SymbolKind {
    match kind {
        SymbolKindInfo::Module => SymbolKind::MODULE,
        SymbolKindInfo::Class => SymbolKind::CLASS,
        SymbolKindInfo::Procedure => SymbolKind::FUNCTION,
        SymbolKindInfo::Property => SymbolKind::PROPERTY,
        SymbolKindInfo::Constant => SymbolKind::CONSTANT,
        SymbolKindInfo::Enum => SymbolKind::ENUM,
        SymbolKindInfo::EnumMember => SymbolKind::ENUM_MEMBER,
        SymbolKindInfo::Type => SymbolKind::STRUCT,
        SymbolKindInfo::Field => SymbolKind::FIELD,
        SymbolKindInfo::Variable => SymbolKind::VARIABLE,
        SymbolKindInfo::Parameter => SymbolKind::VARIABLE,
        SymbolKindInfo::Event => SymbolKind::EVENT,
    }
}

fn completion_kind(kind: &vba::SymbolKindInfo) -> CompletionItemKind {
    match kind {
        vba::SymbolKindInfo::Module => CompletionItemKind::MODULE,
        vba::SymbolKindInfo::Class => CompletionItemKind::CLASS,
        vba::SymbolKindInfo::Procedure => CompletionItemKind::FUNCTION,
        vba::SymbolKindInfo::Property => CompletionItemKind::PROPERTY,
        vba::SymbolKindInfo::Constant => CompletionItemKind::CONSTANT,
        vba::SymbolKindInfo::Enum => CompletionItemKind::ENUM,
        vba::SymbolKindInfo::EnumMember => CompletionItemKind::ENUM_MEMBER,
        vba::SymbolKindInfo::Type => CompletionItemKind::STRUCT,
        vba::SymbolKindInfo::Field => CompletionItemKind::FIELD,
        vba::SymbolKindInfo::Variable => CompletionItemKind::VARIABLE,
        vba::SymbolKindInfo::Parameter => CompletionItemKind::VARIABLE,
        vba::SymbolKindInfo::Event => CompletionItemKind::EVENT,
    }
}

fn span_to_range(span: vba::SourceSpan) -> Range {
    Range {
        start: Position {
            line: span.start.line.saturating_sub(1) as u32,
            character: span.start.column.saturating_sub(1) as u32,
        },
        end: Position {
            line: span.end.line.saturating_sub(1) as u32,
            character: span.end.column.saturating_sub(1) as u32,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::{completion_items_for_position, completion_triggered_by_dot};
    use lsp_types::{CompletionContext, CompletionTriggerKind, Position};
    use std::path::Path;
    use vba::analyze_document;

    #[test]
    fn dot_trigger_context_is_detected() {
        let context = CompletionContext {
            trigger_kind: CompletionTriggerKind::TRIGGER_CHARACTER,
            trigger_character: Some(".".to_string()),
        };
        assert!(completion_triggered_by_dot(Some(&context)));
    }

    #[test]
    fn dot_trigger_returns_member_completions_when_document_text_lags_one_character() {
        let source = "\
Sub Main()\n\
    Dim app As Excel.Application\n\
    Set app = CreateObject(\"Excel.Application\")\n\
    app\n\
End Sub\n";
        let analysis = analyze_document(Some(Path::new("sample.bas")), source);
        let items = completion_items_for_position(
            source,
            &analysis,
            Position {
                line: 3,
                character: 8,
            },
            Some(&CompletionContext {
                trigger_kind: CompletionTriggerKind::TRIGGER_CHARACTER,
                trigger_character: Some(".".to_string()),
            }),
        );

        assert!(
            items.iter().any(|item| item.label == "ActiveWorkbook"),
            "dot-triggered completion should include Excel members, got: {:?}",
            items.iter().map(|item| &item.label).collect::<Vec<_>>()
        );
    }

    #[test]
    fn dot_trigger_returns_member_completions_when_document_already_contains_dot() {
        let source = "\
Sub Main()\n\
    Dim app As Excel.Application\n\
    Set app = CreateObject(\"Excel.Application\")\n\
    app.\n\
End Sub\n";
        let analysis = analyze_document(Some(Path::new("sample.bas")), source);
        let items = completion_items_for_position(
            source,
            &analysis,
            Position {
                line: 3,
                character: 8,
            },
            Some(&CompletionContext {
                trigger_kind: CompletionTriggerKind::TRIGGER_CHARACTER,
                trigger_character: Some(".".to_string()),
            }),
        );

        assert!(
            items.iter().any(|item| item.label == "ActiveWorkbook"),
            "synced dot-triggered completion should include Excel members, got: {:?}",
            items.iter().map(|item| &item.label).collect::<Vec<_>>()
        );
    }
}
