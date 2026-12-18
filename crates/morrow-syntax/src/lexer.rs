//! Hand-written lexer for Morrow.
//!
//! The lexer keeps newlines as tokens. The parser decides where a newline is a
//! statement terminator (spec 01 §1.1), so the rule lives in one place.

use morrow_diagnostics::{Diagnostic, Span};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Punct {
    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Comma,
    Colon,
    Semi,
    Dot,
    DotDotLess,
    DotDotEq,
    Plus,
    PlusPlus,
    Minus,
    MinusMinus,
    Star,
    Slash,
    Percent,
    Eq,
    EqEq,
    NotEq,
    Lt,
    LtEq,
    Gt,
    GtEq,
    Amp,
    AmpAmp,
    Pipe,
    PipePipe,
    PipeGt,
    Caret,
    Tilde,
    Shl,
    Shr,
    PlusEq,
    MinusEq,
    StarEq,
    SlashEq,
    PercentEq,
    AmpEq,
    PipeEq,
    CaretEq,
    ShlEq,
    ShrEq,
    Arrow,
    FatArrow,
    Question,
    QuestionQuestion,
    At,
    Bang,
}

impl Punct {
    pub fn text(self) -> &'static str {
        use Punct::*;
        match self {
            LParen => "(",
            RParen => ")",
            LBrace => "{",
            RBrace => "}",
            LBracket => "[",
            RBracket => "]",
            Comma => ",",
            Colon => ":",
            Semi => ";",
            Dot => ".",
            DotDotLess => "..<",
            DotDotEq => "..=",
            Plus => "+",
            PlusPlus => "++",
            Minus => "-",
            MinusMinus => "--",
            Star => "*",
            Slash => "/",
            Percent => "%",
            Eq => "=",
            EqEq => "==",
            NotEq => "!=",
            Lt => "<",
            LtEq => "<=",
            Gt => ">",
            GtEq => ">=",
            Amp => "&",
            AmpAmp => "&&",
            Pipe => "|",
            PipePipe => "||",
            PipeGt => "|>",
            Caret => "^",
            Tilde => "~",
            Shl => "<<",
            Shr => ">>",
            PlusEq => "+=",
            MinusEq => "-=",
            StarEq => "*=",
            SlashEq => "/=",
            PercentEq => "%=",
            AmpEq => "&=",
            PipeEq => "|=",
            CaretEq => "^=",
            ShlEq => "<<=",
            ShrEq => ">>=",
            Arrow => "->",
            FatArrow => "=>",
            Question => "?",
            QuestionQuestion => "??",
            At => "@",
            Bang => "!",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum TokenKind {
    Ident(String),
    /// The decoded integer value. The suffix is not kept: the checker types
    /// literals from context and the range check uses the value.
    Int(i64),
    Float(f64),
    /// Raw text between the quotes, before escape or interpolation processing.
    Text(String),
    /// Raw string (`r"..."`): no escapes and no interpolation.
    RawText(String),
    Char(char),
    Bytes(Vec<u8>),
    /// `'name`: a loop label or a region label.
    Lifetime(String),
    Punct(Punct),
    Newline,
    Eof,
}

#[derive(Clone, Debug)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
}

impl Token {
    pub fn same_punct(&self, punct: Punct) -> bool {
        matches!(&self.kind, TokenKind::Punct(p) if *p == punct)
    }
}

pub struct LexResult {
    pub tokens: Vec<Token>,
    pub diagnostics: Vec<Diagnostic>,
}

pub fn lex(source: &str) -> LexResult {
    Lexer::new(source).run()
}

struct Lexer<'a> {
    source: &'a str,
    bytes: &'a [u8],
    pos: usize,
    tokens: Vec<Token>,
    diagnostics: Vec<Diagnostic>,
}

impl<'a> Lexer<'a> {
    fn new(source: &'a str) -> Self {
        Lexer {
            source,
            bytes: source.as_bytes(),
            pos: 0,
            tokens: Vec::new(),
            diagnostics: Vec::new(),
        }
    }

    fn run(mut self) -> LexResult {
        if self.source.starts_with("#!") {
            while self.pos < self.bytes.len() && self.bytes[self.pos] != b'\n' {
                self.pos += 1;
            }
        }
        while self.pos < self.bytes.len() {
            self.skip_trivia();
            if self.pos >= self.bytes.len() {
                break;
            }
            let start = self.pos;
            let byte = self.bytes[self.pos];
            match byte {
                b'\n' => {
                    self.pos += 1;
                    self.tokens.push(Token {
                        kind: TokenKind::Newline,
                        span: Span::new(start, self.pos),
                    });
                }
                b'r' if self.bytes.get(self.pos + 1) == Some(&b'"') => self.lex_raw_text(),
                b'b' if self.bytes.get(self.pos + 1) == Some(&b'"') => self.lex_bytes(),
                b'a'..=b'z' | b'A'..=b'Z' | b'_' => self.lex_ident(),
                b'0'..=b'9' => self.lex_number(),
                b'"' => self.lex_text(),
                b'\'' => self.lex_char_or_lifetime(),
                _ => self.lex_punct(),
            }
            if self.pos == start {
                // Guarantee progress on an unexpected byte.
                let ch = self.source[start..].chars().next().unwrap_or('?');
                self.diagnostics.push(Diagnostic::error(
                    "L0001",
                    format!("unexpected character `{ch}`"),
                    Span::new(start, start + ch.len_utf8()),
                ));
                self.pos += ch.len_utf8();
            }
        }
        self.tokens.push(Token {
            kind: TokenKind::Eof,
            span: Span::new(self.bytes.len(), self.bytes.len()),
        });
        LexResult {
            tokens: self.tokens,
            diagnostics: self.diagnostics,
        }
    }

    fn skip_trivia(&mut self) {
        loop {
            if self.pos >= self.bytes.len() {
                return;
            }
            match self.bytes[self.pos] {
                b' ' | b'\t' | b'\r' => self.pos += 1,
                b'/' if self.bytes.get(self.pos + 1) == Some(&b'/') => {
                    while self.pos < self.bytes.len() && self.bytes[self.pos] != b'\n' {
                        self.pos += 1;
                    }
                }
                b'/' if self.bytes.get(self.pos + 1) == Some(&b'*') => self.skip_block_comment(),
                _ => return,
            }
        }
    }

    fn skip_block_comment(&mut self) {
        let start = self.pos;
        self.pos += 2;
        let mut depth = 1usize;
        while self.pos < self.bytes.len() && depth > 0 {
            if self.bytes[self.pos] == b'/' && self.bytes.get(self.pos + 1) == Some(&b'*') {
                depth += 1;
                self.pos += 2;
            } else if self.bytes[self.pos] == b'*' && self.bytes.get(self.pos + 1) == Some(&b'/') {
                depth -= 1;
                self.pos += 2;
            } else {
                self.pos += 1;
            }
        }
        if depth > 0 {
            self.diagnostics.push(Diagnostic::error(
                "L0002",
                "unterminated block comment",
                Span::new(start, self.pos),
            ));
        }
    }

    fn lex_ident(&mut self) {
        let start = self.pos;
        while self.pos < self.bytes.len() {
            let byte = self.bytes[self.pos];
            if byte.is_ascii_alphanumeric() || byte == b'_' {
                self.pos += 1;
            } else if byte >= 0x80 {
                let ch = self.source[self.pos..].chars().next().unwrap_or('?');
                if ch.is_alphanumeric() {
                    self.pos += ch.len_utf8();
                } else {
                    break;
                }
            } else {
                break;
            }
        }
        self.push(
            TokenKind::Ident(self.source[start..self.pos].to_string()),
            start,
        );
    }

    fn lex_number(&mut self) {
        let start = self.pos;
        let mut is_float = false;
        if self.bytes[self.pos] == b'0' {
            let next = self.bytes.get(self.pos + 1).copied();
            if matches!(
                next,
                Some(b'x') | Some(b'X') | Some(b'o') | Some(b'O') | Some(b'b') | Some(b'B')
            ) {
                let base = match next.unwrap() {
                    b'x' | b'X' => 16,
                    b'o' | b'O' => 8,
                    _ => 2,
                };
                self.pos += 2;
                let digits_start = self.pos;
                while self.pos < self.bytes.len()
                    && (self.bytes[self.pos].is_ascii_hexdigit() || self.bytes[self.pos] == b'_')
                {
                    self.pos += 1;
                }
                let digits = self.source[digits_start..self.pos].replace('_', "");
                self.skip_suffix();
                match i64::from_str_radix(&digits, base) {
                    Ok(value) => self.push(TokenKind::Int(value), start),
                    Err(_) => self.bad_number(start, "invalid integer literal"),
                }
                return;
            }
            // `0755` is rejected, per 01 §1.1.
            if matches!(next, Some(b'0'..=b'9')) {
                self.diagnostics.push(
                    Diagnostic::error(
                        "L0003",
                        "leading zeros are not allowed in decimal literals",
                        Span::new(start, start + 2),
                    )
                    .with_help("write the value as decimal (`755`) or octal (`0o755`)"),
                );
                while self.pos < self.bytes.len()
                    && (self.bytes[self.pos].is_ascii_digit() || self.bytes[self.pos] == b'_')
                {
                    self.pos += 1;
                }
                self.skip_suffix();
                return;
            }
        }
        while self.pos < self.bytes.len()
            && (self.bytes[self.pos].is_ascii_digit() || self.bytes[self.pos] == b'_')
        {
            self.pos += 1;
        }
        if self.pos < self.bytes.len()
            && self.bytes[self.pos] == b'.'
            && self.bytes.get(self.pos + 1).is_some_and(u8::is_ascii_digit)
        {
            is_float = true;
            self.pos += 1;
            while self.pos < self.bytes.len()
                && (self.bytes[self.pos].is_ascii_digit() || self.bytes[self.pos] == b'_')
            {
                self.pos += 1;
            }
        }
        if self.pos < self.bytes.len() && matches!(self.bytes[self.pos], b'e' | b'E') {
            is_float = true;
            self.pos += 1;
            if self.pos < self.bytes.len() && matches!(self.bytes[self.pos], b'+' | b'-') {
                self.pos += 1;
            }
            while self.pos < self.bytes.len()
                && (self.bytes[self.pos].is_ascii_digit() || self.bytes[self.pos] == b'_')
            {
                self.pos += 1;
            }
        }
        let raw = self.source[start..self.pos].replace('_', "");
        self.skip_suffix();
        if is_float {
            match raw.parse::<f64>() {
                Ok(value) => self.push(TokenKind::Float(value), start),
                Err(_) => self.bad_number(start, "invalid float literal"),
            }
        } else {
            match raw.parse::<i64>() {
                Ok(value) => self.push(TokenKind::Int(value), start),
                Err(_) => self.bad_number(start, "integer literal is too large"),
            }
        }
    }

    fn skip_suffix(&mut self) {
        let start = self.pos;
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_alphanumeric() {
            self.pos += 1;
        }
        let suffix = &self.source[start..self.pos];
        const SUFFIXES: [&str; 14] = [
            "i8", "i16", "i32", "i64", "i128", "u8", "u16", "u32", "u64", "u128", "isize", "usize",
            "f32", "f64",
        ];
        if !suffix.is_empty() && !SUFFIXES.contains(&suffix) {
            self.diagnostics.push(
                Diagnostic::error(
                    "L0004",
                    format!("unknown numeric suffix `{suffix}`"),
                    Span::new(start, self.pos),
                )
                .with_help("valid suffixes are i8..i128, u8..u128, isize, usize, f32, f64"),
            );
        }
    }

    fn bad_number(&mut self, start: usize, message: &str) {
        self.diagnostics.push(Diagnostic::error(
            "L0005",
            message.to_string(),
            Span::new(start, self.pos),
        ));
    }

    fn lex_text(&mut self) {
        let start = self.pos;
        self.pos += 1; // opening quote
        let content_start = self.pos;
        let mut escaped = false;
        let mut terminated = false;
        while self.pos < self.bytes.len() {
            let byte = self.bytes[self.pos];
            if escaped {
                escaped = false;
                self.pos += 1;
            } else if byte == b'\\' {
                escaped = true;
                self.pos += 1;
            } else if byte == b'"' {
                terminated = true;
                let content = self.source[content_start..self.pos].to_string();
                self.pos += 1;
                self.push(TokenKind::Text(content), start);
                break;
            } else if byte == b'\n' {
                break;
            } else {
                self.pos += 1;
            }
        }
        if !terminated {
            self.diagnostics.push(
                Diagnostic::error(
                    "L0006",
                    "unterminated text literal",
                    Span::new(start, self.pos),
                )
                .with_help("close the literal with `\"`, or use a raw string `r\"...\"`"),
            );
        }
    }

    fn lex_raw_text(&mut self) {
        let start = self.pos;
        self.pos += 1; // r
        self.pos += 1; // quote
        let content_start = self.pos;
        let mut terminated = false;
        while self.pos < self.bytes.len() {
            if self.bytes[self.pos] == b'"' {
                terminated = true;
                let content = self.source[content_start..self.pos].to_string();
                self.pos += 1;
                self.push(TokenKind::RawText(content), start);
                break;
            }
            self.pos += 1;
        }
        if !terminated {
            self.diagnostics.push(Diagnostic::error(
                "L0006",
                "unterminated raw text literal",
                Span::new(start, self.pos),
            ));
        }
    }

    fn lex_bytes(&mut self) {
        let start = self.pos;
        self.pos += 1; // b
        self.pos += 1; // quote
        let mut out = Vec::new();
        let mut terminated = false;
        while self.pos < self.bytes.len() {
            let byte = self.bytes[self.pos];
            if byte == b'"' {
                terminated = true;
                self.pos += 1;
                break;
            }
            if byte == b'\\' {
                self.pos += 1;
                let escaped = self.bytes.get(self.pos).copied().unwrap_or(b'?');
                self.pos += 1;
                match escaped {
                    b'n' => out.push(b'\n'),
                    b't' => out.push(b'\t'),
                    b'r' => out.push(b'\r'),
                    b'0' => out.push(0),
                    b'\\' => out.push(b'\\'),
                    b'"' => out.push(b'"'),
                    b'x' => {
                        let hi = self.bytes.get(self.pos).copied().unwrap_or(b'0');
                        let lo = self.bytes.get(self.pos + 1).copied().unwrap_or(b'0');
                        self.pos += 2;
                        let digits = [hi, lo];
                        let text = String::from_utf8_lossy(&digits);
                        if let Ok(value) = u8::from_str_radix(&text, 16) {
                            out.push(value);
                        }
                    }
                    other => out.push(other),
                }
            } else {
                out.push(byte);
                self.pos += 1;
            }
        }
        if !terminated {
            self.diagnostics.push(Diagnostic::error(
                "L0006",
                "unterminated byte literal",
                Span::new(start, self.pos),
            ));
        } else {
            self.push(TokenKind::Bytes(out), start);
        }
    }

    fn lex_char_or_lifetime(&mut self) {
        let start = self.pos;
        // Find the closing quote before any newline. `'a'` is a char, `'name`
        // with no closing quote is a lifetime/label.
        let mut index = self.pos + 1;
        let mut escaped = false;
        let mut closing = None;
        while index < self.bytes.len() {
            let byte = self.bytes[index];
            if byte == b'\n' {
                break;
            }
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'\'' {
                closing = Some(index);
                break;
            }
            index += 1;
        }
        if let Some(close) = closing {
            let inner = &self.source[self.pos + 1..close];
            if let Some(ch) = decode_char(inner) {
                self.pos = close + 1;
                self.push(TokenKind::Char(ch), start);
                return;
            }
        }
        // Lifetime or label.
        self.pos += 1;
        let name_start = self.pos;
        while self.pos < self.bytes.len()
            && (self.bytes[self.pos].is_ascii_alphanumeric() || self.bytes[self.pos] == b'_')
        {
            self.pos += 1;
        }
        if self.pos == name_start {
            self.diagnostics.push(Diagnostic::error(
                "L0007",
                "expected a character or a label after `'`",
                Span::new(start, self.pos),
            ));
        } else {
            self.push(
                TokenKind::Lifetime(self.source[name_start..self.pos].to_string()),
                start,
            );
        }
    }

    fn lex_punct(&mut self) {
        use Punct::*;
        let start = self.pos;
        let rest = &self.bytes[self.pos..];
        let (punct, width) = if rest.starts_with(b"|>") {
            (PipeGt, 2)
        } else if rest.starts_with(b"..<") {
            (DotDotLess, 3)
        } else if rest.starts_with(b"..=") {
            (DotDotEq, 3)
        } else if rest.starts_with(b"<<=") {
            (ShlEq, 3)
        } else if rest.starts_with(b">>=") {
            (ShrEq, 3)
        } else if rest.starts_with(b"==") {
            (EqEq, 2)
        } else if rest.starts_with(b"!=") {
            (NotEq, 2)
        } else if rest.starts_with(b"<=") {
            (LtEq, 2)
        } else if rest.starts_with(b">=") {
            (GtEq, 2)
        } else if rest.starts_with(b"??") {
            (QuestionQuestion, 2)
        } else if rest.starts_with(b"&&") {
            (AmpAmp, 2)
        } else if rest.starts_with(b"||") {
            (PipePipe, 2)
        } else if rest.starts_with(b"<<") {
            (Shl, 2)
        } else if rest.starts_with(b">>") {
            (Shr, 2)
        } else if rest.starts_with(b"++") {
            (PlusPlus, 2)
        } else if rest.starts_with(b"--") {
            (MinusMinus, 2)
        } else if rest.starts_with(b"+=") {
            (PlusEq, 2)
        } else if rest.starts_with(b"-=") {
            (MinusEq, 2)
        } else if rest.starts_with(b"*=") {
            (StarEq, 2)
        } else if rest.starts_with(b"/=") {
            (SlashEq, 2)
        } else if rest.starts_with(b"%=") {
            (PercentEq, 2)
        } else if rest.starts_with(b"&=") {
            (AmpEq, 2)
        } else if rest.starts_with(b"|=") {
            (PipeEq, 2)
        } else if rest.starts_with(b"^=") {
            (CaretEq, 2)
        } else if rest.starts_with(b"->") {
            (Arrow, 2)
        } else if rest.starts_with(b"=>") {
            (FatArrow, 2)
        } else {
            let single = match self.bytes[self.pos] {
                b'(' => LParen,
                b')' => RParen,
                b'{' => LBrace,
                b'}' => RBrace,
                b'[' => LBracket,
                b']' => RBracket,
                b',' => Comma,
                b':' => Colon,
                b';' => Semi,
                b'.' => Dot,
                b'+' => Plus,
                b'-' => Minus,
                b'*' => Star,
                b'/' => Slash,
                b'%' => Percent,
                b'=' => Eq,
                b'<' => Lt,
                b'>' => Gt,
                b'&' => Amp,
                b'|' => Pipe,
                b'^' => Caret,
                b'~' => Tilde,
                b'?' => Question,
                b'@' => At,
                b'!' => Bang,
                other => {
                    let ch = other as char;
                    self.diagnostics.push(Diagnostic::error(
                        "L0008",
                        format!("unexpected character `{ch}`"),
                        Span::new(start, start + 1),
                    ));
                    self.pos += 1;
                    return;
                }
            };
            (single, 1)
        };
        // `..` alone is not a range operator, but it is the rest marker in
        // patterns (`Point { x, .. }`). Emit two dots and let the parser decide.
        if punct == Dot && rest.starts_with(b"..") {
            self.pos += 1;
            self.push(TokenKind::Punct(Dot), start);
            self.pos += 1;
            self.push(TokenKind::Punct(Dot), start + 1);
            return;
        }
        self.pos += width;
        self.push(TokenKind::Punct(punct), start);
    }

    fn push(&mut self, kind: TokenKind, start: usize) {
        self.tokens.push(Token {
            kind,
            span: Span::new(start, self.pos),
        });
    }
}

fn decode_char(inner: &str) -> Option<char> {
    if inner.starts_with('\\') {
        let escaped = &inner[1..];
        return match escaped {
            "n" => Some('\n'),
            "t" => Some('\t'),
            "r" => Some('\r'),
            "0" => Some('\0'),
            "\\" => Some('\\'),
            "'" => Some('\''),
            "{" => Some('{'),
            "}" => Some('}'),
            other if other.starts_with("u{") && other.ends_with('}') => {
                u32::from_str_radix(&other[2..other.len() - 1], 16)
                    .ok()
                    .and_then(char::from_u32)
            }
            _ => None,
        };
    }
    let mut chars = inner.chars();
    let first = chars.next()?;
    if chars.next().is_some() {
        None
    } else {
        Some(first)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(source: &str) -> Vec<TokenKind> {
        lex(source)
            .tokens
            .into_iter()
            .map(|t| t.kind)
            .filter(|k| !matches!(k, TokenKind::Newline | TokenKind::Eof))
            .collect()
    }

    #[test]
    fn lexes_a_function() {
        let result = lex("fn main() { print(\"hi\") }");
        assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
        assert_eq!(
            result.tokens.first().unwrap().kind,
            TokenKind::Ident("fn".into())
        );
    }

    #[test]
    fn lexes_numbers_and_suffixes() {
        assert_eq!(
            kinds("42 0xff 1_000"),
            vec![
                TokenKind::Int(42),
                TokenKind::Int(255),
                TokenKind::Int(1000)
            ]
        );
        assert_eq!(
            kinds("3.5 f64 1.0e9"),
            vec![
                TokenKind::Float(3.5),
                TokenKind::Ident("f64".into()),
                TokenKind::Float(1.0e9)
            ]
        );
        assert_eq!(kinds("42u32"), vec![TokenKind::Int(42)]);
    }

    #[test]
    fn rejects_leading_zero() {
        let result = lex("0755");
        assert!(result.diagnostics.iter().any(|d| d.code == "L0003"));
    }

    #[test]
    fn lexes_labels_and_chars() {
        assert_eq!(kinds("'a'"), vec![TokenKind::Char('a')]);
        assert_eq!(
            kinds("'outer:"),
            vec![
                TokenKind::Lifetime("outer".into()),
                TokenKind::Punct(Punct::Colon)
            ]
        );
    }

    #[test]
    fn raw_text_is_not_escaped() {
        assert_eq!(
            kinds(r#"r"a\{b}""#),
            vec![TokenKind::RawText("a\\{b}".into())]
        );
    }
}
