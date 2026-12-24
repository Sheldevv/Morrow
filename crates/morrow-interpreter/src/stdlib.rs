//! Runtime implementation for the expanded standard library: core combinators,
//! text processing and encodings, collection algorithms, lazy iterators and
//! pure namespace functions. Host-facing modules live in `stdlib_sys.rs`.

use super::*;
use crate::regex_engine::{Regex as CompiledRegex, RegexMatch};
use std::cmp::Ordering;
use std::collections::VecDeque;

// ---------------------------------------------------------------------------
// Lazy iterators
// ---------------------------------------------------------------------------

/// A lazy iterator pipeline. The source is either a snapshot of values or a
/// bounded integer range. Adapters are stages evaluated on demand, one element
/// at a time, so intermediate lists are never built.
#[derive(Clone, Debug)]
pub(crate) struct IterValue {
    source: IterSource,
    stages: Vec<IterStage>,
    peeked: Option<Value>,
}

#[derive(Clone, Debug)]
enum IterSource {
    Values {
        items: Vec<Value>,
        index: usize,
    },
    Range {
        current: i64,
        end: i64,
        inclusive: bool,
        done: bool,
    },
}

#[derive(Clone, Debug)]
enum IterStage {
    Map(Value),
    Filter(Value),
    Take {
        remaining: i64,
    },
    Skip {
        remaining: i64,
    },
    TakeWhile {
        function: Value,
        finished: bool,
    },
    DropWhile {
        function: Value,
        dropping: bool,
    },
    Enumerate {
        next_index: i64,
    },
    Chain {
        second: Box<IterValue>,
        use_second: bool,
    },
    Zip {
        other: Box<IterValue>,
    },
    FlatMap {
        function: Value,
        pending: VecDeque<Value>,
    },
}

impl IterValue {
    pub(crate) fn from_values(items: Vec<Value>) -> IterValue {
        IterValue {
            source: IterSource::Values { items, index: 0 },
            stages: Vec::new(),
            peeked: None,
        }
    }

    pub(crate) fn from_range(start: i64, end: i64, inclusive: bool) -> IterValue {
        IterValue {
            source: IterSource::Range {
                current: start,
                end,
                inclusive,
                done: false,
            },
            stages: Vec::new(),
            peeked: None,
        }
    }

    fn with_stage(&self, stage: IterStage) -> IterValue {
        let mut next = self.clone();
        next.peeked = None;
        next.stages.push(stage);
        next
    }
}

fn pull_source(source: &mut IterSource) -> Option<Value> {
    match source {
        IterSource::Values { items, index } => {
            if *index >= items.len() {
                None
            } else {
                let value = items[*index].clone();
                *index += 1;
                Some(value)
            }
        }
        IterSource::Range {
            current,
            end,
            inclusive,
            done,
        } => {
            if *done {
                return None;
            }
            let in_range = if *inclusive {
                *current <= *end
            } else {
                *current < *end
            };
            if !in_range {
                *done = true;
                return None;
            }
            let value = *current;
            if *current == i64::MAX {
                *done = true;
            } else {
                *current += 1;
            }
            Some(Value::Int(value))
        }
    }
}

fn iter_next_value(
    interp: &mut Interpreter,
    iter: &mut IterValue,
    span: Span,
) -> Result<Option<Value>, Signal> {
    if let Some(value) = iter.peeked.take() {
        return Ok(Some(value));
    }
    pull_with(interp, &mut iter.source, &mut iter.stages, span)
}

fn pull_with(
    interp: &mut Interpreter,
    source: &mut IterSource,
    stages: &mut [IterStage],
    span: Span,
) -> Result<Option<Value>, Signal> {
    let Some((last, earlier)) = stages.split_last_mut() else {
        return Ok(pull_source(source));
    };
    match last {
        IterStage::Map(function) => {
            let Some(item) = pull_with(interp, source, earlier, span)? else {
                return Ok(None);
            };
            Ok(Some(interp.call_value(
                function.clone(),
                vec![item],
                span,
            )?))
        }
        IterStage::Filter(function) => loop {
            let Some(item) = pull_with(interp, source, earlier, span)? else {
                return Ok(None);
            };
            match interp.call_value(function.clone(), vec![item.clone()], span)? {
                Value::Bool(true) => return Ok(Some(item)),
                Value::Bool(false) => {}
                other => {
                    return Err(Signal::Panic(format!(
                        "Iterator.filter predicate must return Bool, found {}",
                        display_value(&other)
                    )))
                }
            }
        },
        IterStage::Take { remaining } => {
            if *remaining <= 0 {
                return Ok(None);
            }
            let Some(item) = pull_with(interp, source, earlier, span)? else {
                return Ok(None);
            };
            *remaining -= 1;
            Ok(Some(item))
        }
        IterStage::Skip { remaining } => {
            while *remaining > 0 {
                if pull_with(interp, source, earlier, span)?.is_none() {
                    *remaining = 0;
                    return Ok(None);
                }
                *remaining -= 1;
            }
            pull_with(interp, source, earlier, span)
        }
        IterStage::TakeWhile { function, finished } => {
            if *finished {
                return Ok(None);
            }
            let Some(item) = pull_with(interp, source, earlier, span)? else {
                *finished = true;
                return Ok(None);
            };
            match interp.call_value(function.clone(), vec![item.clone()], span)? {
                Value::Bool(true) => Ok(Some(item)),
                Value::Bool(false) => {
                    *finished = true;
                    Ok(None)
                }
                other => Err(Signal::Panic(format!(
                    "Iterator.takeWhile predicate must return Bool, found {}",
                    display_value(&other)
                ))),
            }
        }
        IterStage::DropWhile { function, dropping } => loop {
            let Some(item) = pull_with(interp, source, earlier, span)? else {
                return Ok(None);
            };
            if *dropping {
                match interp.call_value(function.clone(), vec![item.clone()], span)? {
                    Value::Bool(true) => continue,
                    Value::Bool(false) => {
                        *dropping = false;
                        return Ok(Some(item));
                    }
                    other => {
                        return Err(Signal::Panic(format!(
                            "Iterator.dropWhile predicate must return Bool, found {}",
                            display_value(&other)
                        )))
                    }
                }
            }
            return Ok(Some(item));
        },
        IterStage::Enumerate { next_index } => {
            let Some(item) = pull_with(interp, source, earlier, span)? else {
                return Ok(None);
            };
            let index = *next_index;
            *next_index = next_index.saturating_add(1);
            Ok(Some(Value::Tuple(vec![Value::Int(index), item])))
        }
        IterStage::Chain { second, use_second } => {
            if !*use_second {
                if let Some(item) = pull_with(interp, source, earlier, span)? {
                    return Ok(Some(item));
                }
                *use_second = true;
            }
            iter_next_value(interp, second, span)
        }
        IterStage::Zip { other } => {
            let Some(left) = pull_with(interp, source, earlier, span)? else {
                return Ok(None);
            };
            let Some(right) = iter_next_value(interp, other, span)? else {
                return Ok(None);
            };
            Ok(Some(Value::Tuple(vec![left, right])))
        }
        IterStage::FlatMap { function, pending } => loop {
            if let Some(item) = pending.pop_front() {
                return Ok(Some(item));
            }
            let Some(item) = pull_with(interp, source, earlier, span)? else {
                return Ok(None);
            };
            match interp.call_value(function.clone(), vec![item], span)? {
                Value::List(items) | Value::Array(items) => pending.extend(items),
                other => {
                    return Err(Signal::Panic(format!(
                        "Iterator.flatMap function must return List, found {}",
                        display_value(&other)
                    )))
                }
            }
        },
    }
}

/// Pull one value from a runtime iterator value. Used by `Iterator.next` and
/// by `for` loops over iterators.
pub(crate) fn iter_next(
    interp: &mut Interpreter,
    value: &mut Value,
    span: Span,
) -> Result<Option<Value>, Signal> {
    let Value::Iterator(iter) = value else {
        return Err(Signal::Panic(format!(
            "{} is not an iterator",
            display_value(value)
        )));
    };
    iter_next_value(interp, iter, span)
}

fn source_values(value: &Value) -> Result<Vec<Value>, Signal> {
    match value {
        Value::List(items) | Value::Array(items) => Ok(items.clone()),
        Value::Tuple(items) => Ok(items.clone()),
        other => Err(Signal::Panic(format!(
            "expected a collection of values, found {}",
            display_value(other)
        ))),
    }
}

fn iterator_from_value(value: &Value) -> Result<IterValue, Signal> {
    match value {
        Value::Iterator(iter) => Ok((**iter).clone()),
        Value::List(items) | Value::Array(items) => Ok(IterValue::from_values(items.clone())),
        Value::Set(items) | Value::Stack(items) => Ok(IterValue::from_values(items.clone())),
        Value::Queue(items) | Value::Deque(items) => {
            Ok(IterValue::from_values(items.iter().cloned().collect()))
        }
        Value::Text(text) => Ok(IterValue::from_values(
            text.chars().map(Value::Char).collect(),
        )),
        Value::Map(entries) => Ok(IterValue::from_values(
            entries
                .iter()
                .map(|(key, value)| Value::Tuple(vec![key.clone(), value.clone()]))
                .collect(),
        )),
        Value::Range {
            start,
            end,
            inclusive,
        } => Ok(IterValue::from_range(*start, *end, *inclusive)),
        other => Err(Signal::Panic(format!(
            "{} is not iterable",
            display_value(other)
        ))),
    }
}

pub(crate) fn iterator_item_list(
    iter: &mut IterValue,
    interp: &mut Interpreter,
    span: Span,
) -> Result<Vec<Value>, Signal> {
    let mut items = Vec::new();
    while let Some(item) = iter_next_value(interp, iter, span)? {
        items.push(item);
        if items.len() > 10_000_000 {
            return Err(Signal::Panic(
                "iterator collected more than 10,000,000 elements".into(),
            ));
        }
    }
    Ok(items)
}

// ---------------------------------------------------------------------------
// Shared helpers
// ---------------------------------------------------------------------------

fn text_arg(name: &str, values: &[Value], index: usize) -> Result<String, Signal> {
    match values.get(index) {
        Some(Value::Text(text)) => Ok(text.clone()),
        Some(other) => Err(Signal::Panic(format!(
            "{name} needs Text at argument {}, found {}",
            index + 1,
            display_value(other)
        ))),
        None => Err(Signal::Panic(format!(
            "{name} needs a Text argument at position {}",
            index + 1
        ))),
    }
}

fn byte_list(name: &str, values: &[Value], index: usize) -> Result<Vec<u8>, Result<Value, String>> {
    let items = match values.get(index) {
        Some(Value::List(items)) | Some(Value::Array(items)) => items,
        _ => {
            return Err(Err(format!(
                "{name} needs a list of byte values as argument {}",
                index + 1
            )))
        }
    };
    let mut bytes = Vec::with_capacity(items.len());
    for (position, item) in items.iter().enumerate() {
        match item {
            Value::Int(value) => match u8::try_from(*value) {
                Ok(byte) => bytes.push(byte),
                Err(_) => {
                    return Err(Ok(err_value(parse_error(format!(
                        "byte value {value} out of range at index {position}"
                    )))))
                }
            },
            other => {
                return Err(Err(format!(
                    "{name} needs Int byte values, found {} at index {position}",
                    display_value(other)
                )))
            }
        }
    }
    Ok(bytes)
}

fn call_list_callback(
    interp: &mut Interpreter,
    function: &Value,
    args: Vec<Value>,
    span: Span,
) -> Result<Value, Signal> {
    interp.call_value(function.clone(), args, span)
}

fn call_bool(
    interp: &mut Interpreter,
    function: &Value,
    args: Vec<Value>,
    label: &str,
    span: Span,
) -> Result<bool, Signal> {
    match interp.call_value(function.clone(), args, span)? {
        Value::Bool(value) => Ok(value),
        other => Err(Signal::Panic(format!(
            "{label} predicate must return Bool, found {}",
            display_value(&other)
        ))),
    }
}

fn require_args(name: &str, values: &[Value], expected: usize) -> Result<(), Signal> {
    if values.len() != expected {
        return Err(Signal::Panic(format!(
            "{name} needs {expected} argument(s), found {}",
            values.len()
        )));
    }
    Ok(())
}

fn compare_option(first: Option<&Value>, second: &Value) -> Ordering {
    match first {
        Some(first) => compare_values(first, second),
        None => Ordering::Less,
    }
}

fn list_min(
    interp: &mut Interpreter,
    items: &[Value],
    by: Option<&Value>,
    span: Span,
) -> Result<Value, Signal> {
    let mut best: Option<(Value, Value)> = None;
    for item in items {
        let key = match by {
            Some(function) => call_list_callback(interp, function, vec![item.clone()], span)?,
            None => item.clone(),
        };
        let replace = match &best {
            None => true,
            Some((_, best_key)) => compare_values(&key, best_key) == Ordering::Less,
        };
        if replace {
            best = Some((item.clone(), key));
        }
    }
    Ok(match best {
        Some((item, _)) => some_value(item),
        None => none_value(),
    })
}

fn list_max(
    interp: &mut Interpreter,
    items: &[Value],
    by: Option<&Value>,
    span: Span,
) -> Result<Value, Signal> {
    let mut best: Option<(Value, Value)> = None;
    for item in items {
        let key = match by {
            Some(function) => call_list_callback(interp, function, vec![item.clone()], span)?,
            None => item.clone(),
        };
        let replace = match &best {
            None => true,
            Some((_, best_key)) => compare_values(&key, best_key) == Ordering::Greater,
        };
        if replace {
            best = Some((item.clone(), key));
        }
    }
    Ok(match best {
        Some((item, _)) => some_value(item),
        None => none_value(),
    })
}

fn sort_values(items: &mut [Value], descending: bool) {
    if descending {
        items.sort_by(|a, b| compare_values(b, a));
    } else {
        items.sort_by(compare_values);
    }
}

fn partition_values(
    interp: &mut Interpreter,
    items: &[Value],
    function: &Value,
    span: Span,
) -> Result<(Vec<Value>, Vec<Value>), Signal> {
    let mut left = Vec::new();
    let mut right = Vec::new();
    for item in items {
        if call_bool(interp, function, vec![item.clone()], "List.partition", span)? {
            left.push(item.clone());
        } else {
            right.push(item.clone());
        }
    }
    Ok((left, right))
}

fn group_values(
    interp: &mut Interpreter,
    items: &[Value],
    function: &Value,
    span: Span,
) -> Result<Vec<(Value, Value)>, Signal> {
    let mut groups: Vec<(Value, Value)> = Vec::new();
    for item in items {
        let key = call_list_callback(interp, function, vec![item.clone()], span)?;
        if let Some((_, Value::List(values))) = groups
            .iter_mut()
            .find(|(existing, _)| values_equal(existing, &key))
        {
            values.push(item.clone());
        } else {
            groups.push((key, Value::List(vec![item.clone()])));
        }
    }
    Ok(groups)
}

fn binary_search_values(items: &[Value], needle: &Value) -> Option<usize> {
    let mut low = 0usize;
    let mut high = items.len();
    while low < high {
        let middle = low + (high - low) / 2;
        match compare_values(&items[middle], needle) {
            Ordering::Less => low = middle + 1,
            Ordering::Greater => high = middle,
            Ordering::Equal => return Some(middle),
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Pure `std.text` additions
// ---------------------------------------------------------------------------

fn hex_of(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((bytes.len() + 2) / 3 * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let value = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((value >> 18) & 63) as usize] as char);
        out.push(TABLE[((value >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((value >> 6) & 63) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(value & 63) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

fn url_encode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*byte as char)
            }
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

fn url_decode(text: &str) -> Result<String, String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let Some(high) = bytes.get(index + 1).and_then(|byte| hex_value(*byte)) else {
                return Err(format!("invalid percent escape at byte {index}"));
            };
            let Some(low) = bytes.get(index + 2).and_then(|byte| hex_value(*byte)) else {
                return Err(format!("invalid percent escape at byte {index}"));
            };
            out.push((high << 4) | low);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(out).map_err(|_| "percent-decoded data is not valid UTF-8".to_string())
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn encode_utf16_bytes(text: &str) -> Vec<u8> {
    let mut out = vec![0xFF, 0xFE];
    for unit in text.encode_utf16() {
        out.push((unit & 0xFF) as u8);
        out.push((unit >> 8) as u8);
    }
    out
}

fn decode_utf16_bytes(bytes: &[u8]) -> Result<String, String> {
    if bytes.len() < 2 {
        return Err("UTF-16 data needs a byte-order mark".into());
    }
    let big_endian = match (bytes[0], bytes[1]) {
        (0xFF, 0xFE) => false,
        (0xFE, 0xFF) => true,
        _ => return Err("UTF-16 data needs a byte-order mark".into()),
    };
    let payload = &bytes[2..];
    if payload.len() % 2 != 0 {
        return Err("UTF-16 data has an odd number of bytes".into());
    }
    let mut units = Vec::with_capacity(payload.len() / 2);
    for pair in payload.chunks(2) {
        let unit = if big_endian {
            ((pair[0] as u16) << 8) | pair[1] as u16
        } else {
            ((pair[1] as u16) << 8) | pair[0] as u16
        };
        units.push(unit);
    }
    String::from_utf16(&units).map_err(|_| "UTF-16 data contains an unpaired surrogate".to_string())
}

fn regex_match_result(text: &str, pattern: &str) -> Result<RegexMatch, ()> {
    CompiledRegex::new(pattern)
        .ok()
        .and_then(|regex| regex.find(text))
        .ok_or(())
}

/// New pure `std.text` namespace functions.
pub(crate) fn eval_text(name: &str, values: &[Value]) -> Option<Eval> {
    let result = match name {
        "encodeUrl" => {
            let text = match text_arg("std.text.encodeUrl", values, 0) {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(Value::Text(url_encode(&text)))
        }
        "decodeUrl" => {
            let text = match text_arg("std.text.decodeUrl", values, 0) {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(match url_decode(&text) {
                Ok(decoded) => ok_value(Value::Text(decoded)),
                Err(message) => err_value(parse_error(message)),
            })
        }
        "encodeUtf16" => {
            let text = match text_arg("std.text.encodeUtf16", values, 0) {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(Value::List(
                encode_utf16_bytes(&text)
                    .into_iter()
                    .map(|byte| Value::Int(byte as i64))
                    .collect(),
            ))
        }
        "decodeUtf16" => {
            let bytes = match byte_list("std.text.decodeUtf16", values, 0) {
                Ok(bytes) => bytes,
                Err(Ok(value)) => return Some(Ok(value)),
                Err(Err(message)) => return Some(Err(Signal::Panic(message))),
            };
            Ok(match decode_utf16_bytes(&bytes) {
                Ok(text) => ok_value(Value::Text(text)),
                Err(message) => err_value(parse_error(message)),
            })
        }
        "encodeHexBytes" => {
            let bytes = match byte_list("std.text.encodeHexBytes", values, 0) {
                Ok(bytes) => bytes,
                Err(Ok(value)) => return Some(Ok(value)),
                Err(Err(message)) => return Some(Err(Signal::Panic(message))),
            };
            Ok(ok_value(Value::Text(hex_of(&bytes))))
        }
        "decodeHexBytes" => {
            let text = match text_arg("std.text.decodeHexBytes", values, 0) {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(match decode_hex(&text) {
                Ok(bytes) => ok_value(Value::List(
                    bytes.iter().map(|byte| Value::Int(*byte as i64)).collect(),
                )),
                Err(message) => err_value(parse_error(message)),
            })
        }
        "encodeBase64Bytes" => {
            let bytes = match byte_list("std.text.encodeBase64Bytes", values, 0) {
                Ok(bytes) => bytes,
                Err(Ok(value)) => return Some(Ok(value)),
                Err(Err(message)) => return Some(Err(Signal::Panic(message))),
            };
            Ok(ok_value(Value::Text(base64_encode(&bytes))))
        }
        "decodeBase64Bytes" => {
            let text = match text_arg("std.text.decodeBase64Bytes", values, 0) {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(match decode_base64(&text) {
                Ok(bytes) => ok_value(Value::List(
                    bytes.iter().map(|byte| Value::Int(*byte as i64)).collect(),
                )),
                Err(message) => err_value(parse_error(message)),
            })
        }
        "regexIsValid" => {
            let pattern = match text_arg("std.text.regexIsValid", values, 0) {
                Ok(pattern) => pattern,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(Value::Bool(CompiledRegex::new(&pattern).is_ok()))
        }
        "regexMatch" => {
            let text = match text_arg("std.text.regexMatch", values, 0) {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            let pattern = match text_arg("std.text.regexMatch", values, 1) {
                Ok(pattern) => pattern,
                Err(signal) => return Some(Err(signal)),
            };
            match CompiledRegex::new(&pattern) {
                Ok(regex) => Ok(ok_value(Value::Bool(regex.is_match(&text)))),
                Err(message) => Ok(err_value(parse_error(message))),
            }
        }
        "regexFind" | "regexFindIndex" => {
            let text = match text_arg("std.text.regexFind", values, 0) {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            let pattern = match text_arg("std.text.regexFind", values, 1) {
                Ok(pattern) => pattern,
                Err(signal) => return Some(Err(signal)),
            };
            match CompiledRegex::new(&pattern) {
                Ok(regex) => Ok(ok_value(match regex.find(&text) {
                    Some(found) if name == "regexFind" => some_value(Value::Text(found.text)),
                    Some(found) => some_value(Value::Int(found.start as i64)),
                    None => none_value(),
                })),
                Err(message) => Ok(err_value(parse_error(message))),
            }
        }
        "regexFindAll" => {
            let text = match text_arg("std.text.regexFindAll", values, 0) {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            let pattern = match text_arg("std.text.regexFindAll", values, 1) {
                Ok(pattern) => pattern,
                Err(signal) => return Some(Err(signal)),
            };
            match CompiledRegex::new(&pattern) {
                Ok(regex) => Ok(ok_value(Value::List(
                    regex
                        .find_all(&text)
                        .into_iter()
                        .map(|found| Value::Text(found.text))
                        .collect(),
                ))),
                Err(message) => Ok(err_value(parse_error(message))),
            }
        }
        "regexReplace" => {
            let text = match text_arg("std.text.regexReplace", values, 0) {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            let pattern = match text_arg("std.text.regexReplace", values, 1) {
                Ok(pattern) => pattern,
                Err(signal) => return Some(Err(signal)),
            };
            let replacement = match text_arg("std.text.regexReplace", values, 2) {
                Ok(replacement) => replacement,
                Err(signal) => return Some(Err(signal)),
            };
            match CompiledRegex::new(&pattern) {
                Ok(regex) => Ok(ok_value(Value::Text(
                    regex.replace_all(&text, &replacement),
                ))),
                Err(message) => Ok(err_value(parse_error(message))),
            }
        }
        "regexSplit" => {
            let text = match text_arg("std.text.regexSplit", values, 0) {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            let pattern = match text_arg("std.text.regexSplit", values, 1) {
                Ok(pattern) => pattern,
                Err(signal) => return Some(Err(signal)),
            };
            match CompiledRegex::new(&pattern) {
                Ok(regex) => Ok(ok_value(Value::List(
                    regex.split(&text).into_iter().map(Value::Text).collect(),
                ))),
                Err(message) => Ok(err_value(parse_error(message))),
            }
        }
        _ => return None,
    };
    Some(result)
}

// ---------------------------------------------------------------------------
// New `std.math` functions
// ---------------------------------------------------------------------------

pub(crate) fn eval_math(interp: &mut Interpreter, name: &str, values: &[Value]) -> Option<Eval> {
    let float = |index: usize, name: &str| -> Result<f64, Signal> {
        match values.get(index) {
            Some(Value::Float(value)) => Ok(*value),
            _ => Err(Signal::Panic(format!(
                "std.math.{name} needs a Float argument at position {}",
                index + 1
            ))),
        }
    };
    let result = match name {
        "log" => {
            let value = match float(0, name) {
                Ok(value) => value,
                Err(signal) => return Some(Err(signal)),
            };
            let base = match float(1, name) {
                Ok(value) => value,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(Value::Float(value.ln() / base.ln()))
        }
        "fract" => {
            let value = match float(0, name) {
                Ok(value) => value,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(Value::Float(value - value.trunc()))
        }
        "wrap" => {
            let value = match float(0, name) {
                Ok(value) => value,
                Err(signal) => return Some(Err(signal)),
            };
            let min = match float(1, name) {
                Ok(value) => value,
                Err(signal) => return Some(Err(signal)),
            };
            let max = match float(2, name) {
                Ok(value) => value,
                Err(signal) => return Some(Err(signal)),
            };
            if max <= min {
                return Some(Err(Signal::Panic(
                    "std.math.wrap needs max greater than min".into(),
                )));
            }
            let range = max - min;
            Ok(Value::Float((value - min).rem_euclid(range) + min))
        }
        "roundTo" => {
            let value = match float(0, name) {
                Ok(value) => value,
                Err(signal) => return Some(Err(signal)),
            };
            let digits = match values.get(1) {
                Some(Value::Int(digits)) => *digits,
                _ => {
                    return Some(Err(Signal::Panic(
                        "std.math.roundTo needs an Int digit count".into(),
                    )))
                }
            };
            if !(-15..=15).contains(&digits) {
                return Some(Err(Signal::Panic(
                    "std.math.roundTo needs between -15 and 15 digits".into(),
                )));
            }
            let factor = 10f64.powi(digits as i32);
            Ok(Value::Float((value * factor).round() / factor))
        }
        "approxEqual" => {
            let a = match float(0, name) {
                Ok(value) => value,
                Err(signal) => return Some(Err(signal)),
            };
            let b = match float(1, name) {
                Ok(value) => value,
                Err(signal) => return Some(Err(signal)),
            };
            let epsilon = match float(2, name) {
                Ok(value) => value,
                Err(signal) => return Some(Err(signal)),
            };
            if epsilon < 0.0 {
                return Some(Err(Signal::Panic(
                    "std.math.approxEqual needs a non-negative epsilon".into(),
                )));
            }
            Ok(Value::Bool((a - b).abs() <= epsilon))
        }
        "moveTowards" => {
            let current = match float(0, name) {
                Ok(value) => value,
                Err(signal) => return Some(Err(signal)),
            };
            let target = match float(1, name) {
                Ok(value) => value,
                Err(signal) => return Some(Err(signal)),
            };
            let max_delta = match float(2, name) {
                Ok(value) => value,
                Err(signal) => return Some(Err(signal)),
            };
            if max_delta < 0.0 {
                return Some(Err(Signal::Panic(
                    "std.math.moveTowards needs a non-negative limit".into(),
                )));
            }
            let delta = target - current;
            Ok(Value::Float(if delta.abs() <= max_delta {
                target
            } else if delta > 0.0 {
                current + max_delta
            } else {
                current - max_delta
            }))
        }
        "shuffle" => {
            let items = match values.first() {
                Some(Value::List(items)) | Some(Value::Array(items)) => items.clone(),
                _ => {
                    return Some(Err(Signal::Panic(
                        "std.math.shuffle needs a List or array".into(),
                    )))
                }
            };
            let mut items = items;
            for index in (1..items.len()).rev() {
                let choice = interp.math_rng.random_int(0, index as i64).unwrap_or(0) as usize;
                items.swap(index, choice);
            }
            Ok(Value::List(items))
        }
        "randomChoice" => {
            let items = match values.first() {
                Some(Value::List(items)) | Some(Value::Array(items)) => items.clone(),
                _ => {
                    return Some(Err(Signal::Panic(
                        "std.math.randomChoice needs a List or array".into(),
                    )))
                }
            };
            if items.is_empty() {
                Ok(none_value())
            } else {
                let index = interp
                    .math_rng
                    .random_int(0, items.len() as i64 - 1)
                    .unwrap_or(0) as usize;
                Ok(some_value(items[index].clone()))
            }
        }
        _ => return None,
    };
    Some(result)
}

// ---------------------------------------------------------------------------
// Core and collection namespace functions
// ---------------------------------------------------------------------------

fn namespace_core(
    interp: &mut Interpreter,
    name: &str,
    values: &[Value],
    span: Span,
) -> Option<Eval> {
    let result = match name {
        "toText" => {
            if let Err(signal) = require_args("std.core.toText", values, 1) {
                return Some(Err(signal));
            }
            Ok(Value::Text(display_value(&values[0])))
        }
        "typeName" => {
            if let Err(signal) = require_args("std.core.typeName", values, 1) {
                return Some(Err(signal));
            }
            Ok(Value::Text(value_type_name(&values[0])))
        }
        "identity" => {
            if let Err(signal) = require_args("std.core.identity", values, 1) {
                return Some(Err(signal));
            }
            Ok(values[0].clone())
        }
        "compare" => {
            if let Err(signal) = require_args("std.core.compare", values, 2) {
                return Some(Err(signal));
            }
            let ordering = compare_values(&values[0], &values[1]);
            Ok(Value::Int(match ordering {
                Ordering::Less => -1,
                Ordering::Equal => 0,
                Ordering::Greater => 1,
            }))
        }
        _ => return None,
    };
    let _ = (interp, span);
    Some(result)
}

fn namespace_collections(
    interp: &mut Interpreter,
    name: &str,
    values: &[Value],
    span: Span,
) -> Option<Eval> {
    let result = match name {
        "zip" => {
            let first = match values.first().map(source_values) {
                Some(Ok(items)) => items,
                Some(Err(signal)) => return Some(Err(signal)),
                None => {
                    return Some(Err(Signal::Panic(
                        "std.collections.zip needs two lists".into(),
                    )))
                }
            };
            let second = match values.get(1).map(source_values) {
                Some(Ok(items)) => items,
                Some(Err(signal)) => return Some(Err(signal)),
                None => {
                    return Some(Err(Signal::Panic(
                        "std.collections.zip needs two lists".into(),
                    )))
                }
            };
            Ok(Value::List(
                first
                    .into_iter()
                    .zip(second)
                    .map(|(a, b)| Value::Tuple(vec![a, b]))
                    .collect(),
            ))
        }
        "enumerate" => {
            let items = match values.first().map(source_values) {
                Some(Ok(items)) => items,
                Some(Err(signal)) => return Some(Err(signal)),
                None => {
                    return Some(Err(Signal::Panic(
                        "std.collections.enumerate needs a list".into(),
                    )))
                }
            };
            Ok(Value::List(
                items
                    .into_iter()
                    .enumerate()
                    .map(|(index, item)| Value::Tuple(vec![Value::Int(index as i64), item]))
                    .collect(),
            ))
        }
        "flatten" => {
            let items = match values.first().map(source_values) {
                Some(Ok(items)) => items,
                Some(Err(signal)) => return Some(Err(signal)),
                None => {
                    return Some(Err(Signal::Panic(
                        "std.collections.flatten needs a list of lists".into(),
                    )))
                }
            };
            let mut out = Vec::new();
            for item in items {
                match item {
                    Value::List(inner) | Value::Array(inner) => out.extend(inner),
                    other => {
                        return Some(Err(Signal::Panic(format!(
                            "std.collections.flatten needs lists, found {}",
                            display_value(&other)
                        ))))
                    }
                }
            }
            Ok(Value::List(out))
        }
        "unique" => {
            let items = match values.first().map(source_values) {
                Some(Ok(items)) => items,
                Some(Err(signal)) => return Some(Err(signal)),
                None => {
                    return Some(Err(Signal::Panic(
                        "std.collections.unique needs a list".into(),
                    )))
                }
            };
            let mut out: Vec<Value> = Vec::new();
            for item in items {
                if !out.iter().any(|existing| values_equal(existing, &item)) {
                    out.push(item);
                }
            }
            Ok(Value::List(out))
        }
        "groupBy" => {
            let items = match values.first().map(source_values) {
                Some(Ok(items)) => items,
                Some(Err(signal)) => return Some(Err(signal)),
                None => {
                    return Some(Err(Signal::Panic(
                        "std.collections.groupBy needs a list and a function".into(),
                    )))
                }
            };
            let Some(function) = values.get(1) else {
                return Some(Err(Signal::Panic(
                    "std.collections.groupBy needs a list and a function".into(),
                )));
            };
            match group_values(interp, &items, function, span) {
                Ok(groups) => Ok(Value::Map(groups)),
                Err(signal) => Err(signal),
            }
        }
        "partition" => {
            let items = match values.first().map(source_values) {
                Some(Ok(items)) => items,
                Some(Err(signal)) => return Some(Err(signal)),
                None => {
                    return Some(Err(Signal::Panic(
                        "std.collections.partition needs a list and a function".into(),
                    )))
                }
            };
            let Some(function) = values.get(1) else {
                return Some(Err(Signal::Panic(
                    "std.collections.partition needs a list and a function".into(),
                )));
            };
            match partition_values(interp, &items, function, span) {
                Ok((left, right)) => Ok(Value::Tuple(vec![Value::List(left), Value::List(right)])),
                Err(signal) => Err(signal),
            }
        }
        "binarySearch" => {
            let items = match values.first().map(source_values) {
                Some(Ok(items)) => items,
                Some(Err(signal)) => return Some(Err(signal)),
                None => {
                    return Some(Err(Signal::Panic(
                        "std.collections.binarySearch needs a list and a value".into(),
                    )))
                }
            };
            let Some(needle) = values.get(1) else {
                return Some(Err(Signal::Panic(
                    "std.collections.binarySearch needs a list and a value".into(),
                )));
            };
            Ok(match binary_search_values(&items, needle) {
                Some(index) => some_value(Value::Int(index as i64)),
                None => none_value(),
            })
        }
        "sort" => {
            let mut items = match values.first().map(source_values) {
                Some(Ok(items)) => items,
                Some(Err(signal)) => return Some(Err(signal)),
                None => {
                    return Some(Err(Signal::Panic(
                        "std.collections.sort needs a list".into(),
                    )))
                }
            };
            sort_values(&mut items, false);
            Ok(Value::List(items))
        }
        "sortBy" => {
            let items = match values.first().map(source_values) {
                Some(Ok(items)) => items,
                Some(Err(signal)) => return Some(Err(signal)),
                None => {
                    return Some(Err(Signal::Panic(
                        "std.collections.sortBy needs a list and a function".into(),
                    )))
                }
            };
            let Some(function) = values.get(1) else {
                return Some(Err(Signal::Panic(
                    "std.collections.sortBy needs a list and a function".into(),
                )));
            };
            let mut keyed: Vec<(Value, Value)> = Vec::with_capacity(items.len());
            for item in items {
                match call_list_callback(interp, function, vec![item.clone()], span) {
                    Ok(key) => keyed.push((key, item)),
                    Err(signal) => return Some(Err(signal)),
                }
            }
            keyed.sort_by(|a, b| compare_values(&a.0, &b.0));
            Ok(Value::List(
                keyed.into_iter().map(|(_, item)| item).collect(),
            ))
        }
        "reverse" => {
            let mut items = match values.first().map(source_values) {
                Some(Ok(items)) => items,
                Some(Err(signal)) => return Some(Err(signal)),
                None => {
                    return Some(Err(Signal::Panic(
                        "std.collections.reverse needs a list".into(),
                    )))
                }
            };
            items.reverse();
            Ok(Value::List(items))
        }
        "intersperse" => {
            let items = match values.first().map(source_values) {
                Some(Ok(items)) => items,
                Some(Err(signal)) => return Some(Err(signal)),
                None => {
                    return Some(Err(Signal::Panic(
                        "std.collections.intersperse needs a list and a separator".into(),
                    )))
                }
            };
            let Some(separator) = values.get(1) else {
                return Some(Err(Signal::Panic(
                    "std.collections.intersperse needs a list and a separator".into(),
                )));
            };
            let mut out = Vec::new();
            for (index, item) in items.into_iter().enumerate() {
                if index > 0 {
                    out.push(separator.clone());
                }
                out.push(item);
            }
            Ok(Value::List(out))
        }
        _ => return None,
    };
    Some(result)
}

pub(crate) fn eval_namespace(
    interp: &mut Interpreter,
    namespace: &str,
    name: &str,
    values: &[Value],
    span: Span,
) -> Option<Eval> {
    match namespace {
        "core" => namespace_core(interp, name, values, span),
        "collections" => namespace_collections(interp, name, values, span),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// New builtin methods
// ---------------------------------------------------------------------------

fn option_parts(receiver: &Value) -> Option<(&'static str, Vec<Value>)> {
    let Value::Enum {
        type_name,
        variant,
        fields,
    } = receiver
    else {
        return None;
    };
    if type_name != "Option" {
        return None;
    }
    let payload = fields
        .first()
        .map(|(_, value)| value.clone())
        .into_iter()
        .collect();
    let tag = if variant == "Some" { "Some" } else { "None" };
    Some((tag, payload))
}

fn result_parts(receiver: &Value) -> Option<(&'static str, Vec<Value>)> {
    let Value::Enum {
        type_name,
        variant,
        fields,
    } = receiver
    else {
        return None;
    };
    if type_name != "Result" {
        return None;
    }
    let payload = fields
        .first()
        .map(|(_, value)| value.clone())
        .into_iter()
        .collect::<Vec<_>>();
    Some((if variant == "Ok" { "Ok" } else { "Err" }, payload))
}

/// New built-in methods implemented on top of the expanded standard library.
pub(crate) fn eval_method(
    interp: &mut Interpreter,
    receiver: &mut Value,
    name: &str,
    args: &[Value],
    span: Span,
) -> Option<Eval> {
    // ----- Core: Option / Result -----
    if let Some((tag, payload)) = option_parts(receiver) {
        return match name {
            "okOr" => {
                let error = args.first().cloned().unwrap_or(Value::Unit);
                Some(Ok(if tag == "Some" {
                    ok_value(payload.into_iter().next().unwrap_or(Value::Unit))
                } else {
                    err_value(error)
                }))
            }
            "contains" => {
                let needle = args.first().cloned().unwrap_or(Value::Unit);
                Some(Ok(Value::Bool(match payload.first() {
                    Some(value) => values_equal(value, &needle),
                    None => false,
                })))
            }
            "mapOr" => {
                let fallback = args.first().cloned().unwrap_or(Value::Unit);
                if tag == "Some" {
                    let function = args.get(1).cloned().unwrap_or(Value::Unit);
                    let value = payload.into_iter().next().unwrap_or(Value::Unit);
                    Some(interp.call_value(function, vec![value], span))
                } else {
                    Some(Ok(fallback))
                }
            }
            "zip" => {
                let other = args.first().cloned().unwrap_or(Value::Unit);
                let Some((other_tag, other_payload)) = option_parts(&other) else {
                    return Some(Err(Signal::Panic("Option.zip needs an Option".into())));
                };
                Some(Ok(if tag == "Some" && other_tag == "Some" {
                    some_value(Value::Tuple(vec![
                        payload.into_iter().next().unwrap_or(Value::Unit),
                        other_payload.into_iter().next().unwrap_or(Value::Unit),
                    ]))
                } else {
                    none_value()
                }))
            }
            "or" => Some(Ok(if tag == "Some" {
                receiver.clone()
            } else {
                args.first().cloned().unwrap_or_else(none_value)
            })),
            "expect" => {
                let message = args.first().map(display_value).unwrap_or_default();
                Some(Ok(if tag == "Some" {
                    payload.into_iter().next().unwrap_or(Value::Unit)
                } else {
                    return Some(Err(Signal::Panic(format!("Option.expect: {message}"))));
                }))
            }
            "inspect" => {
                if tag == "Some" {
                    let function = args.first().cloned().unwrap_or(Value::Unit);
                    let value = payload.into_iter().next().unwrap_or(Value::Unit);
                    if let Err(signal) = interp.call_value(function, vec![value], span) {
                        return Some(Err(signal));
                    }
                }
                Some(Ok(receiver.clone()))
            }
            _ => None,
        };
    }
    if let Some((tag, payload)) = result_parts(receiver) {
        return match name {
            "unwrap" => Some(Ok(if tag == "Ok" {
                payload.into_iter().next().unwrap_or(Value::Unit)
            } else {
                return Some(Err(Signal::Panic(format!(
                    "Result.unwrap: called on an error value {}",
                    payload
                        .first()
                        .map(display_value)
                        .unwrap_or_else(|| "Err".into())
                ))));
            })),
            "expect" => {
                let message = args.first().map(display_value).unwrap_or_default();
                Some(Ok(if tag == "Ok" {
                    payload.into_iter().next().unwrap_or(Value::Unit)
                } else {
                    return Some(Err(Signal::Panic(format!("Result.expect: {message}"))));
                }))
            }
            "mapOr" => {
                let fallback = args.first().cloned().unwrap_or(Value::Unit);
                if tag == "Ok" {
                    let function = args.get(1).cloned().unwrap_or(Value::Unit);
                    let value = payload.into_iter().next().unwrap_or(Value::Unit);
                    Some(interp.call_value(function, vec![value], span))
                } else {
                    Some(Ok(fallback))
                }
            }
            "or" => Some(Ok(if tag == "Ok" {
                receiver.clone()
            } else {
                args.first().cloned().unwrap_or(Value::Unit)
            })),
            "inspect" => {
                if tag == "Ok" {
                    let function = args.first().cloned().unwrap_or(Value::Unit);
                    let value = payload.into_iter().next().unwrap_or(Value::Unit);
                    if let Err(signal) = interp.call_value(function, vec![value], span) {
                        return Some(Err(signal));
                    }
                }
                Some(Ok(receiver.clone()))
            }
            _ => None,
        };
    }

    // ----- Numeric, Bool and Char methods -----
    match receiver {
        Value::Int(value) => {
            let value = *value;
            return match name {
                "toText" => Some(Ok(Value::Text(value.to_string()))),
                "toFloat" => Some(Ok(Value::Float(value as f64))),
                "abs" => Some(
                    value
                        .checked_abs()
                        .map(|result| Ok(Value::Int(result)))
                        .unwrap_or_else(|| Err(Signal::Panic("Int.abs overflows".into()))),
                ),
                "sign" => Some(Ok(Value::Int(value.signum()))),
                "isEven" => Some(Ok(Value::Bool(value % 2 == 0))),
                "isOdd" => Some(Ok(Value::Bool(value % 2 != 0))),
                "pow" => {
                    let Some(Value::Int(exponent)) = args.first() else {
                        return Some(Err(Signal::Panic("Int.pow needs an Int exponent".into())));
                    };
                    if *exponent < 0 {
                        return Some(Err(Signal::Panic(
                            "Int.pow needs a non-negative exponent".into(),
                        )));
                    }
                    let Ok(exponent) = u32::try_from(*exponent) else {
                        return Some(Err(Signal::Panic("Int.pow exponent is too large".into())));
                    };
                    Some(
                        value
                            .checked_pow(exponent)
                            .map(|result| Ok(Value::Int(result)))
                            .unwrap_or_else(|| Err(Signal::Panic("Int.pow overflows".into()))),
                    )
                }
                "clamp" => {
                    let (Some(Value::Int(min)), Some(Value::Int(max))) =
                        (args.first(), args.get(1))
                    else {
                        return Some(Err(Signal::Panic("Int.clamp needs two Int bounds".into())));
                    };
                    if min > max {
                        return Some(Err(Signal::Panic("Int.clamp needs min <= max".into())));
                    }
                    Some(Ok(Value::Int(value.max(*min).min(*max))))
                }
                "min" | "max" => {
                    let Some(Value::Int(other)) = args.first() else {
                        return Some(Err(Signal::Panic(
                            "Int.min/max needs an Int argument".into(),
                        )));
                    };
                    Some(Ok(Value::Int(if name == "min" {
                        value.min(*other)
                    } else {
                        value.max(*other)
                    })))
                }
                _ => None,
            };
        }
        Value::Float(value) => {
            let value = *value;
            return match name {
                "toText" => Some(Ok(Value::Text(display_value(&Value::Float(value))))),
                "toInt" => {
                    let truncated = value.trunc();
                    let result = if truncated.is_finite()
                        && truncated >= -9_223_372_036_854_775_808.0
                        && truncated < 9_223_372_036_854_775_808.0
                    {
                        some_value(Value::Int(truncated as i64))
                    } else {
                        none_value()
                    };
                    Some(Ok(result))
                }
                "roundToInt" => {
                    let rounded = value.round();
                    let result = if rounded.is_finite()
                        && rounded >= -9_223_372_036_854_775_808.0
                        && rounded < 9_223_372_036_854_775_808.0
                    {
                        some_value(Value::Int(rounded as i64))
                    } else {
                        none_value()
                    };
                    Some(Ok(result))
                }
                "isFinite" => Some(Ok(Value::Bool(value.is_finite()))),
                "min" | "max" => {
                    let Some(Value::Float(other)) = args.first() else {
                        return Some(Err(Signal::Panic(
                            "Float.min/max needs a Float argument".into(),
                        )));
                    };
                    Some(Ok(Value::Float(if name == "min" {
                        value.min(*other)
                    } else {
                        value.max(*other)
                    })))
                }
                "clamp" => {
                    let (Some(Value::Float(min)), Some(Value::Float(max))) =
                        (args.first(), args.get(1))
                    else {
                        return Some(Err(Signal::Panic(
                            "Float.clamp needs two Float bounds".into(),
                        )));
                    };
                    if min > max {
                        return Some(Err(Signal::Panic("Float.clamp needs min <= max".into())));
                    }
                    Some(Ok(Value::Float(value.max(*min).min(*max))))
                }
                _ => None,
            };
        }
        Value::Bool(value) => {
            let value = *value;
            return match name {
                "toText" => Some(Ok(Value::Text(value.to_string()))),
                "toInt" => Some(Ok(Value::Int(if value { 1 } else { 0 }))),
                _ => None,
            };
        }
        Value::Char(value) => {
            let value = *value;
            return match name {
                "isDigit" => Some(Ok(Value::Bool(value.is_ascii_digit()))),
                "isAlphabetic" => Some(Ok(Value::Bool(value.is_alphabetic()))),
                "isAlphanumeric" => Some(Ok(Value::Bool(value.is_alphanumeric()))),
                "isWhitespace" => Some(Ok(Value::Bool(value.is_whitespace()))),
                "isUpper" => Some(Ok(Value::Bool(value.is_uppercase()))),
                "isLower" => Some(Ok(Value::Bool(value.is_lowercase()))),
                "isAscii" => Some(Ok(Value::Bool(value.is_ascii()))),
                "toUpper" => Some(Ok(Value::Text(value.to_uppercase().to_string()))),
                "toLower" => Some(Ok(Value::Text(value.to_lowercase().to_string()))),
                "toText" => Some(Ok(Value::Text(value.to_string()))),
                "toInt" => Some(Ok(Value::Int(value as u32 as i64))),
                _ => None,
            };
        }
        _ => {}
    }

    // ----- Text methods -----
    if let Value::Text(text) = receiver {
        let text = text.clone();
        return match name {
            "byteLen" => Some(Ok(Value::Int(text.len() as i64))),
            "trimStart" => Some(Ok(Value::Text(text.trim_start().to_string()))),
            "trimEnd" => Some(Ok(Value::Text(text.trim_end().to_string()))),
            "reverse" => Some(Ok(Value::Text(text.chars().rev().collect()))),
            "repeat" => {
                let Some(Value::Int(count)) = args.first() else {
                    return Some(Err(Signal::Panic("Text.repeat needs an Int count".into())));
                };
                if *count < 0 {
                    return Some(Err(Signal::Panic(
                        "Text.repeat needs a non-negative count".into(),
                    )));
                }
                let count = *count as usize;
                let mut out = String::new();
                if out.try_reserve(text.len().saturating_mul(count)).is_err() {
                    return Some(Err(Signal::Panic("Text.repeat result is too large".into())));
                }
                for _ in 0..count {
                    out.push_str(&text);
                }
                Some(Ok(Value::Text(out)))
            }
            "padStart" | "padEnd" => {
                let (Some(Value::Int(width)), Some(Value::Text(fill))) =
                    (args.first(), args.get(1))
                else {
                    return Some(Err(Signal::Panic(
                        "Text.padStart/padEnd needs an Int width and Text fill".into(),
                    )));
                };
                let current = text.chars().count();
                let width = usize::try_from(*width).unwrap_or(0);
                if width <= current || fill.is_empty() {
                    return Some(Ok(Value::Text(text)));
                }
                let needed = width - current;
                let fill_chars: Vec<char> = fill.chars().collect();
                let padding: String = fill_chars.iter().cycle().take(needed).collect::<String>();
                Some(Ok(Value::Text(if name == "padStart" {
                    format!("{padding}{text}")
                } else {
                    format!("{text}{padding}")
                })))
            }
            "capitalize" => {
                let mut chars = text.chars();
                let result = match chars.next() {
                    Some(first) => format!(
                        "{}{}",
                        first.to_uppercase().collect::<String>(),
                        chars.as_str()
                    ),
                    None => String::new(),
                };
                Some(Ok(Value::Text(result)))
            }
            "replaceFirst" => {
                let from = args.first().map(display_value).unwrap_or_default();
                let to = args.get(1).map(display_value).unwrap_or_default();
                Some(Ok(Value::Text(text.replacen(&from, &to, 1))))
            }
            "stripPrefix" => {
                let prefix = args.first().map(display_value).unwrap_or_default();
                Some(Ok(match text.strip_prefix(&prefix) {
                    Some(rest) => some_value(Value::Text(rest.to_string())),
                    None => none_value(),
                }))
            }
            "stripSuffix" => {
                let suffix = args.first().map(display_value).unwrap_or_default();
                Some(Ok(match text.strip_suffix(&suffix) {
                    Some(rest) => some_value(Value::Text(rest.to_string())),
                    None => none_value(),
                }))
            }
            "count" => {
                let needle = args.first().map(display_value).unwrap_or_default();
                let count = if needle.is_empty() {
                    text.chars().count() + 1
                } else {
                    text.match_indices(&needle).count()
                };
                Some(Ok(Value::Int(count as i64)))
            }
            "words" => Some(Ok(Value::List(
                text.split_whitespace()
                    .map(|part| Value::Text(part.to_string()))
                    .collect(),
            ))),
            "isBlank" => Some(Ok(Value::Bool(text.chars().all(char::is_whitespace)))),
            "parseFloat" => Some(Ok(match text.trim().parse::<f64>() {
                Ok(value) => ok_value(Value::Float(value)),
                Err(_) => err_value(parse_error(format!("`{text}` is not a number"))),
            })),
            "iter" => Some(Ok(Value::Iterator(Box::new(IterValue::from_values(
                text.chars().map(Value::Char).collect(),
            ))))),
            _ => None,
        };
    }

    // ----- Range methods -----
    if let Value::Range {
        start,
        end,
        inclusive,
    } = receiver
    {
        let (start, end, inclusive) = (*start, *end, *inclusive);
        return match name {
            "isEmpty" => Some(Ok(Value::Bool(!range_contains_value(
                start, end, inclusive, start,
            )))),
            "values" => {
                let mut iter = IterValue::from_range(start, end, inclusive);
                match iterator_item_list(&mut iter, interp, span) {
                    Ok(items) => Some(Ok(Value::List(items))),
                    Err(signal) => Some(Err(signal)),
                }
            }
            "iter" => Some(Ok(Value::Iterator(Box::new(IterValue::from_range(
                start, end, inclusive,
            ))))),
            "first" => Some(Ok(if range_contains_value(start, end, inclusive, start) {
                some_value(Value::Int(start))
            } else {
                none_value()
            })),
            "last" => {
                let last = if inclusive {
                    Some(end)
                } else {
                    end.checked_sub(1)
                };
                Some(Ok(match last {
                    Some(last) if start <= last => some_value(Value::Int(last)),
                    _ => none_value(),
                }))
            }
            _ => None,
        };
    }

    // ----- List / array methods -----
    if matches!(receiver, Value::List(_) | Value::Array(_)) {
        let items = match receiver {
            Value::List(items) | Value::Array(items) => items.clone(),
            _ => unreachable!(),
        };
        return match name {
            "iter" => Some(Ok(Value::Iterator(Box::new(IterValue::from_values(items))))),
            "sum" => {
                let mut total: i64 = 0;
                for item in &items {
                    let Value::Int(value) = item else {
                        return Some(Err(Signal::Panic(format!(
                            "List.sum needs Int elements, found {}",
                            display_value(item)
                        ))));
                    };
                    match total.checked_add(*value) {
                        Some(next) => total = next,
                        None => return Some(Err(Signal::Panic("List.sum overflows Int".into()))),
                    }
                }
                Some(Ok(Value::Int(total)))
            }
            "product" => {
                let mut total: i64 = 1;
                for item in &items {
                    let Value::Int(value) = item else {
                        return Some(Err(Signal::Panic(format!(
                            "List.product needs Int elements, found {}",
                            display_value(item)
                        ))));
                    };
                    match total.checked_mul(*value) {
                        Some(next) => total = next,
                        None => {
                            return Some(Err(Signal::Panic("List.product overflows Int".into())))
                        }
                    }
                }
                Some(Ok(Value::Int(total)))
            }
            "min" => Some(list_min(interp, &items, None, span)),
            "max" => Some(list_max(interp, &items, None, span)),
            "minBy" => {
                let Some(function) = args.first() else {
                    return Some(Err(Signal::Panic("List.minBy needs a function".into())));
                };
                Some(list_min(interp, &items, Some(function), span))
            }
            "maxBy" => {
                let Some(function) = args.first() else {
                    return Some(Err(Signal::Panic("List.maxBy needs a function".into())));
                };
                Some(list_max(interp, &items, Some(function), span))
            }
            "partition" => {
                let Some(function) = args.first() else {
                    return Some(Err(Signal::Panic("List.partition needs a function".into())));
                };
                match partition_values(interp, &items, function, span) {
                    Ok((left, right)) => Some(Ok(Value::Tuple(vec![
                        Value::List(left),
                        Value::List(right),
                    ]))),
                    Err(signal) => Some(Err(signal)),
                }
            }
            "groupBy" => {
                let Some(function) = args.first() else {
                    return Some(Err(Signal::Panic("List.groupBy needs a function".into())));
                };
                match group_values(interp, &items, function, span) {
                    Ok(groups) => Some(Ok(Value::Map(groups))),
                    Err(signal) => Some(Err(signal)),
                }
            }
            "distinct" => {
                let mut out: Vec<Value> = Vec::new();
                for item in items {
                    if !out.iter().any(|existing| values_equal(existing, &item)) {
                        out.push(item);
                    }
                }
                Some(Ok(Value::List(out)))
            }
            "zip" => {
                let other = match args.first().map(source_values) {
                    Some(Ok(other)) => other,
                    Some(Err(signal)) => return Some(Err(signal)),
                    None => return Some(Err(Signal::Panic("List.zip needs a list".into()))),
                };
                Some(Ok(Value::List(
                    items
                        .into_iter()
                        .zip(other)
                        .map(|(a, b)| Value::Tuple(vec![a, b]))
                        .collect(),
                )))
            }
            "enumerate" => Some(Ok(Value::List(
                items
                    .into_iter()
                    .enumerate()
                    .map(|(index, item)| Value::Tuple(vec![Value::Int(index as i64), item]))
                    .collect(),
            ))),
            "windowed" => {
                let Some(Value::Int(size)) = args.first() else {
                    return Some(Err(Signal::Panic("List.windowed needs an Int size".into())));
                };
                if *size <= 0 {
                    return Some(Err(Signal::Panic(
                        "List.windowed needs a positive size".into(),
                    )));
                }
                let size = *size as usize;
                let windows = if size > items.len() {
                    Vec::new()
                } else {
                    items
                        .windows(size)
                        .map(|window| Value::List(window.to_vec()))
                        .collect()
                };
                Some(Ok(Value::List(windows)))
            }
            "sortedDescending" => {
                let mut out = items;
                sort_values(&mut out, true);
                Some(Ok(Value::List(out)))
            }
            "sortDescending" => {
                if let Value::List(current) = receiver {
                    sort_values(current, true);
                    Some(Ok(Value::Unit))
                } else {
                    let mut out = items;
                    sort_values(&mut out, true);
                    Some(Ok(Value::List(out)))
                }
            }
            "binarySearch" => {
                let Some(needle) = args.first() else {
                    return Some(Err(Signal::Panic("List.binarySearch needs a value".into())));
                };
                Some(Ok(match binary_search_values(&items, needle) {
                    Some(index) => some_value(Value::Int(index as i64)),
                    None => none_value(),
                }))
            }
            "intersperse" => {
                let Some(separator) = args.first() else {
                    return Some(Err(Signal::Panic(
                        "List.intersperse needs a separator value".into(),
                    )));
                };
                let mut out = Vec::new();
                for (index, item) in items.into_iter().enumerate() {
                    if index > 0 {
                        out.push(separator.clone());
                    }
                    out.push(item);
                }
                Some(Ok(Value::List(out)))
            }
            "flatten" => {
                let mut out = Vec::new();
                for item in items {
                    match item {
                        Value::List(inner) | Value::Array(inner) => out.extend(inner),
                        other => {
                            return Some(Err(Signal::Panic(format!(
                                "List.flatten needs list elements, found {}",
                                display_value(&other)
                            ))))
                        }
                    }
                }
                Some(Ok(Value::List(out)))
            }
            _ => None,
        };
    }

    // ----- Map methods -----
    if let Value::Map(entries) = receiver {
        let entries = entries.clone();
        return match name {
            "iter" => Some(Ok(Value::Iterator(Box::new(IterValue::from_values(
                entries
                    .into_iter()
                    .map(|(key, value)| Value::Tuple(vec![key, value]))
                    .collect(),
            ))))),
            "filter" => {
                let Some(function) = args.first() else {
                    return Some(Err(Signal::Panic("Map.filter needs a function".into())));
                };
                let mut out = Vec::new();
                for (key, value) in entries {
                    match call_bool(interp, function, vec![value.clone()], "Map.filter", span) {
                        Ok(true) => out.push((key, value)),
                        Ok(false) => {}
                        Err(signal) => return Some(Err(signal)),
                    }
                }
                Some(Ok(Value::Map(out)))
            }
            "mapKeys" => {
                let Some(function) = args.first() else {
                    return Some(Err(Signal::Panic("Map.mapKeys needs a function".into())));
                };
                let mut out: Vec<(Value, Value)> = Vec::new();
                for (key, value) in entries {
                    let mapped = match call_list_callback(interp, function, vec![key], span) {
                        Ok(mapped) => mapped,
                        Err(signal) => return Some(Err(signal)),
                    };
                    if let Some(slot) = out
                        .iter_mut()
                        .find(|(existing, _)| values_equal(existing, &mapped))
                    {
                        slot.1 = value;
                    } else {
                        out.push((mapped, value));
                    }
                }
                Some(Ok(Value::Map(out)))
            }
            "invert" => {
                let mut out: Vec<(Value, Value)> = Vec::new();
                for (key, value) in entries {
                    if let Some(slot) = out
                        .iter_mut()
                        .find(|(existing, _)| values_equal(existing, &value))
                    {
                        slot.1 = key;
                    } else {
                        out.push((value, key));
                    }
                }
                Some(Ok(Value::Map(out)))
            }
            "getOrInsert" => {
                let key = args.first().cloned().unwrap_or(Value::Unit);
                let value = args.get(1).cloned().unwrap_or(Value::Unit);
                if let Value::Map(entries) = receiver {
                    if let Some((_, existing)) = entries
                        .iter()
                        .find(|(existing, _)| values_equal(existing, &key))
                    {
                        return Some(Ok(existing.clone()));
                    }
                    entries.push((key, value.clone()));
                    return Some(Ok(value));
                }
                Some(Ok(value))
            }
            _ => None,
        };
    }

    // ----- Set methods -----
    if let Value::Set(items) = receiver {
        let items = items.clone();
        return match name {
            "iter" => Some(Ok(Value::Iterator(Box::new(IterValue::from_values(items))))),
            "toList" | "values" => Some(Ok(Value::List(items))),
            "first" => Some(Ok(match items.first() {
                Some(item) => some_value(item.clone()),
                None => none_value(),
            })),
            "map" => {
                let Some(function) = args.first() else {
                    return Some(Err(Signal::Panic("Set.map needs a function".into())));
                };
                let mut out: Vec<Value> = Vec::new();
                for item in items {
                    let mapped = match call_list_callback(interp, function, vec![item], span) {
                        Ok(mapped) => mapped,
                        Err(signal) => return Some(Err(signal)),
                    };
                    if !out.iter().any(|existing| values_equal(existing, &mapped)) {
                        out.push(mapped);
                    }
                }
                Some(Ok(Value::Set(out)))
            }
            "filter" => {
                let Some(function) = args.first() else {
                    return Some(Err(Signal::Panic("Set.filter needs a function".into())));
                };
                let mut out = Vec::new();
                for item in items {
                    match call_bool(interp, function, vec![item.clone()], "Set.filter", span) {
                        Ok(true) => out.push(item),
                        Ok(false) => {}
                        Err(signal) => return Some(Err(signal)),
                    }
                }
                Some(Ok(Value::Set(out)))
            }
            "fold" => {
                let initial = args.first().cloned().unwrap_or(Value::Unit);
                let Some(function) = args.get(1) else {
                    return Some(Err(Signal::Panic(
                        "Set.fold needs an initial value and a function".into(),
                    )));
                };
                let mut total = initial;
                for item in items {
                    match call_list_callback(interp, function, vec![total, item], span) {
                        Ok(next) => total = next,
                        Err(signal) => return Some(Err(signal)),
                    }
                }
                Some(Ok(total))
            }
            "any" | "all" => {
                let Some(function) = args.first() else {
                    return Some(Err(Signal::Panic(format!("Set.{name} needs a function"))));
                };
                if name == "any" {
                    for item in items {
                        match call_bool(interp, function, vec![item], "Set.any", span) {
                            Ok(true) => return Some(Ok(Value::Bool(true))),
                            Ok(false) => {}
                            Err(signal) => return Some(Err(signal)),
                        }
                    }
                    Some(Ok(Value::Bool(false)))
                } else {
                    for item in items {
                        match call_bool(interp, function, vec![item], "Set.all", span) {
                            Ok(true) => {}
                            Ok(false) => return Some(Ok(Value::Bool(false))),
                            Err(signal) => return Some(Err(signal)),
                        }
                    }
                    Some(Ok(Value::Bool(true)))
                }
            }
            "count" => {
                let Some(function) = args.first() else {
                    return Some(Err(Signal::Panic("Set.count needs a function".into())));
                };
                let mut count = 0i64;
                for item in items {
                    match call_bool(interp, function, vec![item], "Set.count", span) {
                        Ok(true) => count += 1,
                        Ok(false) => {}
                        Err(signal) => return Some(Err(signal)),
                    }
                }
                Some(Ok(Value::Int(count)))
            }
            "isDisjointFrom" => {
                let Some(Value::Set(other)) = args.first() else {
                    return Some(Err(Signal::Panic("Set.isDisjointFrom needs a Set".into())));
                };
                Some(Ok(Value::Bool(!items.iter().any(|item| {
                    other.iter().any(|value| values_equal(item, value))
                }))))
            }
            _ => None,
        };
    }

    // ----- Queue / Stack / Deque methods -----
    match receiver {
        Value::Queue(items) => {
            let values: Vec<Value> = items.iter().cloned().collect();
            return match name {
                "iter" => Some(Ok(Value::Iterator(Box::new(IterValue::from_values(
                    values,
                ))))),
                "toList" => Some(Ok(Value::List(values))),
                _ => None,
            };
        }
        Value::Stack(items) => {
            let values: Vec<Value> = items.clone();
            return match name {
                "iter" => Some(Ok(Value::Iterator(Box::new(IterValue::from_values(
                    values,
                ))))),
                "toList" => Some(Ok(Value::List(values))),
                _ => None,
            };
        }
        Value::Deque(items) => {
            let values: Vec<Value> = items.iter().cloned().collect();
            return match name {
                "iter" => Some(Ok(Value::Iterator(Box::new(IterValue::from_values(
                    values,
                ))))),
                "toList" => Some(Ok(Value::List(values))),
                _ => None,
            };
        }
        _ => {}
    }

    // ----- TextBuilder methods -----
    if let Value::TextBuilder(buffer) = receiver {
        return match name {
            "appendInt" => {
                let Some(Value::Int(value)) = args.first() else {
                    return Some(Err(Signal::Panic(
                        "TextBuilder.appendInt needs an Int".into(),
                    )));
                };
                buffer.push_str(&value.to_string());
                Some(Ok(Value::Unit))
            }
            "appendFloat" => {
                let Some(Value::Float(value)) = args.first() else {
                    return Some(Err(Signal::Panic(
                        "TextBuilder.appendFloat needs a Float".into(),
                    )));
                };
                buffer.push_str(&display_value(&Value::Float(*value)));
                Some(Ok(Value::Unit))
            }
            "appendBool" => {
                let Some(Value::Bool(value)) = args.first() else {
                    return Some(Err(Signal::Panic(
                        "TextBuilder.appendBool needs a Bool".into(),
                    )));
                };
                buffer.push_str(if *value { "true" } else { "false" });
                Some(Ok(Value::Unit))
            }
            _ => None,
        };
    }

    // ----- Iterator methods -----
    if let Value::Iterator(iter) = receiver {
        let snapshot = (**iter).clone();
        let fire = args.first().cloned().unwrap_or(Value::Unit);
        let result: Eval = match name {
            "next" => iter_next_value(interp, iter, span).map(|value| match value {
                Some(value) => some_value(value),
                None => none_value(),
            }),
            "peek" => {
                if iter.peeked.is_none() {
                    match iter_next_value(interp, iter, span) {
                        Ok(Some(value)) => iter.peeked = Some(value),
                        Ok(None) => {}
                        Err(signal) => return Some(Err(signal)),
                    }
                }
                Ok(match &iter.peeked {
                    Some(value) => some_value(value.clone()),
                    None => none_value(),
                })
            }
            "map" => Ok(Value::Iterator(Box::new(
                snapshot.with_stage(IterStage::Map(fire)),
            ))),
            "filter" => Ok(Value::Iterator(Box::new(
                snapshot.with_stage(IterStage::Filter(fire)),
            ))),
            "take" => {
                let Some(Value::Int(count)) = args.first() else {
                    return Some(Err(Signal::Panic("Iterator.take needs an Int".into())));
                };
                if *count < 0 {
                    return Some(Err(Signal::Panic(
                        "Iterator.take needs a non-negative count".into(),
                    )));
                }
                Ok(Value::Iterator(Box::new(
                    snapshot.with_stage(IterStage::Take { remaining: *count }),
                )))
            }
            "skip" => {
                let Some(Value::Int(count)) = args.first() else {
                    return Some(Err(Signal::Panic("Iterator.skip needs an Int".into())));
                };
                if *count < 0 {
                    return Some(Err(Signal::Panic(
                        "Iterator.skip needs a non-negative count".into(),
                    )));
                }
                Ok(Value::Iterator(Box::new(
                    snapshot.with_stage(IterStage::Skip { remaining: *count }),
                )))
            }
            "takeWhile" => Ok(Value::Iterator(Box::new(snapshot.with_stage(
                IterStage::TakeWhile {
                    function: fire,
                    finished: false,
                },
            )))),
            "dropWhile" => Ok(Value::Iterator(Box::new(snapshot.with_stage(
                IterStage::DropWhile {
                    function: fire,
                    dropping: true,
                },
            )))),
            "enumerate" => Ok(Value::Iterator(Box::new(
                snapshot.with_stage(IterStage::Enumerate { next_index: 0 }),
            ))),
            "chain" => {
                let Some(other) = args
                    .first()
                    .and_then(|value| iterator_from_value(value).ok())
                else {
                    return Some(Err(Signal::Panic(
                        "Iterator.chain needs an Iterator".into(),
                    )));
                };
                Ok(Value::Iterator(Box::new(snapshot.with_stage(
                    IterStage::Chain {
                        second: Box::new(other),
                        use_second: false,
                    },
                ))))
            }
            "zip" => {
                let Some(other) = args
                    .first()
                    .and_then(|value| iterator_from_value(value).ok())
                else {
                    return Some(Err(Signal::Panic("Iterator.zip needs an Iterator".into())));
                };
                Ok(Value::Iterator(Box::new(snapshot.with_stage(
                    IterStage::Zip {
                        other: Box::new(other),
                    },
                ))))
            }
            "flatMap" => Ok(Value::Iterator(Box::new(snapshot.with_stage(
                IterStage::FlatMap {
                    function: fire,
                    pending: VecDeque::new(),
                },
            )))),
            "collect" | "toList" => iterator_item_list(iter, interp, span).map(Value::List),
            "count" => {
                let mut count = 0i64;
                loop {
                    match iter_next_value(interp, iter, span) {
                        Ok(Some(_)) => count = count.saturating_add(1),
                        Ok(None) => break,
                        Err(signal) => return Some(Err(signal)),
                    }
                }
                Ok(Value::Int(count))
            }
            "forEach" => {
                loop {
                    match iter_next_value(interp, iter, span) {
                        Ok(Some(item)) => {
                            if let Err(signal) = interp.call_value(fire.clone(), vec![item], span) {
                                return Some(Err(signal));
                            }
                        }
                        Ok(None) => break,
                        Err(signal) => return Some(Err(signal)),
                    }
                }
                Ok(Value::Unit)
            }
            "fold" => {
                let mut total = args.first().cloned().unwrap_or(Value::Unit);
                let Some(function) = args.get(1) else {
                    return Some(Err(Signal::Panic(
                        "Iterator.fold needs an initial value and a function".into(),
                    )));
                };
                loop {
                    match iter_next_value(interp, iter, span) {
                        Ok(Some(item)) => {
                            match interp.call_value(function.clone(), vec![total, item], span) {
                                Ok(next) => total = next,
                                Err(signal) => return Some(Err(signal)),
                            }
                        }
                        Ok(None) => break,
                        Err(signal) => return Some(Err(signal)),
                    }
                }
                Ok(total)
            }
            "reduce" => {
                let mut total: Option<Value> = None;
                loop {
                    match iter_next_value(interp, iter, span) {
                        Ok(Some(item)) => match total.take() {
                            None => total = Some(item),
                            Some(previous) => {
                                match interp.call_value(fire.clone(), vec![previous, item], span) {
                                    Ok(next) => total = Some(next),
                                    Err(signal) => return Some(Err(signal)),
                                }
                            }
                        },
                        Ok(None) => break,
                        Err(signal) => return Some(Err(signal)),
                    }
                }
                Ok(match total {
                    Some(value) => some_value(value),
                    None => none_value(),
                })
            }
            "any" => {
                let mut found = false;
                loop {
                    match iter_next_value(interp, iter, span) {
                        Ok(Some(item)) => {
                            match call_bool(interp, &fire, vec![item], "Iterator.any", span) {
                                Ok(true) => {
                                    found = true;
                                    break;
                                }
                                Ok(false) => {}
                                Err(signal) => return Some(Err(signal)),
                            }
                        }
                        Ok(None) => break,
                        Err(signal) => return Some(Err(signal)),
                    }
                }
                Ok(Value::Bool(found))
            }
            "all" => {
                let mut all = true;
                loop {
                    match iter_next_value(interp, iter, span) {
                        Ok(Some(item)) => {
                            match call_bool(interp, &fire, vec![item], "Iterator.all", span) {
                                Ok(true) => {}
                                Ok(false) => {
                                    all = false;
                                    break;
                                }
                                Err(signal) => return Some(Err(signal)),
                            }
                        }
                        Ok(None) => break,
                        Err(signal) => return Some(Err(signal)),
                    }
                }
                Ok(Value::Bool(all))
            }
            "find" => {
                let mut found = None;
                loop {
                    match iter_next_value(interp, iter, span) {
                        Ok(Some(item)) => {
                            match call_bool(
                                interp,
                                &fire,
                                vec![item.clone()],
                                "Iterator.find",
                                span,
                            ) {
                                Ok(true) => {
                                    found = Some(item);
                                    break;
                                }
                                Ok(false) => {}
                                Err(signal) => return Some(Err(signal)),
                            }
                        }
                        Ok(None) => break,
                        Err(signal) => return Some(Err(signal)),
                    }
                }
                Ok(match found {
                    Some(item) => some_value(item),
                    None => none_value(),
                })
            }
            "first" => match iter_next_value(interp, iter, span) {
                Ok(Some(item)) => Ok(some_value(item)),
                Ok(None) => Ok(none_value()),
                Err(signal) => Err(signal),
            },
            "last" => {
                let mut last = None;
                loop {
                    match iter_next_value(interp, iter, span) {
                        Ok(Some(item)) => last = Some(item),
                        Ok(None) => break,
                        Err(signal) => return Some(Err(signal)),
                    }
                }
                Ok(match last {
                    Some(item) => some_value(item),
                    None => none_value(),
                })
            }
            "toSet" => {
                let mut items: Vec<Value> = Vec::new();
                loop {
                    match iter_next_value(interp, iter, span) {
                        Ok(Some(item)) => {
                            if !items.iter().any(|existing| values_equal(existing, &item)) {
                                items.push(item);
                            }
                        }
                        Ok(None) => break,
                        Err(signal) => return Some(Err(signal)),
                    }
                }
                Ok(Value::Set(items))
            }
            "toQueue" => {
                let mut items = VecDeque::new();
                loop {
                    match iter_next_value(interp, iter, span) {
                        Ok(Some(item)) => items.push_back(item),
                        Ok(None) => break,
                        Err(signal) => return Some(Err(signal)),
                    }
                }
                Ok(Value::Queue(items))
            }
            "toStack" => {
                let mut items = Vec::new();
                loop {
                    match iter_next_value(interp, iter, span) {
                        Ok(Some(item)) => items.push(item),
                        Ok(None) => break,
                        Err(signal) => return Some(Err(signal)),
                    }
                }
                Ok(Value::Stack(items))
            }
            "toDeque" => {
                let mut items = VecDeque::new();
                loop {
                    match iter_next_value(interp, iter, span) {
                        Ok(Some(item)) => items.push_back(item),
                        Ok(None) => break,
                        Err(signal) => return Some(Err(signal)),
                    }
                }
                Ok(Value::Deque(items))
            }
            "join" => {
                let separator = args.first().map(display_value).unwrap_or_default();
                let mut parts = Vec::new();
                loop {
                    match iter_next_value(interp, iter, span) {
                        Ok(Some(item)) => parts.push(display_value(&item)),
                        Ok(None) => break,
                        Err(signal) => return Some(Err(signal)),
                    }
                }
                Ok(Value::Text(parts.join(&separator)))
            }
            "sum" => {
                let mut total: i64 = 0;
                loop {
                    match iter_next_value(interp, iter, span) {
                        Ok(Some(Value::Int(value))) => match total.checked_add(value) {
                            Some(next) => total = next,
                            None => {
                                return Some(Err(Signal::Panic(
                                    "Iterator.sum overflows Int".into(),
                                )))
                            }
                        },
                        Ok(Some(other)) => {
                            return Some(Err(Signal::Panic(format!(
                                "Iterator.sum needs Int elements, found {}",
                                display_value(&other)
                            ))))
                        }
                        Ok(None) => break,
                        Err(signal) => return Some(Err(signal)),
                    }
                }
                Ok(Value::Int(total))
            }
            "product" => {
                let mut total: i64 = 1;
                loop {
                    match iter_next_value(interp, iter, span) {
                        Ok(Some(Value::Int(value))) => match total.checked_mul(value) {
                            Some(next) => total = next,
                            None => {
                                return Some(Err(Signal::Panic(
                                    "Iterator.product overflows Int".into(),
                                )))
                            }
                        },
                        Ok(Some(other)) => {
                            return Some(Err(Signal::Panic(format!(
                                "Iterator.product needs Int elements, found {}",
                                display_value(&other)
                            ))))
                        }
                        Ok(None) => break,
                        Err(signal) => return Some(Err(signal)),
                    }
                }
                Ok(Value::Int(total))
            }
            "min" | "max" => {
                let mut best: Option<Value> = None;
                loop {
                    match iter_next_value(interp, iter, span) {
                        Ok(Some(item)) => {
                            let replace = match &best {
                                None => true,
                                Some(current) => {
                                    let ordering = compare_values(&item, current);
                                    if name == "min" {
                                        ordering == Ordering::Less
                                    } else {
                                        ordering == Ordering::Greater
                                    }
                                }
                            };
                            if replace {
                                best = Some(item);
                            }
                        }
                        Ok(None) => break,
                        Err(signal) => return Some(Err(signal)),
                    }
                }
                Ok(match best {
                    Some(item) => some_value(item),
                    None => none_value(),
                })
            }
            _ => return None,
        };
        return Some(result);
    }

    let _ = (compare_option, regex_match_result);
    None
}

fn range_contains_value(start: i64, end: i64, inclusive: bool, value: i64) -> bool {
    if inclusive {
        start <= value && value <= end
    } else {
        start <= value && value < end
    }
}
