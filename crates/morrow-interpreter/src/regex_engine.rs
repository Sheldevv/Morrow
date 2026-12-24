//! A small, dependency-free backtracking regular expression engine.
//!
//! It is used by the Morrow standard library (`Regex` and `std.text.regex*`).
//! Matching operates on Unicode scalar values (characters), never on UTF-8
//! bytes, so `RegexMatch::start` and `RegexMatch::end` are character indexes.
//!
//! Supported syntax:
//!
//! - literals, `.` (any character except `\n`)
//! - anchors `^` and `$` (start and end of the whole text)
//! - character classes `[abc]`, `[^a-z]`, ranges, and the shorthand escapes
//!   `\d \D \w \W \s \S` (inside and outside classes), `\n \r \t`, and escaped
//!   metacharacters
//! - alternation `|`, capturing groups `(...)`, non-capturing groups `(?:...)`
//! - greedy quantifiers `* + ? {m} {m,} {m,n}` and lazy variants `*? +? ?? {m,n}?`
//!
//! Matching is leftmost-first with greedy/lazy backtracking. Every public
//! operation has a bounded backtracking budget so pathological patterns
//! terminate instead of hanging; exhausting the budget stops the search and
//! never panics.

/// Backtracking step budget for one public operation (all start positions of
/// `find`/`find_all`/`replace_all`/`split` share it).
const STEP_BUDGET: u64 = 5_000_000;

/// Maximum expansion of a `{m,n}` repetition count.
const MAX_REPEAT: usize = 1000;

#[derive(Clone, Debug)]
enum ClassItem {
    Char(char),
    Range(char, char),
    Digit,
    NotDigit,
    Word,
    NotWord,
    Space,
    NotSpace,
}

impl ClassItem {
    fn matches(&self, ch: char) -> bool {
        match self {
            ClassItem::Char(want) => ch == *want,
            ClassItem::Range(start, end) => *start <= ch && ch <= *end,
            ClassItem::Digit => ch.is_numeric(),
            ClassItem::NotDigit => !ch.is_numeric(),
            ClassItem::Word => ch.is_alphanumeric() || ch == '_',
            ClassItem::NotWord => !(ch.is_alphanumeric() || ch == '_'),
            ClassItem::Space => ch.is_whitespace(),
            ClassItem::NotSpace => !ch.is_whitespace(),
        }
    }
}

#[derive(Clone, Debug)]
struct CharClass {
    negated: bool,
    items: Vec<ClassItem>,
}

impl CharClass {
    fn matches(&self, ch: char) -> bool {
        let hit = self.items.iter().any(|item| item.matches(ch));
        if self.negated {
            !hit
        } else {
            hit
        }
    }
}

#[derive(Clone, Debug)]
enum Node {
    Empty,
    Literal(char),
    Any,
    Class(CharClass),
    Start,
    End,
    Concat(Vec<Node>),
    Alt(Vec<Node>),
    Group {
        index: Option<usize>,
        inner: Box<Node>,
    },
    Repeat {
        inner: Box<Node>,
        min: usize,
        max: Option<usize>,
        lazy: bool,
    },
}

#[derive(Clone, Debug)]
enum Inst {
    Char(char),
    Any,
    Class(CharClass),
    Start,
    End,
    Save(usize),
    Split(usize, usize),
    Jmp(usize),
    SetMark(usize),
    LoopCheck {
        slot: usize,
        back: usize,
        after: usize,
    },
    Match,
}

/// A compiled regular expression.
#[derive(Clone, Debug)]
pub struct Regex {
    program: Vec<Inst>,
    group_count: usize,
    mark_count: usize,
}

/// One match. `start` and `end` are Unicode character indexes. `groups`
/// contains the capturing groups in order (not including the whole match,
/// which is `text`): `groups[0]` is `$1` in a replacement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegexMatch {
    pub start: usize,
    pub end: usize,
    pub text: String,
    pub groups: Vec<Option<String>>,
}

pub struct PatternParser {
    chars: Vec<char>,
    pos: usize,
    groups: usize,
}

impl PatternParser {
    fn new(pattern: &str) -> Self {
        PatternParser {
            chars: pattern.chars().collect(),
            pos: 0,
            groups: 0,
        }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.pos += 1;
        Some(ch)
    }

    fn eat(&mut self, ch: char) -> bool {
        if self.peek() == Some(ch) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn parse(mut self) -> Result<(Node, usize), String> {
        let node = self.parse_alt()?;
        if let Some(ch) = self.peek() {
            return Err(format!("unexpected `{ch}` at position {}", self.pos));
        }
        Ok((node, self.groups))
    }

    fn parse_alt(&mut self) -> Result<Node, String> {
        let mut branches = vec![self.parse_concat()?];
        while self.eat('|') {
            branches.push(self.parse_concat()?);
        }
        if branches.len() == 1 {
            Ok(branches.pop().unwrap_or(Node::Empty))
        } else {
            Ok(Node::Alt(branches))
        }
    }

    fn parse_concat(&mut self) -> Result<Node, String> {
        let mut nodes = Vec::new();
        while let Some(ch) = self.peek() {
            if ch == ')' || ch == '|' {
                break;
            }
            nodes.push(self.parse_repeat()?);
        }
        match nodes.len() {
            0 => Ok(Node::Empty),
            1 => Ok(nodes.pop().unwrap_or(Node::Empty)),
            _ => Ok(Node::Concat(nodes)),
        }
    }

    fn parse_repeat(&mut self) -> Result<Node, String> {
        let atom = self.parse_atom()?;
        let Some(ch) = self.peek() else {
            return Ok(atom);
        };
        let (min, max, lazy) = match ch {
            '*' => {
                self.bump();
                (0usize, None, self.eat('?'))
            }
            '+' => {
                self.bump();
                (1usize, None, self.eat('?'))
            }
            '?' => {
                self.bump();
                (0usize, Some(1usize), self.eat('?'))
            }
            '{' => self.parse_braces()?,
            _ => return Ok(atom),
        };
        if let Some(next) = self.peek() {
            if matches!(next, '*' | '+' | '?' | '{') {
                return Err(format!(
                    "multiple repetition operators at position {}",
                    self.pos
                ));
            }
        }
        Ok(Node::Repeat {
            inner: Box::new(atom),
            min,
            max,
            lazy,
        })
    }

    fn parse_braces(&mut self) -> Result<(usize, Option<usize>, bool), String> {
        let start = self.pos;
        self.bump(); // {
        let min = self.parse_repeat_number(start)?;
        let max = if self.eat('}') {
            Some(min)
        } else if self.eat(',') {
            if self.eat('}') {
                None
            } else {
                let max = self.parse_repeat_number(start)?;
                if !self.eat('}') {
                    return Err(format!(
                        "unexpected character in repetition at position {}",
                        self.pos
                    ));
                }
                if max < min {
                    return Err(format!(
                        "repetition range {{{min},{max}}} is reversed at position {start}"
                    ));
                }
                Some(max)
            }
        } else {
            return Err(format!("unterminated repetition at position {start}"));
        };
        if min > MAX_REPEAT || max.is_some_and(|max| max > MAX_REPEAT) {
            return Err(format!(
                "repetition count above {MAX_REPEAT} at position {start}"
            ));
        }
        let lazy = self.eat('?');
        Ok((min, max, lazy))
    }

    fn parse_repeat_number(&mut self, start: usize) -> Result<usize, String> {
        let digits_start = self.pos;
        let mut value = 0usize;
        while let Some(ch) = self.peek() {
            let Some(digit) = ch.to_digit(10) else {
                break;
            };
            self.bump();
            value = value.saturating_mul(10).saturating_add(digit as usize);
        }
        if self.pos == digits_start {
            return Err(format!("expected a repetition count at position {start}"));
        }
        Ok(value)
    }

    fn parse_atom(&mut self) -> Result<Node, String> {
        let position = self.pos;
        let Some(ch) = self.bump() else {
            return Err("unexpected end of pattern".into());
        };
        match ch {
            '(' => {
                let index = if self.peek() == Some('?') {
                    if self.chars.get(self.pos + 1) == Some(&':') {
                        self.pos += 2;
                        None
                    } else {
                        return Err(format!("unsupported group syntax at position {position}"));
                    }
                } else {
                    self.groups += 1;
                    Some(self.groups)
                };
                let inner = self.parse_alt()?;
                if !self.eat(')') {
                    return Err(format!("unclosed group at position {position}"));
                }
                Ok(Node::Group {
                    index,
                    inner: Box::new(inner),
                })
            }
            '[' => self.parse_class(position),
            '.' => Ok(Node::Any),
            '^' => Ok(Node::Start),
            '$' => Ok(Node::End),
            '\\' => self.parse_escape_node(position),
            '*' | '+' | '?' => Err(format!("nothing to repeat at position {position}")),
            '{' => Err(format!("unexpected `{{` at position {position}")),
            ')' => Err(format!("unmatched `)` at position {position}")),
            other => Ok(Node::Literal(other)),
        }
    }

    fn parse_escape_node(&mut self, position: usize) -> Result<Node, String> {
        let class = self.parse_escape_class_item(position)?;
        Ok(match class {
            EscapePiece::Char(ch) => Node::Literal(ch),
            EscapePiece::Item(item) => Node::Class(CharClass {
                negated: false,
                items: vec![item],
            }),
        })
    }

    fn parse_escape_class_item(&mut self, position: usize) -> Result<EscapePiece, String> {
        let Some(ch) = self.bump() else {
            return Err(format!("trailing backslash at position {position}"));
        };
        let piece = match ch {
            'd' => EscapePiece::Item(ClassItem::Digit),
            'D' => EscapePiece::Item(ClassItem::NotDigit),
            'w' => EscapePiece::Item(ClassItem::Word),
            'W' => EscapePiece::Item(ClassItem::NotWord),
            's' => EscapePiece::Item(ClassItem::Space),
            'S' => EscapePiece::Item(ClassItem::NotSpace),
            'n' => EscapePiece::Char('\n'),
            'r' => EscapePiece::Char('\r'),
            't' => EscapePiece::Char('\t'),
            '\\' | '.' | '^' | '$' | '*' | '+' | '?' | '(' | ')' | '[' | ']' | '{' | '}' | '|'
            | '-' => EscapePiece::Char(ch),
            other => {
                return Err(format!(
                    "unsupported escape `\\{other}` at position {position}"
                ))
            }
        };
        Ok(piece)
    }

    fn parse_class(&mut self, position: usize) -> Result<Node, String> {
        let negated = self.eat('^');
        let mut items = Vec::new();
        let mut first = true;
        loop {
            let Some(ch) = self.peek() else {
                return Err(format!("unclosed character class at position {position}"));
            };
            if ch == ']' && !first {
                self.bump();
                break;
            }
            if ch == ']' && first {
                // A leading `]` is a literal `]`, as in most engines.
                self.bump();
                items.push(ClassItem::Char(']'));
                first = false;
                continue;
            }
            first = false;
            let start_piece = self.parse_class_piece(position)?;
            if self.peek() == Some('-') && self.chars.get(self.pos + 1) != Some(&']') {
                let dash = self.pos;
                self.bump();
                let end_piece = self.parse_class_piece(position)?;
                match (start_piece, end_piece) {
                    (EscapePiece::Char(start), EscapePiece::Char(end)) => {
                        if start > end {
                            return Err(format!(
                                "character range `{start}-{end}` is reversed at position {dash}"
                            ));
                        }
                        items.push(ClassItem::Range(start, end));
                    }
                    _ => return Err(format!("invalid character range at position {dash}")),
                }
            } else {
                match start_piece {
                    EscapePiece::Char(ch) => items.push(ClassItem::Char(ch)),
                    EscapePiece::Item(item) => items.push(item),
                }
            }
        }
        Ok(Node::Class(CharClass { negated, items }))
    }

    fn parse_class_piece(&mut self, position: usize) -> Result<EscapePiece, String> {
        let Some(ch) = self.bump() else {
            return Err(format!("unclosed character class at position {position}"));
        };
        if ch == '\\' {
            self.parse_escape_class_item(position)
        } else {
            Ok(EscapePiece::Char(ch))
        }
    }
}

enum EscapePiece {
    Char(char),
    Item(ClassItem),
}

struct Compiler {
    program: Vec<Inst>,
    marks: usize,
}

impl Compiler {
    fn new() -> Self {
        Compiler {
            program: Vec::new(),
            marks: 0,
        }
    }

    fn emit(&mut self, node: &Node) {
        match node {
            Node::Empty => {}
            Node::Literal(ch) => self.program.push(Inst::Char(*ch)),
            Node::Any => self.program.push(Inst::Any),
            Node::Class(class) => self.program.push(Inst::Class(class.clone())),
            Node::Start => self.program.push(Inst::Start),
            Node::End => self.program.push(Inst::End),
            Node::Concat(nodes) => {
                for node in nodes {
                    self.emit(node);
                }
            }
            Node::Alt(branches) => self.emit_alt(branches),
            Node::Group { index, inner } => {
                if let Some(index) = index {
                    self.program.push(Inst::Save(index * 2));
                }
                self.emit(inner);
                if let Some(index) = index {
                    self.program.push(Inst::Save(index * 2 + 1));
                }
            }
            Node::Repeat {
                inner,
                min,
                max,
                lazy,
            } => self.emit_repeat(inner, *min, *max, *lazy),
        }
    }

    fn emit_alt(&mut self, branches: &[Node]) {
        if branches.is_empty() {
            return;
        }
        if branches.len() == 1 {
            self.emit(&branches[0]);
            return;
        }
        let split = self.program.len();
        self.program.push(Inst::Split(0, 0));
        let first = self.program.len();
        self.emit(&branches[0]);
        let jump = self.program.len();
        self.program.push(Inst::Jmp(0));
        let second = self.program.len();
        self.program[split] = Inst::Split(first, second);
        self.emit_alt(&branches[1..]);
        let after = self.program.len();
        self.program[jump] = Inst::Jmp(after);
    }

    fn emit_star(&mut self, inner: &Node, lazy: bool) {
        let slot = self.marks;
        self.marks += 1;
        let start = self.program.len();
        self.program.push(Inst::Split(0, 0));
        let body = self.program.len();
        self.program.push(Inst::SetMark(slot));
        self.emit(inner);
        let check = self.program.len();
        self.program.push(Inst::LoopCheck {
            slot,
            back: start,
            after: 0,
        });
        let after = self.program.len();
        self.program[start] = if lazy {
            Inst::Split(after, body)
        } else {
            Inst::Split(body, after)
        };
        self.program[check] = Inst::LoopCheck {
            slot,
            back: start,
            after,
        };
    }

    fn emit_optional(&mut self, inner: &Node, lazy: bool) {
        let split = self.program.len();
        self.program.push(Inst::Split(0, 0));
        let body = self.program.len();
        self.emit(inner);
        let after = self.program.len();
        self.program[split] = if lazy {
            Inst::Split(after, body)
        } else {
            Inst::Split(body, after)
        };
    }

    fn emit_repeat(&mut self, inner: &Node, min: usize, max: Option<usize>, lazy: bool) {
        for _ in 0..min {
            self.emit(inner);
        }
        match max {
            None => self.emit_star(inner, lazy),
            Some(max) => {
                for _ in min..max {
                    self.emit_optional(inner, lazy);
                }
            }
        }
    }
}

impl Regex {
    /// Compile a pattern. Errors describe the first invalid construct.
    pub fn new(pattern: &str) -> Result<Regex, String> {
        let parser = PatternParser::new(pattern);
        let (node, group_count) = parser.parse()?;
        let mut compiler = Compiler::new();
        compiler.program.push(Inst::Save(0));
        compiler.emit(&node);
        compiler.program.push(Inst::Save(1));
        compiler.program.push(Inst::Match);
        Ok(Regex {
            program: compiler.program,
            group_count,
            mark_count: compiler.marks,
        })
    }

    pub fn group_count(&self) -> usize {
        self.group_count
    }

    /// True when the pattern matches anywhere in `text`.
    pub fn is_match(&self, text: &str) -> bool {
        let chars: Vec<char> = text.chars().collect();
        let mut budget = STEP_BUDGET;
        self.search(&chars, 0, &mut budget).is_some()
    }

    /// Leftmost-first match anywhere in `text`.
    pub fn find(&self, text: &str) -> Option<RegexMatch> {
        let chars: Vec<char> = text.chars().collect();
        let mut budget = STEP_BUDGET;
        self.search(&chars, 0, &mut budget)
            .map(|(start, end, saves)| self.build_match(&chars, start, end, &saves))
    }

    /// Every non-overlapping match from left to right. After an empty match
    /// the search advances by one character so progress is guaranteed.
    pub fn find_all(&self, text: &str) -> Vec<RegexMatch> {
        let chars: Vec<char> = text.chars().collect();
        let mut budget = STEP_BUDGET;
        let mut out = Vec::new();
        let mut from = 0usize;
        while from <= chars.len() {
            let Some((start, end, saves)) = self.search(&chars, from, &mut budget) else {
                break;
            };
            out.push(self.build_match(&chars, start, end, &saves));
            from = if end == start { start + 1 } else { end };
        }
        out
    }

    /// Replace every non-overlapping match. `replacement` supports `$0` (the
    /// whole match), `$1`..`$9` (capture groups, empty when unmatched), and
    /// `$$` for a literal `$`. Other `$` characters stay literal.
    pub fn replace_all(&self, text: &str, replacement: &str) -> String {
        let chars: Vec<char> = text.chars().collect();
        let matches = self.find_all(text);
        let mut out = String::new();
        let mut copied = 0usize;
        for found in &matches {
            if found.start > copied {
                out.extend(chars[copied..found.start].iter());
            }
            let repl: Vec<char> = replacement.chars().collect();
            let mut index = 0usize;
            while index < repl.len() {
                if repl[index] == '$' {
                    if let Some(next) = repl.get(index + 1).copied() {
                        if next == '$' {
                            out.push('$');
                            index += 2;
                            continue;
                        }
                        if let Some(digit) = next.to_digit(10) {
                            let digit = digit as usize;
                            if digit == 0 {
                                out.push_str(&found.text);
                            } else if let Some(Some(group)) = found.groups.get(digit - 1) {
                                out.push_str(group);
                            }
                            index += 2;
                            continue;
                        }
                    }
                }
                out.push(repl[index]);
                index += 1;
            }
            copied = found.end;
        }
        if copied < chars.len() {
            out.extend(chars[copied..].iter());
        }
        out
    }

    /// Split `text` at every non-empty match. Empty matches never split, so an
    /// empty pattern returns the whole text as one piece. Leading and trailing
    /// matches produce leading and trailing empty pieces.
    pub fn split(&self, text: &str) -> Vec<String> {
        let chars: Vec<char> = text.chars().collect();
        let matches = self.find_all(text);
        let mut out = Vec::new();
        let mut copied = 0usize;
        for found in &matches {
            if found.start == found.end {
                continue;
            }
            out.push(chars[copied..found.start].iter().collect());
            copied = found.end;
        }
        out.push(chars[copied..].iter().collect());
        out
    }

    fn build_match(
        &self,
        chars: &[char],
        start: usize,
        end: usize,
        saves: &[Option<usize>],
    ) -> RegexMatch {
        let mut groups = Vec::with_capacity(self.group_count);
        for index in 1..=self.group_count {
            let span = saves
                .get(index * 2)
                .copied()
                .flatten()
                .zip(saves.get(index * 2 + 1).copied().flatten());
            groups.push(span.map(|(a, b)| chars[a..b].iter().collect()));
        }
        RegexMatch {
            start,
            end,
            text: chars[start..end].iter().collect(),
            groups,
        }
    }

    fn search(
        &self,
        chars: &[char],
        from: usize,
        budget: &mut u64,
    ) -> Option<(usize, usize, Vec<Option<usize>>)> {
        for start in from..=chars.len() {
            match self.run_at(chars, start, budget) {
                VmOutcome::Matched(end, saves) => return Some((start, end, saves)),
                VmOutcome::Failed => continue,
                VmOutcome::Exhausted => return None,
            }
        }
        None
    }

    fn run_at(&self, chars: &[char], start: usize, budget: &mut u64) -> VmOutcome {
        let slots = (self.group_count + 1) * 2;
        let mut saves = vec![None; slots];
        let mut marks = vec![usize::MAX; self.mark_count];
        let mut pc = 0usize;
        let mut pos = start;
        let mut stack: Vec<(usize, usize, Vec<Option<usize>>, Vec<usize>)> = Vec::new();
        loop {
            if *budget == 0 {
                return VmOutcome::Exhausted;
            }
            *budget -= 1;
            let instruction = &self.program[pc];
            let step = match instruction {
                Inst::Char(want) => {
                    if chars.get(pos) == Some(want) {
                        pos += 1;
                        pc += 1;
                        true
                    } else {
                        false
                    }
                }
                Inst::Any => {
                    if chars.get(pos).is_some_and(|ch| *ch != '\n') {
                        pos += 1;
                        pc += 1;
                        true
                    } else {
                        false
                    }
                }
                Inst::Class(class) => {
                    if chars.get(pos).is_some_and(|ch| class.matches(*ch)) {
                        pos += 1;
                        pc += 1;
                        true
                    } else {
                        false
                    }
                }
                Inst::Start => {
                    if pos == 0 {
                        pc += 1;
                        true
                    } else {
                        false
                    }
                }
                Inst::End => {
                    if pos == chars.len() {
                        pc += 1;
                        true
                    } else {
                        false
                    }
                }
                Inst::Save(slot) => {
                    saves[*slot] = Some(pos);
                    pc += 1;
                    true
                }
                Inst::Split(first, second) => {
                    stack.push((*second, pos, saves.clone(), marks.clone()));
                    pc = *first;
                    true
                }
                Inst::Jmp(target) => {
                    pc = *target;
                    true
                }
                Inst::SetMark(slot) => {
                    marks[*slot] = pos;
                    pc += 1;
                    true
                }
                Inst::LoopCheck { slot, back, after } => {
                    if marks[*slot] == pos {
                        pc = *after;
                    } else {
                        pc = *back;
                    }
                    true
                }
                Inst::Match => return VmOutcome::Matched(pos, saves),
            };
            if !step {
                match stack.pop() {
                    Some((next_pc, next_pos, next_saves, next_marks)) => {
                        pc = next_pc;
                        pos = next_pos;
                        saves = next_saves;
                        marks = next_marks;
                    }
                    None => return VmOutcome::Failed,
                }
            }
        }
    }
}

enum VmOutcome {
    Matched(usize, Vec<Option<usize>>),
    Failed,
    Exhausted,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matched(pattern: &str, text: &str) -> Option<RegexMatch> {
        Regex::new(pattern)
            .unwrap_or_else(|error| panic!("pattern `{pattern}`: {error}"))
            .find(text)
    }

    #[test]
    fn literal_and_any() {
        assert!(Regex::new("abc").unwrap().is_match("xxabcxx"));
        assert!(!Regex::new("abc").unwrap().is_match("ab"));
        assert_eq!(matched("a.c", "zzabc").unwrap().text, "abc");
        assert!(Regex::new("a.c").unwrap().find("a\nc").is_none());
    }

    #[test]
    fn anchors() {
        let regex = Regex::new("^ab$").unwrap();
        assert!(regex.is_match("ab"));
        assert!(!regex.is_match("xab"));
        assert!(!regex.is_match("abx"));
        let starts = Regex::new("^a").unwrap();
        assert_eq!(starts.find_all("aaa").len(), 1);
    }

    #[test]
    fn classes_and_ranges() {
        let regex = Regex::new("[a-c]+").unwrap();
        assert_eq!(regex.find("xxabcax").unwrap().text, "abca");
        let negated = Regex::new("[^0-9]+").unwrap();
        assert_eq!(negated.find("123abc45").unwrap().text, "abc");
        let digits = Regex::new("\\d+").unwrap();
        assert_eq!(digits.find("ab123cd").unwrap().text, "123");
        let words = Regex::new("\\w+").unwrap();
        assert_eq!(words.find("héllo world").unwrap().text, "héllo");
        let spaces = Regex::new("\\s+").unwrap();
        assert_eq!(spaces.find("a \t b").unwrap().text, " \t ");
        let mixed = Regex::new("[\\d_]+").unwrap();
        assert_eq!(mixed.find("a12_3b").unwrap().text, "12_3");
    }

    #[test]
    fn escaped_metacharacters() {
        let regex = Regex::new("a\\.b\\*c\\+d").unwrap();
        assert!(regex.is_match("a.b*c+d"));
        assert!(!regex.is_match("axbxcxd"));
        let newline = Regex::new("a\\nb").unwrap();
        assert!(newline.is_match("a\nb"));
    }

    #[test]
    fn quantifiers() {
        assert_eq!(matched("ab*c", "ac").unwrap().text, "ac");
        assert_eq!(matched("ab*c", "abbbc").unwrap().text, "abbbc");
        assert_eq!(matched("ab+c", "ac"), None);
        assert_eq!(matched("ab?c", "ac").unwrap().text, "ac");
        assert_eq!(matched("a{3}", "aaaa").unwrap().text, "aaa");
        assert_eq!(matched("a{2,4}", "aaaaa").unwrap().text, "aaaa");
        assert_eq!(matched("a{2,}", "aaaa").unwrap().text, "aaaa");
        assert_eq!(matched("a{0}b", "b").unwrap().text, "b");
    }

    #[test]
    fn lazy_quantifiers() {
        assert_eq!(matched("<.*>", "<a><b>").unwrap().text, "<a><b>");
        assert_eq!(matched("<.*?>", "<a><b>").unwrap().text, "<a>");
        assert_eq!(matched("a+?", "aaa").unwrap().text, "a");
        assert_eq!(matched("a??b", "ab").unwrap().text, "ab");
        assert_eq!(matched("a{2,4}?", "aaaa").unwrap().text, "aa");
    }

    #[test]
    fn alternation() {
        let regex = Regex::new("cat|dog|bird").unwrap();
        assert_eq!(regex.find("a bird here").unwrap().text, "bird");
        assert_eq!(matched("a|ab", "ab").unwrap().text, "a");
        assert_eq!(matched("ab|a", "ab").unwrap().text, "ab");
    }

    #[test]
    fn groups_and_captures() {
        let found = matched("([a-z]+)-(\\d+)", "id: abc-123.").unwrap();
        assert_eq!(found.text, "abc-123");
        assert_eq!(found.groups, vec![Some("abc".into()), Some("123".into())]);
        assert_eq!(found.start, 4);
        assert_eq!(found.end, 11);
        let non_capturing = matched("(?:ab)(c)", "abc").unwrap();
        assert_eq!(non_capturing.groups, vec![Some("c".into())]);
        let optional = matched("(a)?b", "b").unwrap();
        assert_eq!(optional.groups, vec![None]);
    }

    #[test]
    fn unicode_character_indexes() {
        let found = matched("é(😀)", "aé😀z").unwrap();
        assert_eq!(found.start, 1);
        assert_eq!(found.end, 3);
        assert_eq!(found.text, "é😀");
        assert_eq!(found.groups, vec![Some("😀".into())]);
        let dots = Regex::new(".").unwrap();
        assert_eq!(dots.find("hé😀").unwrap().end, 1);
    }

    #[test]
    fn nested_and_empty_repetition_terminates() {
        let regex = Regex::new("(a*)*").unwrap();
        assert_eq!(regex.find("aaa").unwrap().text, "aaa");
        assert_eq!(regex.find("bbb").unwrap().text, "");
        let empty_group = Regex::new("(a?)*b").unwrap();
        assert_eq!(empty_group.find("aaab").unwrap().text, "aaab");
    }

    #[test]
    fn find_all_advances_after_empty_matches() {
        let regex = Regex::new("a*").unwrap();
        let matches: Vec<String> = regex.find_all("ba").into_iter().map(|m| m.text).collect();
        assert_eq!(matches, vec!["", "a", ""]);
        let empty = Regex::new("").unwrap();
        let positions: Vec<usize> = empty.find_all("ab").into_iter().map(|m| m.start).collect();
        assert_eq!(positions, vec![0, 1, 2]);
    }

    #[test]
    fn replace_all_expands_groups() {
        let regex = Regex::new("(\\w+)@(\\w+)").unwrap();
        let result = regex.replace_all("a@b and c@d", "$2.$1");
        assert_eq!(result, "b.a and d.c");
        let whole = Regex::new("\\d+").unwrap().replace_all("a1b22", "[$0]");
        assert_eq!(whole, "a[1]b[22]");
        let dollar = Regex::new("x").unwrap().replace_all("x", "$$");
        assert_eq!(dollar, "$");
        let unmatched = Regex::new("(a)|b").unwrap().replace_all("b", "<$1>");
        assert_eq!(unmatched, "<>");
        let empty = Regex::new("").unwrap().replace_all("ab", "-");
        assert_eq!(empty, "-a-b-");
    }

    #[test]
    fn split_on_matches() {
        let parts = Regex::new(",\\s*").unwrap().split("a, b,c");
        assert_eq!(parts, vec!["a", "b", "c"]);
        let edges = Regex::new(",").unwrap().split(",a,");
        assert_eq!(edges, vec!["", "a", ""]);
        let empty = Regex::new("").unwrap().split("abc");
        assert_eq!(empty, vec!["abc"]);
        let empties = Regex::new("a*").unwrap().split("babb");
        assert_eq!(empties, vec!["b", "bb"]);
    }

    #[test]
    fn invalid_patterns_report_errors() {
        for pattern in [
            "(", ")", "[a", "a**", "*a", "a{3,2}", "a{", "\\", "\\q", "[z-a]", "(?P<x>a)",
        ] {
            assert!(
                Regex::new(pattern).is_err(),
                "expected `{pattern}` to be rejected"
            );
        }
    }

    #[test]
    fn pathological_pattern_stops() {
        let regex = Regex::new("(a+)+$").unwrap();
        let text = format!("{}b", "a".repeat(30));
        assert!(regex.find(&text).is_none());
    }

    #[test]
    fn syntax_doc_adjacent_behavior() {
        let regex = Regex::new("[A-Z][a-z]*").unwrap();
        assert_eq!(regex.find("helloWorldAgain").unwrap().text, "World");
        let escaped = Regex::new("\\d+\\.\\d+").unwrap();
        assert_eq!(escaped.find("price 12.5").unwrap().start, 6);
        let dash = Regex::new("[-a]+").unwrap();
        assert_eq!(dash.find("x-a-b").unwrap().text, "-a-");
        let close = Regex::new("[]a]+").unwrap();
        assert_eq!(close.find("x]a]").unwrap().text, "]a]");
    }
}
