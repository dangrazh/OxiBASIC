use std::path::{Path, PathBuf};

use crate::frontend::diagnostic::Diagnostic;
use crate::frontend::source_text::{SourceLocation, SourceSpan};
use crate::host::project::{
    FormObject, FormProperty, FormPropertyValue, FormResourceRef, ProjectForm,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormParseResult {
    pub form: Option<ProjectForm>,
    pub diagnostics: Vec<Diagnostic>,
}

pub fn parse_frm_document(path: &Path, logical_name: &str, source: &str) -> FormParseResult {
    let lines: Vec<&str> = source.lines().collect();
    let mut diagnostics = Vec::new();
    let mut preamble_lines = Vec::new();
    let mut index = 0usize;

    while index < lines.len() {
        let trimmed = lines[index].trim();
        if trimmed.is_empty()
            || trimmed.starts_with("VERSION ")
            || trimmed.starts_with("Object =")
            || trimmed.starts_with("Begin VB.MDIForm")
        {
            preamble_lines.push(lines[index].to_string());
            index += 1;
            continue;
        }

        if trimmed.starts_with("Begin ") {
            break;
        }

        diagnostics.push(Diagnostic::error(
            format!("unexpected form preamble line `{trimmed}`"),
            line_span(index + 1, lines[index]),
        ));
        preamble_lines.push(lines[index].to_string());
        index += 1;
    }

    if index >= lines.len() {
        diagnostics.push(Diagnostic::error(
            "expected `Begin ...` root object in .frm file",
            line_span(1, ""),
        ));
        return FormParseResult {
            form: None,
            diagnostics,
        };
    }

    let Some((designer_root, next_index)) = parse_object(&lines, index, &mut diagnostics) else {
        return FormParseResult {
            form: None,
            diagnostics,
        };
    };

    let mut attribute_lines = Vec::new();
    let mut code_lines = Vec::new();
    for line in &lines[next_index..] {
        let trimmed = line.trim_start();
        if trimmed.starts_with("Attribute ") {
            attribute_lines.push((*line).to_string());
        } else {
            code_lines.push((*line).to_string());
        }
    }

    FormParseResult {
        form: Some(ProjectForm {
            logical_name: logical_name.to_string(),
            path: PathBuf::from(path),
            designer_root,
            preamble_lines,
            attribute_lines,
            code_behind: code_lines.join("\n"),
        }),
        diagnostics,
    }
}

fn parse_object(
    lines: &[&str],
    start_index: usize,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<(FormObject, usize)> {
    let header = lines.get(start_index)?.trim();
    let Some(rest) = header.strip_prefix("Begin ") else {
        diagnostics.push(Diagnostic::error(
            "expected `Begin <type> <name>`",
            line_span(start_index + 1, lines[start_index]),
        ));
        return None;
    };

    let mut parts = rest.split_whitespace();
    let Some(type_name) = parts.next() else {
        diagnostics.push(Diagnostic::error(
            "expected object type after `Begin`",
            line_span(start_index + 1, lines[start_index]),
        ));
        return None;
    };
    let Some(name) = parts.next() else {
        diagnostics.push(Diagnostic::error(
            "expected object name after object type",
            line_span(start_index + 1, lines[start_index]),
        ));
        return None;
    };

    let mut index = start_index + 1;
    let mut properties = Vec::new();
    let mut children = Vec::new();

    while index < lines.len() {
        let line = lines[index];
        let trimmed = line.trim();

        if trimmed.eq_ignore_ascii_case("End") {
            let object = FormObject {
                type_name: type_name.to_string(),
                name: name.to_string(),
                properties,
                children,
                span: span_between_lines(start_index + 1, index + 1, lines[index]),
            };
            return Some((object, index + 1));
        }

        if trimmed.is_empty() {
            index += 1;
            continue;
        }

        if trimmed.starts_with("BeginProperty ") {
            let (property, next_index) = parse_property_block(lines, index, diagnostics);
            properties.push(property);
            index = next_index;
            continue;
        }

        if trimmed.starts_with("Begin ") {
            let Some((child, next_index)) = parse_object(lines, index, diagnostics) else {
                return None;
            };
            children.push(child);
            index = next_index;
            continue;
        }

        if let Some((name, value)) = parse_assignment(trimmed) {
            properties.push(FormProperty {
                name: name.to_string(),
                value: parse_property_value(value, line_span(index + 1, line)),
                span: line_span(index + 1, line),
            });
            index += 1;
            continue;
        }

        diagnostics.push(Diagnostic::error(
            format!("unsupported or malformed form line `{trimmed}`"),
            line_span(index + 1, line),
        ));
        index += 1;
    }

    diagnostics.push(Diagnostic::error(
        format!("unterminated form object `{name}`"),
        line_span(start_index + 1, lines[start_index]),
    ));
    None
}

fn parse_property_block(
    lines: &[&str],
    start_index: usize,
    diagnostics: &mut Vec<Diagnostic>,
) -> (FormProperty, usize) {
    let header = lines[start_index].trim();
    let name = header
        .strip_prefix("BeginProperty ")
        .map(|rest| rest.split_whitespace().next().unwrap_or(rest).trim())
        .unwrap_or("Property");
    let mut entries = Vec::new();
    let mut index = start_index + 1;

    while index < lines.len() {
        let line = lines[index];
        let trimmed = line.trim();

        if trimmed.eq_ignore_ascii_case("EndProperty") {
            return (
                FormProperty {
                    name: name.to_string(),
                    value: FormPropertyValue::Block(entries),
                    span: span_between_lines(start_index + 1, index + 1, lines[index]),
                },
                index + 1,
            );
        }

        if trimmed.is_empty() {
            index += 1;
            continue;
        }

        if let Some((entry_name, value)) = parse_assignment(trimmed) {
            entries.push(FormProperty {
                name: entry_name.to_string(),
                value: parse_property_value(value, line_span(index + 1, line)),
                span: line_span(index + 1, line),
            });
            index += 1;
            continue;
        }

        diagnostics.push(Diagnostic::error(
            format!("unsupported or malformed property line `{trimmed}`"),
            line_span(index + 1, line),
        ));
        index += 1;
    }

    diagnostics.push(Diagnostic::error(
        format!("unterminated property block `{name}`"),
        line_span(start_index + 1, lines[start_index]),
    ));
    (
        FormProperty {
            name: name.to_string(),
            value: FormPropertyValue::Block(entries),
            span: line_span(start_index + 1, lines[start_index]),
        },
        lines.len(),
    )
}

fn parse_assignment(line: &str) -> Option<(&str, &str)> {
    let (name, value) = line.split_once('=')?;
    Some((name.trim(), value.trim()))
}

fn parse_property_value(value: &str, span: SourceSpan) -> FormPropertyValue {
    if let Some(reference) = parse_frx_reference(value, span) {
        FormPropertyValue::ResourceRef(reference)
    } else {
        FormPropertyValue::Scalar(value.to_string())
    }
}

fn parse_frx_reference(value: &str, span: SourceSpan) -> Option<FormResourceRef> {
    let trimmed = value.trim();
    let Some((path_part, offset_part)) = trimmed.rsplit_once(':') else {
        return None;
    };
    let relative_path = path_part.trim().trim_matches('"');
    if !relative_path.to_ascii_lowercase().ends_with(".frx") {
        return None;
    }
    let offset = u32::from_str_radix(offset_part.trim(), 16).ok()?;
    Some(FormResourceRef {
        relative_path: relative_path.to_string(),
        offset,
        span,
    })
}

fn line_span(line: usize, text: &str) -> SourceSpan {
    SourceSpan {
        start: SourceLocation {
            offset: 0,
            line,
            column: 1,
        },
        end: SourceLocation {
            offset: text.len(),
            line,
            column: text.len().saturating_add(1),
        },
    }
}

fn span_between_lines(start_line: usize, end_line: usize, final_line_text: &str) -> SourceSpan {
    SourceSpan {
        start: SourceLocation {
            offset: 0,
            line: start_line,
            column: 1,
        },
        end: SourceLocation {
            offset: final_line_text.len(),
            line: end_line,
            column: final_line_text.len().saturating_add(1),
        },
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use crate::host::frm::parse_frm_document;
    use crate::host::project::FormPropertyValue;

    #[test]
    fn parses_form_designer_and_code_behind() {
        let source = "VERSION 5.00\nBegin VB.Form Form1\n   Caption         =   \"Demo\"\n   Icon            =   \"Form1.frx\":0000\n   Begin VB.CommandButton cmdOk\n      Caption         =   \"OK\"\n      BeginProperty Font\n         Name            =   \"Tahoma\"\n      EndProperty\n   End\nEnd\nAttribute VB_Name = \"Form1\"\nOption Explicit\nPrivate Sub cmdOk_Click()\nEnd Sub\n";

        let parsed = parse_frm_document(Path::new("form1.frm"), "Form1", source);
        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        let form = parsed.form.expect("expected form");
        assert_eq!(form.designer_root.type_name, "VB.Form");
        assert_eq!(form.designer_root.name, "Form1");
        assert_eq!(form.designer_root.children.len(), 1);
        assert_eq!(form.designer_root.children[0].name, "cmdOk");
        assert_eq!(form.attribute_lines.len(), 1);
        assert!(form.code_behind.contains("Private Sub cmdOk_Click()"));
        match &form.designer_root.properties[1].value {
            FormPropertyValue::ResourceRef(reference) => {
                assert_eq!(reference.relative_path, "Form1.frx");
                assert_eq!(reference.offset, 0);
            }
            other => panic!("expected resource ref, got {other:?}"),
        }
        let font = &form.designer_root.children[0].properties[1];
        assert_eq!(font.name, "Font");
        match &font.value {
            FormPropertyValue::Block(entries) => assert_eq!(entries[0].name, "Name"),
            other => panic!("expected property block, got {other:?}"),
        }
    }
}
