//! Byte offsets to LSP positions.
//!
//! Morrow spans are byte ranges. LSP positions are a line number and a
//! UTF-16 code-unit column, so every conversion goes through this index.

#[derive(Clone, Debug, Default)]
pub struct LineIndex {
    starts: Vec<usize>,
    len: usize,
}

impl LineIndex {
    pub fn new(source: &str) -> Self {
        let mut starts = vec![0];
        for (index, byte) in source.bytes().enumerate() {
            if byte == b'\n' {
                starts.push(index + 1);
            }
        }
        LineIndex {
            starts,
            len: source.len(),
        }
    }

    /// Zero-based line and UTF-16 column for a byte offset.
    pub fn position(&self, source: &str, offset: usize) -> (u32, u32) {
        let offset = offset.min(self.len);
        let line = match self.starts.binary_search(&offset) {
            Ok(line) => line,
            Err(next) => next.saturating_sub(1),
        };
        let start = self.starts[line];
        let end = offset.min(source.len());
        let column = source[start..end].encode_utf16().count();
        (line as u32, column as u32)
    }

    /// Byte offset for a zero-based line and UTF-16 column. Out-of-range
    /// positions clamp to the end of the line or the end of the file.
    pub fn offset(&self, source: &str, line: u32, character: u32) -> usize {
        let Some(&start) = self.starts.get(line as usize) else {
            return self.len;
        };
        let end = self
            .starts
            .get(line as usize + 1)
            .copied()
            .unwrap_or(self.len);
        let mut units = 0u32;
        for (index, ch) in source[start..end].char_indices() {
            if units >= character {
                return start + index;
            }
            units += ch.len_utf16() as u32;
        }
        end
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_between_offsets_and_positions() {
        let source = "let a = \"é😀\"\nprint(a)\n";
        let index = LineIndex::new(source);
        let offset = source.find('a').unwrap();
        assert_eq!(index.position(source, offset), (0, 4));
        assert_eq!(index.offset(source, 0, 4), offset);
        let print = source.find("print").unwrap();
        assert_eq!(index.position(source, print), (1, 0));
        assert_eq!(index.offset(source, 1, 99), source.len());
    }
}
