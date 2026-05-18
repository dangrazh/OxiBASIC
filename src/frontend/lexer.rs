use crate::frontend::diagnostic::Diagnostic;
use crate::frontend::source_text::SourceText;
use crate::frontend::token::{Token, TokenKind, keyword_kind};

#[derive(Debug, Clone)]
pub struct LexResult {
    pub source: SourceText,
    pub tokens: Vec<Token>,
    pub diagnostics: Vec<Diagnostic>,
}

pub fn lex(text: &str) -> LexResult {
    let source = SourceText::new(text);
    let mut lexer = Lexer::new(source.clone());
    lexer.lex_all();

    LexResult {
        source,
        tokens: lexer.tokens,
        diagnostics: lexer.diagnostics,
    }
}

struct Lexer {
    source: SourceText,
    chars: Vec<char>,
    offset: usize,
    tokens: Vec<Token>,
    diagnostics: Vec<Diagnostic>,
}

impl Lexer {
    fn new(source: SourceText) -> Self {
        let chars = source.as_str().chars().collect();

        Self {
            source,
            chars,
            offset: 0,
            tokens: Vec::new(),
            diagnostics: Vec::new(),
        }
    }

    fn lex_all(&mut self) {
        while let Some(ch) = self.peek() {
            match ch {
                ' ' | '\t' => {
                    self.bump();
                }
                '\r' => {
                    self.bump();
                }
                '\n' => {
                    self.push_simple(TokenKind::Newline, 1);
                }
                '\'' => self.skip_comment(),
                ':' => {
                    if self.peek_next() == Some('=') {
                        self.push_simple(TokenKind::ColonEq, 2);
                    } else {
                        self.push_simple(TokenKind::Colon, 1);
                    }
                }
                ',' => self.push_simple(TokenKind::Comma, 1),
                '.' => self.push_simple(TokenKind::Dot, 1),
                '(' => self.push_simple(TokenKind::LParen, 1),
                ')' => self.push_simple(TokenKind::RParen, 1),
                '#' => self.push_simple(TokenKind::Hash, 1),
                '^' => self.push_simple(TokenKind::Caret, 1),
                '[' => self.lex_bracketed_identifier(),
                '&' if self
                    .peek_next()
                    .is_some_and(|next| matches!(next, 'H' | 'h' | 'O' | 'o')) =>
                {
                    self.lex_based_number();
                }
                '&' => self.push_simple(TokenKind::Ampersand, 1),
                '+' => self.push_simple(TokenKind::Plus, 1),
                '-' => self.push_simple(TokenKind::Minus, 1),
                '*' => self.push_simple(TokenKind::Star, 1),
                '/' => self.push_simple(TokenKind::Slash, 1),
                '\\' => self.push_simple(TokenKind::Backslash, 1),
                '=' => self.push_simple(TokenKind::Eq, 1),
                '<' => self.lex_angle_left(),
                '>' => self.lex_angle_right(),
                '"' => self.lex_string(),
                c if c.is_ascii_digit() => self.lex_number(),
                c if is_identifier_start(c) => self.lex_identifier_or_keyword(),
                _ => {
                    let start = self.offset;
                    self.bump();
                    let span = self.source.span(start, self.offset);
                    self.diagnostics.push(Diagnostic::error(
                        format!("unexpected character `{ch}`"),
                        span,
                    ));
                }
            }
        }

        let eof_span = self.source.span(self.offset, self.offset);
        self.tokens
            .push(Token::new(TokenKind::EndOfFile, String::new(), eof_span));
    }

    fn lex_identifier_or_keyword(&mut self) {
        let start = self.offset;
        while matches!(self.peek(), Some(c) if is_identifier_part(c)) {
            self.bump();
        }

        let text = self.slice(start, self.offset);
        let kind = keyword_kind(&text).unwrap_or(TokenKind::Identifier);
        self.tokens
            .push(Token::new(kind, text, self.source.span(start, self.offset)));
    }

    fn lex_bracketed_identifier(&mut self) {
        let start = self.offset;
        self.bump();
        while !matches!(self.peek(), None | Some(']') | Some('\n') | Some('\r')) {
            self.bump();
        }

        let Some(']') = self.peek() else {
            self.diagnostics.push(Diagnostic::error(
                "unterminated bracketed identifier",
                self.source.span(start, self.offset),
            ));
            return;
        };
        self.bump();

        let full_text = self.slice(start, self.offset);
        let inner = full_text[1..full_text.len().saturating_sub(1)].to_string();
        self.tokens.push(Token::new(
            TokenKind::Identifier,
            inner,
            self.source.span(start, self.offset),
        ));
    }

    fn lex_number(&mut self) {
        let start = self.offset;
        while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
            self.bump();
        }

        let mut kind = TokenKind::IntegerLiteral;
        if self.peek() == Some('.') && matches!(self.peek_next(), Some(c) if c.is_ascii_digit()) {
            kind = TokenKind::FloatLiteral;
            self.bump();
            while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
                self.bump();
            }
        }

        if matches!(self.peek(), Some('&' | '%' | '!' | '#' | '@')) {
            self.bump();
        }

        let text = self.slice(start, self.offset);
        self.tokens
            .push(Token::new(kind, text, self.source.span(start, self.offset)));
    }

    fn lex_based_number(&mut self) {
        let start = self.offset;
        self.bump();
        let Some(base_marker) = self.peek() else {
            self.tokens.push(Token::new(
                TokenKind::Ampersand,
                self.slice(start, self.offset),
                self.source.span(start, self.offset),
            ));
            return;
        };
        self.bump();

        match base_marker {
            'H' | 'h' => {
                while matches!(self.peek(), Some(c) if c.is_ascii_hexdigit()) {
                    self.bump();
                }
            }
            'O' | 'o' => {
                while matches!(self.peek(), Some(c) if ('0'..='7').contains(&c)) {
                    self.bump();
                }
            }
            _ => unreachable!(),
        }

        let text = self.slice(start, self.offset);
        self.tokens.push(Token::new(
            TokenKind::IntegerLiteral,
            text,
            self.source.span(start, self.offset),
        ));
    }

    fn lex_string(&mut self) {
        let start = self.offset;
        self.bump();

        let mut terminated = false;
        while let Some(ch) = self.peek() {
            self.bump();

            if ch == '"' {
                if self.peek() == Some('"') {
                    self.bump();
                    continue;
                }

                terminated = true;
                break;
            }
        }

        let span = self.source.span(start, self.offset);
        if !terminated {
            self.diagnostics
                .push(Diagnostic::error("unterminated string literal", span));
        }

        let text = self.slice(start, self.offset);
        self.tokens
            .push(Token::new(TokenKind::StringLiteral, text, span));
    }

    fn lex_angle_left(&mut self) {
        let start = self.offset;
        self.bump();

        let kind = match self.peek() {
            Some('=') => {
                self.bump();
                TokenKind::Le
            }
            Some('>') => {
                self.bump();
                TokenKind::Ne
            }
            _ => TokenKind::Lt,
        };

        let span = self.source.span(start, self.offset);
        self.tokens
            .push(Token::new(kind, self.slice(start, self.offset), span));
    }

    fn lex_angle_right(&mut self) {
        let start = self.offset;
        self.bump();

        let kind = if self.peek() == Some('=') {
            self.bump();
            TokenKind::Ge
        } else {
            TokenKind::Gt
        };

        let span = self.source.span(start, self.offset);
        self.tokens
            .push(Token::new(kind, self.slice(start, self.offset), span));
    }

    fn skip_comment(&mut self) {
        while !matches!(self.peek(), None | Some('\n')) {
            self.bump();
        }
    }

    fn push_simple(&mut self, kind: TokenKind, width: usize) {
        let start = self.offset;
        for _ in 0..width {
            self.bump();
        }

        self.tokens.push(Token::new(
            kind,
            self.slice(start, self.offset),
            self.source.span(start, self.offset),
        ));
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.offset).copied()
    }

    fn peek_next(&self) -> Option<char> {
        self.chars.get(self.offset + 1).copied()
    }

    fn bump(&mut self) {
        self.offset += 1;
    }

    fn slice(&self, start: usize, end: usize) -> String {
        self.chars[start..end].iter().collect()
    }
}

fn is_identifier_start(ch: char) -> bool {
    ch.is_ascii_alphabetic() || ch == '_'
}

fn is_identifier_part(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_' || ch == '$'
}

#[cfg(test)]
mod tests {
    use super::lex;
    use crate::frontend::token::TokenKind;

    #[test]
    fn lexes_keywords_identifiers_and_comments() {
        let result = lex("Option Explicit\nSub Main()\n  Dim value As Integer ' note\nEnd Sub\n");
        let kinds: Vec<TokenKind> = result.tokens.iter().map(|token| token.kind).collect();

        assert!(result.diagnostics.is_empty());
        assert_eq!(
            kinds,
            vec![
                TokenKind::KwOption,
                TokenKind::KwExplicit,
                TokenKind::Newline,
                TokenKind::KwSub,
                TokenKind::Identifier,
                TokenKind::LParen,
                TokenKind::RParen,
                TokenKind::Newline,
                TokenKind::KwDim,
                TokenKind::Identifier,
                TokenKind::KwAs,
                TokenKind::Identifier,
                TokenKind::Newline,
                TokenKind::KwEnd,
                TokenKind::KwSub,
                TokenKind::Newline,
                TokenKind::EndOfFile,
            ]
        );
    }

    #[test]
    fn lexes_file_handle_marker() {
        let result = lex("Print #fileNo, \"hello\"\n");
        let kinds: Vec<TokenKind> = result.tokens.iter().map(|token| token.kind).collect();

        assert!(result.diagnostics.is_empty());
        assert_eq!(
            kinds,
            vec![
                TokenKind::Identifier,
                TokenKind::Hash,
                TokenKind::Identifier,
                TokenKind::Comma,
                TokenKind::StringLiteral,
                TokenKind::Newline,
                TokenKind::EndOfFile,
            ]
        );
    }

    #[test]
    fn lexes_hex_integer_literals() {
        let result = lex("&H100\n");
        assert!(result.diagnostics.is_empty());
        assert_eq!(result.tokens[0].kind, TokenKind::IntegerLiteral);
        assert_eq!(result.tokens[0].text, "&H100");
    }
}
