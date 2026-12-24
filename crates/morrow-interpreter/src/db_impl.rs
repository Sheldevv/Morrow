//! Persistent JSON document store used by `std.db`.
//!
//! The store is a small embedded document database: named tables hold
//! documents as [`JsonValue`] trees, and every record has an auto-incrementing
//! integer id. The whole store survives as one compact, deterministic JSON
//! document:
//!
//! ```json
//! {"tables":[{"name":"users","next_id":2,"records":[{"id":1,"document":{"name":"Ada"}}]}]}
//! ```
//!
//! Table names are non-empty ASCII identifiers: they start with a letter or
//! `_`, and the remaining characters may be letters, digits, `_` or `-`.

use crate::JsonValue;

/// One stored document with its stable id.
#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    pub id: i64,
    pub document: JsonValue,
}

/// One table: a named ordered list of documents plus the next id to assign.
#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    pub name: String,
    pub next_id: i64,
    pub records: Vec<Record>,
}

/// A complete document store.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Store {
    pub tables: Vec<Table>,
}

impl Store {
    pub fn new() -> Store {
        Store { tables: Vec::new() }
    }

    /// Parse a persisted store. The document must be an object with a
    /// `tables` array. Unknown fields are ignored so newer files can be read
    /// when the extra fields are not needed.
    pub fn from_json(text: &str) -> Result<Store, String> {
        let value = parse_json(text)?;
        let JsonValue::Object(fields) = value else {
            return Err("invalid database: the root must be a JSON object".to_string());
        };
        let Some(tables_value) = object_get(&fields, "tables") else {
            return Err("invalid database: missing `tables` array".to_string());
        };
        let JsonValue::Array(table_values) = tables_value else {
            return Err("invalid database: `tables` must be an array".to_string());
        };
        let mut tables = Vec::new();
        let mut names = std::collections::HashSet::new();
        for table_value in table_values {
            let JsonValue::Object(table_fields) = table_value else {
                return Err("invalid database: each table must be an object".to_string());
            };
            let name = match object_get(table_fields, "name") {
                Some(JsonValue::Text(name)) => name.clone(),
                _ => return Err("invalid database: table `name` must be text".to_string()),
            };
            validate_table_name(&name)?;
            if !names.insert(name.clone()) {
                return Err(format!("invalid database: duplicate table `{name}`"));
            }
            let next_id = match object_get(table_fields, "next_id") {
                Some(value) => parse_i64(value, "next_id")?,
                None => {
                    return Err(format!(
                        "invalid database: table `{name}` is missing `next_id`"
                    ))
                }
            };
            if next_id < 1 {
                return Err(format!(
                    "invalid database: table `{name}` needs `next_id` of at least 1"
                ));
            }
            let records_value = match object_get(table_fields, "records") {
                Some(value) => value,
                None => {
                    return Err(format!(
                        "invalid database: table `{name}` is missing `records`"
                    ))
                }
            };
            let JsonValue::Array(record_values) = records_value else {
                return Err(format!(
                    "invalid database: `records` of table `{name}` must be an array"
                ));
            };
            let mut records = Vec::new();
            let mut ids = std::collections::HashSet::new();
            let mut max_id = 0i64;
            for record_value in record_values {
                let JsonValue::Object(record_fields) = record_value else {
                    return Err(format!(
                        "invalid database: each record of table `{name}` must be an object"
                    ));
                };
                let id = match object_get(record_fields, "id") {
                    Some(value) => parse_i64(value, "id")?,
                    None => {
                        return Err(format!(
                            "invalid database: a record in table `{name}` is missing `id`"
                        ))
                    }
                };
                if id < 1 {
                    return Err(format!(
                        "invalid database: record ids in table `{name}` must be positive"
                    ));
                }
                if !ids.insert(id) {
                    return Err(format!(
                        "invalid database: duplicate record id {id} in table `{name}`"
                    ));
                }
                let Some(document) = object_get(record_fields, "document") else {
                    return Err(format!(
                        "invalid database: record {id} in table `{name}` is missing `document`"
                    ));
                };
                if id > max_id {
                    max_id = id;
                }
                records.push(Record {
                    id,
                    document: document.clone(),
                });
            }
            if next_id <= max_id {
                return Err(format!(
                    "invalid database: `next_id` of table `{name}` must be greater than every record id"
                ));
            }
            tables.push(Table {
                name,
                next_id,
                records,
            });
        }
        Ok(Store { tables })
    }

    /// Serialize the store as compact JSON with a fixed key order.
    pub fn to_json(&self) -> String {
        let mut out = String::from("{\"tables\":[");
        for (index, table) in self.tables.iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            out.push_str("{\"name\":");
            write_json_string(&table.name, &mut out);
            out.push_str(",\"next_id\":");
            out.push_str(&table.next_id.to_string());
            out.push_str(",\"records\":[");
            for (record_index, record) in table.records.iter().enumerate() {
                if record_index > 0 {
                    out.push(',');
                }
                out.push_str("{\"id\":");
                out.push_str(&record.id.to_string());
                out.push_str(",\"document\":");
                write_json(&record.document, &mut out);
                out.push('}');
            }
            out.push_str("]}");
        }
        out.push_str("]}");
        out
    }

    pub fn table(&self, name: &str) -> Option<&Table> {
        self.tables.iter().find(|table| table.name == name)
    }

    fn table_mut(&mut self, name: &str) -> Result<&mut Table, String> {
        self.tables
            .iter_mut()
            .find(|table| table.name == name)
            .ok_or_else(|| format!("no such table `{name}`"))
    }

    pub fn create_table(&mut self, name: &str) -> Result<(), String> {
        validate_table_name(name)?;
        if self.tables.iter().any(|table| table.name == name) {
            return Err(format!("table `{name}` already exists"));
        }
        self.tables.push(Table {
            name: name.to_string(),
            next_id: 1,
            records: Vec::new(),
        });
        Ok(())
    }

    pub fn drop_table(&mut self, name: &str) -> Result<(), String> {
        let Some(index) = self.tables.iter().position(|table| table.name == name) else {
            return Err(format!("no such table `{name}`"));
        };
        self.tables.remove(index);
        Ok(())
    }

    pub fn tables(&self) -> Vec<String> {
        self.tables.iter().map(|table| table.name.clone()).collect()
    }

    pub fn insert(&mut self, table: &str, document: JsonValue) -> Result<i64, String> {
        let table = self.table_mut(table)?;
        let id = table.next_id;
        let next = id
            .checked_add(1)
            .ok_or_else(|| "record id overflow".to_string())?;
        table.next_id = next;
        table.records.push(Record { id, document });
        Ok(id)
    }

    pub fn all(&self, table: &str) -> Result<Vec<JsonValue>, String> {
        let table = self
            .table(table)
            .ok_or_else(|| format!("no such table `{table}`"))?;
        Ok(table
            .records
            .iter()
            .map(|record| record.document.clone())
            .collect())
    }

    pub fn get(&self, table: &str, id: i64) -> Result<Option<JsonValue>, String> {
        let table = self
            .table(table)
            .ok_or_else(|| format!("no such table `{table}`"))?;
        Ok(table
            .records
            .iter()
            .find(|record| record.id == id)
            .map(|record| record.document.clone()))
    }

    pub fn update(&mut self, table: &str, id: i64, document: JsonValue) -> Result<(), String> {
        let table = self.table_mut(table)?;
        let Some(record) = table.records.iter_mut().find(|record| record.id == id) else {
            return Err(format!("no record with id {id} in table `{}`", table.name));
        };
        record.document = document;
        Ok(())
    }

    pub fn delete(&mut self, table: &str, id: i64) -> Result<bool, String> {
        let table = self.table_mut(table)?;
        let Some(index) = table.records.iter().position(|record| record.id == id) else {
            return Ok(false);
        };
        table.records.remove(index);
        Ok(true)
    }

    pub fn count(&self, table: &str) -> Result<i64, String> {
        let table = self
            .table(table)
            .ok_or_else(|| format!("no such table `{table}`"))?;
        Ok(table.records.len() as i64)
    }

    pub fn all_ids(&self, table: &str) -> Result<Vec<i64>, String> {
        let table = self
            .table(table)
            .ok_or_else(|| format!("no such table `{table}`"))?;
        Ok(table.records.iter().map(|record| record.id).collect())
    }
}

fn validate_table_name(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("table name must not be empty".to_string());
    }
    let mut chars = name.chars();
    let first = chars.next().unwrap_or('\0');
    if !(first.is_ascii_alphabetic() || first == '_') {
        return Err(format!(
            "invalid table name `{name}`: start with an ASCII letter or `_`"
        ));
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(format!(
            "invalid table name `{name}`: use only ASCII letters, digits, `_` or `-`"
        ));
    }
    Ok(())
}

fn object_get<'a>(fields: &'a [(String, JsonValue)], key: &str) -> Option<&'a JsonValue> {
    fields
        .iter()
        .rev()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value)
}

fn parse_i64(value: &JsonValue, field: &str) -> Result<i64, String> {
    let JsonValue::Number(text) = value else {
        return Err(format!("invalid database: `{field}` must be an integer"));
    };
    text.parse::<i64>()
        .map_err(|_| format!("invalid database: `{field}` must be a whole integer"))
}

// ---------------------------------------------------------------------------
// JSON writing
// ---------------------------------------------------------------------------

fn write_json(value: &JsonValue, out: &mut String) {
    match value {
        JsonValue::Null => out.push_str("null"),
        JsonValue::Bool(true) => out.push_str("true"),
        JsonValue::Bool(false) => out.push_str("false"),
        JsonValue::Number(number) => out.push_str(number),
        JsonValue::Text(text) => write_json_string(text, out),
        JsonValue::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_json(item, out);
            }
            out.push(']');
        }
        JsonValue::Object(fields) => {
            out.push('{');
            for (index, (key, item)) in fields.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_json_string(key, out);
                out.push(':');
                write_json(item, out);
            }
            out.push('}');
        }
    }
}

fn write_json_string(text: &str, out: &mut String) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch if (ch as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", ch as u32));
            }
            ch => out.push(ch),
        }
    }
    out.push('"');
}

// ---------------------------------------------------------------------------
// JSON parsing
// ---------------------------------------------------------------------------

const MAX_DEPTH: usize = 256;

fn parse_json(text: &str) -> Result<JsonValue, String> {
    JsonParser {
        bytes: text.as_bytes(),
        pos: 0,
        depth: 0,
    }
    .parse_document()
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
    depth: usize,
}

impl<'a> JsonParser<'a> {
    fn parse_document(mut self) -> Result<JsonValue, String> {
        self.skip_ws();
        let value = self.parse_value()?;
        self.skip_ws();
        if self.pos != self.bytes.len() {
            return Err(self.error("unexpected trailing characters"));
        }
        Ok(value)
    }

    fn error(&self, message: &str) -> String {
        format!("invalid JSON at byte {}: {message}", self.pos)
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn bump(&mut self) -> Option<u8> {
        let byte = self.peek()?;
        self.pos += 1;
        Some(byte)
    }

    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.pos += 1;
        }
    }

    fn parse_value(&mut self) -> Result<JsonValue, String> {
        match self.peek() {
            Some(b'{') => self.parse_object(),
            Some(b'[') => self.parse_array(),
            Some(b'"') => self.parse_string().map(JsonValue::Text),
            Some(b't') => {
                self.parse_literal("true")?;
                Ok(JsonValue::Bool(true))
            }
            Some(b'f') => {
                self.parse_literal("false")?;
                Ok(JsonValue::Bool(false))
            }
            Some(b'n') => {
                self.parse_literal("null")?;
                Ok(JsonValue::Null)
            }
            Some(b'-' | b'0'..=b'9') => self.parse_number(),
            Some(_) => Err(self.error("expected a JSON value")),
            None => Err(self.error("unexpected end of input")),
        }
    }

    fn parse_literal(&mut self, literal: &str) -> Result<(), String> {
        if self.bytes[self.pos..].starts_with(literal.as_bytes()) {
            self.pos += literal.len();
            Ok(())
        } else {
            Err(self.error("expected a JSON literal"))
        }
    }

    fn enter(&mut self) -> Result<(), String> {
        if self.depth >= MAX_DEPTH {
            return Err(self.error("JSON nesting is too deep"));
        }
        self.depth += 1;
        Ok(())
    }

    fn parse_object(&mut self) -> Result<JsonValue, String> {
        self.enter()?;
        self.bump(); // {
        let mut fields = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.bump();
            self.depth -= 1;
            return Ok(JsonValue::Object(fields));
        }
        loop {
            self.skip_ws();
            if self.peek() != Some(b'"') {
                return Err(self.error("expected a string key"));
            }
            let key = self.parse_string()?;
            self.skip_ws();
            if self.bump() != Some(b':') {
                return Err(self.error("expected `:` after an object key"));
            }
            self.skip_ws();
            let value = self.parse_value()?;
            fields.push((key, value));
            self.skip_ws();
            match self.bump() {
                Some(b',') => continue,
                Some(b'}') => break,
                Some(_) => return Err(self.error("expected `,` or `}` in an object")),
                None => return Err(self.error("unterminated object")),
            }
        }
        self.depth -= 1;
        Ok(JsonValue::Object(fields))
    }

    fn parse_array(&mut self) -> Result<JsonValue, String> {
        self.enter()?;
        self.bump(); // [
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.bump();
            self.depth -= 1;
            return Ok(JsonValue::Array(items));
        }
        loop {
            self.skip_ws();
            items.push(self.parse_value()?);
            self.skip_ws();
            match self.bump() {
                Some(b',') => continue,
                Some(b']') => break,
                Some(_) => return Err(self.error("expected `,` or `]` in an array")),
                None => return Err(self.error("unterminated array")),
            }
        }
        self.depth -= 1;
        Ok(JsonValue::Array(items))
    }

    fn parse_number(&mut self) -> Result<JsonValue, String> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.bump();
        }
        match self.peek() {
            Some(b'0') => {
                self.bump();
                if matches!(self.peek(), Some(b'0'..=b'9')) {
                    return Err(self.error("a number must not have leading zeros"));
                }
            }
            Some(b'1'..=b'9') => {
                self.bump();
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.bump();
                }
            }
            _ => return Err(self.error("expected digits in a number")),
        }
        if self.peek() == Some(b'.') {
            self.bump();
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(self.error("expected digits after a decimal point"));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.bump();
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.bump();
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.bump();
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(self.error("expected digits in an exponent"));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.bump();
            }
        }
        let lexeme = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| self.error("number is not valid UTF-8"))?;
        Ok(JsonValue::Number(lexeme.to_string()))
    }

    fn parse_string(&mut self) -> Result<String, String> {
        self.bump(); // opening quote
        let mut out: Vec<u8> = Vec::new();
        loop {
            let Some(byte) = self.bump() else {
                return Err(self.error("unterminated string"));
            };
            match byte {
                b'"' => {
                    return String::from_utf8(out)
                        .map_err(|_| self.error("string is not valid UTF-8"));
                }
                b'\\' => {
                    let Some(escape) = self.bump() else {
                        return Err(self.error("unterminated escape sequence"));
                    };
                    match escape {
                        b'"' => out.push(b'"'),
                        b'\\' => out.push(b'\\'),
                        b'/' => out.push(b'/'),
                        b'b' => out.push(0x08),
                        b'f' => out.push(0x0c),
                        b'n' => out.push(b'\n'),
                        b'r' => out.push(b'\r'),
                        b't' => out.push(b'\t'),
                        b'u' => {
                            let high = self.parse_hex4()?;
                            let scalar = if (0xD800..=0xDBFF).contains(&high) {
                                if self.bump() != Some(b'\\') || self.bump() != Some(b'u') {
                                    return Err(
                                        self.error("a high surrogate must be followed by `\\u`")
                                    );
                                }
                                let low = self.parse_hex4()?;
                                if !(0xDC00..=0xDFFF).contains(&low) {
                                    return Err(self.error("invalid low surrogate"));
                                }
                                0x10000 + ((high - 0xD800) << 10) + (low - 0xDC00)
                            } else if (0xDC00..=0xDFFF).contains(&high) {
                                return Err(self.error("unexpected low surrogate"));
                            } else {
                                high
                            };
                            let Some(ch) = char::from_u32(scalar) else {
                                return Err(self.error("escape is not a Unicode scalar value"));
                            };
                            let mut encoded = [0u8; 4];
                            out.extend_from_slice(ch.encode_utf8(&mut encoded).as_bytes());
                        }
                        _ => return Err(self.error("unknown escape sequence")),
                    }
                }
                byte if byte < 0x20 => {
                    return Err(self.error("control character in a string must be escaped"));
                }
                byte => out.push(byte),
            }
        }
    }

    fn parse_hex4(&mut self) -> Result<u32, String> {
        let mut value = 0u32;
        for _ in 0..4 {
            let Some(byte) = self.bump() else {
                return Err(self.error("unterminated `\\u` escape"));
            };
            let digit = match byte {
                b'0'..=b'9' => (byte - b'0') as u32,
                b'a'..=b'f' => (byte - b'a' + 10) as u32,
                b'A'..=b'F' => (byte - b'A' + 10) as u32,
                _ => return Err(self.error("`\\u` needs four hexadecimal digits")),
            };
            value = value * 16 + digit;
        }
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(name: &str, age: i64) -> JsonValue {
        JsonValue::Object(vec![
            ("name".to_string(), JsonValue::Text(name.to_string())),
            ("age".to_string(), JsonValue::Number(age.to_string())),
        ])
    }

    #[test]
    fn crud_and_ids_work() {
        let mut store = Store::new();
        assert!(store.tables().is_empty());
        store.create_table("users").unwrap();
        assert_eq!(store.tables(), vec!["users".to_string()]);
        let first = store.insert("users", doc("Ada", 36)).unwrap();
        let second = store.insert("users", doc("Linus", 55)).unwrap();
        assert_eq!(first, 1);
        assert_eq!(second, 2);
        assert_eq!(store.count("users").unwrap(), 2);
        assert_eq!(store.all_ids("users").unwrap(), vec![1, 2]);
        assert_eq!(
            store.all("users").unwrap(),
            vec![doc("Ada", 36), doc("Linus", 55)]
        );
        assert_eq!(store.get("users", 2).unwrap(), Some(doc("Linus", 55)));
        assert_eq!(store.get("users", 9).unwrap(), None);
        assert_eq!(store.table("users").unwrap().next_id, 3);

        store.update("users", 1, doc("Ada", 37)).unwrap();
        assert_eq!(store.get("users", 1).unwrap(), Some(doc("Ada", 37)));

        assert!(store.delete("users", 2).unwrap());
        assert!(!store.delete("users", 2).unwrap());
        assert_eq!(store.all_ids("users").unwrap(), vec![1]);
        assert_eq!(store.count("users").unwrap(), 1);

        let third = store.insert("users", doc("Grace", 85)).unwrap();
        assert_eq!(third, 3, "ids are not reused after deletion");

        store.drop_table("users").unwrap();
        assert!(store.table("users").is_none());
        assert!(store.insert("users", JsonValue::Null).is_err());
    }

    #[test]
    fn errors_are_clear() {
        let mut store = Store::new();
        assert!(store.create_table("").is_err());
        assert!(store.create_table("bad name").is_err());
        assert!(store.create_table("1abc").is_err());
        assert!(store.create_table("_ok-1").is_ok());
        assert!(store.create_table("_ok-1").is_err());
        assert!(store.drop_table("missing").is_err());
        assert!(store.insert("missing", JsonValue::Null).is_err());
        assert!(store.all("missing").is_err());
        assert!(store.get("missing", 1).is_err());
        assert!(store.update("missing", 1, JsonValue::Null).is_err());
        assert!(store.delete("missing", 1).is_err());
        assert!(store.count("missing").is_err());
        assert!(store.all_ids("missing").is_err());
        store.create_table("t").unwrap();
        let missing = store.update("t", 42, JsonValue::Null).unwrap_err();
        assert!(missing.contains("42"), "{missing}");
        assert!(missing.contains('t'), "{missing}");
    }

    #[test]
    fn persistence_round_trip_and_determinism() {
        let mut store = Store::new();
        store.create_table("users").unwrap();
        store
            .insert(
                "users",
                JsonValue::Object(vec![
                    ("name".to_string(), JsonValue::Text("Ada".to_string())),
                    (
                        "tags".to_string(),
                        JsonValue::Array(vec![
                            JsonValue::Text("math".to_string()),
                            JsonValue::Null,
                            JsonValue::Bool(true),
                            JsonValue::Number("-12.5e2".to_string()),
                        ]),
                    ),
                    (
                        "meta".to_string(),
                        JsonValue::Object(vec![("empty".to_string(), JsonValue::Object(vec![]))]),
                    ),
                ]),
            )
            .unwrap();
        store.insert("users", JsonValue::Array(vec![])).unwrap();
        store.insert("users", doc("Grace", 85)).unwrap();
        store.delete("users", 2).unwrap();
        store.create_table("empty").unwrap();

        let text = store.to_json();
        assert_eq!(text, store.to_json());
        assert!(!text.contains('\n'));
        assert!(text.starts_with("{\"tables\":["));
        let restored = Store::from_json(&text).unwrap();
        assert_eq!(restored, store);
        assert_eq!(restored.to_json(), text);
        store.get("empty", 1).unwrap();

        let other = Store::from_json(
            " { \"tables\" : [ {\"name\": \"t\", \"next_id\": 5, \"records\": [{\"id\": 4, \"document\": 7}], \"extra\": true} ] } ",
        )
        .unwrap();
        assert_eq!(
            other.tables[0].records[0].document,
            JsonValue::Number("7".into())
        );
        assert_eq!(other.table("t").unwrap().next_id, 5);

        let empty = Store::from_json(&Store::new().to_json()).unwrap();
        assert_eq!(empty, Store::new());
    }

    #[test]
    fn strings_are_escaped_and_unescaped() {
        let tricky = "quote \" slash \\ newline \n tab \t control \u{1} unicode é 😀";
        let mut store = Store::new();
        store.create_table("t").unwrap();
        store
            .insert(
                "t",
                JsonValue::Object(vec![(
                    "k\"ey".to_string(),
                    JsonValue::Text(tricky.to_string()),
                )]),
            )
            .unwrap();
        let text = store.to_json();
        assert!(text.contains("\\\""));
        assert!(text.contains("\\\\"));
        assert!(text.contains("\\n"));
        assert!(text.contains("\\t"));
        assert!(text.contains("\\u0001"));
        let restored = Store::from_json(&text).unwrap();
        assert_eq!(
            restored.get("t", 1).unwrap(),
            Some(JsonValue::Object(vec![(
                "k\"ey".to_string(),
                JsonValue::Text(tricky.to_string())
            )]))
        );

        let parsed = parse_json(r#""\u00e9\uD83D\uDE00\/\b\f\r""#).unwrap();
        assert_eq!(parsed, JsonValue::Text("é😀/\u{08}\u{0c}\r".to_string()));
    }

    #[test]
    fn invalid_json_is_rejected() {
        for bad in [
            "",
            "   ",
            "{",
            "[]",
            "null",
            "{\"tables\":{}}",
            "{}",
            "{\"tables\":[]} trailing",
            "{\"tables\":[{\"name\":\"t\",\"next_id\":1,\"records\":[]},]}",
            "{\"tables\":[{\"name\":\"\",\"next_id\":1,\"records\":[]}]}",
            "{\"tables\":[{\"name\":\"t\",\"next_id\":0,\"records\":[]}]}",
            "{\"tables\":[{\"name\":\"t\",\"next_id\":1.5,\"records\":[]}]}",
            "{\"tables\":[{\"name\":\"t\",\"next_id\":1,\"records\":[{\"id\":1,\"document\":1}]}]}",
            "{\"tables\":[{\"name\":\"t\",\"next_id\":3,\"records\":[{\"id\":2,\"document\":1},{\"id\":2,\"document\":2}]}]}",
            "{\"tables\":[{\"name\":\"t\",\"next_id\":1,\"records\":[{\"id\":0,\"document\":1}]}]}",
            "{\"tables\":[{\"name\":\"t\",\"next_id\":1,\"records\":[{\"id\":1}]}]}",
            "{\"tables\":[{\"name\":\"t\",\"next_id\":2,\"records\":[{\"id\":1,\"document\":1}]},{\"name\":\"t\",\"next_id\":1,\"records\":[]}]}",
            "\"\\x\"",
            "\"\\u12\"",
            "\"\\uD800\"",
            "\"\\uDC00\"",
            "\"\\uD800\\u0041\"",
            "\"line\nbreak\"",
            "01",
            "1.",
            "1e",
            "-",
            "tru",
            "{1: 2}",
            "{\"a\" 1}",
            "[1 2]",
        ] {
            let result = Store::from_json(bad);
            assert!(result.is_err(), "expected error for {bad:?}");
        }
        let inner = parse_json("{\"bad\": tru}").unwrap_err();
        assert!(inner.contains("invalid JSON"), "{inner}");
    }
}
