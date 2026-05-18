#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceLocation {
    pub offset: usize,
    pub line: usize,
    pub column: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceSpan {
    pub start: SourceLocation,
    pub end: SourceLocation,
}

impl SourceSpan {
    pub fn merge(self, other: Self) -> Self {
        Self {
            start: self.start,
            end: other.end,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceText {
    text: String,
    line_starts: Vec<usize>,
}

impl SourceText {
    pub fn new(text: impl Into<String>) -> Self {
        let text = text.into();
        let mut line_starts = vec![0];

        for (index, ch) in text.char_indices() {
            if ch == '\n' {
                line_starts.push(index + ch.len_utf8());
            }
        }

        Self { text, line_starts }
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    pub fn len(&self) -> usize {
        self.text.len()
    }

    pub fn location(&self, offset: usize) -> SourceLocation {
        let offset = offset.min(self.text.len());
        let line_index = self
            .line_starts
            .partition_point(|line_start| *line_start <= offset)
            .saturating_sub(1);
        let line_start = self.line_starts[line_index];

        SourceLocation {
            offset,
            line: line_index + 1,
            column: offset - line_start + 1,
        }
    }

    pub fn span(&self, start: usize, end: usize) -> SourceSpan {
        SourceSpan {
            start: self.location(start),
            end: self.location(end),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::SourceText;

    #[test]
    fn calculates_line_and_column() {
        let source = SourceText::new("a\nbc\n");
        let location = source.location(3);

        assert_eq!(location.line, 2);
        assert_eq!(location.column, 2);
    }
}
