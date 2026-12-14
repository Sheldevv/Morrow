//! Source spans and human-readable diagnostics.
//!
//! Every diagnostic carries a stable code, a span and optional notes. The
//! renderer prints one line per diagnostic plus a source excerpt. The same
//! renderer is used by `morrow check`, `morrow run` and `morrow test`.

use serde::{Deserialize, Serialize};
use std::fmt::Write as _;

/// A half-open byte range in one source file.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

impl Span {
    pub const fn new(start: usize, end: usize) -> Self {
        Self { start, end }
    }

    pub fn join(self, other: Span) -> Span {
        Span {
            start: self.start.min(other.start),
            end: self.end.max(other.end),
        }
    }

    pub fn len(self) -> usize {
        self.end.saturating_sub(self.start)
    }

    pub fn is_empty(self) -> bool {
        self.len() == 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
}

impl Severity {
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Diagnostic {
    pub severity: Severity,
    pub code: &'static str,
    pub message: String,
    pub span: Span,
    pub notes: Vec<String>,
    pub help: Option<String>,
}

impl Diagnostic {
    pub fn error(code: &'static str, message: impl Into<String>, span: Span) -> Self {
        Diagnostic {
            severity: Severity::Error,
            code,
            message: message.into(),
            span,
            notes: Vec::new(),
            help: None,
        }
    }

    pub fn warning(code: &'static str, message: impl Into<String>, span: Span) -> Self {
        Diagnostic {
            severity: Severity::Warning,
            code,
            message: message.into(),
            span,
            notes: Vec::new(),
            help: None,
        }
    }

    pub fn with_help(mut self, help: impl Into<String>) -> Self {
        self.help = Some(help.into());
        self
    }

    pub fn with_note(mut self, note: impl Into<String>) -> Self {
        self.notes.push(note.into());
        self
    }

    pub fn is_error(&self) -> bool {
        self.severity == Severity::Error
    }
}

/// Line and column, both 1-based. Columns count characters, not bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Location {
    pub line: usize,
    pub column: usize,
}

pub fn locate(source: &str, offset: usize) -> Location {
    let offset = offset.min(source.len());
    let mut line = 1;
    let mut line_start = 0;
    for (index, byte) in source.bytes().enumerate() {
        if index >= offset {
            break;
        }
        if byte == b'\n' {
            line += 1;
            line_start = index + 1;
        }
    }
    let column = source[line_start..offset].chars().count() + 1;
    Location { line, column }
}

fn source_line(source: &str, line: usize) -> &str {
    source.lines().nth(line.saturating_sub(1)).unwrap_or("")
}

/// Render a diagnostic with source context.
pub fn render(path: &str, source: &str, diagnostic: &Diagnostic) -> String {
    let location = locate(source, diagnostic.span.start);
    let mut out = String::new();
    let _ = writeln!(
        out,
        "{path}:{}:{}: {}[{}]: {}",
        location.line,
        location.column,
        diagnostic.severity.as_str(),
        diagnostic.code,
        diagnostic.message
    );

    let line = source_line(source, location.line);
    let number = location.line.to_string();
    let gutter = " ".repeat(number.len());
    let _ = writeln!(out, "{gutter} |");
    let _ = writeln!(out, "{number} | {line}");

    let carets = if diagnostic.span.end > diagnostic.span.start {
        let end = locate(source, diagnostic.span.end.min(source.len()));
        let count = if end.line == location.line {
            end.column.saturating_sub(location.column).max(1)
        } else {
            line.chars().count().saturating_sub(location.column) + 1
        };
        "^".repeat(count.max(1))
    } else {
        "^".to_string()
    };
    let _ = writeln!(
        out,
        "{gutter} | {}{}",
        " ".repeat(location.column.saturating_sub(1)),
        carets
    );

    for note in &diagnostic.notes {
        let _ = writeln!(out, "{gutter} = note: {note}");
    }
    if let Some(help) = &diagnostic.help {
        let _ = writeln!(out, "{gutter} = help: {help}");
    }
    out
}

pub fn render_all(path: &str, source: &str, diagnostics: &[Diagnostic]) -> String {
    diagnostics
        .iter()
        .map(|d| render(path, source, d))
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn has_errors(diagnostics: &[Diagnostic]) -> bool {
    diagnostics.iter().any(Diagnostic::is_error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn location_is_one_based() {
        let source = "fn main() {\n    print(1)\n}\n";
        assert_eq!(locate(source, 0), Location { line: 1, column: 1 });
        let offset = source.find("print").unwrap();
        assert_eq!(locate(source, offset), Location { line: 2, column: 5 });
    }

    #[test]
    fn render_marks_the_span() {
        let source = "let x = 1\n";
        let d = Diagnostic::error("T0001", "bad thing", Span::new(4, 5));
        let text = render("a.morrow", source, &d);
        assert!(text.contains("a.morrow:1:5: error[T0001]: bad thing"));
        assert!(text.contains("^"));
    }
}
