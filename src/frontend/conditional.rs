use std::collections::HashMap;

use crate::frontend::diagnostic::Diagnostic;
use crate::frontend::source_text::{SourceSpan, SourceText};
use crate::semantic::scope::normalize_name;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConditionalCompileOptions {
    pub constants: HashMap<String, ConditionalValue>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConditionalValue {
    Boolean(bool),
    Integer(i64),
    String(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConditionalCompileResult {
    pub processed_text: String,
    pub diagnostics: Vec<Diagnostic>,
}

#[derive(Debug, Clone)]
struct ConditionalFrame {
    parent_active: bool,
    branch_matched: bool,
    branch_active: bool,
    saw_else: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ExprToken {
    Identifier(String),
    Integer(i64),
    String(String),
    Boolean(bool),
    LParen,
    RParen,
    Eq,
    Ne,
    Lt,
    Gt,
    Le,
    Ge,
    And,
    Or,
    Xor,
    Not,
}

pub fn preprocess_conditionals(
    text: &str,
    options: &ConditionalCompileOptions,
) -> ConditionalCompileResult {
    let source = SourceText::new(text);
    let mut state = ConditionalState::new(source, options);
    state.process();
    ConditionalCompileResult {
        processed_text: state.output,
        diagnostics: state.diagnostics,
    }
}

impl Default for ConditionalCompileOptions {
    fn default() -> Self {
        Self {
            constants: default_conditional_constants(),
        }
    }
}

fn default_conditional_constants() -> HashMap<String, ConditionalValue> {
    let mut constants = HashMap::new();
    constants.insert(normalize_name("VBA6"), ConditionalValue::Boolean(true));
    constants.insert(
        normalize_name("VBA7"),
        ConditionalValue::Boolean(cfg!(target_pointer_width = "64")),
    );
    constants.insert(
        normalize_name("Win32"),
        ConditionalValue::Boolean(cfg!(windows) && cfg!(target_pointer_width = "32")),
    );
    constants.insert(
        normalize_name("Win64"),
        ConditionalValue::Boolean(cfg!(windows) && cfg!(target_pointer_width = "64")),
    );
    constants.insert(normalize_name("Mac"), ConditionalValue::Boolean(false));
    constants
}

struct ConditionalState {
    source: SourceText,
    constants: HashMap<String, ConditionalValue>,
    output: String,
    diagnostics: Vec<Diagnostic>,
    frames: Vec<ConditionalFrame>,
    offset: usize,
}

impl ConditionalState {
    fn new(source: SourceText, options: &ConditionalCompileOptions) -> Self {
        let output_capacity = source.len();
        Self {
            source,
            constants: options.constants.clone(),
            output: String::with_capacity(output_capacity),
            diagnostics: Vec::new(),
            frames: Vec::new(),
            offset: 0,
        }
    }

    fn process(&mut self) {
        let segments = split_lines_preserve(self.source.as_str())
            .into_iter()
            .map(str::to_string)
            .collect::<Vec<_>>();
        for segment in segments {
            let line_start = self.offset;
            let line_end = line_start + segment.len();
            let trimmed = segment.trim_start_matches([' ', '\t']);
            if trimmed.starts_with('#') {
                self.process_directive(&segment, trimmed, line_start, line_end);
                self.output.push_str(&mask_segment(&segment));
            } else if self.is_active() {
                self.output.push_str(&segment);
            } else {
                self.output.push_str(&mask_segment(&segment));
            }
            self.offset = line_end;
        }

        if self.frames.last().is_some() {
            self.diagnostics.push(Diagnostic::error(
                "unterminated conditional compilation block; expected `#End If`",
                self.line_span_from_offset(frame_span_hint(self)),
            ));
        }
    }

    fn process_directive(
        &mut self,
        segment: &str,
        trimmed: &str,
        line_start: usize,
        line_end: usize,
    ) {
        let body = trimmed[1..].trim_start();
        let upper = body.to_ascii_uppercase();
        if upper.starts_with("CONST") {
            self.process_const(body, line_start, line_end);
        } else if upper.starts_with("IF") {
            self.process_if(body, line_start, line_end);
        } else if upper.starts_with("ELSEIF") {
            self.process_elseif(body, line_start, line_end);
        } else if upper.starts_with("ELSE") {
            self.process_else(line_start, line_end);
        } else if upper.starts_with("END IF") {
            self.process_end_if(line_start, line_end);
        } else {
            let _ = segment;
            self.diagnostics.push(Diagnostic::error(
                "unsupported conditional compilation directive",
                self.source.span(line_start, line_end),
            ));
        }
    }

    fn process_const(&mut self, body: &str, line_start: usize, line_end: usize) {
        if !self.is_active() {
            return;
        }
        let rest = body[5..].trim_start();
        let Some((name, expr)) = rest.split_once('=') else {
            self.diagnostics.push(Diagnostic::error(
                "expected `#Const Name = Value`",
                self.source.span(line_start, line_end),
            ));
            return;
        };
        let name = name.trim();
        if name.is_empty() || !is_identifier(name) {
            self.diagnostics.push(Diagnostic::error(
                "expected identifier after `#Const`",
                self.source.span(line_start, line_end),
            ));
            return;
        }
        let expr = strip_directive_comment(expr).trim();
        match evaluate_conditional_expr(expr, &self.constants, &self.source, line_start) {
            Ok(value) => {
                self.constants.insert(normalize_name(name), value);
            }
            Err(message) => self.diagnostics.push(Diagnostic::error(
                message,
                self.source.span(line_start, line_end),
            )),
        }
    }

    fn process_if(&mut self, body: &str, line_start: usize, line_end: usize) {
        let Some(expr_text) = strip_then_suffix(body[2..].trim_start()) else {
            self.diagnostics.push(Diagnostic::error(
                "expected `Then` in `#If` directive",
                self.source.span(line_start, line_end),
            ));
            self.frames.push(ConditionalFrame {
                parent_active: self.is_active(),
                branch_matched: false,
                branch_active: false,
                saw_else: false,
            });
            return;
        };
        let expr_text = strip_directive_comment(expr_text).trim();
        let branch_matched =
            match evaluate_conditional_expr(expr_text, &self.constants, &self.source, line_start) {
                Ok(value) => value.truthy(),
                Err(message) => {
                    self.diagnostics.push(Diagnostic::error(
                        message,
                        self.source.span(line_start, line_end),
                    ));
                    false
                }
            };
        let parent_active = self.is_active();
        self.frames.push(ConditionalFrame {
            parent_active,
            branch_matched,
            branch_active: parent_active && branch_matched,
            saw_else: false,
        });
    }

    fn process_elseif(&mut self, body: &str, line_start: usize, line_end: usize) {
        let Some(frame) = self.frames.last_mut() else {
            self.diagnostics.push(Diagnostic::error(
                "`#ElseIf` without matching `#If`",
                self.source.span(line_start, line_end),
            ));
            return;
        };
        if frame.saw_else {
            self.diagnostics.push(Diagnostic::error(
                "`#ElseIf` cannot appear after `#Else`",
                self.source.span(line_start, line_end),
            ));
            frame.branch_active = false;
            return;
        }
        let Some(expr_text) = strip_then_suffix(body[6..].trim_start()) else {
            self.diagnostics.push(Diagnostic::error(
                "expected `Then` in `#ElseIf` directive",
                self.source.span(line_start, line_end),
            ));
            frame.branch_active = false;
            return;
        };
        let expr_text = strip_directive_comment(expr_text).trim();
        let cond =
            match evaluate_conditional_expr(expr_text, &self.constants, &self.source, line_start) {
                Ok(value) => value.truthy(),
                Err(message) => {
                    self.diagnostics.push(Diagnostic::error(
                        message,
                        self.source.span(line_start, line_end),
                    ));
                    false
                }
            };
        frame.branch_active = frame.parent_active && !frame.branch_matched && cond;
        frame.branch_matched |= cond;
    }

    fn process_else(&mut self, line_start: usize, line_end: usize) {
        let Some(frame) = self.frames.last_mut() else {
            self.diagnostics.push(Diagnostic::error(
                "`#Else` without matching `#If`",
                self.source.span(line_start, line_end),
            ));
            return;
        };
        if frame.saw_else {
            self.diagnostics.push(Diagnostic::error(
                "duplicate `#Else` in conditional compilation block",
                self.source.span(line_start, line_end),
            ));
            frame.branch_active = false;
            return;
        }
        frame.saw_else = true;
        frame.branch_active = frame.parent_active && !frame.branch_matched;
        frame.branch_matched = true;
    }

    fn process_end_if(&mut self, line_start: usize, line_end: usize) {
        if self.frames.pop().is_none() {
            self.diagnostics.push(Diagnostic::error(
                "`#End If` without matching `#If`",
                self.source.span(line_start, line_end),
            ));
        }
    }

    fn is_active(&self) -> bool {
        self.frames.last().is_none_or(|frame| frame.branch_active)
    }

    fn line_span_from_offset(&self, offset: usize) -> SourceSpan {
        let start = self.source.location(offset);
        let mut end_offset = offset;
        while end_offset < self.source.len() && self.source.as_str().as_bytes()[end_offset] != b'\n'
        {
            end_offset += 1;
        }
        self.source.span(start.offset, end_offset)
    }
}

fn frame_span_hint(state: &ConditionalState) -> usize {
    state.offset.min(state.source.len())
}

fn split_lines_preserve(text: &str) -> Vec<&str> {
    let mut segments = Vec::new();
    let mut start = 0usize;
    for (index, byte) in text.bytes().enumerate() {
        if byte == b'\n' {
            segments.push(&text[start..=index]);
            start = index + 1;
        }
    }
    if start < text.len() {
        segments.push(&text[start..]);
    }
    if text.is_empty() {
        segments.push("");
    }
    segments
}

fn mask_segment(segment: &str) -> String {
    segment
        .bytes()
        .map(|byte| {
            if byte == b'\n' || byte == b'\r' {
                byte
            } else {
                b' '
            }
        })
        .map(char::from)
        .collect()
}

fn strip_then_suffix(text: &str) -> Option<&str> {
    let upper = text.to_ascii_uppercase();
    upper.rfind("THEN").and_then(|index| {
        if upper[index + 4..].trim().is_empty() {
            Some(text[..index].trim_end())
        } else {
            None
        }
    })
}

fn strip_directive_comment(text: &str) -> &str {
    let mut in_string = false;
    let bytes = text.as_bytes();
    let mut index = 0;

    while index < bytes.len() {
        match bytes[index] {
            b'"' => {
                if in_string && index + 1 < bytes.len() && bytes[index + 1] == b'"' {
                    index += 1;
                } else {
                    in_string = !in_string;
                }
            }
            b'\'' if !in_string => return &text[..index],
            _ => {}
        }
        index += 1;
    }

    text
}

fn evaluate_conditional_expr(
    text: &str,
    constants: &HashMap<String, ConditionalValue>,
    source: &SourceText,
    offset: usize,
) -> Result<ConditionalValue, String> {
    let tokens =
        tokenize_expr(text).map_err(|message| format!("{message} in conditional expression"))?;
    let mut parser = ExprParser {
        tokens: &tokens,
        position: 0,
        constants,
        _source: source,
        _offset: offset,
    };
    let value = parser.parse_expr()?;
    if parser.position != parser.tokens.len() {
        return Err("unexpected trailing tokens".to_string());
    }
    Ok(value)
}

struct ExprParser<'a> {
    tokens: &'a [ExprToken],
    position: usize,
    constants: &'a HashMap<String, ConditionalValue>,
    _source: &'a SourceText,
    _offset: usize,
}

impl ExprParser<'_> {
    fn parse_expr(&mut self) -> Result<ConditionalValue, String> {
        self.parse_or()
    }

    fn parse_or(&mut self) -> Result<ConditionalValue, String> {
        let mut value = self.parse_and()?;
        while let Some(token) = self.peek() {
            match token {
                ExprToken::Or => {
                    self.position += 1;
                    let right = self.parse_and()?;
                    value = ConditionalValue::Boolean(value.truthy() || right.truthy());
                }
                ExprToken::Xor => {
                    self.position += 1;
                    let right = self.parse_and()?;
                    value = ConditionalValue::Boolean(value.truthy() ^ right.truthy());
                }
                _ => break,
            }
        }
        Ok(value)
    }

    fn parse_and(&mut self) -> Result<ConditionalValue, String> {
        let mut value = self.parse_not()?;
        while matches!(self.peek(), Some(ExprToken::And)) {
            self.position += 1;
            let right = self.parse_not()?;
            value = ConditionalValue::Boolean(value.truthy() && right.truthy());
        }
        Ok(value)
    }

    fn parse_not(&mut self) -> Result<ConditionalValue, String> {
        if matches!(self.peek(), Some(ExprToken::Not)) {
            self.position += 1;
            let value = self.parse_not()?;
            return Ok(ConditionalValue::Boolean(!value.truthy()));
        }
        self.parse_compare()
    }

    fn parse_compare(&mut self) -> Result<ConditionalValue, String> {
        let left = self.parse_primary()?;
        let Some(token) = self.peek().cloned() else {
            return Ok(left);
        };
        let compare = matches!(
            token,
            ExprToken::Eq
                | ExprToken::Ne
                | ExprToken::Lt
                | ExprToken::Gt
                | ExprToken::Le
                | ExprToken::Ge
        );
        if !compare {
            return Ok(left);
        }
        self.position += 1;
        let right = self.parse_primary()?;
        Ok(ConditionalValue::Boolean(compare_values(
            left, token, right,
        )?))
    }

    fn parse_primary(&mut self) -> Result<ConditionalValue, String> {
        let Some(token) = self.peek().cloned() else {
            return Err("unexpected end of conditional expression".to_string());
        };
        self.position += 1;
        match token {
            ExprToken::Boolean(value) => Ok(ConditionalValue::Boolean(value)),
            ExprToken::Integer(value) => Ok(ConditionalValue::Integer(value)),
            ExprToken::String(value) => Ok(ConditionalValue::String(value)),
            ExprToken::Identifier(name) => self
                .constants
                .get(&normalize_name(&name))
                .cloned()
                .ok_or_else(|| format!("unknown conditional compile constant `{name}`")),
            ExprToken::LParen => {
                let value = self.parse_expr()?;
                if !matches!(self.peek(), Some(ExprToken::RParen)) {
                    return Err("expected `)` in conditional expression".to_string());
                }
                self.position += 1;
                Ok(value)
            }
            other => Err(format!(
                "unexpected token {other:?} in conditional expression"
            )),
        }
    }

    fn peek(&self) -> Option<&ExprToken> {
        self.tokens.get(self.position)
    }
}

fn compare_values(
    left: ConditionalValue,
    op: ExprToken,
    right: ConditionalValue,
) -> Result<bool, String> {
    match (left, right) {
        (ConditionalValue::String(left), ConditionalValue::String(right)) => Ok(match op {
            ExprToken::Eq => left.eq_ignore_ascii_case(&right),
            ExprToken::Ne => !left.eq_ignore_ascii_case(&right),
            ExprToken::Lt => left.to_ascii_lowercase() < right.to_ascii_lowercase(),
            ExprToken::Gt => left.to_ascii_lowercase() > right.to_ascii_lowercase(),
            ExprToken::Le => left.to_ascii_lowercase() <= right.to_ascii_lowercase(),
            ExprToken::Ge => left.to_ascii_lowercase() >= right.to_ascii_lowercase(),
            _ => unreachable!(),
        }),
        (left, right) => {
            let left = left.as_i64();
            let right = right.as_i64();
            Ok(match op {
                ExprToken::Eq => left == right,
                ExprToken::Ne => left != right,
                ExprToken::Lt => left < right,
                ExprToken::Gt => left > right,
                ExprToken::Le => left <= right,
                ExprToken::Ge => left >= right,
                _ => unreachable!(),
            })
        }
    }
}

impl ConditionalValue {
    fn truthy(&self) -> bool {
        match self {
            Self::Boolean(value) => *value,
            Self::Integer(value) => *value != 0,
            Self::String(value) => !value.is_empty(),
        }
    }

    fn as_i64(&self) -> i64 {
        match self {
            Self::Boolean(value) => i64::from(*value),
            Self::Integer(value) => *value,
            Self::String(value) => value.parse::<i64>().unwrap_or_default(),
        }
    }
}

fn tokenize_expr(text: &str) -> Result<Vec<ExprToken>, String> {
    let bytes = text.as_bytes();
    let mut tokens = Vec::new();
    let mut index = 0usize;
    while index < bytes.len() {
        let byte = bytes[index];
        if byte.is_ascii_whitespace() {
            index += 1;
            continue;
        }
        match byte {
            b'(' => {
                tokens.push(ExprToken::LParen);
                index += 1;
            }
            b')' => {
                tokens.push(ExprToken::RParen);
                index += 1;
            }
            b'=' => {
                tokens.push(ExprToken::Eq);
                index += 1;
            }
            b'<' => {
                if bytes.get(index + 1) == Some(&b'=') {
                    tokens.push(ExprToken::Le);
                    index += 2;
                } else if bytes.get(index + 1) == Some(&b'>') {
                    tokens.push(ExprToken::Ne);
                    index += 2;
                } else {
                    tokens.push(ExprToken::Lt);
                    index += 1;
                }
            }
            b'>' => {
                if bytes.get(index + 1) == Some(&b'=') {
                    tokens.push(ExprToken::Ge);
                    index += 2;
                } else {
                    tokens.push(ExprToken::Gt);
                    index += 1;
                }
            }
            b'"' => {
                let start = index + 1;
                index += 1;
                while index < bytes.len() && bytes[index] != b'"' {
                    index += 1;
                }
                if index >= bytes.len() {
                    return Err("unterminated string literal".to_string());
                }
                tokens.push(ExprToken::String(text[start..index].to_string()));
                index += 1;
            }
            b'0'..=b'9' => {
                let start = index;
                index += 1;
                while index < bytes.len() && bytes[index].is_ascii_digit() {
                    index += 1;
                }
                let value = text[start..index]
                    .parse::<i64>()
                    .map_err(|_| "invalid integer literal".to_string())?;
                tokens.push(ExprToken::Integer(value));
            }
            _ if is_ident_start(byte) => {
                let start = index;
                index += 1;
                while index < bytes.len() && is_ident_continue(bytes[index]) {
                    index += 1;
                }
                let ident = &text[start..index];
                let upper = ident.to_ascii_uppercase();
                tokens.push(match upper.as_str() {
                    "TRUE" => ExprToken::Boolean(true),
                    "FALSE" => ExprToken::Boolean(false),
                    "AND" => ExprToken::And,
                    "OR" => ExprToken::Or,
                    "XOR" => ExprToken::Xor,
                    "NOT" => ExprToken::Not,
                    _ => ExprToken::Identifier(ident.to_string()),
                });
            }
            _ => return Err(format!("unexpected character `{}`", char::from(byte))),
        }
    }
    Ok(tokens)
}

fn is_ident_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_'
}

fn is_ident_continue(byte: u8) -> bool {
    is_ident_start(byte) || byte.is_ascii_digit()
}

fn is_identifier(text: &str) -> bool {
    let mut bytes = text.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    is_ident_start(first) && bytes.all(is_ident_continue)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::{ConditionalCompileOptions, ConditionalValue, preprocess_conditionals};

    #[test]
    fn preprocesses_default_vba6_branch() {
        let result = preprocess_conditionals(
            "#If VBA6 Then\nvalue = 1\n#Else\nvalue = 2\n#End If\n",
            &ConditionalCompileOptions::default(),
        );
        assert!(result.diagnostics.is_empty(), "{:#?}", result.diagnostics);
        assert!(result.processed_text.contains("value = 1"));
        assert!(!result.processed_text.contains("value = 2"));
    }

    #[test]
    fn preprocesses_custom_const_branch() {
        let mut options = ConditionalCompileOptions {
            constants: HashMap::new(),
        };
        options
            .constants
            .insert("feature".to_string(), ConditionalValue::Boolean(false));
        let result = preprocess_conditionals(
            "#Const LocalFeature = True\n#If LocalFeature And Not Feature Then\nvalue = 1\n#Else\nvalue = 2\n#End If\n",
            &options,
        );
        assert!(result.diagnostics.is_empty(), "{:#?}", result.diagnostics);
        assert!(result.processed_text.contains("value = 1"));
        assert!(!result.processed_text.contains("value = 2"));
    }
}
