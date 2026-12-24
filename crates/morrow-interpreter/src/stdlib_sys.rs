//! Runtime implementation for host-facing standard library modules:
//! `std.data`, `std.fs`, `std.time`, `std.sys`, `std.cli`, the new capabilities
//! (`Env`, `Process`, `System`, extended `Fs`/`Args`/`Clock`) and the `Regex`,
//! `File`, `ArgParser` and `ParsedArgs` types.

use super::*;
use crate::cli_support::{self, CommandSpec};
use crate::data_formats::{self, DataValue};
use crate::host_fs;
use crate::host_sys;
use crate::regex_engine::Regex as CompiledRegex;
use crate::time_support;
use std::rc::Rc;

fn text_at(name: &str, values: &[Value], index: usize) -> Result<String, Signal> {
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

fn int_at(name: &str, values: &[Value], index: usize) -> Result<i64, Signal> {
    match values.get(index) {
        Some(Value::Int(value)) => Ok(*value),
        Some(other) => Err(Signal::Panic(format!(
            "{name} needs Int at argument {}, found {}",
            index + 1,
            display_value(other)
        ))),
        None => Err(Signal::Panic(format!(
            "{name} needs an Int argument at position {}",
            index + 1
        ))),
    }
}

fn text_items(name: &str, value: Option<&Value>) -> Result<Vec<String>, Signal> {
    let items = match value {
        Some(Value::List(items)) | Some(Value::Array(items)) => items,
        Some(other) => {
            return Err(Signal::Panic(format!(
                "{name} needs a list of Text, found {}",
                display_value(other)
            )))
        }
        None => return Err(Signal::Panic(format!("{name} needs a list of Text"))),
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        match item {
            Value::Text(text) => out.push(text.clone()),
            other => {
                return Err(Signal::Panic(format!(
                    "{name} needs Text items, found {}",
                    display_value(other)
                )))
            }
        }
    }
    Ok(out)
}

fn text_rows(name: &str, value: Option<&Value>) -> Result<Vec<Vec<String>>, Signal> {
    let rows = match value {
        Some(Value::List(items)) | Some(Value::Array(items)) => items,
        Some(other) => {
            return Err(Signal::Panic(format!(
                "{name} needs a list of rows, found {}",
                display_value(other)
            )))
        }
        None => return Err(Signal::Panic(format!("{name} needs a list of rows"))),
    };
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let cells = match row {
            Value::List(cells) | Value::Array(cells) => cells,
            other => {
                return Err(Signal::Panic(format!(
                    "{name} needs list rows, found {}",
                    display_value(other)
                )))
            }
        };
        let mut texts = Vec::with_capacity(cells.len());
        for cell in cells {
            match cell {
                Value::Text(text) => texts.push(text.clone()),
                other => {
                    return Err(Signal::Panic(format!(
                        "{name} needs Text cells, found {}",
                        display_value(other)
                    )))
                }
            }
        }
        out.push(texts);
    }
    Ok(out)
}

fn bytes_from_value(name: &str, value: Option<&Value>) -> Result<Vec<u8>, Value> {
    let items = match value {
        Some(Value::List(items)) | Some(Value::Array(items)) => items,
        _ => {
            return Err(io_error_other(&format!(
                "{name} needs a list of byte values"
            )))
        }
    };
    let mut bytes = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        match item {
            Value::Int(value) => match u8::try_from(*value) {
                Ok(byte) => bytes.push(byte),
                Err(_) => {
                    return Err(io_error_other(&format!(
                        "byte value {value} is out of range at index {index}"
                    )))
                }
            },
            _ => {
                return Err(io_error_other(&format!(
                    "{name} needs Int byte values at index {index}"
                )))
            }
        }
    }
    Ok(bytes)
}

fn io_error_other(message: &str) -> Value {
    Value::Enum {
        type_name: "IOError".into(),
        variant: "Other".into(),
        fields: vec![("message".into(), Value::Text(message.into()))],
    }
}

fn value_to_data(value: &Value) -> Result<DataValue, String> {
    if let Value::Json(json) = value {
        return Ok(json_to_data(json));
    }
    let json = value_to_json(value)?;
    Ok(json_to_data(&json))
}

fn json_to_data(json: &JsonValue) -> DataValue {
    match json {
        JsonValue::Null => DataValue::Null,
        JsonValue::Bool(value) => DataValue::Bool(*value),
        JsonValue::Number(text) => DataValue::Number(text.clone()),
        JsonValue::Text(text) => DataValue::Text(text.clone()),
        JsonValue::Array(items) => DataValue::Array(items.iter().map(json_to_data).collect()),
        JsonValue::Object(fields) => DataValue::Object(
            fields
                .iter()
                .map(|(name, value)| (name.clone(), json_to_data(value)))
                .collect(),
        ),
    }
}

fn data_to_json(value: &DataValue) -> JsonValue {
    match value {
        DataValue::Null => JsonValue::Null,
        DataValue::Bool(value) => JsonValue::Bool(*value),
        DataValue::Number(text) => JsonValue::Number(text.clone()),
        DataValue::Text(text) => JsonValue::Text(text.clone()),
        DataValue::Array(items) => JsonValue::Array(items.iter().map(data_to_json).collect()),
        DataValue::Object(fields) => JsonValue::Object(
            fields
                .iter()
                .map(|(name, value)| (name.clone(), data_to_json(value)))
                .collect(),
        ),
    }
}

fn bytes_to_value(bytes: &[u8]) -> Value {
    Value::List(bytes.iter().map(|byte| Value::Int(*byte as i64)).collect())
}

fn text_option(value: Option<String>) -> Value {
    match value {
        Some(text) => some_value(Value::Text(text)),
        None => none_value(),
    }
}

fn list_of_text(items: &[String]) -> Value {
    Value::List(items.iter().map(|item| Value::Text(item.clone())).collect())
}

// ---------------------------------------------------------------------------
// Static constructors on built-in types
// ---------------------------------------------------------------------------

pub(crate) fn eval_static(
    interp: &mut Interpreter,
    type_name: &str,
    method: &str,
    values: &[Value],
    span: Span,
) -> Option<Eval> {
    let _ = (interp, span);
    let result = match (type_name, method) {
        ("Regex", "new") => {
            let pattern = match text_at("Regex.new", values, 0) {
                Ok(pattern) => pattern,
                Err(signal) => return Some(Err(signal)),
            };
            match CompiledRegex::new(&pattern) {
                Ok(compiled) => Ok(ok_value(Value::Regex(Rc::new((pattern, compiled))))),
                Err(message) => Ok(err_value(parse_error(message))),
            }
        }
        ("ArgParser", "new") => {
            let name = match text_at("ArgParser.new", values, 0) {
                Ok(name) => name,
                Err(signal) => return Some(Err(signal)),
            };
            let description = match text_at("ArgParser.new", values, 1) {
                Ok(description) => description,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(Value::ArgParser(Box::new(CommandSpec::new(
                &name,
                &description,
            ))))
        }
        ("Float", "parse") => {
            let text = match text_at("Float.parse", values, 0) {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(match text.trim().parse::<f64>() {
                Ok(value) => ok_value(Value::Float(value)),
                Err(_) => err_value(parse_error(format!("`{text}` is not a number"))),
            })
        }
        ("Bool", "parse") => {
            let text = match text_at("Bool.parse", values, 0) {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(match text.trim().to_ascii_lowercase().as_str() {
                "true" => ok_value(Value::Bool(true)),
                "false" => ok_value(Value::Bool(false)),
                _ => err_value(parse_error(format!("`{text}` is not a Boolean"))),
            })
        }
        ("Json", "isValid") => {
            let text = match text_at("Json.isValid", values, 0) {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(Value::Bool(parse_json(&text).is_ok()))
        }
        ("Iterator", "new") => Ok(Value::Iterator(Box::new(stdlib::IterValue::from_values(
            Vec::new(),
        )))),
        ("Iterator", "of") => Ok(Value::Iterator(Box::new(stdlib::IterValue::from_values(
            values.to_vec(),
        )))),
        _ => return None,
    };
    Some(result)
}

// ---------------------------------------------------------------------------
// Namespace dispatch
// ---------------------------------------------------------------------------

pub(crate) fn eval_namespace(
    interp: &mut Interpreter,
    namespace: &str,
    name: &str,
    values: &[Value],
    span: Span,
) -> Option<Eval> {
    match namespace {
        "core" | "collections" => stdlib::eval_namespace(interp, namespace, name, values, span),
        "math" => stdlib::eval_math(interp, name, values),
        "data" => eval_data(name, values),
        "fs" => eval_fs_path(name, values),
        "time" => eval_time(name, values),
        "sys" => eval_sys(name, values),
        "cli" => eval_cli(interp, name, values, span),
        _ => None,
    }
}

fn eval_data(name: &str, values: &[Value]) -> Option<Eval> {
    let result = match name {
        "parseCsv" | "parseCsvWith" => {
            let text = match text_at("std.data.parseCsv", values, 0) {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            let parsed = if name == "parseCsvWith" {
                let delimiter = match text_at("std.data.parseCsvWith", values, 1) {
                    Ok(text) => text,
                    Err(signal) => return Some(Err(signal)),
                };
                let mut chars = delimiter.chars();
                match (chars.next(), chars.next()) {
                    (Some(ch), None) => data_formats::parse_csv_with_delimiter(&text, ch),
                    _ => Err("delimiter must be exactly one character".into()),
                }
            } else {
                data_formats::parse_csv(&text)
            };
            Ok(match parsed {
                Ok(rows) => ok_value(Value::List(
                    rows.into_iter()
                        .map(|row| Value::List(row.into_iter().map(Value::Text).collect()))
                        .collect(),
                )),
                Err(message) => err_value(parse_error(message)),
            })
        }
        "formatCsv" | "formatCsvWith" => {
            let rows = match text_rows("std.data.formatCsv", values.first()) {
                Ok(rows) => rows,
                Err(signal) => return Some(Err(signal)),
            };
            if name == "formatCsvWith" {
                let delimiter = match text_at("std.data.formatCsvWith", values, 1) {
                    Ok(text) => text,
                    Err(signal) => return Some(Err(signal)),
                };
                let mut chars = delimiter.chars();
                match (chars.next(), chars.next()) {
                    (Some(ch), None) => Ok(Value::Text(data_formats::format_csv_with_delimiter(
                        &rows, ch,
                    ))),
                    _ => {
                        return Some(Err(Signal::Panic(
                            "std.data.formatCsvWith needs a one-character delimiter".into(),
                        )))
                    }
                }
            } else {
                Ok(Value::Text(data_formats::format_csv(&rows)))
            }
        }
        "parseToml" => {
            let text = match text_at("std.data.parseToml", values, 0) {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(match data_formats::parse_toml(&text) {
                Ok(value) => ok_value(Value::Json(data_to_json(&value))),
                Err(message) => err_value(parse_error(message)),
            })
        }
        "formatToml" => {
            let Some(value) = values.first() else {
                return Some(Err(Signal::Panic(
                    "std.data.formatToml needs one value".into(),
                )));
            };
            Ok(match value_to_data(value) {
                Ok(data) => match data_formats::format_toml(&data) {
                    Ok(text) => ok_value(Value::Text(text)),
                    Err(message) => err_value(parse_error(message)),
                },
                Err(message) => err_value(parse_error(message)),
            })
        }
        "parseXml" => {
            let text = match text_at("std.data.parseXml", values, 0) {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(match data_formats::parse_xml(&text) {
                Ok(value) => ok_value(Value::Json(data_to_json(&value))),
                Err(message) => err_value(parse_error(message)),
            })
        }
        "formatXml" => {
            let Some(value) = values.first() else {
                return Some(Err(Signal::Panic(
                    "std.data.formatXml needs one value".into(),
                )));
            };
            Ok(match value_to_data(value) {
                Ok(data) => match data_formats::format_xml(&data) {
                    Ok(text) => ok_value(Value::Text(text)),
                    Err(message) => err_value(parse_error(message)),
                },
                Err(message) => err_value(parse_error(message)),
            })
        }
        _ => return None,
    };
    Some(result)
}

fn eval_fs_path(name: &str, values: &[Value]) -> Option<Eval> {
    let result = match name {
        "join" => {
            let first = match text_at("std.fs.join", values, 0) {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            let second = match text_at("std.fs.join", values, 1) {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(Value::Text(host_fs::join_path(&first, &second)))
        }
        "separator" => Ok(Value::Text(host_fs::separator().to_string())),
        "parent" => {
            let path = match text_at("std.fs.parent", values, 0) {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(text_option(host_fs::parent_path(&path)))
        }
        "fileName" => {
            let path = match text_at("std.fs.fileName", values, 0) {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(text_option(host_fs::file_name(&path)))
        }
        "fileStem" => {
            let path = match text_at("std.fs.fileStem", values, 0) {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(text_option(host_fs::file_stem(&path)))
        }
        "extension" => {
            let path = match text_at("std.fs.extension", values, 0) {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(text_option(host_fs::extension(&path)))
        }
        "isAbsolute" => {
            let path = match text_at("std.fs.isAbsolute", values, 0) {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(Value::Bool(host_fs::is_absolute_path(&path)))
        }
        "normalize" => {
            let path = match text_at("std.fs.normalize", values, 0) {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(Value::Text(host_fs::normalize_path(&path)))
        }
        "resolve" => {
            let base = match text_at("std.fs.resolve", values, 0) {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            let path = match text_at("std.fs.resolve", values, 1) {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(Value::Text(host_fs::resolve_path(&base, &path)))
        }
        "components" => {
            let path = match text_at("std.fs.components", values, 0) {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(list_of_text(&host_fs::path_components(&path)))
        }
        _ => return None,
    };
    Some(result)
}

fn eval_time(name: &str, values: &[Value]) -> Option<Eval> {
    let int = |index: usize, label: &str| -> Result<i64, Signal> {
        int_at(&format!("std.time.{label}"), values, index)
    };
    let result = match name {
        "formatIso" => {
            let millis = match int(0, name) {
                Ok(value) => value,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(Value::Text(time_support::format_iso(millis)))
        }
        "parseIso" => {
            let text = match text_at("std.time.parseIso", values, 0) {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(match time_support::parse_iso(&text) {
                Ok(millis) => ok_value(Value::Int(millis)),
                Err(message) => err_value(parse_error(message)),
            })
        }
        "formatDuration" => {
            let millis = match int(0, name) {
                Ok(value) => value,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(Value::Text(time_support::format_duration(millis)))
        }
        "year" | "month" | "day" | "hour" | "minute" | "second" | "millisecond" | "weekday"
        | "dayOfYear" => {
            let millis = match int(0, name) {
                Ok(value) => value,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(Value::Int(
                time_support::part(millis, name).unwrap_or_default(),
            ))
        }
        "isLeapYear" => {
            let year = match int(0, name) {
                Ok(value) => value,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(Value::Bool(time_support::is_leap_year(year)))
        }
        "daysInMonth" => {
            let year = match int(0, name) {
                Ok(value) => value,
                Err(signal) => return Some(Err(signal)),
            };
            let month = match int(1, name) {
                Ok(value) => value,
                Err(signal) => return Some(Err(signal)),
            };
            if !(1..=12).contains(&month) {
                return Some(Err(Signal::Panic(
                    "std.time.daysInMonth needs a month from 1 to 12".into(),
                )));
            }
            Ok(Value::Int(
                time_support::days_in_month(year, month as u32) as i64
            ))
        }
        "startOfDay" => {
            let millis = match int(0, name) {
                Ok(value) => value,
                Err(signal) => return Some(Err(signal)),
            };
            let day = 86_400_000i128;
            let start = (millis as i128).div_euclid(day) * day;
            Ok(Value::Int(start as i64))
        }
        "fromParts" => {
            let year = match int(0, name) {
                Ok(value) => value,
                Err(signal) => return Some(Err(signal)),
            };
            let month = match int(1, name) {
                Ok(value) => value,
                Err(signal) => return Some(Err(signal)),
            };
            let day = match int(2, name) {
                Ok(value) => value,
                Err(signal) => return Some(Err(signal)),
            };
            let hour = match int(3, name) {
                Ok(value) => value,
                Err(signal) => return Some(Err(signal)),
            };
            let minute = match int(4, name) {
                Ok(value) => value,
                Err(signal) => return Some(Err(signal)),
            };
            let second = match int(5, name) {
                Ok(value) => value,
                Err(signal) => return Some(Err(signal)),
            };
            let valid_month = (1..=12).contains(&month);
            let valid_day = valid_month
                && day >= 1
                && day <= time_support::days_in_month(year, month as u32) as i64;
            let valid_time =
                (0..24).contains(&hour) && (0..60).contains(&minute) && (0..=59).contains(&second);
            if !valid_day || !valid_time {
                Ok(err_value(parse_error(format!(
                    "invalid date or time: {year}-{month}-{day} {hour}:{minute}:{second}"
                ))))
            } else {
                match time_support::days_from_civil(year, month as u32, day as u32) {
                    Some(days) => {
                        let millis = days as i128 * 86_400_000
                            + hour as i128 * 3_600_000
                            + minute as i128 * 60_000
                            + second as i128 * 1_000;
                        match i64::try_from(millis) {
                            Ok(millis) => Ok(ok_value(Value::Int(millis))),
                            Err(_) => {
                                Ok(err_value(parse_error("timestamp is out of range".into())))
                            }
                        }
                    }
                    None => Ok(err_value(parse_error("invalid date".into()))),
                }
            }
        }
        _ => return None,
    };
    Some(result)
}

fn eval_sys(name: &str, values: &[Value]) -> Option<Eval> {
    let _ = values;
    let result = match name {
        "osName" => Ok(Value::Text(host_sys::os_name())),
        "arch" => Ok(Value::Text(host_sys::arch())),
        "family" => Ok(Value::Text(host_sys::family())),
        "pathSeparator" => Ok(Value::Text(host_sys::path_separator())),
        "lineSeparator" => Ok(Value::Text(host_sys::line_separator())),
        _ => return None,
    };
    Some(result)
}

fn style(text: &str, code: &str) -> Value {
    if text.is_empty() {
        Value::Text(String::new())
    } else {
        Value::Text(format!("\u{1b}[{code}m{text}\u{1b}[0m"))
    }
}

fn eval_cli(interp: &mut Interpreter, name: &str, values: &[Value], _span: Span) -> Option<Eval> {
    let result = match name {
        "bold" | "dim" | "underline" | "red" | "green" | "yellow" | "blue" | "magenta" | "cyan"
        | "white" | "gray" => {
            let code = match name {
                "bold" => "1",
                "dim" => "2",
                "underline" => "4",
                "red" => "31",
                "green" => "32",
                "yellow" => "33",
                "blue" => "34",
                "magenta" => "35",
                "cyan" => "36",
                "white" => "37",
                _ => "90",
            };
            let text = match text_at("std.cli.style", values, 0) {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(style(&text, code))
        }
        "colorEnabled" => Ok(Value::Bool(host_sys::color_enabled())),
        "table" => {
            let headers = match text_items("std.cli.table", values.first()) {
                Ok(headers) => headers,
                Err(signal) => return Some(Err(signal)),
            };
            let rows = match text_rows("std.cli.table", values.get(1)) {
                Ok(rows) => rows,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(Value::Text(cli_support::render_table(&headers, &rows)))
        }
        "progressBar" => {
            let label = match text_at("std.cli.progressBar", values, 0) {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            let done = match int_at("std.cli.progressBar", values, 1) {
                Ok(value) => value,
                Err(signal) => return Some(Err(signal)),
            };
            let total = match int_at("std.cli.progressBar", values, 2) {
                Ok(value) => value,
                Err(signal) => return Some(Err(signal)),
            };
            let width = match int_at("std.cli.progressBar", values, 3) {
                Ok(value) => usize::try_from(value).unwrap_or(0),
                Err(signal) => return Some(Err(signal)),
            };
            Ok(Value::Text(cli_support::progress_bar(
                &label, done, total, width,
            )))
        }
        "spinner" => {
            let frame = match int_at("std.cli.spinner", values, 0) {
                Ok(value) => value,
                Err(signal) => return Some(Err(signal)),
            };
            let label = match text_at("std.cli.spinner", values, 1) {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(Value::Text(cli_support::spinner(frame, &label)))
        }
        "clearLine" => Ok(Value::Text("\u{1b}[2K".into())),
        "clearScreen" => Ok(Value::Text("\u{1b}[2J\u{1b}[H".into())),
        "cursorUp" | "cursorDown" => {
            let count = match int_at("std.cli.cursor", values, 0) {
                Ok(value) => value,
                Err(signal) => return Some(Err(signal)),
            };
            let direction = if name == "cursorUp" { "A" } else { "B" };
            Ok(Value::Text(if count > 0 {
                format!("\u{1b}[{count}{direction}")
            } else {
                String::new()
            }))
        }
        "cursorToColumn" => {
            let column = match int_at("std.cli.cursorToColumn", values, 0) {
                Ok(value) => value,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(Value::Text(if column > 0 {
                format!("\u{1b}[{column}G")
            } else {
                String::new()
            }))
        }
        "confirm" => {
            let prompt = match text_at("std.cli.confirm", values, 0) {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            let default_yes = match values.get(1) {
                Some(Value::Bool(value)) => *value,
                Some(other) => {
                    return Some(Err(Signal::Panic(format!(
                        "std.cli.confirm needs a Bool default, found {}",
                        display_value(other)
                    ))))
                }
                None => {
                    return Some(Err(Signal::Panic(
                        "std.cli.confirm needs a default Bool".into(),
                    )))
                }
            };
            let suffix = if default_yes { "[Y/n]" } else { "[y/N]" };
            loop {
                interp.stdout.push_str(&format!("{prompt} {suffix} "));
                interp.flush_live_output();
                match interp.read_line_stripped() {
                    Ok(Some(line)) => {
                        let answer = line.trim().to_ascii_lowercase();
                        if answer.is_empty() {
                            return Some(Ok(Value::Bool(default_yes)));
                        }
                        match answer.as_str() {
                            "y" | "yes" | "true" => return Some(Ok(Value::Bool(true))),
                            "n" | "no" | "false" => return Some(Ok(Value::Bool(false))),
                            _ => {
                                interp.stdout.push_str("Please answer yes or no.\n");
                                interp.flush_live_output();
                            }
                        }
                    }
                    Ok(None) => return Some(Ok(Value::Bool(default_yes))),
                    Err(error) => {
                        return Some(Err(Signal::Panic(format!("std.cli.confirm: {error}"))))
                    }
                }
            }
        }
        "select" => {
            let title = match text_at("std.cli.select", values, 0) {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            let options = match text_items("std.cli.select", values.get(1)) {
                Ok(options) => options,
                Err(signal) => return Some(Err(signal)),
            };
            if !title.is_empty() {
                interp.stdout.push_str(&title);
                interp.stdout.push('\n');
            }
            for (index, option) in options.iter().enumerate() {
                interp
                    .stdout
                    .push_str(&format!("  {}) {option}\n", index + 1));
            }
            interp.stdout.push_str("> ");
            interp.flush_live_output();
            match interp.read_line_stripped() {
                Ok(Some(line)) => match line.trim().parse::<usize>() {
                    Ok(choice) if choice >= 1 && choice <= options.len() => {
                        Ok(some_value(Value::Int(choice as i64 - 1)))
                    }
                    _ => Ok(none_value()),
                },
                Ok(None) => Ok(none_value()),
                Err(error) => Err(Signal::Panic(format!("std.cli.select: {error}"))),
            }
        }
        _ => return None,
    };
    Some(result)
}

// ---------------------------------------------------------------------------
// Builtin methods for host-facing types and capabilities
// ---------------------------------------------------------------------------

pub(crate) fn eval_method(
    interp: &mut Interpreter,
    receiver: &mut Value,
    name: &str,
    args: &[Value],
    span: Span,
) -> Option<Eval> {
    let _ = span;
    match receiver {
        Value::Regex(regex) => {
            let compiled = regex.1.clone();
            let source = regex.0.clone();
            return match name {
                "pattern" => Some(Ok(Value::Text(source))),
                "groupCount" => Some(Ok(Value::Int(compiled.group_count() as i64))),
                "isMatch" => {
                    let text = match text_at("Regex.isMatch", args, 0) {
                        Ok(text) => text,
                        Err(signal) => return Some(Err(signal)),
                    };
                    Some(Ok(Value::Bool(compiled.is_match(&text))))
                }
                "find" | "findIndex" => {
                    let text = match text_at("Regex.find", args, 0) {
                        Ok(text) => text,
                        Err(signal) => return Some(Err(signal)),
                    };
                    Some(Ok(match compiled.find(&text) {
                        Some(found) if name == "find" => some_value(Value::Text(found.text)),
                        Some(found) => some_value(Value::Int(found.start as i64)),
                        None => none_value(),
                    }))
                }
                "findAll" => {
                    let text = match text_at("Regex.findAll", args, 0) {
                        Ok(text) => text,
                        Err(signal) => return Some(Err(signal)),
                    };
                    Some(Ok(Value::List(
                        compiled
                            .find_all(&text)
                            .into_iter()
                            .map(|found| Value::Text(found.text))
                            .collect(),
                    )))
                }
                "replace" => {
                    let text = match text_at("Regex.replace", args, 0) {
                        Ok(text) => text,
                        Err(signal) => return Some(Err(signal)),
                    };
                    let replacement = match text_at("Regex.replace", args, 1) {
                        Ok(text) => text,
                        Err(signal) => return Some(Err(signal)),
                    };
                    Some(Ok(Value::Text(compiled.replace_all(&text, &replacement))))
                }
                "split" => {
                    let text = match text_at("Regex.split", args, 0) {
                        Ok(text) => text,
                        Err(signal) => return Some(Err(signal)),
                    };
                    Some(Ok(Value::List(
                        compiled.split(&text).into_iter().map(Value::Text).collect(),
                    )))
                }
                _ => None,
            };
        }
        Value::File(id) => {
            let id = *id;
            let closed = id >= interp.files.len() || interp.files[id].is_none();
            return match name {
                "isClosed" => Some(Ok(Value::Bool(closed))),
                "readLine" => {
                    let Some(handle) = file_handle(interp, id) else {
                        return Some(Ok(err_value(io_error_other("the file is closed"))));
                    };
                    match handle.read_line() {
                        Ok(Some(line)) => Some(Ok(ok_value(some_value(Value::Text(
                            strip_line_ending(&line).to_string(),
                        ))))),
                        Ok(None) => Some(Ok(ok_value(none_value()))),
                        Err(error) => Some(Ok(err_value(io_error(&error)))),
                    }
                }
                "readAll" => {
                    let Some(handle) = file_handle(interp, id) else {
                        return Some(Ok(err_value(io_error_other("the file is closed"))));
                    };
                    match handle.read_all() {
                        Ok(text) => Some(Ok(ok_value(Value::Text(text)))),
                        Err(error) => Some(Ok(err_value(io_error(&error)))),
                    }
                }
                "readBytes" => {
                    let Some(Value::Int(max)) = args.first() else {
                        return Some(Err(Signal::Panic(
                            "File.readBytes needs an Int byte count".into(),
                        )));
                    };
                    if *max < 0 {
                        return Some(Err(Signal::Panic(
                            "File.readBytes needs a non-negative byte count".into(),
                        )));
                    }
                    let max = usize::try_from(*max).unwrap_or(usize::MAX);
                    let Some(handle) = file_handle(interp, id) else {
                        return Some(Ok(err_value(io_error_other("the file is closed"))));
                    };
                    match handle.read_bytes(max) {
                        Ok(bytes) => Some(Ok(ok_value(bytes_to_value(&bytes)))),
                        Err(error) => Some(Ok(err_value(io_error(&error)))),
                    }
                }
                "write" | "writeLine" => {
                    let text = match text_at("File.write", args, 0) {
                        Ok(text) => text,
                        Err(signal) => return Some(Err(signal)),
                    };
                    let Some(handle) = file_handle(interp, id) else {
                        return Some(Ok(err_value(io_error_other("the file is closed"))));
                    };
                    let result = handle.write(&text).and_then(|_| {
                        if name == "writeLine" {
                            handle.write("\n")
                        } else {
                            Ok(())
                        }
                    });
                    Some(Ok(match result {
                        Ok(()) => ok_value(Value::Unit),
                        Err(error) => err_value(io_error(&error)),
                    }))
                }
                "writeBytes" => {
                    let bytes = match bytes_from_value("File.writeBytes", args.first()) {
                        Ok(bytes) => bytes,
                        Err(error) => return Some(Ok(err_value(error))),
                    };
                    let Some(handle) = file_handle(interp, id) else {
                        return Some(Ok(err_value(io_error_other("the file is closed"))));
                    };
                    Some(Ok(match handle.write_bytes(&bytes) {
                        Ok(()) => ok_value(Value::Unit),
                        Err(error) => err_value(io_error(&error)),
                    }))
                }
                "flush" | "close" => {
                    let Some(handle) = file_handle(interp, id) else {
                        return Some(Ok(err_value(io_error_other("the file is closed"))));
                    };
                    let result = if name == "close" {
                        handle.close()
                    } else {
                        handle.flush()
                    };
                    let value = match result {
                        Ok(()) => ok_value(Value::Unit),
                        Err(error) => err_value(io_error(&error)),
                    };
                    if name == "close" && value_is_ok(&value) && id < interp.files.len() {
                        interp.files[id] = None;
                    }
                    Some(Ok(value))
                }
                _ => None,
            };
        }
        Value::ArgParser(spec) => {
            return match name {
                "flag" | "option" => {
                    let long = match text_at("ArgParser.flag", args, 0) {
                        Ok(text) => text,
                        Err(signal) => return Some(Err(signal)),
                    };
                    let short = match text_at("ArgParser.flag", args, 1) {
                        Ok(text) => text,
                        Err(signal) => return Some(Err(signal)),
                    };
                    let help = match text_at("ArgParser.flag", args, 2) {
                        Ok(text) => text,
                        Err(signal) => return Some(Err(signal)),
                    };
                    let short = if short.is_empty() {
                        None
                    } else {
                        Some(short.as_str())
                    };
                    if name == "flag" {
                        spec.add_flag(&long, short, &help);
                    } else {
                        spec.add_option(&long, short, &help);
                    }
                    Some(Ok(Value::Unit))
                }
                "positional" => {
                    let positional = match text_at("ArgParser.positional", args, 0) {
                        Ok(text) => text,
                        Err(signal) => return Some(Err(signal)),
                    };
                    let help = match text_at("ArgParser.positional", args, 1) {
                        Ok(text) => text,
                        Err(signal) => return Some(Err(signal)),
                    };
                    let required = match args.get(2) {
                        Some(Value::Bool(value)) => *value,
                        Some(other) => {
                            return Some(Err(Signal::Panic(format!(
                                "ArgParser.positional needs a Bool, found {}",
                                display_value(other)
                            ))))
                        }
                        None => {
                            return Some(Err(Signal::Panic(
                                "ArgParser.positional needs a Bool required flag".into(),
                            )))
                        }
                    };
                    spec.add_positional(&positional, &help, required);
                    Some(Ok(Value::Unit))
                }
                "command" => {
                    let command = match text_at("ArgParser.command", args, 0) {
                        Ok(text) => text,
                        Err(signal) => return Some(Err(signal)),
                    };
                    let description = match text_at("ArgParser.command", args, 1) {
                        Ok(text) => text,
                        Err(signal) => return Some(Err(signal)),
                    };
                    let Some(Value::ArgParser(sub)) = args.get(2) else {
                        return Some(Err(Signal::Panic(
                            "ArgParser.command needs an ArgParser".into(),
                        )));
                    };
                    let mut sub = sub.clone();
                    sub.name = command;
                    sub.description = description;
                    spec.add_subcommand((*sub).clone());
                    Some(Ok(Value::Unit))
                }
                "help" => Some(Ok(Value::Text(spec.help()))),
                "parse" => {
                    let arguments = match text_items("ArgParser.parse", args.first()) {
                        Ok(arguments) => arguments,
                        Err(signal) => return Some(Err(signal)),
                    };
                    Some(Ok(match spec.parse(&arguments) {
                        Ok(parsed) => ok_value(Value::ParsedArgs(Box::new(parsed))),
                        Err(message) => err_value(parse_error(message)),
                    }))
                }
                _ => None,
            };
        }
        Value::ParsedArgs(parsed) => {
            return match name {
                "flag" => {
                    let key = match text_at("ParsedArgs.flag", args, 0) {
                        Ok(text) => text,
                        Err(signal) => return Some(Err(signal)),
                    };
                    Some(Ok(Value::Bool(parsed.flag(&key))))
                }
                "option" => {
                    let key = match text_at("ParsedArgs.option", args, 0) {
                        Ok(text) => text,
                        Err(signal) => return Some(Err(signal)),
                    };
                    Some(Ok(text_option(parsed.option(&key).map(str::to_string))))
                }
                "optionOr" => {
                    let key = match text_at("ParsedArgs.optionOr", args, 0) {
                        Ok(text) => text,
                        Err(signal) => return Some(Err(signal)),
                    };
                    let fallback = match text_at("ParsedArgs.optionOr", args, 1) {
                        Ok(text) => text,
                        Err(signal) => return Some(Err(signal)),
                    };
                    Some(Ok(Value::Text(
                        parsed.option(&key).map(str::to_string).unwrap_or(fallback),
                    )))
                }
                "optionAll" => {
                    let key = match text_at("ParsedArgs.optionAll", args, 0) {
                        Ok(text) => text,
                        Err(signal) => return Some(Err(signal)),
                    };
                    Some(Ok(list_of_text(
                        &parsed
                            .option_all(&key)
                            .into_iter()
                            .map(str::to_string)
                            .collect::<Vec<_>>(),
                    )))
                }
                "positional" => {
                    let index = match int_at("ParsedArgs.positional", args, 0) {
                        Ok(value) => value,
                        Err(signal) => return Some(Err(signal)),
                    };
                    Some(Ok(
                        match usize::try_from(index)
                            .ok()
                            .and_then(|index| parsed.positional(index))
                        {
                            Some(text) => some_value(Value::Text(text.to_string())),
                            None => none_value(),
                        },
                    ))
                }
                "positionals" => Some(Ok(list_of_text(&parsed.positionals().to_vec()))),
                "command" => Some(Ok(text_option(parsed.command().map(str::to_string)))),
                "commandArgs" => Some(Ok(match parsed.subcommand() {
                    Some(sub) => some_value(Value::ParsedArgs(Box::new((*sub).clone()))),
                    None => none_value(),
                })),
                "help" => Some(Ok(Value::Bool(parsed.help()))),
                _ => None,
            };
        }
        Value::ProcessOutput(output) => {
            return match name {
                "exitCode" => Some(Ok(Value::Int(output.exit_code))),
                "success" => Some(Ok(Value::Bool(output.exit_code == 0))),
                "stdout" => Some(Ok(Value::Text(output.stdout.clone()))),
                "stderr" => Some(Ok(Value::Text(output.stderr.clone()))),
                _ => None,
            };
        }
        Value::Capability(capability) => {
            let capability = capability.clone();
            return eval_capability_method(interp, &capability, name, args);
        }
        _ => {}
    }
    None
}

fn file_handle<'a>(interp: &'a mut Interpreter, id: usize) -> Option<&'a mut host_fs::OpenFile> {
    interp.files.get_mut(id).and_then(|slot| slot.as_mut())
}

fn value_is_ok(value: &Value) -> bool {
    matches!(
        value,
        Value::Enum {
            type_name,
            variant,
            ..
        } if type_name == "Result" && variant == "Ok"
    )
}

fn eval_capability_method(
    interp: &mut Interpreter,
    capability: &str,
    name: &str,
    args: &[Value],
) -> Option<Eval> {
    let result: Eval = match (capability, name) {
        // ----- Fs -----
        ("Fs", "readBytes") => {
            let path = match text_at("fs.readBytes", args, 0) {
                Ok(path) => path,
                Err(signal) => return Some(Err(signal)),
            };
            match host_fs::read_bytes(&path) {
                Ok(bytes) => Ok(ok_value(bytes_to_value(&bytes))),
                Err(error) => Ok(err_value(io_error(&error))),
            }
        }
        ("Fs", "writeBytes") => {
            let path = match text_at("fs.writeBytes", args, 0) {
                Ok(path) => path,
                Err(signal) => return Some(Err(signal)),
            };
            let bytes = match bytes_from_value("fs.writeBytes", args.get(1)) {
                Ok(bytes) => bytes,
                Err(error) => return Some(Ok(err_value(error))),
            };
            Ok(match host_fs::write_bytes(&path, &bytes) {
                Ok(()) => ok_value(Value::Unit),
                Err(error) => err_value(io_error(&error)),
            })
        }
        ("Fs", "appendText") => {
            let path = match text_at("fs.appendText", args, 0) {
                Ok(path) => path,
                Err(signal) => return Some(Err(signal)),
            };
            let text = match text_at("fs.appendText", args, 1) {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(match host_fs::append_text(&path, &text) {
                Ok(()) => ok_value(Value::Unit),
                Err(error) => err_value(io_error(&error)),
            })
        }
        ("Fs", "copy") | ("Fs", "rename") => {
            let from = match text_at("fs.copy", args, 0) {
                Ok(path) => path,
                Err(signal) => return Some(Err(signal)),
            };
            let to = match text_at("fs.copy", args, 1) {
                Ok(path) => path,
                Err(signal) => return Some(Err(signal)),
            };
            let outcome = if name == "copy" {
                host_fs::copy_path(&from, &to)
            } else {
                host_fs::rename_path(&from, &to)
            };
            Ok(match outcome {
                Ok(()) => ok_value(Value::Unit),
                Err(error) => err_value(io_error(&error)),
            })
        }
        ("Fs", "removeFile") => {
            let path = match text_at("fs.removeFile", args, 0) {
                Ok(path) => path,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(match host_fs::remove_file(&path) {
                Ok(()) => ok_value(Value::Unit),
                Err(error) => err_value(io_error(&error)),
            })
        }
        ("Fs", "removeDir") => {
            let path = match text_at("fs.removeDir", args, 0) {
                Ok(path) => path,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(match host_fs::remove_dir(&path) {
                Ok(()) => ok_value(Value::Unit),
                Err(error) => err_value(io_error(&error)),
            })
        }
        ("Fs", "removeDirAll") => {
            let path = match text_at("fs.removeDirAll", args, 0) {
                Ok(path) => path,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(match host_fs::remove_dir_all(&path) {
                Ok(()) => ok_value(Value::Unit),
                Err(error) => err_value(io_error(&error)),
            })
        }
        ("Fs", "createDir") => {
            let path = match text_at("fs.createDir", args, 0) {
                Ok(path) => path,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(match host_fs::create_dir(&path) {
                Ok(()) => ok_value(Value::Unit),
                Err(error) => err_value(io_error(&error)),
            })
        }
        ("Fs", "createDirAll") => {
            let path = match text_at("fs.createDirAll", args, 0) {
                Ok(path) => path,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(match host_fs::create_dir_all(&path) {
                Ok(()) => ok_value(Value::Unit),
                Err(error) => err_value(io_error(&error)),
            })
        }
        ("Fs", "listDir") => {
            let path = match text_at("fs.listDir", args, 0) {
                Ok(path) => path,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(match host_fs::list_dir(&path) {
                Ok(names) => ok_value(list_of_text(&names)),
                Err(error) => err_value(io_error(&error)),
            })
        }
        ("Fs", "walk") => {
            let path = match text_at("fs.walk", args, 0) {
                Ok(path) => path,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(match host_fs::walk_dir(&path) {
                Ok(names) => ok_value(list_of_text(&names)),
                Err(error) => err_value(io_error(&error)),
            })
        }
        ("Fs", "isFile") => {
            let path = match text_at("fs.isFile", args, 0) {
                Ok(path) => path,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(Value::Bool(host_fs::is_file(&path)))
        }
        ("Fs", "isDir") => {
            let path = match text_at("fs.isDir", args, 0) {
                Ok(path) => path,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(Value::Bool(host_fs::is_dir(&path)))
        }
        ("Fs", "isReadOnly") => {
            let path = match text_at("fs.isReadOnly", args, 0) {
                Ok(path) => path,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(Value::Bool(host_fs::is_read_only(&path)))
        }
        ("Fs", "size") => {
            let path = match text_at("fs.size", args, 0) {
                Ok(path) => path,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(match host_fs::file_size(&path) {
                Ok(size) => ok_value(Value::Int(size as i64)),
                Err(error) => err_value(io_error(&error)),
            })
        }
        ("Fs", "modifiedMillis") => {
            let path = match text_at("fs.modifiedMillis", args, 0) {
                Ok(path) => path,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(match host_fs::modified_millis(&path) {
                Ok(millis) => ok_value(Value::Int(millis as i64)),
                Err(error) => err_value(io_error(&error)),
            })
        }
        ("Fs", "setReadOnly") => {
            let path = match text_at("fs.setReadOnly", args, 0) {
                Ok(path) => path,
                Err(signal) => return Some(Err(signal)),
            };
            let read_only = match args.get(1) {
                Some(Value::Bool(value)) => *value,
                _ => {
                    return Some(Err(Signal::Panic(
                        "fs.setReadOnly needs a Bool flag".into(),
                    )))
                }
            };
            Ok(match host_fs::set_read_only(&path, read_only) {
                Ok(()) => ok_value(Value::Unit),
                Err(error) => err_value(io_error(&error)),
            })
        }
        ("Fs", "openRead") | ("Fs", "openWrite") | ("Fs", "openAppend") => {
            let path = match text_at("fs.openRead", args, 0) {
                Ok(path) => path,
                Err(signal) => return Some(Err(signal)),
            };
            let opened = if name == "openRead" {
                host_fs::OpenFile::open_read(&path)
            } else {
                host_fs::OpenFile::open_write(&path, name == "openAppend")
            };
            Ok(match opened {
                Ok(handle) => {
                    interp.files.push(Some(handle));
                    ok_value(Value::File(interp.files.len() - 1))
                }
                Err(error) => err_value(io_error(&error)),
            })
        }
        // ----- Args -----
        ("Args", "all") => Ok(Value::List(
            interp
                .args
                .iter()
                .map(|argument| Value::Text(argument.clone()))
                .collect(),
        )),
        ("Args", "isEmpty") => Ok(Value::Bool(interp.args.is_empty())),
        ("Args", "contains") => {
            let needle = match text_at("args.contains", args, 0) {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(Value::Bool(interp.args.iter().any(|item| item == &needle)))
        }
        ("Args", "first") => Ok(match interp.args.first() {
            Some(argument) => some_value(Value::Text(argument.clone())),
            None => none_value(),
        }),
        // ----- Env -----
        ("Env", "get") => {
            let key = match text_at("env.get", args, 0) {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(text_option(host_sys::env_get(&key)))
        }
        ("Env", "getOrElse") => {
            let key = match text_at("env.getOrElse", args, 0) {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            let fallback = match text_at("env.getOrElse", args, 1) {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(Value::Text(host_sys::env_get(&key).unwrap_or(fallback)))
        }
        ("Env", "contains") => {
            let key = match text_at("env.contains", args, 0) {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(Value::Bool(host_sys::env_get(&key).is_some()))
        }
        ("Env", "entries") => Ok(Value::List(
            host_sys::env_entries()
                .into_iter()
                .map(|(key, value)| Value::Tuple(vec![Value::Text(key), Value::Text(value)]))
                .collect(),
        )),
        // ----- Process -----
        ("Process", "run") => {
            let program = match text_at("process.run", args, 0) {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            let arguments = match text_items("process.run", args.get(1)) {
                Ok(items) => items,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(match host_sys::run_process(&program, &arguments) {
                Ok(output) => ok_value(Value::ProcessOutput(Box::new(output))),
                Err(error) => err_value(io_error(&error)),
            })
        }
        ("Process", "exit") => {
            let code = match args.first() {
                Some(Value::Int(value)) => match i32::try_from(*value) {
                    Ok(code) => code,
                    Err(_) => {
                        return Some(Err(Signal::Panic(
                            "process.exit needs an exit code that fits in 32 bits".into(),
                        )))
                    }
                },
                _ => return Some(Err(Signal::Panic("process.exit needs an Int".into()))),
            };
            return Some(Err(Signal::Exit(code)));
        }
        ("Process", "id") => Ok(Value::Int(host_sys::process_id())),
        // ----- System -----
        ("System", "osName") => Ok(Value::Text(host_sys::os_name())),
        ("System", "arch") => Ok(Value::Text(host_sys::arch())),
        ("System", "family") => Ok(Value::Text(host_sys::family())),
        ("System", "pathSeparator") => Ok(Value::Text(host_sys::path_separator())),
        ("System", "lineSeparator") => Ok(Value::Text(host_sys::line_separator())),
        ("System", "tempDir") => Ok(Value::Text(host_sys::temp_dir())),
        ("System", "executablePath") => Ok(text_option(host_sys::executable_path())),
        ("System", "currentDir") => Ok(match host_sys::current_dir() {
            Ok(path) => ok_value(Value::Text(path)),
            Err(error) => err_value(io_error(&error)),
        }),
        // ----- Clock -----
        ("Clock", "nowSeconds") => Ok(Value::Int(host_sys::now_millis().div_euclid(1000))),
        ("Clock", "monotonicMillis") => Ok(Value::Int(host_sys::monotonic_millis())),
        ("Clock", "sleep") => {
            let millis = match args.first() {
                Some(Value::Int(value)) => *value,
                _ => return Some(Err(Signal::Panic("clock.sleep needs an Int".into()))),
            };
            if millis < 0 {
                return Some(Err(Signal::Panic(
                    "clock.sleep needs a non-negative duration".into(),
                )));
            }
            host_sys::sleep_millis(millis as u64);
            Ok(Value::Unit)
        }
        _ => return None,
    };
    Some(result)
}
