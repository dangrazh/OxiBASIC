use crate::frontend::source_text::SourceSpan;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub severity: Severity,
    pub message: String,
    pub span: SourceSpan,
    pub suggestion: Option<String>,
}

impl Diagnostic {
    pub fn error(message: impl Into<String>, span: SourceSpan) -> Self {
        let message = message.into();
        Self {
            severity: Severity::Error,
            suggestion: infer_suggestion(&message),
            message,
            span,
        }
    }
}

fn infer_suggestion(message: &str) -> Option<String> {
    let suggestion = if message.starts_with("expected `)`") {
        "add missing closing bracket `)`"
    } else if message.starts_with("expected `]`") {
        "add missing closing bracket `]`"
    } else if message.starts_with("expected `}`") {
        "add missing closing brace `}`"
    } else if message.starts_with("expected `Then`") {
        "add `Then` to complete the statement"
    } else if message.starts_with("expected `End If`") {
        "add `End If` to close the block"
    } else if message.starts_with("expected `End Sub`") {
        "add `End Sub` to close the procedure"
    } else if message.starts_with("expected `End Function`") {
        "add `End Function` to close the procedure"
    } else if message.starts_with("expected `End Property`") {
        "add `End Property` to close the property"
    } else if message.starts_with("expected `(`") {
        "add missing opening bracket `(`"
    } else {
        return None;
    };
    Some(suggestion.to_string())
}

#[cfg(test)]
mod tests {
    use crate::frontend::source_text::{SourceLocation, SourceSpan};

    use super::Diagnostic;

    fn dummy_span() -> SourceSpan {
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

    #[test]
    fn infers_suggestion_for_common_parser_error() {
        let diagnostic = Diagnostic::error("expected `)` after argument list", dummy_span());
        assert_eq!(
            diagnostic.suggestion.as_deref(),
            Some("add missing closing bracket `)`")
        );
    }
}
