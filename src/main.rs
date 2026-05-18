use std::env;
use std::fs;
use std::path::Path;
use std::process::ExitCode;

use vba::frontend::conditional::ConditionalCompileOptions;
use vba::{
    Diagnostic, HostRuntime, ProjectDiagnostic, Severity, compile_input_path_in_runtime,
    run_input_path_in_runtime,
};

const STACK_SIZE: usize = 8 * 1024 * 1024;

fn main() -> ExitCode {
    let result = std::thread::Builder::new()
        .stack_size(STACK_SIZE)
        .spawn(run)
        .expect("failed to spawn worker thread")
        .join()
        .expect("worker thread panicked");

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::from(1)
        }
    }
}

fn run() -> Result<(), String> {
    let mut runtime = HostRuntime::default();
    let mut path = None;

    for arg in env::args().skip(1) {
        if arg == "--excel-host" {
            runtime = HostRuntime::with_excel_host();
            continue;
        }
        if path.is_some() {
            return Err(format!(
                "expected one input path and optional --excel-host flag\n\n{}",
                usage()
            ));
        }
        path = Some(arg);
    }

    let Some(path) = path else {
        return Err(usage());
    };

    let options = ConditionalCompileOptions::default();
    let compiled = compile_input_path_in_runtime(Path::new(&path), &options, &runtime)
        .map_err(|error| error.to_string())?;
    if !compiled.diagnostics.is_empty() {
        print_project_diagnostics(&compiled.diagnostics);
        return Err("compilation failed".to_string());
    }

    run_input_path_in_runtime(Path::new(&path), &options, &runtime)
        .map_err(|error| error.to_string())?;

    Ok(())
}

fn usage() -> String {
    "usage: cargo run -- [--excel-host] <path-to-module.bas|path-to-project.vbp>".to_string()
}

fn print_diagnostics(path: &Path, diagnostics: &[Diagnostic]) {
    for diagnostic in diagnostics {
        let severity = match diagnostic.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
        };
        eprintln!(
            "{}:{}:{}: {}: {}",
            path.display(),
            diagnostic.span.start.line,
            diagnostic.span.start.column,
            severity,
            diagnostic.message
        );
        if let Some(source_line) = read_source_line(path, diagnostic.span.start.line) {
            eprintln!("{source_line}");
            eprintln!(
                "{}{}{}",
                marker_padding(&source_line, diagnostic.span.start.column),
                marker_text(diagnostic, &source_line),
                format_diagnostic_suffix(diagnostic)
            );
        }
    }
}

fn print_project_diagnostics(diagnostics: &[ProjectDiagnostic]) {
    for entry in diagnostics {
        let path = entry
            .path
            .as_deref()
            .unwrap_or_else(|| Path::new("<project>"));
        print_diagnostics(path, std::slice::from_ref(&entry.diagnostic));
    }
}

fn read_source_line(path: &Path, line_number: usize) -> Option<String> {
    if path == Path::new("<project>") || line_number == 0 {
        return None;
    }
    let text = fs::read_to_string(path).ok()?;
    text.lines().nth(line_number.saturating_sub(1)).map(str::to_string)
}

fn marker_padding(source_line: &str, column: usize) -> String {
    let mut padding = String::new();
    let target = column.saturating_sub(1);
    for ch in source_line.chars().take(target) {
        if ch == '\t' {
            padding.push_str("    ");
        } else {
            padding.push(' ');
        }
    }
    padding
}

fn marker_text(diagnostic: &Diagnostic, source_line: &str) -> String {
    let available = source_line.chars().count().saturating_sub(diagnostic.span.start.column - 1);
    let width = if diagnostic.span.start.line == diagnostic.span.end.line
        && diagnostic.span.end.column > diagnostic.span.start.column
    {
        diagnostic.span.end.column - diagnostic.span.start.column
    } else {
        7.max(available.min(7))
    };
    format!("^{}", "+".repeat(width.saturating_sub(1)))
}

fn format_diagnostic_suffix(diagnostic: &Diagnostic) -> String {
    match diagnostic.suggestion.as_deref() {
        Some(suggestion) => format!(" {} | suggestion: {suggestion}", diagnostic.message),
        None => format!(" {}", diagnostic.message),
    }
}
