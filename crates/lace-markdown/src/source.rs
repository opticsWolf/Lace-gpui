//! Small line-index helper shared by headless outline and chunker range
//! reconstruction. (Frontmatter scanning uses its own LF-only line model to
//! match published Mordant's meta opener.)
//!
//! Line endings follow the native GPUI Mordant adapter's `LineIndex`: `\n`,
//! `\r\n` and bare `\r` all terminate a line, and `content_end` is the byte
//! offset just before the line terminator (or the end of the source for the
//! final line).

/// A single source line with byte offsets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Line {
    /// Zero-based line index.
    pub index: usize,
    /// Byte offset of the first byte of the line.
    pub start: usize,
    /// Byte offset just before the line terminator.
    pub content_end: usize,
    /// Byte offset just after the line terminator (or EOF).
    pub end: usize,
}

/// A source split into lines with byte offsets.
pub(crate) struct LineIndex {
    pub lines: Vec<Line>,
    source_len: usize,
}

impl LineIndex {
    pub fn new(source: &str) -> Self {
        let bytes = source.as_bytes();
        let mut lines = Vec::new();
        let mut start = 0usize;
        let mut i = 0usize;
        let mut index = 0usize;
        while i < bytes.len() {
            match bytes[i] {
                b'\n' => {
                    lines.push(Line {
                        index,
                        start,
                        content_end: i,
                        end: i + 1,
                    });
                    i += 1;
                    start = i;
                    index += 1;
                }
                b'\r' => {
                    let end = if bytes.get(i + 1) == Some(&b'\n') {
                        i + 2
                    } else {
                        i + 1
                    };
                    lines.push(Line {
                        index,
                        start,
                        content_end: i,
                        end,
                    });
                    i = end;
                    start = i;
                    index += 1;
                }
                _ => i += 1,
            }
        }
        lines.push(Line {
            index,
            start,
            content_end: bytes.len(),
            end: bytes.len(),
        });
        Self {
            lines,
            source_len: source.len(),
        }
    }

    /// The line containing `offset`, clamped to the source length.
    pub fn line_at(&self, offset: usize) -> Line {
        if self.lines.is_empty() {
            return Line {
                index: 0,
                start: 0,
                content_end: 0,
                end: 0,
            };
        }
        let offset = offset.min(self.source_len);
        let ix = self
            .lines
            .partition_point(|line| line.start <= offset)
            .saturating_sub(1);
        self.lines[ix.min(self.lines.len() - 1)]
    }

    #[cfg(feature = "outline")]
    pub fn line_start(&self, offset: usize) -> usize {
        self.line_at(offset).start
    }

    #[cfg(feature = "outline")]
    pub fn line_content_end(&self, offset: usize) -> usize {
        self.line_at(offset).content_end
    }
}
