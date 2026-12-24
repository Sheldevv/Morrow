//! Pure data-format helpers for `std.data`: CSV, a practical TOML subset and
//! a well-formed XML subset. No external crates and no host access.

#[derive(Clone, Debug, PartialEq)]
pub enum DataValue {
    Null,
    Bool(bool),
    Number(String),
    Text(String),
    Array(Vec<DataValue>),
    Object(Vec<(String, DataValue)>),
}

// ---------------------------------------------------------------------------
// CSV
// ---------------------------------------------------------------------------

/// Parse RFC 4180 style CSV with comma separators.
pub fn parse_csv(text: &str) -> Result<Vec<Vec<String>>, String> {
    parse_csv_with_delimiter(text, ',')
}

/// Parse RFC 4180 style CSV with a custom one-character delimiter.
pub fn parse_csv_with_delimiter(text: &str, delimiter: char) -> Result<Vec<Vec<String>>, String> {
    if text.is_empty() {
        return Ok(Vec::new());
    }
    let chars: Vec<char> = text.chars().collect();
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut index = 0usize;
    let mut line = 1usize;
    let mut field_started = false;
    let mut in_quotes = false;
    let mut quote_line = 1usize;
    let mut any_content = false;

    while index < chars.len() {
        let ch = chars[index];
        if in_quotes {
            if ch == '"' {
                if chars.get(index + 1) == Some(&'"') {
                    field.push('"');
                    index += 2;
                    continue;
                }
                in_quotes = false;
                index += 1;
                // After a closing quote only a delimiter, newline or EOF is
                // valid; stray characters are an error.
                match chars.get(index) {
                    None => {}
                    Some(&next) if next == delimiter => {}
                    Some(&'\n') => {}
                    Some(&'\r') if chars.get(index + 1) == Some(&'\n') => {}
                    Some(&other) => {
                        return Err(format!(
                            "unexpected character `{other}` after closing quote on line {line}"
                        ));
                    }
                }
                continue;
            }
            if ch == '\r' {
                if chars.get(index + 1) == Some(&'\n') {
                    field.push('\r');
                    field.push('\n');
                    line += 1;
                    index += 2;
                    continue;
                }
                field.push('\r');
                index += 1;
                continue;
            }
            if ch == '\n' {
                line += 1;
            }
            field.push(ch);
            index += 1;
            continue;
        }

        match ch {
            '"' if !field_started && field.is_empty() => {
                in_quotes = true;
                quote_line = line;
                field_started = true;
                any_content = true;
                index += 1;
            }
            '"' => {
                return Err(format!("quote inside an unquoted field on line {line}"));
            }
            c if c == delimiter => {
                row.push(std::mem::take(&mut field));
                field_started = false;
                any_content = true;
                index += 1;
            }
            '\r' if chars.get(index + 1) == Some(&'\n') => {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
                field_started = false;
                any_content = false;
                line += 1;
                index += 2;
            }
            '\n' => {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
                field_started = false;
                any_content = false;
                line += 1;
                index += 1;
            }
            other => {
                field.push(other);
                field_started = true;
                any_content = true;
                index += 1;
            }
        }
    }

    if in_quotes {
        return Err(format!(
            "unterminated quoted field starting on line {quote_line}"
        ));
    }
    if any_content || !row.is_empty() || !field.is_empty() || field_started {
        row.push(field);
        rows.push(row);
    }
    Ok(rows)
}

/// Format rows as RFC 4180 style CSV with comma separators.
pub fn format_csv(rows: &[Vec<String>]) -> String {
    format_csv_with_delimiter(rows, ',')
}

/// Format rows as CSV with a custom delimiter.
pub fn format_csv_with_delimiter(rows: &[Vec<String>], delimiter: char) -> String {
    let mut out = String::new();
    for (row_index, row) in rows.iter().enumerate() {
        if row_index > 0 {
            out.push('\n');
        }
        for (field_index, field) in row.iter().enumerate() {
            if field_index > 0 {
                out.push(delimiter);
            }
            let needs_quotes = field.contains(delimiter)
                || field.contains('"')
                || field.contains('\n')
                || field.contains('\r');
            if needs_quotes {
                out.push('"');
                for ch in field.chars() {
                    if ch == '"' {
                        out.push('"');
                    }
                    out.push(ch);
                }
                out.push('"');
            } else {
                out.push_str(field);
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// TOML (practical subset)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
enum TomlValue {
    Value(DataValue),
    Table(Vec<(String, TomlValue)>),
    ArrayTables(Vec<TomlValue>),
}

impl TomlValue {
    fn into_data(self) -> DataValue {
        match self {
            TomlValue::Value(value) => value,
            TomlValue::Table(entries) => DataValue::Object(
                entries
                    .into_iter()
                    .map(|(key, value)| (key, value.into_data()))
                    .collect(),
            ),
            TomlValue::ArrayTables(items) => {
                DataValue::Array(items.into_iter().map(TomlValue::into_data).collect())
            }
        }
    }
}

struct TomlParser {
    chars: Vec<char>,
    pos: usize,
    line: usize,
}

fn toml_error(line: usize, message: impl Into<String>) -> String {
    format!("line {line}: {}", message.into())
}

/// Parse a practical subset of TOML into a data tree.
pub fn parse_toml(text: &str) -> Result<DataValue, String> {
    let parser = TomlParser {
        chars: text.chars().collect(),
        pos: 0,
        line: 1,
    };
    let root = TomlValue::Table(Vec::new());
    let doc = parser.document(root)?;
    Ok(doc.into_data())
}

impl TomlParser {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn peek_at(&self, offset: usize) -> Option<char> {
        self.chars.get(self.pos + offset).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.pos += 1;
        if ch == '\n' {
            self.line += 1;
        }
        Some(ch)
    }

    fn skip_spaces(&mut self) {
        while matches!(self.peek(), Some(' ' | '\t')) {
            self.pos += 1;
        }
    }

    fn skip_comment(&mut self) {
        if self.peek() == Some('#') {
            while let Some(ch) = self.peek() {
                if ch == '\n' {
                    break;
                }
                self.pos += 1;
            }
        }
    }

    fn skip_blank(&mut self) {
        loop {
            self.skip_spaces();
            self.skip_comment();
            match self.peek() {
                Some('\n' | '\r') => {
                    if self.peek() == Some('\r') && self.peek_at(1) == Some('\n') {
                        self.pos += 1;
                    }
                    self.bump();
                }
                Some('\t') => {
                    self.pos += 1;
                }
                _ => break,
            }
        }
    }

    fn expect_end_of_line(&mut self) -> Result<(), String> {
        self.skip_spaces();
        self.skip_comment();
        match self.peek() {
            None => Ok(()),
            Some('\n') => {
                self.bump();
                Ok(())
            }
            Some('\r') if self.peek_at(1) == Some('\n') => {
                self.pos += 1;
                self.bump();
                Ok(())
            }
            Some(other) => Err(toml_error(
                self.line,
                format!("unexpected trailing character `{other}`"),
            )),
        }
    }

    fn document(mut self, mut root: TomlValue) -> Result<TomlValue, String> {
        let mut current_path: Vec<String> = Vec::new();
        loop {
            self.skip_blank();
            let Some(ch) = self.peek() else {
                break;
            };
            if ch == '[' {
                self.bump();
                let array_table = if self.peek() == Some('[') {
                    self.bump();
                    true
                } else {
                    false
                };
                let path = self.parse_key_path()?;
                self.skip_spaces();
                if self.bump() != Some(']') {
                    return Err(toml_error(self.line, "expected `]` after table header"));
                }
                if array_table && self.bump() != Some(']') {
                    return Err(toml_error(
                        self.line,
                        "expected `]]` after array table header",
                    ));
                }
                self.expect_end_of_line()?;
                ensure_table(&mut root, &path, self.line, array_table)?;
                current_path = path;
            } else {
                let path = self.parse_key_path()?;
                self.skip_spaces();
                if self.bump() != Some('=') {
                    return Err(toml_error(self.line, "expected `=` after a key"));
                }
                self.skip_spaces();
                let value = self.parse_value()?;
                self.expect_end_of_line()?;
                let mut full_path = current_path.clone();
                full_path.extend(path);
                insert_path(&mut root, &full_path, value, self.line)?;
            }
        }
        Ok(root)
    }

    fn parse_key_path(&mut self) -> Result<Vec<String>, String> {
        let mut path = Vec::new();
        loop {
            self.skip_spaces();
            path.push(self.parse_key()?);
            self.skip_spaces();
            if self.peek() == Some('.') {
                self.bump();
                continue;
            }
            break;
        }
        Ok(path)
    }

    fn parse_key(&mut self) -> Result<String, String> {
        match self.peek() {
            Some('"') => self.parse_basic_string(),
            Some('\'') => self.parse_literal_string(),
            Some(ch) if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' => {
                let mut key = String::new();
                while let Some(ch) = self.peek() {
                    if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
                        key.push(ch);
                        self.bump();
                    } else {
                        break;
                    }
                }
                Ok(key)
            }
            Some(other) => Err(toml_error(
                self.line,
                format!("invalid key character `{other}`"),
            )),
            None => Err(toml_error(self.line, "expected a key")),
        }
    }

    fn parse_basic_string(&mut self) -> Result<String, String> {
        self.bump(); // opening quote
        let mut out = String::new();
        loop {
            let Some(ch) = self.bump() else {
                return Err(toml_error(self.line, "unterminated basic string"));
            };
            match ch {
                '"' => return Ok(out),
                '\n' => return Err(toml_error(self.line, "newline in basic string")),
                '\\' => {
                    let Some(escape) = self.bump() else {
                        return Err(toml_error(self.line, "unterminated escape"));
                    };
                    match escape {
                        '"' => out.push('"'),
                        '\\' => out.push('\\'),
                        'b' => out.push('\u{0008}'),
                        't' => out.push('\t'),
                        'n' => out.push('\n'),
                        'f' => out.push('\u{000c}'),
                        'r' => out.push('\r'),
                        'u' => out.push(self.parse_unicode_escape(4)?),
                        'U' => out.push(self.parse_unicode_escape(8)?),
                        other => {
                            return Err(toml_error(
                                self.line,
                                format!("unknown escape `\\{other}`"),
                            ))
                        }
                    }
                }
                other => out.push(other),
            }
        }
    }

    fn parse_unicode_escape(&mut self, digits: usize) -> Result<char, String> {
        let mut text = String::new();
        for _ in 0..digits {
            let Some(ch) = self.bump() else {
                return Err(toml_error(self.line, "short unicode escape"));
            };
            if !ch.is_ascii_hexdigit() {
                return Err(toml_error(self.line, "invalid unicode escape digit"));
            }
            text.push(ch);
        }
        let code = u32::from_str_radix(&text, 16)
            .map_err(|_| toml_error(self.line, "invalid unicode escape"))?;
        char::from_u32(code)
            .ok_or_else(|| toml_error(self.line, "unicode escape is not a scalar value"))
    }

    fn parse_literal_string(&mut self) -> Result<String, String> {
        self.bump(); // opening quote
        let mut out = String::new();
        loop {
            let Some(ch) = self.bump() else {
                return Err(toml_error(self.line, "unterminated literal string"));
            };
            match ch {
                '\'' => return Ok(out),
                '\n' => return Err(toml_error(self.line, "newline in literal string")),
                other => out.push(other),
            }
        }
    }

    fn parse_value(&mut self) -> Result<TomlValue, String> {
        self.skip_spaces();
        match self.peek() {
            Some('"') => Ok(TomlValue::Value(DataValue::Text(
                self.parse_basic_string()?,
            ))),
            Some('\'') => Ok(TomlValue::Value(DataValue::Text(
                self.parse_literal_string()?,
            ))),
            Some('[') => self.parse_array(),
            Some('{') => self.parse_inline_table(),
            Some(_) => self.parse_scalar(),
            None => Err(toml_error(self.line, "expected a value")),
        }
    }

    fn parse_array(&mut self) -> Result<TomlValue, String> {
        self.bump(); // [
        let mut items = Vec::new();
        loop {
            self.skip_array_space();
            if self.peek() == Some(']') {
                self.bump();
                return Ok(TomlValue::Value(DataValue::Array(items)));
            }
            let value = self.parse_value()?;
            let data = match value {
                TomlValue::Value(data) => data,
                _ => return Err(toml_error(self.line, "nested table in inline array")),
            };
            items.push(data);
            self.skip_array_space();
            match self.bump() {
                Some(',') => {
                    self.skip_array_space();
                    if self.peek() == Some(']') {
                        self.bump();
                        return Ok(TomlValue::Value(DataValue::Array(items)));
                    }
                }
                Some(']') => return Ok(TomlValue::Value(DataValue::Array(items))),
                _ => return Err(toml_error(self.line, "expected `,` or `]` in array")),
            }
        }
    }

    fn skip_array_space(&mut self) {
        loop {
            self.skip_spaces();
            self.skip_comment();
            match self.peek() {
                Some('\n') => {
                    self.bump();
                }
                Some('\r') if self.peek_at(1) == Some('\n') => {
                    self.pos += 1;
                    self.bump();
                }
                _ => break,
            }
        }
    }

    fn parse_inline_table(&mut self) -> Result<TomlValue, String> {
        self.bump(); // {
        let mut entries: Vec<(String, TomlValue)> = Vec::new();
        loop {
            self.skip_spaces();
            if self.peek() == Some('}') {
                self.bump();
                return Ok(TomlValue::Table(entries));
            }
            let path = self.parse_key_path()?;
            self.skip_spaces();
            if self.bump() != Some('=') {
                return Err(toml_error(self.line, "expected `=` in inline table"));
            }
            self.skip_spaces();
            let value = self.parse_value()?;
            insert_inline(&mut entries, &path, value, self.line)?;
            self.skip_spaces();
            match self.bump() {
                Some(',') => continue,
                Some('}') => return Ok(TomlValue::Table(entries)),
                _ => return Err(toml_error(self.line, "expected `,` or `}` in inline table")),
            }
        }
    }

    fn parse_scalar(&mut self) -> Result<TomlValue, String> {
        let mut token = String::new();
        while let Some(ch) = self.peek() {
            if ch.is_whitespace() || ch == ',' || ch == ']' || ch == '}' || ch == '#' {
                break;
            }
            token.push(ch);
            self.bump();
        }
        if token.is_empty() {
            return Err(toml_error(self.line, "expected a value"));
        }
        if token == "true" {
            return Ok(TomlValue::Value(DataValue::Bool(true)));
        }
        if token == "false" {
            return Ok(TomlValue::Value(DataValue::Bool(false)));
        }
        if let Some(number) = parse_toml_integer(&token) {
            return Ok(TomlValue::Value(DataValue::Number(number)));
        }
        if is_toml_float(&token) {
            return Ok(TomlValue::Value(DataValue::Number(token)));
        }
        // Date/time literals are kept as text with loose validation.
        if token.contains('-') || token.contains(':') {
            if token
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || "-:+.".contains(ch))
            {
                return Ok(TomlValue::Value(DataValue::Text(token)));
            }
        }
        Err(toml_error(self.line, format!("invalid value `{token}`")))
    }
}

fn parse_toml_integer(token: &str) -> Option<String> {
    let (sign, rest) = match token.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", token.strip_prefix('+').unwrap_or(token)),
    };
    let (radix, digits) = if let Some(rest) = rest.strip_prefix("0x") {
        (16, rest)
    } else if let Some(rest) = rest.strip_prefix("0o") {
        (8, rest)
    } else if let Some(rest) = rest.strip_prefix("0b") {
        (2, rest)
    } else {
        (10, rest)
    };
    if digits.is_empty()
        || digits.starts_with('_')
        || digits.ends_with('_')
        || digits.contains("__")
    {
        return None;
    }
    if digits.chars().any(|ch| ch == '_') {
        if radix != 10 {
            return None;
        }
    }
    if !digits.chars().all(|ch| ch.is_digit(radix) || ch == '_') {
        return None;
    }
    let cleaned: String = digits.chars().filter(|ch| *ch != '_').collect();
    if cleaned.is_empty() {
        return None;
    }
    if radix == 10 && sign.is_empty() && cleaned.len() > 1 && cleaned.starts_with('0') {
        return None;
    }
    let value = i64::from_str_radix(&cleaned, radix).ok()?;
    Some(format!("{sign}{value}"))
}

fn is_toml_float(token: &str) -> bool {
    let rest = token
        .strip_prefix('-')
        .or_else(|| token.strip_prefix('+'))
        .unwrap_or(token);
    if rest.is_empty()
        || rest.contains("__")
        || rest.starts_with('_')
        || rest.ends_with('_')
        || !(rest.contains('.') || rest.contains('e') || rest.contains('E'))
    {
        return false;
    }
    rest.chars()
        .all(|ch| ch.is_ascii_digit() || matches!(ch, '.' | 'e' | 'E' | '+' | '-'))
        && rest.parse::<f64>().is_ok()
}

fn ensure_table(
    root: &mut TomlValue,
    path: &[String],
    line: usize,
    array_table: bool,
) -> Result<(), String> {
    let TomlValue::Table(entries) = root else {
        return Err(toml_error(line, "document root must be a table"));
    };
    if path.is_empty() {
        return Err(toml_error(line, "empty table header"));
    }
    let mut cursor: &mut Vec<(String, TomlValue)> = entries;
    for key in &path[..path.len() - 1] {
        let index = match cursor.iter().position(|(name, _)| name == key) {
            Some(index) => index,
            None => {
                cursor.push((key.clone(), TomlValue::Table(Vec::new())));
                cursor.len() - 1
            }
        };
        cursor = match &mut cursor[index].1 {
            TomlValue::Table(inner) => inner,
            TomlValue::ArrayTables(items) => match items.last_mut() {
                Some(TomlValue::Table(inner)) => inner,
                _ => return Err(toml_error(line, format!("`{key}` is not a table"))),
            },
            _ => return Err(toml_error(line, format!("`{key}` is not a table"))),
        };
    }
    let entries = cursor;
    let last = &path[path.len() - 1];
    if array_table {
        let index = match entries.iter().position(|(name, _)| name == last) {
            Some(index) => index,
            None => {
                entries.push((last.clone(), TomlValue::ArrayTables(Vec::new())));
                entries.len() - 1
            }
        };
        match &mut entries[index].1 {
            TomlValue::ArrayTables(items) => {
                items.push(TomlValue::Table(Vec::new()));
                Ok(())
            }
            _ => Err(toml_error(
                line,
                format!("`{last}` was already defined as a non-array table"),
            )),
        }
    } else {
        match entries.iter().position(|(name, _)| name == last) {
            Some(index) => match &entries[index].1 {
                TomlValue::Table(_) => Ok(()),
                TomlValue::ArrayTables(_) => Err(toml_error(
                    line,
                    format!("`{last}` is an array of tables; use `[[{last}]]`"),
                )),
                _ => Err(toml_error(line, format!("`{last}` is already defined"))),
            },
            None => {
                entries.push((last.clone(), TomlValue::Table(Vec::new())));
                Ok(())
            }
        }
    }
}

fn insert_path(
    root: &mut TomlValue,
    path: &[String],
    value: TomlValue,
    line: usize,
) -> Result<(), String> {
    let TomlValue::Table(entries) = root else {
        return Err(toml_error(line, "document root must be a table"));
    };
    let mut entries_ref: &mut Vec<(String, TomlValue)> = entries;
    for key in &path[..path.len().saturating_sub(1)] {
        let index = match entries_ref.iter().position(|(name, _)| name == key) {
            Some(index) => index,
            None => {
                entries_ref.push((key.clone(), TomlValue::Table(Vec::new())));
                entries_ref.len() - 1
            }
        };
        entries_ref = match &mut entries_ref[index].1 {
            TomlValue::Table(inner) => inner,
            TomlValue::ArrayTables(items) => match items.last_mut() {
                Some(TomlValue::Table(inner)) => inner,
                _ => return Err(toml_error(line, format!("`{key}` is not a table"))),
            },
            _ => return Err(toml_error(line, format!("`{key}` is not a table"))),
        };
    }
    let Some(last) = path.last() else {
        return Err(toml_error(line, "empty key"));
    };
    if entries_ref.iter().any(|(name, _)| name == last) {
        return Err(toml_error(line, format!("duplicate key `{last}`")));
    }
    entries_ref.push((last.clone(), value));
    Ok(())
}

fn insert_inline(
    entries: &mut Vec<(String, TomlValue)>,
    path: &[String],
    value: TomlValue,
    line: usize,
) -> Result<(), String> {
    let mut root = TomlValue::Table(std::mem::take(entries));
    insert_path(&mut root, path, value, line)?;
    if let TomlValue::Table(restored) = root {
        *entries = restored;
    }
    Ok(())
}

/// Encode a data tree as TOML. Top-level objects become key/value lines and
/// nested objects become `[table]` sections. Arrays of objects become arrays of
/// inline tables.
pub fn format_toml(value: &DataValue) -> Result<String, String> {
    let DataValue::Object(entries) = value else {
        return Err("TOML output requires an object at the top level".into());
    };
    let mut out = String::new();
    let mut nested: Vec<(&str, &DataValue)> = Vec::new();
    for (key, item) in entries {
        match item {
            DataValue::Object(_) => nested.push((key, item)),
            _ => {
                out.push_str(&format!("{} = {}\n", toml_key(key), toml_value(item)?));
            }
        }
    }
    for (key, item) in nested {
        out.push('\n');
        out.push_str(&format!("[{}]\n", toml_key(key)));
        if let DataValue::Object(inner) = item {
            for (inner_key, inner_item) in inner {
                out.push_str(&format!(
                    "{} = {}\n",
                    toml_key(inner_key),
                    toml_value(inner_item)?
                ));
            }
        }
    }
    Ok(out)
}

fn toml_key(key: &str) -> String {
    if !key.is_empty()
        && key
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
    {
        key.to_string()
    } else {
        toml_basic_string(key)
    }
}

fn toml_basic_string(text: &str) -> String {
    let mut out = String::from("\"");
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch if (ch as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", ch as u32)),
            ch => out.push(ch),
        }
    }
    out.push('"');
    out
}

fn toml_value(value: &DataValue) -> Result<String, String> {
    Ok(match value {
        DataValue::Null => return Err("TOML has no null value".into()),
        DataValue::Bool(value) => value.to_string(),
        DataValue::Number(text) => {
            if text.parse::<f64>().is_err() {
                return Err(format!("invalid TOML number `{text}`"));
            }
            text.clone()
        }
        DataValue::Text(text) => toml_basic_string(text),
        DataValue::Array(items) => {
            let mut parts = Vec::new();
            for item in items {
                parts.push(toml_value(item)?);
            }
            format!("[{}]", parts.join(", "))
        }
        DataValue::Object(fields) => {
            let mut parts = Vec::new();
            for (key, item) in fields {
                parts.push(format!("{} = {}", toml_key(key), toml_value(item)?));
            }
            format!("{{ {} }}", parts.join(", "))
        }
    })
}

// ---------------------------------------------------------------------------
// XML
// ---------------------------------------------------------------------------

struct XmlParser<'a> {
    chars: Vec<char>,
    pos: usize,
    line: usize,
    source_len: usize,
    _marker: std::marker::PhantomData<&'a ()>,
}

fn xml_error(line: usize, message: impl Into<String>) -> String {
    format!("line {line}: {}", message.into())
}

fn xml_object(
    tag: String,
    attributes: Vec<(String, DataValue)>,
    children: Vec<DataValue>,
    text: String,
) -> DataValue {
    DataValue::Object(vec![
        ("tag".to_string(), DataValue::Text(tag)),
        ("attributes".to_string(), DataValue::Object(attributes)),
        ("children".to_string(), DataValue::Array(children)),
        ("text".to_string(), DataValue::Text(text)),
    ])
}

/// Parse a well-formed XML document into a JSON-like data tree:
/// `{ "tag": ..., "attributes": {...}, "children": [...], "text": "..." }`.
pub fn parse_xml(text: &str) -> Result<DataValue, String> {
    let mut parser = XmlParser {
        chars: text.chars().collect(),
        pos: 0,
        line: 1,
        source_len: text.len(),
        _marker: std::marker::PhantomData,
    };
    parser.document()
}

impl<'a> XmlParser<'a> {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn starts_with(&self, word: &str) -> bool {
        let mut index = 0usize;
        for expected in word.chars() {
            if self.chars.get(self.pos + index) != Some(&expected) {
                return false;
            }
            index += 1;
        }
        true
    }

    fn bump(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.pos += 1;
        if ch == '\n' {
            self.line += 1;
        }
        Some(ch)
    }

    fn skip_whitespace(&mut self) {
        while matches!(self.peek(), Some(' ' | '\t' | '\r' | '\n')) {
            self.bump();
        }
    }

    fn expect(&mut self, word: &str) -> Result<(), String> {
        if self.starts_with(word) {
            for _ in word.chars() {
                self.bump();
            }
            Ok(())
        } else {
            Err(xml_error(self.line, format!("expected `{word}`")))
        }
    }

    fn skip_misc(&mut self) -> Result<(), String> {
        loop {
            self.skip_whitespace();
            if self.starts_with("<?") {
                self.bump();
                self.bump();
                loop {
                    if self.peek().is_none() {
                        return Err(xml_error(self.line, "unterminated processing instruction"));
                    }
                    if self.starts_with("?>") {
                        self.bump();
                        self.bump();
                        break;
                    }
                    self.bump();
                }
            } else if self.starts_with("<!--") {
                self.expect("<!--")?;
                loop {
                    if self.peek().is_none() {
                        return Err(xml_error(self.line, "unterminated comment"));
                    }
                    if self.starts_with("-->") {
                        self.expect("-->")?;
                        break;
                    }
                    self.bump();
                }
            } else if self.starts_with("<!DOCTYPE") {
                // Skip a simple doctype declaration up to `>`.
                while let Some(ch) = self.bump() {
                    if ch == '>' {
                        break;
                    }
                }
            } else {
                break;
            }
        }
        Ok(())
    }

    fn document(&mut self) -> Result<DataValue, String> {
        self.skip_misc()?;
        let Some('<') = self.peek() else {
            return Err(xml_error(self.line, "expected a root element"));
        };
        let root = self.parse_element()?;
        self.skip_misc()?;
        if let Some(ch) = self.peek() {
            return Err(xml_error(
                self.line,
                format!("unexpected text `{ch}` after the root element"),
            ));
        }
        Ok(root)
    }

    fn parse_element(&mut self) -> Result<DataValue, String> {
        if self.bump() != Some('<') {
            return Err(xml_error(self.line, "expected `<`"));
        }
        let tag = self.parse_name()?;
        let mut attributes = Vec::new();
        loop {
            self.skip_whitespace();
            match self.peek() {
                Some('/') => {
                    self.bump();
                    if self.bump() != Some('>') {
                        return Err(xml_error(self.line, "expected `>` after `/`"));
                    }
                    return Ok(xml_object(tag, attributes, Vec::new(), String::new()));
                }
                Some('>') => {
                    self.bump();
                    break;
                }
                Some(_) => {
                    let name = self.parse_name()?;
                    self.skip_whitespace();
                    if self.bump() != Some('=') {
                        return Err(xml_error(
                            self.line,
                            format!("expected `=` after attribute `{name}`"),
                        ));
                    }
                    self.skip_whitespace();
                    let quote = match self.bump() {
                        Some(quote @ ('"' | '\'')) => quote,
                        _ => {
                            return Err(xml_error(
                                self.line,
                                format!("attribute `{name}` needs a quoted value"),
                            ))
                        }
                    };
                    let mut raw = String::new();
                    loop {
                        let Some(ch) = self.bump() else {
                            return Err(xml_error(self.line, "unterminated attribute value"));
                        };
                        if ch == quote {
                            break;
                        }
                        raw.push(ch);
                    }
                    if attributes.iter().any(|(existing, _)| existing == &name) {
                        return Err(xml_error(
                            self.line,
                            format!("duplicate attribute `{name}`"),
                        ));
                    }
                    let decoded = decode_xml_entities(&raw, self.line)?;
                    attributes.push((name, DataValue::Text(decoded)));
                }
                None => {
                    return Err(xml_error(self.line, "unterminated start tag"));
                }
            }
        }

        let mut children = Vec::new();
        let mut text = String::new();
        loop {
            let Some(ch) = self.peek() else {
                return Err(xml_error(self.line, format!("unclosed element `<{tag}>`")));
            };
            if ch == '<' {
                if self.starts_with("</") {
                    self.bump();
                    self.bump();
                    let close = self.parse_name()?;
                    self.skip_whitespace();
                    if self.bump() != Some('>') {
                        return Err(xml_error(
                            self.line,
                            format!("expected `>` after closing tag `{close}`"),
                        ));
                    }
                    if close != tag {
                        return Err(xml_error(
                            self.line,
                            format!("closing tag `</{close}>` does not match `<{tag}>`"),
                        ));
                    }
                    break;
                } else if self.starts_with("<!--") {
                    self.expect("<!--")?;
                    loop {
                        if self.peek().is_none() {
                            return Err(xml_error(self.line, "unterminated comment"));
                        }
                        if self.starts_with("-->") {
                            self.expect("-->")?;
                            break;
                        }
                        self.bump();
                    }
                } else if self.starts_with("<![CDATA[") {
                    self.expect("<![CDATA[")?;
                    loop {
                        if self.peek().is_none() {
                            return Err(xml_error(self.line, "unterminated CDATA section"));
                        }
                        if self.starts_with("]]>") {
                            self.expect("]]>")?;
                            break;
                        }
                        if let Some(ch) = self.bump() {
                            text.push(ch);
                        }
                    }
                } else if self.starts_with("<?") {
                    self.bump();
                    self.bump();
                    loop {
                        if self.peek().is_none() {
                            return Err(xml_error(
                                self.line,
                                "unterminated processing instruction",
                            ));
                        }
                        if self.starts_with("?>") {
                            self.bump();
                            self.bump();
                            break;
                        }
                        self.bump();
                    }
                } else {
                    children.push(self.parse_element()?);
                }
            } else if ch == '&' {
                let decoded = self.parse_entity()?;
                text.push(decoded);
            } else {
                if let Some(ch) = self.bump() {
                    text.push(ch);
                }
            }
            if self.pos > self.source_len * 8 + 10_000_000 {
                return Err(xml_error(self.line, "XML input exceeded the parser limit"));
            }
        }
        let text = text.trim().to_string();
        Ok(xml_object(tag, attributes, children, text))
    }

    fn parse_entity(&mut self) -> Result<char, String> {
        self.bump(); // &
        let mut name = String::new();
        loop {
            let Some(ch) = self.bump() else {
                return Err(xml_error(self.line, "unterminated entity reference"));
            };
            if ch == ';' {
                break;
            }
            if ch == '<' || ch == '&' || ch.is_whitespace() {
                return Err(xml_error(self.line, "invalid entity reference"));
            }
            name.push(ch);
        }
        decode_entity_name(&name, self.line)
    }

    fn parse_name(&mut self) -> Result<String, String> {
        let Some(first) = self.peek() else {
            return Err(xml_error(self.line, "expected a name"));
        };
        if !(first.is_alphabetic() || first == '_' || first == ':') {
            return Err(xml_error(
                self.line,
                format!("invalid name character `{first}`"),
            ));
        }
        let mut name = String::new();
        name.push(first);
        self.bump();
        while let Some(ch) = self.peek() {
            if ch.is_alphanumeric() || matches!(ch, '_' | '-' | '.' | ':') {
                name.push(ch);
                self.bump();
            } else {
                break;
            }
        }
        Ok(name)
    }
}

fn decode_entity_name(name: &str, line: usize) -> Result<char, String> {
    match name {
        "amp" => Ok('&'),
        "lt" => Ok('<'),
        "gt" => Ok('>'),
        "quot" => Ok('"'),
        "apos" => Ok('\''),
        code if code.starts_with("#x") || code.starts_with("#X") => {
            let digits = &code[2..];
            let value = u32::from_str_radix(digits, 16)
                .map_err(|_| xml_error(line, format!("invalid entity `&{name};`")))?;
            char::from_u32(value)
                .ok_or_else(|| xml_error(line, format!("invalid entity `&{name};`")))
        }
        code if code.starts_with('#') => {
            let digits = &code[1..];
            let value = digits
                .parse::<u32>()
                .map_err(|_| xml_error(line, format!("invalid entity `&{name};`")))?;
            char::from_u32(value)
                .ok_or_else(|| xml_error(line, format!("invalid entity `&{name};`")))
        }
        _ => Err(xml_error(line, format!("unknown entity `&{name};`"))),
    }
}

fn decode_xml_entities(raw: &str, line: usize) -> Result<String, String> {
    let mut out = String::new();
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch != '&' {
            out.push(ch);
            continue;
        }
        let mut name = String::new();
        let mut closed = false;
        for next in chars.by_ref() {
            if next == ';' {
                closed = true;
                break;
            }
            name.push(next);
        }
        if !closed {
            return Err(xml_error(line, "unterminated entity reference"));
        }
        out.push(decode_entity_name(&name, line)?);
    }
    Ok(out)
}

/// Encode the data-tree XML convention as indented XML.
pub fn format_xml(root: &DataValue) -> Result<String, String> {
    let mut out = String::new();
    write_xml_node(root, 0, &mut out)?;
    Ok(out)
}

fn xml_field<'a>(fields: &'a [(String, DataValue)], name: &str) -> Result<&'a DataValue, String> {
    fields
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value)
        .ok_or_else(|| format!("XML node is missing `{name}`"))
}

fn write_xml_node(node: &DataValue, depth: usize, out: &mut String) -> Result<(), String> {
    let DataValue::Object(fields) = node else {
        return Err("XML nodes must be objects".into());
    };
    let tag = match xml_field(fields, "tag")? {
        DataValue::Text(tag) => tag.clone(),
        _ => return Err("XML node `tag` must be text".into()),
    };
    if tag.is_empty()
        || !tag
            .chars()
            .next()
            .is_some_and(|ch| ch.is_alphabetic() || ch == '_' || ch == ':')
    {
        return Err(format!("invalid XML tag `{tag}`"));
    }
    let attributes = match xml_field(fields, "attributes")? {
        DataValue::Object(items) => items,
        _ => return Err("XML node `attributes` must be an object".into()),
    };
    let children = match xml_field(fields, "children")? {
        DataValue::Array(items) => items,
        _ => return Err("XML node `children` must be an array".into()),
    };
    let text = match xml_field(fields, "text")? {
        DataValue::Text(text) => text.clone(),
        _ => return Err("XML node `text` must be text".into()),
    };
    let indent = "  ".repeat(depth);
    out.push_str(&indent);
    out.push('<');
    out.push_str(&tag);
    for (name, value) in attributes {
        let DataValue::Text(value) = value else {
            return Err(format!("attribute `{name}` must be text"));
        };
        out.push(' ');
        out.push_str(name);
        out.push_str("=\"");
        out.push_str(&escape_xml_attribute(value));
        out.push('"');
    }
    if children.is_empty() && text.is_empty() {
        out.push_str("/>\n");
        return Ok(());
    }
    out.push('>');
    if children.is_empty() {
        out.push_str(&escape_xml_text(&text));
        out.push_str(&format!("</{tag}>\n"));
        return Ok(());
    }
    out.push('\n');
    if !text.is_empty() {
        out.push_str(&"  ".repeat(depth + 1));
        out.push_str(&escape_xml_text(&text));
        out.push('\n');
    }
    for child in children {
        write_xml_node(child, depth + 1, out)?;
    }
    out.push_str(&indent);
    out.push_str(&format!("</{tag}>\n"));
    Ok(())
}

fn escape_xml_text(text: &str) -> String {
    let mut out = String::new();
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            other => out.push(other),
        }
    }
    out
}

fn escape_xml_attribute(text: &str) -> String {
    let mut out = String::new();
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn object(entries: Vec<(&str, DataValue)>) -> DataValue {
        DataValue::Object(
            entries
                .into_iter()
                .map(|(key, value)| (key.to_string(), value))
                .collect(),
        )
    }

    #[test]
    fn csv_parses_basic_and_quoted_fields() {
        assert_eq!(
            parse_csv("a,b\nc,d\n").unwrap(),
            vec![
                vec!["a".to_string(), "b".to_string()],
                vec!["c".to_string(), "d".to_string()]
            ]
        );
        assert_eq!(
            parse_csv("name,note\r\nA,\"hello, \"\"world\"\"\"\r\nB,\"line1\nline2\"\r\n").unwrap(),
            vec![
                vec!["name".to_string(), "note".to_string()],
                vec!["A".to_string(), "hello, \"world\"".to_string()],
                vec!["B".to_string(), "line1\nline2".to_string()],
            ]
        );
    }

    #[test]
    fn csv_edge_cases() {
        assert_eq!(parse_csv("").unwrap(), Vec::<Vec<String>>::new());
        assert_eq!(parse_csv("\n").unwrap(), vec![vec!["".to_string()]]);
        assert_eq!(
            parse_csv("a,b,").unwrap(),
            vec![vec!["a".to_string(), "b".to_string(), "".to_string()]]
        );
        assert_eq!(parse_csv("x;y").unwrap(), vec![vec!["x;y".to_string()]]);
        assert_eq!(
            parse_csv_with_delimiter("x;\"y;z\"", ';').unwrap(),
            vec![vec!["x".to_string(), "y;z".to_string()]]
        );
    }

    #[test]
    fn csv_rejects_malformed_input() {
        assert!(parse_csv("a,\"b").unwrap_err().contains("unterminated"));
        assert!(parse_csv("a,b\"c").unwrap_err().contains("quote"));
        assert!(parse_csv("\"a\"b,c")
            .unwrap_err()
            .contains("after closing quote"));
    }

    #[test]
    fn csv_formats_and_round_trips() {
        let rows = vec![
            vec!["name".to_string(), "note".to_string()],
            vec!["A".to_string(), "hello, \"world\"\nnext".to_string()],
            vec!["".to_string(), "plain".to_string()],
        ];
        let text = format_csv(&rows);
        assert_eq!(text, "name,note\nA,\"hello, \"\"world\"\"\nnext\"\n,plain");
        assert_eq!(parse_csv(&text).unwrap(), rows);
        assert_eq!(
            format_csv_with_delimiter(&[vec!["a;b".to_string(), "c".to_string()]], ';'),
            "\"a;b\";c"
        );
    }

    #[test]
    fn toml_parses_scalars_tables_and_arrays() {
        let text = r#"
# config
title = "Morrow \"demo\""
count = 1_000
negative = -5
ratio = 3.5e2
hex = 0xFF
enabled = true
literal = 'raw\n'
tags = ["a", "b",]
point = { x = 1, y = 2 }
when = 2026-12-23T10:00:00Z

[server]
host = "localhost"
port = 8080
limits.cpu = 4

[[items]]
name = "one"

[[items]]
name = "two"
"#;
        let value = parse_toml(text).unwrap();
        let DataValue::Object(entries) = &value else {
            panic!("expected object");
        };
        let get = |key: &str| {
            entries
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value)
        };
        assert_eq!(
            get("title"),
            Some(&DataValue::Text("Morrow \"demo\"".into()))
        );
        assert_eq!(get("count"), Some(&DataValue::Number("1000".into())));
        assert_eq!(get("negative"), Some(&DataValue::Number("-5".into())));
        assert_eq!(get("ratio"), Some(&DataValue::Number("3.5e2".into())));
        assert_eq!(get("hex"), Some(&DataValue::Number("255".into())));
        assert_eq!(get("enabled"), Some(&DataValue::Bool(true)));
        assert_eq!(get("literal"), Some(&DataValue::Text("raw\\n".into())));
        assert_eq!(
            get("when"),
            Some(&DataValue::Text("2026-12-23T10:00:00Z".into()))
        );
        assert_eq!(
            get("tags"),
            Some(&DataValue::Array(vec![
                DataValue::Text("a".into()),
                DataValue::Text("b".into()),
            ]))
        );
        assert_eq!(
            get("point"),
            Some(&object(vec![
                ("x", DataValue::Number("1".into())),
                ("y", DataValue::Number("2".into())),
            ]))
        );
        let server = match get("server") {
            Some(DataValue::Object(inner)) => inner,
            other => panic!("expected server table, found {other:?}"),
        };
        assert_eq!(server[0].1, DataValue::Text("localhost".into()));
        let limits = server
            .iter()
            .find(|(name, _)| name == "limits")
            .map(|(_, value)| value)
            .unwrap();
        assert_eq!(
            limits,
            &object(vec![("cpu", DataValue::Number("4".into()))])
        );
        let items = match get("items") {
            Some(DataValue::Array(items)) => items,
            other => panic!("expected items array, found {other:?}"),
        };
        assert_eq!(items.len(), 2);
        assert_eq!(
            items[1],
            object(vec![("name", DataValue::Text("two".into()))])
        );
    }

    #[test]
    fn toml_rejects_malformed_input() {
        assert!(parse_toml("a = ").unwrap_err().contains("expected a value"));
        assert!(parse_toml("a = 1\na = 2")
            .unwrap_err()
            .contains("duplicate"));
        assert!(parse_toml("[a\nb = 1")
            .unwrap_err()
            .contains("expected `]`"));
        assert!(parse_toml("x = \"unterminated")
            .unwrap_err()
            .contains("unterminated"));
        assert!(parse_toml("x = 01").is_err());
        assert!(parse_toml("x = nope")
            .unwrap_err()
            .contains("invalid value"));
        assert!(parse_toml("x = [1, nope]").is_err());
        assert!(parse_toml("x = { a = 1, a = 2 }")
            .unwrap_err()
            .contains("duplicate"));
    }

    #[test]
    fn toml_formats_and_round_trips() {
        let value = object(vec![
            ("name", DataValue::Text("a \"b\"\nc".into())),
            ("count", DataValue::Number("42".into())),
            ("flag", DataValue::Bool(false)),
            (
                "items",
                DataValue::Array(vec![
                    DataValue::Number("1".into()),
                    DataValue::Number("2".into()),
                ]),
            ),
            (
                "server",
                object(vec![("port", DataValue::Number("8080".into()))]),
            ),
        ]);
        let text = format_toml(&value).unwrap();
        assert!(text.contains("name = \"a \\\"b\\\"\\nc\""));
        assert!(text.contains("count = 42"));
        assert!(text.contains("items = [1, 2]"));
        assert!(text.contains("[server]"));
        let parsed = parse_toml(&text).unwrap();
        assert_eq!(parsed, value);
        assert!(format_toml(&DataValue::Null).is_err());
        assert!(format_toml(&object(vec![("none", DataValue::Null)])).is_err());
    }

    #[test]
    fn xml_parses_document_with_attributes_children_and_entities() {
        let text = r#"<?xml version="1.0"?>
<!-- demo -->
<root id="1" kind='a&amp;b'>
  <item name="first">Hello &lt;world&gt; &#65;&#x42;</item>
  <empty />
  <raw><![CDATA[a < b & c]]></raw>
  <!-- note -->
  mixed <b>bold</b> tail
</root>"#;
        let value = parse_xml(text).unwrap();
        let DataValue::Object(fields) = &value else {
            panic!("expected object");
        };
        assert_eq!(
            fields[0],
            ("tag".to_string(), DataValue::Text("root".into()))
        );
        let attributes = match &fields[1].1 {
            DataValue::Object(items) => items.clone(),
            other => panic!("expected attributes, found {other:?}"),
        };
        assert_eq!(
            attributes,
            vec![
                ("id".to_string(), DataValue::Text("1".into())),
                ("kind".to_string(), DataValue::Text("a&b".into())),
            ]
        );
        let children = match &fields[2].1 {
            DataValue::Array(items) => items.clone(),
            other => panic!("expected children, found {other:?}"),
        };
        assert_eq!(children.len(), 4);
        let first = match &children[0] {
            DataValue::Object(items) => items,
            _ => panic!("expected element"),
        };
        assert_eq!(first[3].1, DataValue::Text("Hello <world> AB".into()));
        assert_eq!(
            match &children[1] {
                DataValue::Object(items) => items[0].1.clone(),
                _ => panic!("expected element"),
            },
            DataValue::Text("empty".into())
        );
        let raw = match &children[2] {
            DataValue::Object(items) => items,
            _ => panic!("expected element"),
        };
        assert_eq!(raw[3].1, DataValue::Text("a < b & c".into()));
        assert_eq!(fields[3].1, DataValue::Text("mixed  tail".into()));
    }

    #[test]
    fn xml_rejects_malformed_input() {
        assert!(parse_xml("").unwrap_err().contains("root element"));
        assert!(parse_xml("<a><b></a>")
            .unwrap_err()
            .contains("does not match"));
        assert!(parse_xml("<a>").unwrap_err().contains("unclosed"));
        assert!(parse_xml("<a x=\"1\" x=\"2\"/>")
            .unwrap_err()
            .contains("duplicate"));
        assert!(parse_xml("<a>&nope;</a>")
            .unwrap_err()
            .contains("unknown entity"));
        assert!(parse_xml("<a>&#xZZ;</a>")
            .unwrap_err()
            .contains("invalid entity"));
        assert!(parse_xml("<a></a> trailing")
            .unwrap_err()
            .contains("unexpected text"));
        assert!(parse_xml("<!-- open")
            .unwrap_err()
            .contains("unterminated comment"));
        assert!(parse_xml("<a><![CDATA[x</a>")
            .unwrap_err()
            .contains("unterminated CDATA"));
        assert!(parse_xml("<1bad/>").is_err());
        assert!(parse_xml("<a x=1/>").unwrap_err().contains("quoted"));
    }

    #[test]
    fn xml_formats_and_round_trips() {
        let tree = object(vec![
            ("tag", DataValue::Text("root".into())),
            (
                "attributes",
                object(vec![("id", DataValue::Text("a\"b&<".into()))]),
            ),
            (
                "children",
                DataValue::Array(vec![
                    object(vec![
                        ("tag", DataValue::Text("item".into())),
                        ("attributes", object(vec![])),
                        ("children", DataValue::Array(vec![])),
                        ("text", DataValue::Text("x < y & z".into())),
                    ]),
                    object(vec![
                        ("tag", DataValue::Text("empty".into())),
                        ("attributes", object(vec![])),
                        ("children", DataValue::Array(vec![])),
                        ("text", DataValue::Text(String::new())),
                    ]),
                ]),
            ),
            ("text", DataValue::Text("lead".into())),
        ]);
        let text = format_xml(&tree).unwrap();
        assert_eq!(
            text,
            "<root id=\"a&quot;b&amp;&lt;\">\n  lead\n  <item>x &lt; y &amp; z</item>\n  <empty/>\n</root>\n"
        );
        assert_eq!(parse_xml(&text).unwrap(), tree);
        assert!(format_xml(&DataValue::Text("x".into())).is_err());
        assert!(format_xml(&object(vec![("tag", DataValue::Text("a b".into()))])).is_err());
    }
}
