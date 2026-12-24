//! Runtime for the extended standard library: cryptography, cooperative
//! concurrency, networking, reflection, debugging, testing, benchmarking,
//! databases, media, GUI, trait defaults, and the new I/O, filesystem, time,
//! data and system APIs.

use super::*;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicI64, Ordering};

// ---------------------------------------------------------------------------
// Resource wrapper types stored in `Value`
// ---------------------------------------------------------------------------

/// Backing store for a `BufferedReader`.
#[derive(Debug)]
pub(crate) enum BufferedInput {
    File(usize),
    Memory { text: String, pos: usize },
}

/// Backing store for a `BufferedWriter`.
#[derive(Debug)]
pub(crate) enum BufferedOutput {
    File(usize),
    Memory(Vec<u8>),
}

/// A JSON document database plus its optional persistence path.
#[derive(Debug)]
pub(crate) struct DatabaseHandle {
    pub store: db_impl::Store,
    pub path: Option<String>,
}

/// A cooperative message channel.
#[derive(Debug)]
pub(crate) struct ChannelState {
    pub queue: VecDeque<Value>,
    pub closed: bool,
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct NetStream {
    pub reader: std::io::BufReader<std::net::TcpStream>,
    pub writer: std::net::TcpStream,
}

#[cfg(target_arch = "wasm32")]
pub(crate) struct NetStream;

impl std::fmt::Debug for NetStream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "<TcpStream>")
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct NetListener {
    pub listener: std::net::TcpListener,
}

#[cfg(target_arch = "wasm32")]
pub(crate) struct NetListener;

impl std::fmt::Debug for NetListener {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "<TcpListener>")
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct UdpSocketState {
    pub socket: std::net::UdpSocket,
    pub last_peer: Option<String>,
}

#[cfg(target_arch = "wasm32")]
pub(crate) struct UdpSocketState;

impl std::fmt::Debug for UdpSocketState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "<UdpSocket>")
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct ChildState {
    pub child: std::process::Child,
    pub stdin: Option<std::process::ChildStdin>,
    pub stdout: Option<std::io::BufReader<std::process::ChildStdout>>,
    pub stderr: Option<std::io::BufReader<std::process::ChildStderr>>,
    pub exited: Option<i32>,
}

#[cfg(target_arch = "wasm32")]
pub(crate) struct ChildState;

impl std::fmt::Debug for ChildState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "<Child>")
    }
}

/// A lightweight, deterministic FNV-1a hash over a value's structural bytes.
pub(crate) fn hash_value(value: &Value) -> i64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    let mut mix = |byte: u8| {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    };
    match value {
        Value::Unit => mix(0),
        Value::Int(number) => {
            mix(1);
            for byte in number.to_le_bytes() {
                mix(byte);
            }
        }
        Value::Float(number) => {
            mix(2);
            for byte in number.to_bits().to_le_bytes() {
                mix(byte);
            }
        }
        Value::Bool(flag) => {
            mix(3);
            mix(*flag as u8);
        }
        Value::Char(ch) => {
            mix(4);
            for byte in (*ch as u32).to_le_bytes() {
                mix(byte);
            }
        }
        Value::Text(text) => {
            mix(5);
            for byte in text.as_bytes() {
                mix(*byte);
            }
        }
        Value::Bytes(bytes) => {
            mix(6);
            for byte in bytes {
                mix(*byte);
            }
        }
        Value::List(items) | Value::Array(items) | Value::Tuple(items) => {
            mix(7);
            mix(items.len() as u8);
            for item in items {
                let nested = hash_value(item);
                for byte in nested.to_le_bytes() {
                    mix(byte);
                }
            }
        }
        Value::Set(items) => {
            mix(8);
            let mut hashes: Vec<i64> = items.iter().map(hash_value).collect();
            hashes.sort_unstable();
            for nested in hashes {
                for byte in nested.to_le_bytes() {
                    mix(byte);
                }
            }
        }
        Value::Map(entries) => {
            mix(9);
            let mut hashes: Vec<(i64, i64)> = entries
                .iter()
                .map(|(key, value)| (hash_value(key), hash_value(value)))
                .collect();
            hashes.sort_unstable();
            for (key, value) in hashes {
                for byte in key.to_le_bytes().into_iter().chain(value.to_le_bytes()) {
                    mix(byte);
                }
            }
        }
        Value::Queue(items) | Value::Deque(items) => {
            mix(10);
            for item in items {
                for byte in hash_value(item).to_le_bytes() {
                    mix(byte);
                }
            }
        }
        Value::Stack(items) => {
            mix(11);
            for item in items {
                for byte in hash_value(item).to_le_bytes() {
                    mix(byte);
                }
            }
        }
        Value::Struct { type_name, fields } => {
            mix(12);
            for byte in type_name.as_bytes() {
                mix(*byte);
            }
            for (name, value) in fields {
                for byte in name.as_bytes() {
                    mix(*byte);
                }
                for byte in hash_value(value).to_le_bytes() {
                    mix(byte);
                }
            }
        }
        Value::Enum {
            type_name,
            variant,
            fields,
        } => {
            mix(13);
            for byte in type_name.as_bytes().iter().chain(variant.as_bytes()) {
                mix(*byte);
            }
            for (name, value) in fields {
                for byte in name.as_bytes() {
                    mix(*byte);
                }
                for byte in hash_value(value).to_le_bytes() {
                    mix(byte);
                }
            }
        }
        Value::Record(fields) => {
            mix(14);
            for (name, value) in fields {
                for byte in name.as_bytes() {
                    mix(*byte);
                }
                for byte in hash_value(value).to_le_bytes() {
                    mix(byte);
                }
            }
        }
        Value::Duration(nanos) => {
            mix(16);
            for byte in nanos.to_le_bytes() {
                mix(byte);
            }
        }
        Value::DateTime {
            millis,
            offset_minutes,
        } => {
            mix(17);
            for byte in millis.to_le_bytes() {
                mix(byte);
            }
            for byte in offset_minutes.to_le_bytes() {
                mix(byte);
            }
        }
        other => {
            mix(99);
            for byte in display_value(other).as_bytes() {
                mix(*byte);
            }
        }
    }
    hash as i64
}

// ---------------------------------------------------------------------------
// Shared helpers
// ---------------------------------------------------------------------------

pub(crate) fn media_error(kind: &str, message: impl Into<String>) -> Value {
    err_value(Value::Enum {
        type_name: "MediaError".into(),
        variant: kind.into(),
        fields: vec![("message".into(), Value::Text(message.into()))],
    })
}

pub(crate) fn db_error(kind: &str, message: impl Into<String>) -> Value {
    err_value(Value::Enum {
        type_name: "DbError".into(),
        variant: kind.into(),
        fields: vec![("message".into(), Value::Text(message.into()))],
    })
}

pub(crate) fn net_error(kind: &str, message: impl Into<String>) -> Value {
    err_value(Value::Enum {
        type_name: "NetError".into(),
        variant: kind.into(),
        fields: vec![("message".into(), Value::Text(message.into()))],
    })
}

fn io_err(message: impl Into<String>) -> Value {
    err_value(Value::Enum {
        type_name: "IOError".into(),
        variant: "Other".into(),
        fields: vec![("message".into(), Value::Text(message.into()))],
    })
}

fn option_payload(value: &Value) -> Option<Option<Value>> {
    if let Value::Enum {
        type_name,
        variant,
        fields,
    } = value
    {
        if type_name == "Option" {
            if variant == "Some" {
                return Some(fields.first().map(|(_, value)| value.clone()));
            }
            if variant == "None" {
                return Some(None);
            }
        }
    }
    None
}

fn text_arg(values: &[Value], index: usize, label: &str) -> Result<String, Signal> {
    match values.get(index) {
        Some(Value::Text(text)) => Ok(text.clone()),
        Some(other) => Err(Signal::Panic(format!(
            "{label} needs Text at position {}, found {}",
            index + 1,
            display_value(other)
        ))),
        None => Err(Signal::Panic(format!(
            "{label} needs a Text argument at position {}",
            index + 1
        ))),
    }
}

fn int_arg(values: &[Value], index: usize, label: &str) -> Result<i64, Signal> {
    match values.get(index) {
        Some(Value::Int(value)) => Ok(*value),
        Some(other) => Err(Signal::Panic(format!(
            "{label} needs Int at position {}, found {}",
            index + 1,
            display_value(other)
        ))),
        None => Err(Signal::Panic(format!(
            "{label} needs an Int argument at position {}",
            index + 1
        ))),
    }
}

fn bool_arg(values: &[Value], index: usize, label: &str) -> Result<bool, Signal> {
    match values.get(index) {
        Some(Value::Bool(value)) => Ok(*value),
        _ => Err(Signal::Panic(format!(
            "{label} needs Bool at position {}",
            index + 1
        ))),
    }
}

fn float_arg(values: &[Value], index: usize, label: &str) -> Result<f64, Signal> {
    match values.get(index) {
        Some(Value::Float(value)) => Ok(*value),
        Some(Value::Int(value)) => Ok(*value as f64),
        _ => Err(Signal::Panic(format!(
            "{label} needs Float at position {}",
            index + 1
        ))),
    }
}

fn int_list_arg(values: &[Value], index: usize, label: &str) -> Result<Vec<i64>, Signal> {
    match values.get(index) {
        Some(Value::List(items)) | Some(Value::Array(items)) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                match item {
                    Value::Int(value) => out.push(*value),
                    Value::Char(ch) => out.push(*ch as i64),
                    other => {
                        return Err(Signal::Panic(format!(
                            "{label} needs Int elements, found {}",
                            display_value(other)
                        )))
                    }
                }
            }
            Ok(out)
        }
        _ => Err(Signal::Panic(format!(
            "{label} needs a List<Int> at position {}",
            index + 1
        ))),
    }
}

fn bytes_from_list(list: &[i64]) -> Vec<u8> {
    list.iter().map(|value| *value as u8).collect()
}

fn int_list_from_bytes(bytes: &[u8]) -> Value {
    Value::List(bytes.iter().map(|byte| Value::Int(*byte as i64)).collect())
}

/// Call a free-standing function declaration with a receiver passed as `self`.
/// The receiver is updated in place when the method declares `mut Self`.
pub(crate) fn call_method_decl(
    interp: &mut Interpreter,
    function: &FnDecl,
    receiver: &mut Value,
    args: Vec<Value>,
    _span: Span,
) -> Eval {
    if function.params.is_empty() {
        return interp.call_decl(function, args, vec![None; function.params.len()]);
    }
    let temp = {
        interp.tmp_counter += 1;
        format!("__morrow_tmp_{}", interp.tmp_counter)
    };
    interp.push_scope();
    interp.declare(&temp, receiver.clone());
    let mut values = vec![receiver.clone()];
    values.extend(args);
    let mut write_backs = vec![None; function.params.len()];
    if function
        .params
        .first()
        .is_some_and(|param| param.mode == ParamMode::Write)
    {
        write_backs[0] = Some((temp.clone(), Vec::new()));
    }
    let result = interp.call_decl(function, values, write_backs);
    let updated = interp.lookup(&temp).unwrap_or_else(|| receiver.clone());
    interp.pop_scope();
    *receiver = updated;
    result
}

fn find_trait_method_decl(interp: &Interpreter, receiver: &Value, name: &str) -> Option<FnDecl> {
    let type_name = value_type_name(receiver);
    if let Some(method) = interp.methods.get(&(type_name.clone(), name.to_string())) {
        return Some(method.clone());
    }
    let traits = interp
        .trait_impls
        .get(&type_name)
        .cloned()
        .unwrap_or_default();
    for trait_name in traits {
        if let Some(method) = interp
            .trait_defaults
            .get(&trait_name)
            .and_then(|methods| methods.get(name))
        {
            return Some(method.clone());
        }
        // Built-in supertrait lookup (`Comparable` provides `Equatable`).
        if trait_name == "Comparable" {
            if let Some(method) = interp
                .trait_defaults
                .get("Comparable")
                .and_then(|methods| methods.get(name))
            {
                return Some(method.clone());
            }
        }
    }
    None
}

/// Structural fallback for the predeclared traits. Runs after user methods and
/// built-in methods, so explicit implementations always win.
pub(crate) fn call_trait_method(
    interp: &mut Interpreter,
    receiver: &mut Value,
    name: &str,
    args: &[Value],
    span: Span,
) -> Option<Eval> {
    // Default methods of an explicitly implemented trait.
    let type_name = value_type_name(receiver);
    let traits = interp
        .trait_impls
        .get(&type_name)
        .cloned()
        .unwrap_or_default();
    for trait_name in traits {
        let is_default = interp
            .trait_defaults
            .get(&trait_name)
            .and_then(|methods| methods.get(name))
            .is_some();
        if is_default {
            if let Some(method) = find_trait_method_decl(interp, receiver, name) {
                return Some(call_method_decl(
                    interp,
                    &method,
                    receiver,
                    args.to_vec(),
                    span,
                ));
            }
        }
    }
    match name {
        "toText" if args.is_empty() => Some(Ok(Value::Text(display_value(receiver)))),
        "hash" if args.is_empty() => Some(Ok(Value::Int(hash_value(receiver)))),
        "equals" if args.len() == 1 => Some(Ok(Value::Bool(values_equal(receiver, &args[0])))),
        "compare" if args.len() == 1 => {
            let ordering = compare_values(receiver, &args[0]);
            Some(Ok(Value::Int(match ordering {
                std::cmp::Ordering::Less => -1,
                std::cmp::Ordering::Equal => 0,
                std::cmp::Ordering::Greater => 1,
            })))
        }
        "lessThan" if args.len() == 1 => Some(Ok(Value::Bool(
            compare_values(receiver, &args[0]) == std::cmp::Ordering::Less,
        ))),
        "lessThanOrEqual" if args.len() == 1 => Some(Ok(Value::Bool(
            compare_values(receiver, &args[0]) != std::cmp::Ordering::Greater,
        ))),
        "greaterThan" if args.len() == 1 => Some(Ok(Value::Bool(
            compare_values(receiver, &args[0]) == std::cmp::Ordering::Greater,
        ))),
        "greaterThanOrEqual" if args.len() == 1 => Some(Ok(Value::Bool(
            compare_values(receiver, &args[0]) != std::cmp::Ordering::Less,
        ))),
        "clone" if args.is_empty() => Some(Ok(receiver.clone())),
        "toJson" if args.is_empty() => Some(match value_to_json(receiver) {
            Ok(json) => Ok(Value::Json(json)),
            Err(message) => Err(Signal::Panic(message)),
        }),
        "iter" if args.is_empty() => builtin_iterable_items(receiver).map(|items| {
            Ok(Value::Iterator(Box::new(stdlib::IterValue::from_values(
                items,
            ))))
        }),
        _ => None,
    }
}

fn builtin_iterable_items(value: &Value) -> Option<Vec<Value>> {
    match value {
        Value::List(items) | Value::Array(items) | Value::Set(items) | Value::Stack(items) => {
            Some(items.clone())
        }
        Value::Queue(items) | Value::Deque(items) => Some(items.iter().cloned().collect()),
        Value::Text(text) => Some(text.chars().map(Value::Char).collect()),
        Value::Map(entries) => Some(
            entries
                .iter()
                .map(|(key, value)| Value::Tuple(vec![key.clone(), value.clone()]))
                .collect(),
        ),
        _ => None,
    }
}

fn drain_user_iterator(
    interp: &mut Interpreter,
    mut iterator: Value,
    span: Span,
) -> Result<Vec<Value>, Signal> {
    let mut items = Vec::new();
    loop {
        let Some(method) = find_trait_method_decl(interp, &iterator, "next") else {
            return Err(Signal::Panic(format!(
                "iterator value `{}` has no `next` method",
                value_type_name(&iterator)
            )));
        };
        let next = call_method_decl(interp, &method, &mut iterator, Vec::new(), span)?;
        match option_payload(&next) {
            Some(Some(value)) => {
                items.push(value);
                if items.len() > 10_000_000 {
                    return Err(Signal::Panic(
                        "iterator produced more than 10,000,000 elements".into(),
                    ));
                }
            }
            Some(None) => break,
            None => {
                return Err(Signal::Panic(format!(
                    "`next` must return Option, found {}",
                    display_value(&next)
                )))
            }
        }
    }
    Ok(items)
}

/// Iterate a user type that implements `Iterable<T>` or `Iterator<T>`.
pub(crate) fn user_iter_values(
    interp: &mut Interpreter,
    mut value: Value,
    span: Span,
) -> Option<Result<Vec<Value>, Signal>> {
    let type_name = value_type_name(&value);
    let traits = interp
        .trait_impls
        .get(&type_name)
        .cloned()
        .unwrap_or_default();
    let iterable = traits.iter().any(|name| name == "Iterable");
    let iterator = traits.iter().any(|name| name == "Iterator");
    if iterable {
        let method = find_trait_method_decl(interp, &value, "iter")?;
        let result = match call_method_decl(interp, &method, &mut value, Vec::new(), span) {
            Ok(result) => result,
            Err(signal) => return Some(Err(signal)),
        };
        return Some(match result {
            Value::Iterator(mut iter) => stdlib::iterator_item_list(&mut iter, interp, span),
            other => drain_user_iterator(interp, other, span),
        });
    }
    if iterator {
        return Some(drain_user_iterator(interp, value, span));
    }
    None
}

/// Construct a default value for a class/struct without a user-provided
/// `default` method. Fields without explicit defaults need a default value.
pub(crate) fn default_value_for_type(interp: &Interpreter, name: &str) -> Option<Value> {
    let decl = interp.structs.get(name)?.clone();
    let mut fields = Vec::new();
    for field in &decl.fields {
        let value = if let Some(default) = &field.default {
            // Default expressions are evaluated by the caller when needed; here
            // only literal defaults are handled, otherwise a type default.
            match &default.kind {
                ExprKind::Int(value) => Value::Int(*value),
                ExprKind::Float(value) => Value::Float(*value),
                ExprKind::Bool(value) => Value::Bool(*value),
                ExprKind::Char(value) => Value::Char(*value),
                ExprKind::Text(parts) if parts.len() == 1 => match &parts[0] {
                    TextPart::Literal(text) => Value::Text(text.clone()),
                    _ => return None,
                },
                _ => return None,
            }
        } else {
            let ty = type_expr_to_ty(&field.ty)?;
            default_value_for_ty(&ty)?
        };
        fields.push((field.name.clone(), value));
    }
    Some(Value::Struct {
        type_name: name.to_string(),
        fields,
    })
}

pub(crate) fn default_value_for_ty(ty: &Ty) -> Option<Value> {
    match ty {
        Ty::Unit => Some(Value::Unit),
        Ty::Int => Some(Value::Int(0)),
        Ty::Float => Some(Value::Float(0.0)),
        Ty::Number => Some(Value::Int(0)),
        Ty::Bool => Some(Value::Bool(false)),
        Ty::Char => Some(Value::Char('\0')),
        Ty::Text => Some(Value::Text(String::new())),
        Ty::Bytes => Some(Value::Bytes(Vec::new())),
        Ty::List(_) => Some(Value::List(Vec::new())),
        Ty::Map(_, _) => Some(Value::Map(Vec::new())),
        Ty::Set(_) => Some(Value::Set(Vec::new())),
        Ty::Queue(_) => Some(Value::Queue(VecDeque::new())),
        Ty::Stack(_) => Some(Value::Stack(Vec::new())),
        Ty::Deque(_) => Some(Value::Deque(VecDeque::new())),
        Ty::Option(_) => Some(none_value()),
        Ty::Json => Some(Value::Json(JsonValue::Null)),
        Ty::Duration => Some(Value::Duration(0)),
        Ty::DateTime => Some(Value::DateTime {
            millis: 0,
            offset_minutes: 0,
        }),
        _ => None,
    }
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
        "text" => eval_text(name, values),
        "crypto" => eval_crypto(name, values),
        "time" => eval_time_ext(interp, name, values, span),
        "fs" => eval_fs(interp, name, values, span),
        "io" => eval_io(interp, name, values, span),
        "sys" => eval_sys_ext(interp, name, values, span),
        "data" => eval_data_ext(interp, name, values, span),
        "concurrent" => eval_concurrent(interp, name, values, span),
        "net" => eval_net(name, values, span),
        "reflect" => eval_reflect(interp, name, values),
        "debug" => eval_debug(interp, name, values),
        "test" => eval_test(interp, name, values),
        "bench" => eval_bench(interp, name, values, span),
        "db" => eval_db(interp, "db", name, values, span),
        "media" => eval_media(name, values, span),
        "gui" => eval_gui(name, values),
        _ => None,
    }
}

fn text_at(values: &[Value], index: usize, label: &str) -> Result<String, Signal> {
    match values.get(index) {
        Some(Value::Text(text)) => Ok(text.clone()),
        _ => Err(Signal::Panic(format!(
            "{label} needs a Text argument at position {}",
            index + 1
        ))),
    }
}

fn int_at(values: &[Value], index: usize, label: &str) -> Result<i64, Signal> {
    match values.get(index) {
        Some(Value::Int(value)) => Ok(*value),
        _ => Err(Signal::Panic(format!(
            "{label} needs an Int argument at position {}",
            index + 1
        ))),
    }
}

fn bytes_at(values: &[Value], index: usize, label: &str) -> Result<Vec<u8>, Signal> {
    match values.get(index) {
        Some(Value::Bytes(bytes)) => Ok(bytes.clone()),
        Some(other) => Err(Signal::Panic(format!(
            "{label} needs Bytes at position {}, found {}",
            index + 1,
            display_value(other)
        ))),
        None => Err(Signal::Panic(format!(
            "{label} needs a Bytes argument at position {}",
            index + 1
        ))),
    }
}

// ---------------------------------------------------------------------------
// std.text additions
// ---------------------------------------------------------------------------

fn normalize_nfd(text: &str) -> String {
    let mut out = String::new();
    for ch in text.chars() {
        let pair: (char, Option<char>) = match ch {
            'À' => ('A', Some('\u{0300}')),
            'Á' => ('A', Some('\u{0301}')),
            'Â' => ('A', Some('\u{0302}')),
            'Ã' => ('A', Some('\u{0303}')),
            'Ä' => ('A', Some('\u{0308}')),
            'Å' => ('A', Some('\u{030A}')),
            'à' => ('a', Some('\u{0300}')),
            'á' => ('a', Some('\u{0301}')),
            'â' => ('a', Some('\u{0302}')),
            'ã' => ('a', Some('\u{0303}')),
            'ä' => ('a', Some('\u{0308}')),
            'å' => ('a', Some('\u{030A}')),
            'È' => ('E', Some('\u{0300}')),
            'É' => ('E', Some('\u{0301}')),
            'Ê' => ('E', Some('\u{0302}')),
            'Ë' => ('E', Some('\u{0308}')),
            'è' => ('e', Some('\u{0300}')),
            'é' => ('e', Some('\u{0301}')),
            'ê' => ('e', Some('\u{0302}')),
            'ë' => ('e', Some('\u{0308}')),
            'Ì' => ('I', Some('\u{0300}')),
            'Í' => ('I', Some('\u{0301}')),
            'Î' => ('I', Some('\u{0302}')),
            'Ï' => ('I', Some('\u{0308}')),
            'ì' => ('i', Some('\u{0300}')),
            'í' => ('i', Some('\u{0301}')),
            'î' => ('i', Some('\u{0302}')),
            'ï' => ('i', Some('\u{0308}')),
            'Ò' => ('O', Some('\u{0300}')),
            'Ó' => ('O', Some('\u{0301}')),
            'Ô' => ('O', Some('\u{0302}')),
            'Õ' => ('O', Some('\u{0303}')),
            'Ö' => ('O', Some('\u{0308}')),
            'ò' => ('o', Some('\u{0300}')),
            'ó' => ('o', Some('\u{0301}')),
            'ô' => ('o', Some('\u{0302}')),
            'õ' => ('o', Some('\u{0303}')),
            'ö' => ('o', Some('\u{0308}')),
            'Ù' => ('U', Some('\u{0300}')),
            'Ú' => ('U', Some('\u{0301}')),
            'Û' => ('U', Some('\u{0302}')),
            'Ü' => ('U', Some('\u{0308}')),
            'ù' => ('u', Some('\u{0300}')),
            'ú' => ('u', Some('\u{0301}')),
            'û' => ('u', Some('\u{0302}')),
            'ü' => ('u', Some('\u{0308}')),
            'Ç' => ('C', Some('\u{0327}')),
            'ç' => ('c', Some('\u{0327}')),
            'Ñ' => ('N', Some('\u{0303}')),
            'ñ' => ('n', Some('\u{0303}')),
            'Ý' => ('Y', Some('\u{0301}')),
            'ý' => ('y', Some('\u{0301}')),
            other => (other, None),
        };
        out.push(pair.0);
        if let Some(mark) = pair.1 {
            out.push(mark);
        }
    }
    out
}

fn compose_latin(base: char, mark: char) -> Option<char> {
    Some(match (base, mark) {
        ('A', '\u{0300}') => 'À',
        ('A', '\u{0301}') => 'Á',
        ('A', '\u{0302}') => 'Â',
        ('A', '\u{0303}') => 'Ã',
        ('A', '\u{0308}') => 'Ä',
        ('A', '\u{030A}') => 'Å',
        ('a', '\u{0300}') => 'à',
        ('a', '\u{0301}') => 'á',
        ('a', '\u{0302}') => 'â',
        ('a', '\u{0303}') => 'ã',
        ('a', '\u{0308}') => 'ä',
        ('a', '\u{030A}') => 'å',
        ('E', '\u{0300}') => 'È',
        ('E', '\u{0301}') => 'É',
        ('E', '\u{0302}') => 'Ê',
        ('E', '\u{0308}') => 'Ë',
        ('e', '\u{0300}') => 'è',
        ('e', '\u{0301}') => 'é',
        ('e', '\u{0302}') => 'ê',
        ('e', '\u{0308}') => 'ë',
        ('I', '\u{0300}') => 'Ì',
        ('I', '\u{0301}') => 'Í',
        ('I', '\u{0302}') => 'Î',
        ('I', '\u{0308}') => 'Ï',
        ('i', '\u{0300}') => 'ì',
        ('i', '\u{0301}') => 'í',
        ('i', '\u{0302}') => 'î',
        ('i', '\u{0308}') => 'ï',
        ('O', '\u{0300}') => 'Ò',
        ('O', '\u{0301}') => 'Ó',
        ('O', '\u{0302}') => 'Ô',
        ('O', '\u{0303}') => 'Õ',
        ('O', '\u{0308}') => 'Ö',
        ('o', '\u{0300}') => 'ò',
        ('o', '\u{0301}') => 'ó',
        ('o', '\u{0302}') => 'ô',
        ('o', '\u{0303}') => 'õ',
        ('o', '\u{0308}') => 'ö',
        ('U', '\u{0300}') => 'Ù',
        ('U', '\u{0301}') => 'Ú',
        ('U', '\u{0302}') => 'Û',
        ('U', '\u{0308}') => 'Ü',
        ('u', '\u{0300}') => 'ù',
        ('u', '\u{0301}') => 'ú',
        ('u', '\u{0302}') => 'û',
        ('u', '\u{0308}') => 'ü',
        ('C', '\u{0327}') => 'Ç',
        ('c', '\u{0327}') => 'ç',
        ('N', '\u{0303}') => 'Ñ',
        ('n', '\u{0303}') => 'ñ',
        ('Y', '\u{0301}') => 'Ý',
        ('y', '\u{0301}') => 'ý',
        _ => return None,
    })
}

fn normalize_nfc(text: &str) -> String {
    let decomposed = normalize_nfd(text);
    let mut out = String::new();
    let mut pending: Option<char> = None;
    for ch in decomposed.chars() {
        if let Some(base) = pending.take() {
            if let Some(composed) = compose_latin(base, ch) {
                out.push(composed);
                continue;
            }
            out.push(base);
        }
        pending = Some(ch);
    }
    if let Some(base) = pending {
        out.push(base);
    }
    out
}

fn strip_accents(text: &str) -> String {
    normalize_nfd(text)
        .chars()
        .filter(|ch| !('\u{0300}'..='\u{036F}').contains(ch))
        .collect()
}

fn encode_utf32(text: &str, little_endian: bool) -> Vec<i64> {
    let mut out = Vec::new();
    for ch in text.chars() {
        let code = ch as u32;
        let bytes = if little_endian {
            code.to_le_bytes()
        } else {
            code.to_be_bytes()
        };
        out.extend(bytes.iter().map(|byte| i64::from(*byte)));
    }
    out
}

fn decode_utf32(units: &[i64], little_endian: bool) -> Result<String, String> {
    if units.len() % 4 != 0 {
        return Err("UTF-32 byte count must be a multiple of four".into());
    }
    let mut text = String::new();
    for chunk in units.chunks(4) {
        let mut bytes = [0u8; 4];
        for (slot, unit) in bytes.iter_mut().zip(chunk) {
            *slot = u8::try_from(*unit).map_err(|_| "UTF-32 byte is out of range".to_string())?;
        }
        let code = if little_endian {
            u32::from_le_bytes(bytes)
        } else {
            u32::from_be_bytes(bytes)
        };
        let Some(ch) = char::from_u32(code) else {
            return Err(format!("invalid UTF-32 code point {code}"));
        };
        text.push(ch);
    }
    Ok(text)
}

pub(crate) fn eval_text(name: &str, values: &[Value]) -> Option<Eval> {
    let result = match name {
        "encodeUtf32Le" | "encodeUtf32Be" => {
            let text = match text_arg(values, 0, &format!("std.text.{name}")) {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            let bytes = encode_utf32(&text, name == "encodeUtf32Le");
            Ok(Value::List(bytes.into_iter().map(Value::Int).collect()))
        }
        "decodeUtf32Le" | "decodeUtf32Be" => {
            let units = match int_list_arg(values, 0, &format!("std.text.{name}")) {
                Ok(units) => units,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(match decode_utf32(&units, name == "decodeUtf32Le") {
                Ok(text) => ok_value(Value::Text(text)),
                Err(message) => err_value(parse_error(message)),
            })
        }
        "normalizeNfc" => {
            let text = match text_arg(values, 0, "std.text.normalizeNfc") {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(Value::Text(normalize_nfc(&text)))
        }
        "normalizeNfd" => {
            let text = match text_arg(values, 0, "std.text.normalizeNfd") {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(Value::Text(normalize_nfd(&text)))
        }
        "stripAccents" => {
            let text = match text_arg(values, 0, "std.text.stripAccents") {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(Value::Text(strip_accents(&text)))
        }
        "isDigit" | "isLetter" | "isAlphabetic" | "isUppercase" | "isLowercase"
        | "isWhitespace" | "isAlphanumeric" | "isControl" | "isPunctuation" => {
            let ch = match values.first() {
                Some(Value::Char(ch)) => *ch,
                Some(Value::Text(text)) => text.chars().next().unwrap_or('\0'),
                _ => return Some(Err(Signal::Panic(format!("std.text.{name} needs a Char")))),
            };
            let flag = match name {
                "isDigit" => ch.is_numeric(),
                "isLetter" | "isAlphabetic" => ch.is_alphabetic(),
                "isUppercase" => ch.is_uppercase(),
                "isLowercase" => ch.is_lowercase(),
                "isWhitespace" => ch.is_whitespace(),
                "isAlphanumeric" => ch.is_alphanumeric(),
                "isControl" => ch.is_control(),
                _ => !ch.is_alphanumeric() && !ch.is_whitespace() && !ch.is_control(),
            };
            Ok(Value::Bool(flag))
        }
        _ => return None,
    };
    Some(result)
}

// ---------------------------------------------------------------------------
// std.crypto
// ---------------------------------------------------------------------------

fn eval_crypto(name: &str, values: &[Value]) -> Option<Eval> {
    let result = match name {
        "sha1" | "sha256" | "sha512" => {
            let text = match text_arg(values, 0, &format!("std.crypto.{name}")) {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            let digest = match name {
                "sha1" => crypto_impl::sha1(text.as_bytes()).to_vec(),
                "sha256" => crypto_impl::sha256(text.as_bytes()).to_vec(),
                _ => crypto_impl::sha512(text.as_bytes()).to_vec(),
            };
            Ok(Value::Text(crypto_impl::hex_encode(&digest)))
        }
        "sha1Bytes" | "sha256Bytes" | "sha512Bytes" => {
            let bytes = match bytes_at(values, 0, &format!("std.crypto.{name}")) {
                Ok(bytes) => bytes,
                Err(signal) => return Some(Err(signal)),
            };
            let digest = match name {
                "sha1Bytes" => crypto_impl::sha1(&bytes).to_vec(),
                "sha256Bytes" => crypto_impl::sha256(&bytes).to_vec(),
                _ => crypto_impl::sha512(&bytes).to_vec(),
            };
            Ok(Value::Text(crypto_impl::hex_encode(&digest)))
        }
        "hmacSha256" => {
            let key = match text_arg(values, 0, "std.crypto.hmacSha256") {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            let message = match text_arg(values, 1, "std.crypto.hmacSha256") {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            let mac = crypto_impl::hmac_sha256(key.as_bytes(), message.as_bytes());
            Ok(Value::Text(crypto_impl::hex_encode(&mac)))
        }
        "hmacSha256Bytes" => {
            let key = match bytes_at(values, 0, "std.crypto.hmacSha256Bytes") {
                Ok(bytes) => bytes,
                Err(signal) => return Some(Err(signal)),
            };
            let message = match bytes_at(values, 1, "std.crypto.hmacSha256Bytes") {
                Ok(bytes) => bytes,
                Err(signal) => return Some(Err(signal)),
            };
            let mac = crypto_impl::hmac_sha256(&key, &message);
            Ok(Value::Text(crypto_impl::hex_encode(&mac)))
        }
        "crc32" => {
            let bytes = match bytes_at(values, 0, "std.crypto.crc32") {
                Ok(bytes) => bytes,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(Value::Int(crypto_impl::crc32(&bytes) as i64))
        }
        "crc32Text" => {
            let text = match text_arg(values, 0, "std.crypto.crc32Text") {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(Value::Int(crypto_impl::crc32(text.as_bytes()) as i64))
        }
        "randomBytes" => {
            let count = match int_arg(values, 0, "std.crypto.randomBytes") {
                Ok(count) => count,
                Err(signal) => return Some(Err(signal)),
            };
            if count < 0 || count > 16 * 1024 * 1024 {
                return Some(Ok(io_err("randomBytes count is out of range")));
            }
            Ok(match crypto_impl::secure_random_bytes(count as usize) {
                Ok(bytes) => ok_value(Value::Bytes(bytes)),
                Err(message) => io_err(message),
            })
        }
        "hexEncode" => {
            let text = match text_arg(values, 0, "std.crypto.hexEncode") {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(Value::Text(crypto_impl::hex_encode(text.as_bytes())))
        }
        "hexDecode" => {
            let text = match text_arg(values, 0, "std.crypto.hexDecode") {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(match crypto_impl::hex_decode(text.trim()) {
                Ok(bytes) => ok_value(Value::Bytes(bytes)),
                Err(message) => err_value(parse_error(message)),
            })
        }
        "constantTimeEquals" => {
            let left = match text_arg(values, 0, "std.crypto.constantTimeEquals") {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            let right = match text_arg(values, 1, "std.crypto.constantTimeEquals") {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(Value::Bool(crypto_impl::constant_time_eq(
                left.as_bytes(),
                right.as_bytes(),
            )))
        }
        "constantTimeEqualsBytes" => {
            let left = match bytes_at(values, 0, "std.crypto.constantTimeEqualsBytes") {
                Ok(bytes) => bytes,
                Err(signal) => return Some(Err(signal)),
            };
            let right = match bytes_at(values, 1, "std.crypto.constantTimeEqualsBytes") {
                Ok(bytes) => bytes,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(Value::Bool(crypto_impl::constant_time_eq(&left, &right)))
        }
        _ => return None,
    };
    Some(result)
}

// ---------------------------------------------------------------------------
// std.fs and std.io
// ---------------------------------------------------------------------------

static TEMP_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn temp_suffix() -> String {
    let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{}-{}", std::process::id(), counter)
}

#[cfg(not(target_arch = "wasm32"))]
fn symlink_path(target: &str, link: &str) -> Result<(), String> {
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, link).map_err(|error| error.to_string())
    }
    #[cfg(windows)]
    {
        std::os::windows::fs::symlink_file(target, link).map_err(|error| error.to_string())
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (target, link);
        Err("symlinks are not supported on this platform".into())
    }
}

#[cfg(target_arch = "wasm32")]
fn symlink_path(_target: &str, _link: &str) -> Result<(), String> {
    Err("symlinks are not supported in the sandbox".into())
}

fn read_link_path(path: &str) -> Result<String, String> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::fs::read_link(path)
            .map(|target| target.to_string_lossy().into_owned())
            .map_err(|error| error.to_string())
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = path;
        Err("symlinks are not supported in the sandbox".into())
    }
}

fn is_symlink_path(path: &str) -> bool {
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::fs::symlink_metadata(path)
            .map(|metadata| metadata.file_type().is_symlink())
            .unwrap_or(false)
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = path;
        false
    }
}

fn create_temp_file(prefix: &str) -> Result<String, String> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let name = format!("{}{}", prefix, temp_suffix());
        let path = std::env::temp_dir().join(name);
        std::fs::File::create(&path).map_err(|error| error.to_string())?;
        Ok(path.to_string_lossy().into_owned())
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = prefix;
        Err("temporary files are not supported in the sandbox".into())
    }
}

fn create_temp_dir(prefix: &str) -> Result<String, String> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let name = format!("{}{}", prefix, temp_suffix());
        let path = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&path).map_err(|error| error.to_string())?;
        Ok(path.to_string_lossy().into_owned())
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = prefix;
        Err("temporary directories are not supported in the sandbox".into())
    }
}

fn eval_fs(_interp: &mut Interpreter, name: &str, values: &[Value], span: Span) -> Option<Eval> {
    let _ = span;
    let result: Eval = match name {
        "readText" => {
            let path = match text_at(values, 0, "std.fs.readText") {
                Ok(path) => path,
                Err(signal) => return Some(Err(signal)),
            };
            match host_fs::read_text(&path) {
                Ok(text) => Ok(ok_value(Value::Text(text))),
                Err(error) => Ok(err_value(io_error(&error))),
            }
        }
        "writeText" | "appendText" => {
            let path = match text_at(values, 0, &format!("std.fs.{name}")) {
                Ok(path) => path,
                Err(signal) => return Some(Err(signal)),
            };
            let text = match text_at(values, 1, &format!("std.fs.{name}")) {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            let written = if name == "writeText" {
                host_fs::write_text(&path, &text)
            } else {
                host_fs::append_text(&path, &text)
            };
            match written {
                Ok(()) => Ok(ok_value(Value::Unit)),
                Err(error) => Ok(err_value(io_error(&error))),
            }
        }
        "readBytes" => {
            let path = match text_at(values, 0, "std.fs.readBytes") {
                Ok(path) => path,
                Err(signal) => return Some(Err(signal)),
            };
            match host_fs::read_bytes(&path) {
                Ok(bytes) => Ok(ok_value(int_list_from_bytes(&bytes))),
                Err(error) => Ok(err_value(io_error(&error))),
            }
        }
        "writeBytes" => {
            let path = match text_at(values, 0, "std.fs.writeBytes") {
                Ok(path) => path,
                Err(signal) => return Some(Err(signal)),
            };
            let list = match int_list_arg(values, 1, "std.fs.writeBytes") {
                Ok(list) => list,
                Err(signal) => return Some(Err(signal)),
            };
            match host_fs::write_bytes(&path, &bytes_from_list(&list)) {
                Ok(()) => Ok(ok_value(Value::Unit)),
                Err(error) => Ok(err_value(io_error(&error))),
            }
        }
        "exists" => {
            let path = match text_at(values, 0, "std.fs.exists") {
                Ok(path) => path,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(Value::Bool(host_fs::exists(&path)))
        }
        "isFile" => {
            let path = match text_at(values, 0, "std.fs.isFile") {
                Ok(path) => path,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(Value::Bool(host_fs::is_file(&path)))
        }
        "isDir" => {
            let path = match text_at(values, 0, "std.fs.isDir") {
                Ok(path) => path,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(Value::Bool(host_fs::is_dir(&path)))
        }
        "isSymlink" => {
            let path = match text_at(values, 0, "std.fs.isSymlink") {
                Ok(path) => path,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(Value::Bool(is_symlink_path(&path)))
        }
        "isReadOnly" => {
            let path = match text_at(values, 0, "std.fs.isReadOnly") {
                Ok(path) => path,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(Value::Bool(host_fs::is_read_only(&path)))
        }
        "createDir" | "createDirAll" | "removeFile" | "removeDir" | "removeDirAll" => {
            let path = match text_at(values, 0, &format!("std.fs.{name}")) {
                Ok(path) => path,
                Err(signal) => return Some(Err(signal)),
            };
            let changed = match name {
                "createDir" => host_fs::create_dir(&path),
                "createDirAll" => host_fs::create_dir_all(&path),
                "removeFile" => host_fs::remove_file(&path),
                "removeDir" => host_fs::remove_dir(&path),
                _ => host_fs::remove_dir_all(&path),
            };
            match changed {
                Ok(()) => Ok(ok_value(Value::Unit)),
                Err(error) => Ok(err_value(io_error(&error))),
            }
        }
        "listDir" | "walk" => {
            let path = match text_at(values, 0, &format!("std.fs.{name}")) {
                Ok(path) => path,
                Err(signal) => return Some(Err(signal)),
            };
            let listed = if name == "listDir" {
                host_fs::list_dir(&path)
            } else {
                host_fs::walk_dir(&path)
            };
            match listed {
                Ok(entries) => Ok(ok_value(Value::List(
                    entries.into_iter().map(Value::Text).collect(),
                ))),
                Err(error) => Ok(err_value(io_error(&error))),
            }
        }
        "copy" | "rename" | "symlink" => {
            let first = match text_at(values, 0, &format!("std.fs.{name}")) {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            let second = match text_at(values, 1, &format!("std.fs.{name}")) {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            let changed = match name {
                "copy" => host_fs::copy_path(&first, &second).map_err(|error| error.to_string()),
                "rename" => {
                    host_fs::rename_path(&first, &second).map_err(|error| error.to_string())
                }
                _ => symlink_path(&first, &second),
            };
            match changed {
                Ok(()) => Ok(ok_value(Value::Unit)),
                Err(error) => Ok(io_err(error)),
            }
        }
        "size" => {
            let path = match text_at(values, 0, "std.fs.size") {
                Ok(path) => path,
                Err(signal) => return Some(Err(signal)),
            };
            match host_fs::file_size(&path) {
                Ok(size) => Ok(ok_value(Value::Int(size as i64))),
                Err(error) => Ok(err_value(io_error(&error))),
            }
        }
        "modifiedMillis" => {
            let path = match text_at(values, 0, "std.fs.modifiedMillis") {
                Ok(path) => path,
                Err(signal) => return Some(Err(signal)),
            };
            match host_fs::modified_millis(&path) {
                Ok(millis) => Ok(ok_value(Value::Int(millis as i64))),
                Err(error) => Ok(err_value(io_error(&error))),
            }
        }
        "setReadOnly" => {
            let path = match text_at(values, 0, "std.fs.setReadOnly") {
                Ok(path) => path,
                Err(signal) => return Some(Err(signal)),
            };
            let read_only = match bool_arg(values, 1, "std.fs.setReadOnly") {
                Ok(flag) => flag,
                Err(signal) => return Some(Err(signal)),
            };
            match host_fs::set_read_only(&path, read_only) {
                Ok(()) => Ok(ok_value(Value::Unit)),
                Err(error) => Ok(err_value(io_error(&error))),
            }
        }
        "metadata" => {
            let path = match text_at(values, 0, "std.fs.metadata") {
                Ok(path) => path,
                Err(signal) => return Some(Err(signal)),
            };
            match host_fs::file_size(&path) {
                Ok(size) => {
                    let modified = host_fs::modified_millis(&path).unwrap_or(0) as i64;
                    let object = JsonValue::Object(vec![
                        ("path".into(), JsonValue::Text(path.clone())),
                        ("isFile".into(), JsonValue::Bool(host_fs::is_file(&path))),
                        ("isDir".into(), JsonValue::Bool(host_fs::is_dir(&path))),
                        ("isSymlink".into(), JsonValue::Bool(is_symlink_path(&path))),
                        ("size".into(), JsonValue::Number(size.to_string())),
                        (
                            "modifiedMillis".into(),
                            JsonValue::Number(modified.to_string()),
                        ),
                        (
                            "readOnly".into(),
                            JsonValue::Bool(host_fs::is_read_only(&path)),
                        ),
                    ]);
                    Ok(ok_value(Value::Json(object)))
                }
                Err(error) => Ok(err_value(io_error(&error))),
            }
        }
        "readLink" => {
            let path = match text_at(values, 0, "std.fs.readLink") {
                Ok(path) => path,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(match read_link_path(&path) {
                Ok(target) => ok_value(Value::Text(target)),
                Err(message) => io_err(message),
            })
        }
        "createTempFile" | "createTempDir" => {
            let prefix = match values.first() {
                Some(Value::Text(text)) => text.clone(),
                _ => "morrow-".into(),
            };
            let created = if name == "createTempFile" {
                create_temp_file(&prefix)
            } else {
                create_temp_dir(&prefix)
            };
            Ok(match created {
                Ok(path) => ok_value(Value::Text(path)),
                Err(message) => io_err(message),
            })
        }
        "tempDir" => Ok(Value::Text(host_sys::temp_dir())),
        _ => return None,
    };
    Some(result)
}

fn buffered_read_chunk(
    interp: &mut Interpreter,
    input: &Rc<RefCell<BufferedInput>>,
    max_bytes: usize,
) -> Result<Vec<u8>, String> {
    let mut guard = input.borrow_mut();
    match &mut *guard {
        BufferedInput::File(index) => {
            match interp.files.get_mut(*index).and_then(|slot| slot.as_mut()) {
                Some(handle) => handle
                    .read_bytes(max_bytes)
                    .map_err(|error| error.to_string()),
                None => Err("reader is closed".into()),
            }
        }
        BufferedInput::Memory { text, pos } => {
            let bytes = text.as_bytes();
            if *pos >= bytes.len() {
                return Ok(Vec::new());
            }
            let end = (*pos + max_bytes).min(bytes.len());
            let chunk = bytes[*pos..end].to_vec();
            *pos = end;
            Ok(chunk)
        }
    }
}

fn buffered_read_line(
    interp: &mut Interpreter,
    input: &Rc<RefCell<BufferedInput>>,
) -> Result<Option<String>, String> {
    let mut guard = input.borrow_mut();
    match &mut *guard {
        BufferedInput::File(index) => {
            match interp.files.get_mut(*index).and_then(|slot| slot.as_mut()) {
                Some(handle) => handle.read_line().map_err(|error| error.to_string()),
                None => Err("reader is closed".into()),
            }
        }
        BufferedInput::Memory { text, pos } => {
            let bytes = text.as_bytes();
            if *pos >= bytes.len() {
                return Ok(None);
            }
            let rest = &text[*pos..];
            let end = match rest.find('\n') {
                Some(index) => index + 1,
                None => rest.len(),
            };
            *pos += end;
            Ok(Some(rest[..end].to_string()))
        }
    }
}

fn buffered_write(
    interp: &mut Interpreter,
    output: &Rc<RefCell<BufferedOutput>>,
    bytes: &[u8],
) -> Result<usize, String> {
    let mut guard = output.borrow_mut();
    match &mut *guard {
        BufferedOutput::File(index) => {
            match interp.files.get_mut(*index).and_then(|slot| slot.as_mut()) {
                Some(handle) => handle
                    .write_bytes(bytes)
                    .map_err(|error| error.to_string())
                    .map(|_| bytes.len()),
                None => Err("writer is closed".into()),
            }
        }
        BufferedOutput::Memory(buffer) => {
            buffer.extend_from_slice(bytes);
            Ok(bytes.len())
        }
    }
}

fn buffered_flush(
    interp: &mut Interpreter,
    output: &Rc<RefCell<BufferedOutput>>,
) -> Result<(), String> {
    let mut guard = output.borrow_mut();
    match &mut *guard {
        BufferedOutput::File(index) => {
            match interp.files.get_mut(*index).and_then(|slot| slot.as_mut()) {
                Some(handle) => handle.flush().map_err(|error| error.to_string()),
                None => Err("writer is closed".into()),
            }
        }
        BufferedOutput::Memory(_) => Ok(()),
    }
}

fn eval_io(interp: &mut Interpreter, name: &str, values: &[Value], _span: Span) -> Option<Eval> {
    let result: Eval = match name {
        "bufferedReader" | "bufferedWriter" => {
            let Some(Value::File(index)) = values.first() else {
                return Some(Err(Signal::Panic(format!("std.io.{name} needs a File"))));
            };
            if name == "bufferedReader" {
                Ok(Value::BufferedReader(Rc::new(RefCell::new(
                    BufferedInput::File(*index),
                ))))
            } else {
                Ok(Value::BufferedWriter(Rc::new(RefCell::new(
                    BufferedOutput::File(*index),
                ))))
            }
        }
        "memoryReader" => {
            let text = match text_at(values, 0, "std.io.memoryReader") {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(Value::BufferedReader(Rc::new(RefCell::new(
                BufferedInput::Memory { text, pos: 0 },
            ))))
        }
        "memoryWriter" => Ok(Value::BufferedWriter(Rc::new(RefCell::new(
            BufferedOutput::Memory(Vec::new()),
        )))),
        "copy" => {
            let (Some(Value::BufferedReader(reader)), Some(Value::BufferedWriter(writer))) =
                (values.first(), values.get(1))
            else {
                return Some(Err(Signal::Panic(
                    "std.io.copy needs a BufferedReader and a BufferedWriter".into(),
                )));
            };
            let reader = reader.clone();
            let writer = writer.clone();
            let mut total = 0i64;
            loop {
                match buffered_read_chunk(interp, &reader, 8192) {
                    Ok(chunk) if chunk.is_empty() => break,
                    Ok(chunk) => match buffered_write(interp, &writer, &chunk) {
                        Ok(written) => total += written as i64,
                        Err(message) => return Some(Ok(io_err(message))),
                    },
                    Err(message) => return Some(Ok(io_err(message))),
                }
            }
            if let Err(message) = buffered_flush(interp, &writer) {
                return Some(Ok(io_err(message)));
            }
            Ok(ok_value(Value::Int(total)))
        }
        _ => return None,
    };
    Some(result)
}

// ---------------------------------------------------------------------------
// std.time (Duration and DateTime)
// ---------------------------------------------------------------------------

fn duration_seconds_nanos(seconds: i64) -> i64 {
    seconds.saturating_mul(1_000_000_000)
}

fn now_epoch_millis() -> i64 {
    host_sys::now_millis()
}

fn parse_offset_minutes(text: &str) -> i32 {
    let bytes = text.as_bytes();
    if bytes.len() < 6 {
        return 0;
    }
    let tail = &text[text.len() - 6..];
    let sign = match tail.as_bytes()[0] {
        b'+' => 1,
        b'-' => -1,
        _ => return 0,
    };
    if tail.as_bytes()[3] != b':' {
        return 0;
    }
    let hours: i32 = tail[1..3].parse().unwrap_or(0);
    let minutes: i32 = tail[4..6].parse().unwrap_or(0);
    sign * (hours * 60 + minutes)
}

fn datetime_local_parts(
    millis: i64,
    offset_minutes: i32,
) -> (i64, u32, u32, i64, i64, i64, i64, i64) {
    let shifted = millis.saturating_add(i64::from(offset_minutes) * 60_000);
    let day_millis = shifted.rem_euclid(86_400_000);
    let days = shifted.div_euclid(86_400_000);
    let (year, month, day) = time_support::civil_from_days(days);
    let hour = day_millis / 3_600_000;
    let minute = (day_millis % 3_600_000) / 60_000;
    let second = (day_millis % 60_000) / 1_000;
    let millisecond = day_millis % 1_000;
    let weekday = i64::from(time_support::weekday_from_days(days));
    (year, month, day, hour, minute, second, millisecond, weekday)
}

fn datetime_day_of_year(millis: i64, offset_minutes: i32) -> i64 {
    let shifted = millis.saturating_add(i64::from(offset_minutes) * 60_000);
    let days = shifted.div_euclid(86_400_000);
    let (year, _, _) = time_support::civil_from_days(days);
    let start = time_support::days_from_civil(year, 1, 1).unwrap_or(days);
    days - start + 1
}

pub(crate) fn format_datetime(millis: i64, offset_minutes: i32, pattern: Option<&str>) -> String {
    let (year, month, day, hour, minute, second, millisecond, _weekday) =
        datetime_local_parts(millis, offset_minutes);
    let Some(pattern) = pattern else {
        let zone = if offset_minutes == 0 {
            "Z".to_string()
        } else {
            let sign = if offset_minutes < 0 { '-' } else { '+' };
            let abs = offset_minutes.unsigned_abs();
            format!("{sign}{:02}:{:02}", abs / 60, abs % 60)
        };
        return format!(
            "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{millisecond:03}{zone}"
        );
    };
    let mut out = String::new();
    let mut chars = pattern.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch != '%' {
            out.push(ch);
            continue;
        }
        match chars.next() {
            Some('Y') => out.push_str(&format!("{year:04}")),
            Some('m') => out.push_str(&format!("{month:02}")),
            Some('d') => out.push_str(&format!("{day:02}")),
            Some('H') => out.push_str(&format!("{hour:02}")),
            Some('M') => out.push_str(&format!("{minute:02}")),
            Some('S') => out.push_str(&format!("{second:02}")),
            Some('f') => out.push_str(&format!("{millisecond:03}")),
            Some('z') => {
                let sign = if offset_minutes < 0 { '-' } else { '+' };
                let abs = offset_minutes.unsigned_abs();
                out.push_str(&format!("{sign}{:02}:{:02}", abs / 60, abs % 60));
            }
            Some('%') => out.push('%'),
            Some(other) => {
                out.push('%');
                out.push(other);
            }
            None => out.push('%'),
        }
    }
    out
}

fn eval_time_ext(
    _interp: &mut Interpreter,
    name: &str,
    values: &[Value],
    _span: Span,
) -> Option<Eval> {
    let result = match name {
        "fromNanos" => Ok(Value::Duration(
            int_arg(values, 0, "std.time.fromNanos").ok()?,
        )),
        "fromMillis" => Ok(Value::Duration(
            int_arg(values, 0, "std.time.fromMillis")
                .ok()?
                .saturating_mul(1_000_000),
        )),
        "fromSeconds" => Ok(Value::Duration(duration_seconds_nanos(
            int_arg(values, 0, "std.time.fromSeconds").ok()?,
        ))),
        "fromMinutes" => Ok(Value::Duration(duration_seconds_nanos(
            int_arg(values, 0, "std.time.fromMinutes")
                .ok()?
                .saturating_mul(60),
        ))),
        "fromHours" => Ok(Value::Duration(duration_seconds_nanos(
            int_arg(values, 0, "std.time.fromHours")
                .ok()?
                .saturating_mul(3600),
        ))),
        "toDateTime" => Ok(Value::DateTime {
            millis: int_arg(values, 0, "std.time.toDateTime").ok()?,
            offset_minutes: 0,
        }),
        "unixEpoch" => Ok(Value::DateTime {
            millis: 0,
            offset_minutes: 0,
        }),
        "now" => Ok(Value::DateTime {
            millis: now_epoch_millis(),
            offset_minutes: 0,
        }),
        "nowMillis" => Ok(Value::Int(now_epoch_millis())),
        "nowNanos" => Ok(Value::Int(now_epoch_millis().saturating_mul(1_000_000))),
        "parseDateTime" | "parseDate" | "parseDateTimePortable" => {
            let text = match text_arg(values, 0, &format!("std.time.{name}")) {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            let trimmed = text.trim();
            if name == "parseDate" && trimmed.contains('T') {
                return Some(Ok(err_value(parse_error(
                    "parseDate expects only a date (YYYY-MM-DD)".into(),
                ))));
            }
            Ok(match time_support::parse_iso(trimmed) {
                Ok(millis) => ok_value(Value::DateTime {
                    millis,
                    offset_minutes: parse_offset_minutes(trimmed),
                }),
                Err(message) => err_value(parse_error(message)),
            })
        }
        "dateTimeFromParts" => {
            let mut parts = [0i64; 6];
            for (index, slot) in parts.iter_mut().enumerate() {
                match int_arg(values, index, "std.time.dateTimeFromParts") {
                    Ok(value) => *slot = value,
                    Err(signal) => return Some(Err(signal)),
                }
            }
            let [year, month, day, hour, minute, second] = parts;
            let valid_month = (1..=12).contains(&month);
            let valid_time = (0..=23).contains(&hour)
                && (0..=59).contains(&minute)
                && (0..=59).contains(&second);
            let valid_day = valid_month
                && day >= 1
                && day <= i64::from(time_support::days_in_month(year, month as u32));
            if !valid_day || !valid_time {
                Ok(err_value(parse_error(format!(
                    "invalid date or time: {year}-{month}-{day} {hour}:{minute}:{second}"
                ))))
            } else {
                match time_support::days_from_civil(year, month as u32, day as u32) {
                    Some(days) => {
                        let millis = days as i128 * 86_400_000
                            + i128::from(hour) * 3_600_000
                            + i128::from(minute) * 60_000
                            + i128::from(second) * 1_000;
                        match i64::try_from(millis) {
                            Ok(millis) => Ok(ok_value(Value::DateTime {
                                millis,
                                offset_minutes: 0,
                            })),
                            Err(_) => {
                                Ok(err_value(parse_error("timestamp is out of range".into())))
                            }
                        }
                    }
                    None => Ok(err_value(parse_error("invalid date".into()))),
                }
            }
        }
        "durationBetween" => {
            let a = match values.first() {
                Some(Value::DateTime { millis, .. }) => *millis,
                _ => {
                    return Some(Err(Signal::Panic(
                        "std.time.durationBetween needs DateTime".into(),
                    )))
                }
            };
            let b = match values.get(1) {
                Some(Value::DateTime { millis, .. }) => *millis,
                _ => {
                    return Some(Err(Signal::Panic(
                        "std.time.durationBetween needs DateTime".into(),
                    )))
                }
            };
            Ok(Value::Duration(
                a.saturating_sub(b).saturating_mul(1_000_000),
            ))
        }
        _ => return None,
    };
    Some(result)
}

// ---------------------------------------------------------------------------
// std.sys additions
// ---------------------------------------------------------------------------

#[cfg(not(target_arch = "wasm32"))]
fn spawn_child(program: &str, args: &[String]) -> Result<ChildState, String> {
    use std::process::{Command, Stdio};
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| error.to_string())?;
    let stdin = child.stdin.take();
    let stdout = child.stdout.take().map(std::io::BufReader::new);
    let stderr = child.stderr.take().map(std::io::BufReader::new);
    Ok(ChildState {
        child,
        stdin,
        stdout,
        stderr,
        exited: None,
    })
}

fn eval_sys_ext(
    interp: &mut Interpreter,
    name: &str,
    values: &[Value],
    _span: Span,
) -> Option<Eval> {
    let result: Eval = match name {
        "env" => {
            let key = match text_at(values, 0, "std.sys.env") {
                Ok(key) => key,
                Err(signal) => return Some(Err(signal)),
            };
            match host_sys::env_get(&key) {
                Some(value) => Ok(some_value(Value::Text(value))),
                None => Ok(none_value()),
            }
        }
        "setEnv" | "removeEnv" => {
            let key = match text_at(values, 0, &format!("std.sys.{name}")) {
                Ok(key) => key,
                Err(signal) => return Some(Err(signal)),
            };
            #[cfg(not(target_arch = "wasm32"))]
            {
                if name == "setEnv" {
                    let value = match text_at(values, 1, "std.sys.setEnv") {
                        Ok(value) => value,
                        Err(signal) => return Some(Err(signal)),
                    };
                    std::env::set_var(&key, &value);
                } else {
                    std::env::remove_var(&key);
                }
                Ok(ok_value(Value::Unit))
            }
            #[cfg(target_arch = "wasm32")]
            {
                let _ = key;
                Ok(io_err(
                    "environment mutation is not supported in the sandbox",
                ))
            }
        }
        "envKeys" => Ok(Value::List(
            host_sys::env_entries()
                .into_iter()
                .map(|(key, _)| Value::Text(key))
                .collect(),
        )),
        "currentDir" => match host_sys::current_dir() {
            Ok(dir) => Ok(ok_value(Value::Text(dir))),
            Err(error) => Ok(err_value(io_error(&error))),
        },
        "setCurrentDir" => {
            let path = match text_at(values, 0, "std.sys.setCurrentDir") {
                Ok(path) => path,
                Err(signal) => return Some(Err(signal)),
            };
            #[cfg(not(target_arch = "wasm32"))]
            {
                match std::env::set_current_dir(&path) {
                    Ok(()) => Ok(ok_value(Value::Unit)),
                    Err(error) => Ok(err_value(io_error(&error))),
                }
            }
            #[cfg(target_arch = "wasm32")]
            {
                let _ = path;
                Ok(io_err(
                    "changing directories is not supported in the sandbox",
                ))
            }
        }
        "tempDir" => Ok(Value::Text(host_sys::temp_dir())),
        "homeDir" => {
            #[cfg(not(target_arch = "wasm32"))]
            {
                let home = std::env::var_os("HOME")
                    .or_else(|| std::env::var_os("USERPROFILE"))
                    .map(|value| value.to_string_lossy().into_owned());
                Ok(match home {
                    Some(home) => some_value(Value::Text(home)),
                    None => none_value(),
                })
            }
            #[cfg(target_arch = "wasm32")]
            {
                Ok(none_value())
            }
        }
        "exePath" => Ok(match host_sys::executable_path() {
            Some(path) => some_value(Value::Text(path)),
            None => none_value(),
        }),
        "processId" => Ok(Value::Int(host_sys::process_id())),
        "args" => Ok(Value::List(
            interp
                .args
                .iter()
                .map(|arg| Value::Text(arg.clone()))
                .collect(),
        )),
        "sleep" => {
            let millis = match int_arg(values, 0, "std.sys.sleep") {
                Ok(millis) => millis,
                Err(signal) => return Some(Err(signal)),
            };
            if millis > 0 {
                host_sys::sleep_millis(millis as u64);
            }
            Ok(Value::Unit)
        }
        "monotonicMillis" => Ok(Value::Int(host_sys::monotonic_millis())),
        "nowMillis" => Ok(Value::Int(host_sys::now_millis())),
        "cpuCount" => {
            #[cfg(not(target_arch = "wasm32"))]
            {
                let count = std::thread::available_parallelism()
                    .map(|count| count.get() as i64)
                    .unwrap_or(1);
                Ok(Value::Int(count))
            }
            #[cfg(target_arch = "wasm32")]
            {
                Ok(Value::Int(1))
            }
        }
        "spawn" => {
            let program = match text_at(values, 0, "std.sys.spawn") {
                Ok(program) => program,
                Err(signal) => return Some(Err(signal)),
            };
            let args: Vec<String> = match values.get(1) {
                Some(Value::List(items)) => items
                    .iter()
                    .map(|item| match item {
                        Value::Text(text) => text.clone(),
                        other => display_value(other),
                    })
                    .collect(),
                _ => Vec::new(),
            };
            #[cfg(not(target_arch = "wasm32"))]
            {
                match spawn_child(&program, &args) {
                    Ok(state) => Ok(ok_value(Value::ChildProcess(Rc::new(RefCell::new(state))))),
                    Err(message) => Ok(io_err(message)),
                }
            }
            #[cfg(target_arch = "wasm32")]
            {
                let _ = (program, args);
                Ok(io_err("processes are not supported in the sandbox"))
            }
        }
        "runPipeline" => {
            let Some(Value::List(raw_commands)) = values.first() else {
                return Some(Err(Signal::Panic(
                    "std.sys.runPipeline needs a List<List<Text>>".into(),
                )));
            };
            let mut commands: Vec<Vec<String>> = Vec::new();
            for command in raw_commands {
                let Value::List(parts) = command else {
                    return Some(Err(Signal::Panic(
                        "std.sys.runPipeline needs a List<List<Text>>".into(),
                    )));
                };
                commands.push(
                    parts
                        .iter()
                        .map(|part| match part {
                            Value::Text(text) => text.clone(),
                            other => display_value(other),
                        })
                        .collect(),
                );
            }
            #[cfg(not(target_arch = "wasm32"))]
            {
                use std::io::Write;
                if commands.is_empty() {
                    return Some(Ok(ok_value(Value::ProcessOutput(Box::new(
                        host_sys::ProcessResult {
                            exit_code: 0,
                            stdout: String::new(),
                            stderr: String::new(),
                        },
                    )))));
                }
                let mut input: Option<Vec<u8>> = None;
                let mut last = host_sys::ProcessResult {
                    exit_code: 0,
                    stdout: String::new(),
                    stderr: String::new(),
                };
                for command in &commands {
                    let Some(program) = command.first() else {
                        return Some(Ok(io_err("empty pipeline command")));
                    };
                    let mut state = match spawn_child(program, &command[1..]) {
                        Ok(state) => state,
                        Err(message) => return Some(Ok(io_err(message))),
                    };
                    if let (Some(stdin), Some(data)) = (state.stdin.as_mut(), input.as_ref()) {
                        if let Err(error) = stdin.write_all(data) {
                            return Some(Ok(io_err(error.to_string())));
                        }
                    }
                    drop(state.stdin.take());
                    let output = match state.child.wait_with_output() {
                        Ok(output) => output,
                        Err(error) => return Some(Ok(io_err(error.to_string()))),
                    };
                    last = host_sys::ProcessResult {
                        exit_code: output.status.code().unwrap_or(-1) as i64,
                        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
                        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
                    };
                    input = Some(output.stdout);
                }
                Ok(ok_value(Value::ProcessOutput(Box::new(last))))
            }
            #[cfg(target_arch = "wasm32")]
            {
                let _ = commands;
                Ok(io_err("processes are not supported in the sandbox"))
            }
        }
        _ => return None,
    };
    Some(result)
}

// ---------------------------------------------------------------------------
// std.data additions
// ---------------------------------------------------------------------------

fn eval_data_ext(
    interp: &mut Interpreter,
    name: &str,
    values: &[Value],
    span: Span,
) -> Option<Eval> {
    let result: Eval = match name {
        "parseJsonLines" => {
            let text = match text_arg(values, 0, "std.data.parseJsonLines") {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            let mut parsed = Vec::new();
            for (index, line) in text.lines().enumerate() {
                let line = line.trim();
                if line.is_empty() {
                    continue;
                }
                match parse_json(line) {
                    Ok(json) => parsed.push(Value::Json(json)),
                    Err(message) => {
                        return Some(Ok(err_value(parse_error(format!(
                            "line {}: {message}",
                            index + 1
                        )))))
                    }
                }
            }
            Ok(ok_value(Value::List(parsed)))
        }
        "formatJsonLines" => {
            let Some(Value::List(items)) = values.first() else {
                return Some(Err(Signal::Panic(
                    "std.data.formatJsonLines needs a List<Json>".into(),
                )));
            };
            let mut out = String::new();
            for item in items {
                let Value::Json(json) = item else {
                    return Some(Ok(err_value(parse_error(
                        "formatJsonLines needs Json elements".into(),
                    ))));
                };
                out.push_str(&stringify_json(json, false, 0));
                out.push('\n');
            }
            Ok(ok_value(Value::Text(out)))
        }
        "forEachCsvRow" => {
            let text = match text_arg(values, 0, "std.data.forEachCsvRow") {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            let callback = values.get(1).cloned().unwrap_or(Value::Unit);
            let rows = match data_formats::parse_csv(&text) {
                Ok(rows) => rows,
                Err(message) => return Some(Ok(err_value(parse_error(message)))),
            };
            let mut count = 0i64;
            for row in rows {
                let list = Value::List(row.into_iter().map(Value::Text).collect());
                if let Err(signal) = interp.call_value(callback.clone(), vec![list], span) {
                    return Some(Err(signal));
                }
                count += 1;
            }
            Ok(ok_value(Value::Int(count)))
        }
        "forEachJsonLine" => {
            let text = match text_arg(values, 0, "std.data.forEachJsonLine") {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            let callback = values.get(1).cloned().unwrap_or(Value::Unit);
            let mut count = 0i64;
            for (index, line) in text.lines().enumerate() {
                let line = line.trim();
                if line.is_empty() {
                    continue;
                }
                match parse_json(line) {
                    Ok(json) => {
                        if let Err(signal) =
                            interp.call_value(callback.clone(), vec![Value::Json(json)], span)
                        {
                            return Some(Err(signal));
                        }
                        count += 1;
                    }
                    Err(message) => {
                        return Some(Ok(err_value(parse_error(format!(
                            "line {}: {message}",
                            index + 1
                        )))))
                    }
                }
            }
            Ok(ok_value(Value::Int(count)))
        }
        "writeCsvRow" => {
            let Some(Value::List(items)) = values.first() else {
                return Some(Err(Signal::Panic(
                    "std.data.writeCsvRow needs a List<Text>".into(),
                )));
            };
            let fields: Vec<String> = items.iter().map(display_value).collect();
            Ok(Value::Text(data_formats::format_csv(&[fields])))
        }
        "xmlEscape" => {
            let text = match text_arg(values, 0, "std.data.xmlEscape") {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(Value::Text(
                text.replace('&', "&amp;")
                    .replace('<', "&lt;")
                    .replace('>', "&gt;")
                    .replace('"', "&quot;")
                    .replace('\'', "&apos;"),
            ))
        }
        "xmlUnescape" => {
            let text = match text_arg(values, 0, "std.data.xmlUnescape") {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(Value::Text(
                text.replace("&lt;", "<")
                    .replace("&gt;", ">")
                    .replace("&quot;", "\"")
                    .replace("&apos;", "'")
                    .replace("&amp;", "&"),
            ))
        }
        "formatXmlPretty" => {
            let Some(Value::Json(json)) = values.first() else {
                return Some(Err(Signal::Panic(
                    "std.data.formatXmlPretty needs Json".into(),
                )));
            };
            match value_to_data(&Value::Json(json.clone())) {
                Ok(data) => match data_formats::format_xml(&data) {
                    Ok(text) => Ok(ok_value(Value::Text(pretty_xml(&text)))),
                    Err(message) => Ok(err_value(parse_error(message))),
                },
                Err(message) => Ok(err_value(parse_error(message))),
            }
        }
        "serializeToJson" => {
            let Some(value) = values.first() else {
                return Some(Err(Signal::Panic(
                    "std.data.serializeToJson needs a value".into(),
                )));
            };
            match value_to_json(value) {
                Ok(json) => Ok(ok_value(Value::Json(json))),
                Err(message) => Ok(err_value(parse_error(message))),
            }
        }
        _ => return None,
    };
    Some(result)
}

fn json_to_data(json: &JsonValue) -> data_formats::DataValue {
    match json {
        JsonValue::Null => data_formats::DataValue::Null,
        JsonValue::Bool(flag) => data_formats::DataValue::Bool(*flag),
        JsonValue::Number(text) => data_formats::DataValue::Number(text.clone()),
        JsonValue::Text(text) => data_formats::DataValue::Text(text.clone()),
        JsonValue::Array(items) => {
            data_formats::DataValue::Array(items.iter().map(json_to_data).collect())
        }
        JsonValue::Object(fields) => data_formats::DataValue::Object(
            fields
                .iter()
                .map(|(name, value)| (name.clone(), json_to_data(value)))
                .collect(),
        ),
    }
}

fn value_to_data(value: &Value) -> Result<data_formats::DataValue, String> {
    match value {
        Value::Json(json) => Ok(json_to_data(json)),
        other => Ok(json_to_data(&value_to_json(other)?)),
    }
}

fn pretty_xml(xml: &str) -> String {
    let mut out = String::new();
    let mut depth = 0usize;
    let mut rest = xml.trim();
    while !rest.is_empty() {
        if let Some(stripped) = rest.strip_prefix('<') {
            let Some(end) = stripped.find('>') else {
                out.push_str(rest);
                out.push('\n');
                break;
            };
            let tag = format!("<{}>", &stripped[..end]);
            rest = &stripped[end + 1..];
            let closing = tag.starts_with("</");
            let special = tag.starts_with("<?") || tag.starts_with("<!");
            let self_closing = tag.ends_with("/>");
            if closing {
                depth = depth.saturating_sub(1);
            }
            for _ in 0..depth {
                out.push_str("  ");
            }
            out.push_str(&tag);
            out.push('\n');
            if !closing && !special && !self_closing {
                depth += 1;
            }
        } else {
            let end = rest.find('<').unwrap_or(rest.len());
            let text = rest[..end].trim();
            rest = &rest[end..];
            if !text.is_empty() {
                for _ in 0..depth {
                    out.push_str("  ");
                }
                out.push_str(text);
                out.push('\n');
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// std.reflect, std.debug, std.test and std.bench
// ---------------------------------------------------------------------------

fn value_kind(value: &Value) -> &'static str {
    match value {
        Value::Unit => "unit",
        Value::Int(_) => "int",
        Value::Float(_) => "float",
        Value::Bool(_) => "bool",
        Value::Char(_) => "char",
        Value::Text(_) => "text",
        Value::Bytes(_) => "bytes",
        Value::List(_) => "list",
        Value::Map(_) => "map",
        Value::Set(_) => "set",
        Value::Queue(_) => "queue",
        Value::Stack(_) => "stack",
        Value::Deque(_) => "deque",
        Value::Struct { .. } => "struct",
        Value::Enum { .. } => "enum",
        Value::Record(_) => "record",
        Value::Tuple(_) => "tuple",
        Value::Array(_) => "array",
        Value::Json(_) => "json",
        Value::Function(_) | Value::Closure(_) => "function",
        Value::Iterator(_) => "iterator",
        Value::Duration(_) => "duration",
        Value::DateTime { .. } => "datetime",
        _ => "value",
    }
}

fn value_fields(value: &Value) -> Vec<(String, Value)> {
    match value {
        Value::Struct { fields, .. } | Value::Enum { fields, .. } | Value::Record(fields) => {
            fields.clone()
        }
        _ => Vec::new(),
    }
}

fn eval_reflect(interp: &mut Interpreter, name: &str, values: &[Value]) -> Option<Eval> {
    let value = values.first();
    let result: Eval = match name {
        "typeName" => Ok(Value::Text(match value {
            Some(value) => value_type_name(value),
            None => "Unit".into(),
        })),
        "valueKind" => Ok(Value::Text(value.map(value_kind).unwrap_or("unit").into())),
        "fields" => Ok(Value::List(
            value
                .map(|v| {
                    value_fields(v)
                        .into_iter()
                        .map(|(name, _)| Value::Text(name))
                        .collect()
                })
                .unwrap_or_default(),
        )),
        "methodNames" => {
            let type_name = value.map(value_type_name).unwrap_or_default();
            let mut names: Vec<String> = interp
                .methods
                .keys()
                .filter(|(owner, _)| *owner == type_name)
                .map(|(_, name)| name.clone())
                .collect();
            if let Some(traits) = interp.trait_impls.get(&type_name) {
                for trait_name in traits {
                    if let Some(methods) = interp.trait_defaults.get(trait_name) {
                        names.extend(methods.keys().cloned());
                    }
                }
            }
            names.sort();
            names.dedup();
            Ok(Value::List(names.into_iter().map(Value::Text).collect()))
        }
        "fieldCount" => Ok(Value::Int(
            value.map(|v| value_fields(v).len() as i64).unwrap_or(0),
        )),
        "getField" => {
            let Some(value) = value else {
                return Some(Err(Signal::Panic(
                    "std.reflect.getField needs a value".into(),
                )));
            };
            let field = match text_at(values, 1, "std.reflect.getField") {
                Ok(field) => field,
                Err(signal) => return Some(Err(signal)),
            };
            match value_fields(value)
                .into_iter()
                .find(|(name, _)| *name == field)
            {
                Some((_, field_value)) => match value_to_json(&field_value) {
                    Ok(json) => Ok(some_value(Value::Json(json))),
                    Err(_) => Ok(none_value()),
                },
                None => Ok(none_value()),
            }
        }
        "hasField" => {
            let Some(value) = value else {
                return Some(Err(Signal::Panic(
                    "std.reflect.hasField needs a value".into(),
                )));
            };
            let field = match text_at(values, 1, "std.reflect.hasField") {
                Ok(field) => field,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(Value::Bool(
                value_fields(value).iter().any(|(name, _)| *name == field),
            ))
        }
        "hasMethod" => {
            let Some(value) = value else {
                return Some(Err(Signal::Panic(
                    "std.reflect.hasMethod needs a value".into(),
                )));
            };
            let method = match text_at(values, 1, "std.reflect.hasMethod") {
                Ok(method) => method,
                Err(signal) => return Some(Err(signal)),
            };
            let type_name = value_type_name(value);
            let exists = interp
                .methods
                .contains_key(&(type_name.clone(), method.clone()))
                || interp.trait_impls.get(&type_name).is_some_and(|traits| {
                    traits.iter().any(|trait_name| {
                        interp
                            .trait_defaults
                            .get(trait_name)
                            .is_some_and(|methods| methods.contains_key(&method))
                    })
                });
            Ok(Value::Bool(exists))
        }
        "enumVariant" => Ok(match value {
            Some(Value::Enum { variant, .. }) => some_value(Value::Text(variant.clone())),
            _ => none_value(),
        }),
        "valueToJson" => Ok(match value {
            Some(value) => match value_to_json(value) {
                Ok(json) => ok_value(Value::Json(json)),
                Err(message) => json_error("NotSerializable", message),
            },
            None => json_error("NotSerializable", "no value".into()),
        }),
        "isStruct" => Ok(Value::Bool(matches!(value, Some(Value::Struct { .. })))),
        "isEnum" => Ok(Value::Bool(matches!(value, Some(Value::Enum { .. })))),
        _ => return None,
    };
    Some(result)
}

fn debug_dump(value: &Value) -> String {
    match value {
        Value::Struct { type_name, fields } => {
            let body = fields
                .iter()
                .map(|(name, value)| format!("{name}: {}", debug_dump(value)))
                .collect::<Vec<_>>()
                .join(", ");
            format!("{type_name} {{ {body} }}")
        }
        Value::Enum {
            type_name,
            variant,
            fields,
        } => {
            if fields.is_empty() {
                format!("{type_name}.{variant}")
            } else {
                let body = fields
                    .iter()
                    .map(|(name, value)| format!("{name}: {}", debug_dump(value)))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("{type_name}.{variant} {{ {body} }}")
            }
        }
        Value::Text(text) => format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\"")),
        Value::Char(ch) => format!("'{ch}'"),
        Value::List(items) => {
            let body = items.iter().map(debug_dump).collect::<Vec<_>>().join(", ");
            format!("[{body}]")
        }
        other => format_value(other, None),
    }
}

fn panic_message(values: &[Value], index: usize, default: &str) -> String {
    values
        .get(index)
        .map(display_value)
        .filter(|text| !text.is_empty())
        .unwrap_or_else(|| default.to_string())
}

fn eval_debug(interp: &mut Interpreter, name: &str, values: &[Value]) -> Option<Eval> {
    let result: Eval = match name {
        "assert" => {
            if matches!(values.first(), Some(Value::Bool(true))) {
                Ok(Value::Unit)
            } else {
                Err(Signal::Panic(panic_message(values, 1, "assertion failed")))
            }
        }
        "assertEq" | "assertNotEqual" => {
            let (Some(left), Some(right)) = (values.first(), values.get(1)) else {
                return Some(Err(Signal::Panic("assertEq needs two values".into())));
            };
            let equal = values_equal(left, right);
            let pass = if name == "assertEq" { equal } else { !equal };
            if pass {
                Ok(Value::Unit)
            } else {
                Err(Signal::Panic(format!(
                    "assertion failed: {} {} {} ({})",
                    debug_dump(left),
                    if name == "assertEq" { "!=" } else { "==" },
                    debug_dump(right),
                    panic_message(values, 2, name)
                )))
            }
        }
        "assertNear" => {
            let actual = match float_arg(values, 0, "std.debug.assertNear") {
                Ok(value) => value,
                Err(signal) => return Some(Err(signal)),
            };
            let expected = match float_arg(values, 1, "std.debug.assertNear") {
                Ok(value) => value,
                Err(signal) => return Some(Err(signal)),
            };
            let tolerance = match float_arg(values, 2, "std.debug.assertNear") {
                Ok(value) => value,
                Err(signal) => return Some(Err(signal)),
            };
            if (actual - expected).abs() <= tolerance {
                Ok(Value::Unit)
            } else {
                Err(Signal::Panic(format!(
                    "assertion failed: {actual} is not within {tolerance} of {expected}"
                )))
            }
        }
        "print" => {
            let text = values
                .first()
                .map(debug_dump)
                .unwrap_or_else(|| "()".into());
            interp.stderr.push_str(&text);
            interp.stderr.push('\n');
            Ok(Value::Unit)
        }
        "dump" => Ok(Value::Text(
            values
                .first()
                .map(debug_dump)
                .unwrap_or_else(|| "()".into()),
        )),
        "trace" => {
            if interp.call_stack.is_empty() {
                Ok(Value::Text("(empty trace)".into()))
            } else {
                Ok(Value::Text(interp.call_stack.join("\n")))
            }
        }
        "stackDepth" => Ok(Value::Int(interp.call_stack.len() as i64)),
        "breakpoint" => Ok(Value::Unit),
        _ => return None,
    };
    Some(result)
}

fn eval_test(interp: &mut Interpreter, name: &str, values: &[Value]) -> Option<Eval> {
    let result: Eval = match name {
        "assertTrue" | "assertFalse" => {
            let actual = matches!(values.first(), Some(Value::Bool(true)));
            let pass = if name == "assertTrue" {
                actual
            } else {
                !actual
            };
            if pass {
                Ok(Value::Unit)
            } else {
                Err(Signal::Panic(panic_message(
                    values,
                    1,
                    if name == "assertTrue" {
                        "expected true"
                    } else {
                        "expected false"
                    },
                )))
            }
        }
        "assertEqual" | "assertNotEqual" => {
            let (Some(left), Some(right)) = (values.first(), values.get(1)) else {
                return Some(Err(Signal::Panic("assertEqual needs two values".into())));
            };
            let equal = values_equal(left, right);
            let pass = if name == "assertEqual" { equal } else { !equal };
            if pass {
                Ok(Value::Unit)
            } else {
                Err(Signal::Panic(format!(
                    "expected {}, found {} ({})",
                    debug_dump(right),
                    debug_dump(left),
                    panic_message(values, 2, name)
                )))
            }
        }
        "assertNear" => {
            let actual = match float_arg(values, 0, "std.test.assertNear") {
                Ok(value) => value,
                Err(signal) => return Some(Err(signal)),
            };
            let expected = match float_arg(values, 1, "std.test.assertNear") {
                Ok(value) => value,
                Err(signal) => return Some(Err(signal)),
            };
            let tolerance = match float_arg(values, 2, "std.test.assertNear") {
                Ok(value) => value,
                Err(signal) => return Some(Err(signal)),
            };
            if (actual - expected).abs() <= tolerance {
                Ok(Value::Unit)
            } else {
                Err(Signal::Panic(format!(
                    "expected {expected} +/- {tolerance}, found {actual}"
                )))
            }
        }
        "fail" => Err(Signal::Panic(panic_message(values, 0, "test failed"))),
        "currentTest" => Ok(Value::Text(
            interp.current_function.clone().unwrap_or_default(),
        )),
        "group" => {
            let body = values.get(1).cloned().unwrap_or(Value::Unit);
            interp.call_value(body, Vec::new(), Span::new(0, 0))
        }
        "expectPanic" => {
            let body = values.first().cloned().unwrap_or(Value::Unit);
            match interp.call_value(body, Vec::new(), Span::new(0, 0)) {
                Err(Signal::Panic(_)) => Ok(Value::Unit),
                Ok(_) => Err(Signal::Panic(panic_message(
                    values,
                    1,
                    "expected the block to panic",
                ))),
                Err(other) => Err(other),
            }
        }
        _ => return None,
    };
    Some(result)
}

fn now_nanos() -> i64 {
    #[cfg(not(target_arch = "wasm32"))]
    {
        use std::sync::OnceLock;
        use std::time::Instant;
        static ORIGIN: OnceLock<Instant> = OnceLock::new();
        let origin = ORIGIN.get_or_init(Instant::now);
        origin.elapsed().as_nanos() as i64
    }
    #[cfg(target_arch = "wasm32")]
    {
        0
    }
}

fn bench_measure(
    interp: &mut Interpreter,
    values: &[Value],
    span: Span,
) -> Result<(i64, i64), Signal> {
    let iterations = int_arg(values, 0, "std.bench")?;
    if iterations < 0 {
        return Err(Signal::Panic(
            "bench iterations must be non-negative".into(),
        ));
    }
    let body = values.get(1).cloned().unwrap_or(Value::Unit);
    let start = now_nanos();
    for _ in 0..iterations {
        interp.call_value(body.clone(), Vec::new(), span)?;
    }
    let total = now_nanos().saturating_sub(start);
    Ok((iterations, total))
}

fn eval_bench(interp: &mut Interpreter, name: &str, values: &[Value], span: Span) -> Option<Eval> {
    match name {
        "nowNanos" => Some(Ok(Value::Int(now_nanos()))),
        "measure" => Some(match bench_measure(interp, values, span) {
            Ok((_, total)) => Ok(Value::Int(total)),
            Err(signal) => Err(signal),
        }),
        "measureAverage" => Some(match bench_measure(interp, values, span) {
            Ok((iterations, total)) => Ok(Value::Float(if iterations > 0 {
                total as f64 / iterations as f64
            } else {
                0.0
            })),
            Err(signal) => Err(signal),
        }),
        "run" | "report" => {
            let label = match text_at(values, 0, &format!("std.bench.{name}")) {
                Ok(label) => label,
                Err(signal) => return Some(Err(signal)),
            };
            let body_values: Vec<Value> = values.iter().skip(1).cloned().collect();
            match bench_measure(interp, &body_values, span) {
                Ok((iterations, total)) => {
                    let average = if iterations > 0 {
                        total as f64 / iterations as f64
                    } else {
                        0.0
                    };
                    let summary = format!(
                        "{label}: {iterations} iterations, total {total} ns, avg {average:.1} ns"
                    );
                    if name == "report" {
                        interp.stdout.push_str(&summary);
                        interp.stdout.push('\n');
                        Some(Ok(Value::Unit))
                    } else {
                        Some(Ok(Value::Text(summary)))
                    }
                }
                Err(signal) => Some(Err(signal)),
            }
        }
        "blackBox" => Some(Ok(values.first().cloned().unwrap_or(Value::Unit))),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// std.concurrent
// ---------------------------------------------------------------------------

fn eval_concurrent(
    interp: &mut Interpreter,
    name: &str,
    values: &[Value],
    span: Span,
) -> Option<Eval> {
    let result: Eval = match name {
        "atomic" => {
            let initial = match int_arg(values, 0, "std.concurrent.atomic") {
                Ok(value) => value,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(Value::AtomicInt(Rc::new(AtomicI64::new(initial))))
        }
        "taskQueue" => Ok(Value::TaskQueue(Rc::new(RefCell::new(VecDeque::new())))),
        "workerCount" => Ok(Value::Int(1)),
        "yield" => Ok(Value::Unit),
        "parallelFor" => {
            let start = match int_arg(values, 0, "std.concurrent.parallelFor") {
                Ok(value) => value,
                Err(signal) => return Some(Err(signal)),
            };
            let end = match int_arg(values, 1, "std.concurrent.parallelFor") {
                Ok(value) => value,
                Err(signal) => return Some(Err(signal)),
            };
            let body = values.get(2).cloned().unwrap_or(Value::Unit);
            for index in start..end {
                if let Err(signal) = interp.call_value(body.clone(), vec![Value::Int(index)], span)
                {
                    return Some(Err(signal));
                }
            }
            Ok(Value::Unit)
        }
        "parallelMap" => {
            let Some(Value::List(items)) = values.first() else {
                return Some(Err(Signal::Panic(
                    "std.concurrent.parallelMap needs a List".into(),
                )));
            };
            let body = values.get(1).cloned().unwrap_or(Value::Unit);
            let mut mapped = Vec::with_capacity(items.len());
            for item in items {
                match interp.call_value(body.clone(), vec![item.clone()], span) {
                    Ok(value) => mapped.push(value),
                    Err(signal) => return Some(Err(signal)),
                }
            }
            Ok(Value::List(mapped))
        }
        "channel" => Ok(Value::Channel(Rc::new(RefCell::new(ChannelState {
            queue: VecDeque::new(),
            closed: false,
        })))),
        "mutex" => Ok(Value::Mutex(Rc::new(RefCell::new(
            values.first().cloned().unwrap_or(Value::Unit),
        )))),
        _ => return None,
    };
    Some(result)
}

// ---------------------------------------------------------------------------
// std.net
// ---------------------------------------------------------------------------

fn eval_net(name: &str, values: &[Value], _span: Span) -> Option<Eval> {
    let result: Eval = match name {
        "isSupported" => {
            #[cfg(not(target_arch = "wasm32"))]
            {
                Ok(Value::Bool(true))
            }
            #[cfg(target_arch = "wasm32")]
            {
                Ok(Value::Bool(false))
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        "tcpConnect" => {
            let host = match text_at(values, 0, "std.net.tcpConnect") {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            let port = match int_at(values, 1, "std.net.tcpConnect") {
                Ok(port) => port,
                Err(signal) => return Some(Err(signal)),
            };
            match std::net::TcpStream::connect((host.as_str(), port as u16)) {
                Ok(stream) => match stream.try_clone() {
                    Ok(writer) => {
                        let reader = std::io::BufReader::new(stream);
                        Ok(ok_value(Value::TcpStream(Rc::new(RefCell::new(
                            NetStream { reader, writer },
                        )))))
                    }
                    Err(error) => Ok(net_error("Unsupported", error.to_string())),
                },
                Err(error) => Ok(net_error(net_kind(&error), error.to_string())),
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        "tcpListen" => {
            let address = match text_at(values, 0, "std.net.tcpListen") {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            let port = match int_at(values, 1, "std.net.tcpListen") {
                Ok(port) => port,
                Err(signal) => return Some(Err(signal)),
            };
            match std::net::TcpListener::bind((address.as_str(), port as u16)) {
                Ok(listener) => Ok(ok_value(Value::TcpListener(Rc::new(RefCell::new(
                    NetListener { listener },
                ))))),
                Err(error) => Ok(net_error(net_kind(&error), error.to_string())),
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        "udpBind" => {
            let address = match text_at(values, 0, "std.net.udpBind") {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            let port = match int_at(values, 1, "std.net.udpBind") {
                Ok(port) => port,
                Err(signal) => return Some(Err(signal)),
            };
            match std::net::UdpSocket::bind((address.as_str(), port as u16)) {
                Ok(socket) => Ok(ok_value(Value::UdpSocket(Rc::new(RefCell::new(
                    UdpSocketState {
                        socket,
                        last_peer: None,
                    },
                ))))),
                Err(error) => Ok(net_error(net_kind(&error), error.to_string())),
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        "resolve" => {
            use std::net::ToSocketAddrs;
            let host = match text_at(values, 0, "std.net.resolve") {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            match (host.as_str(), 0u16).to_socket_addrs() {
                Ok(addresses) => {
                    let mut seen = Vec::new();
                    for address in addresses {
                        let text = address.ip().to_string();
                        if !seen.contains(&text) {
                            seen.push(text);
                        }
                    }
                    Ok(ok_value(Value::List(
                        seen.into_iter().map(Value::Text).collect(),
                    )))
                }
                Err(error) => Ok(net_error("NotFound", error.to_string())),
            }
        }
        #[cfg(target_arch = "wasm32")]
        "tcpConnect" | "tcpListen" | "udpBind" | "resolve" => Ok(net_error(
            "Unsupported",
            "networking is not supported in the browser sandbox",
        )),
        _ => return None,
    };
    Some(result)
}

// ---------------------------------------------------------------------------
// std.db
// ---------------------------------------------------------------------------

fn open_database(path: &str) -> Result<Value, String> {
    let store = match host_fs::read_text(path) {
        Ok(text) => db_impl::Store::from_json(&text)?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => db_impl::Store::new(),
        Err(error) => return Err(error.to_string()),
    };
    Ok(Value::Database(Rc::new(RefCell::new(DatabaseHandle {
        store,
        path: Some(path.to_string()),
    }))))
}

fn eval_db(
    interp: &mut Interpreter,
    namespace: &str,
    name: &str,
    values: &[Value],
    span: Span,
) -> Option<Eval> {
    let result: Eval = match (namespace, name) {
        ("db", "open") | ("db", "openPersistent") => {
            let path = match text_at(values, 0, &format!("std.db.{name}")) {
                Ok(path) => path,
                Err(signal) => return Some(Err(signal)),
            };
            match open_database(&path) {
                Ok(database) => Ok(ok_value(database)),
                Err(message) => Ok(db_error("InvalidInput", message)),
            }
        }
        ("db", "inMemory") => Ok(Value::Database(Rc::new(RefCell::new(DatabaseHandle {
            store: db_impl::Store::new(),
            path: None,
        })))),
        ("db", "fromJson") => {
            let text = match text_at(values, 0, "std.db.fromJson") {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            match db_impl::Store::from_json(&text) {
                Ok(store) => Ok(ok_value(Value::Database(Rc::new(RefCell::new(
                    DatabaseHandle { store, path: None },
                ))))),
                Err(message) => Ok(db_error("InvalidInput", message)),
            }
        }
        ("db", "isAvailable") => Ok(Value::Bool(true)),
        ("db", name) => {
            let Some(Value::Database(database)) = values.first() else {
                return None;
            };
            let database = database.clone();
            let args = &values[1..];
            let db_err = |message: String, code: &str| db_error(code, message);
            match name {
                "createTable" => {
                    let Some(Value::Text(table)) = args.first() else {
                        return Some(Err(Signal::Panic("createTable needs a table name".into())));
                    };
                    let mut guard = database.borrow_mut();
                    match guard.store.create_table(table) {
                        Ok(()) => Ok(ok_value(Value::Unit)),
                        Err(message) => {
                            let code = if message.contains("exists") {
                                "Conflict"
                            } else {
                                "InvalidInput"
                            };
                            Ok(db_err(message, code))
                        }
                    }
                }
                "dropTable" => {
                    let Some(Value::Text(table)) = args.first() else {
                        return Some(Err(Signal::Panic("dropTable needs a table name".into())));
                    };
                    let mut guard = database.borrow_mut();
                    match guard.store.drop_table(table) {
                        Ok(()) => Ok(ok_value(Value::Unit)),
                        Err(message) => Ok(db_err(message, "NotFound")),
                    }
                }
                "tables" => {
                    let guard = database.borrow();
                    Ok(Value::List(
                        guard.store.tables().into_iter().map(Value::Text).collect(),
                    ))
                }
                "insert" => {
                    let (Some(Value::Text(table)), Some(Value::Json(document))) =
                        (args.first(), args.get(1))
                    else {
                        return Some(Err(Signal::Panic(
                            "Database.insert needs a table name and Json".into(),
                        )));
                    };
                    let mut guard = database.borrow_mut();
                    match guard.store.insert(table, document.clone()) {
                        Ok(id) => Ok(ok_value(Value::Int(id))),
                        Err(message) => Ok(db_err(message, "NotFound")),
                    }
                }
                "all" => {
                    let Some(Value::Text(table)) = args.first() else {
                        return Some(Err(Signal::Panic("Database.all needs a table name".into())));
                    };
                    let guard = database.borrow();
                    match guard.store.all(table) {
                        Ok(rows) => Ok(ok_value(Value::List(
                            rows.into_iter().map(Value::Json).collect(),
                        ))),
                        Err(message) => Ok(db_err(message, "NotFound")),
                    }
                }
                "get" => {
                    let (Some(Value::Text(table)), Some(Value::Int(id))) =
                        (args.first(), args.get(1))
                    else {
                        return Some(Err(Signal::Panic(
                            "Database.get needs a table name and Int id".into(),
                        )));
                    };
                    let guard = database.borrow();
                    match guard.store.get(table, *id) {
                        Ok(Some(row)) => Ok(ok_value(some_value(Value::Json(row)))),
                        Ok(None) => Ok(ok_value(none_value())),
                        Err(message) => Ok(db_err(message, "NotFound")),
                    }
                }
                "update" => {
                    let (
                        Some(Value::Text(table)),
                        Some(Value::Int(id)),
                        Some(Value::Json(document)),
                    ) = (args.first(), args.get(1), args.get(2))
                    else {
                        return Some(Err(Signal::Panic(
                            "Database.update needs a table name, Int id and Json".into(),
                        )));
                    };
                    let mut guard = database.borrow_mut();
                    match guard.store.update(table, *id, document.clone()) {
                        Ok(()) => Ok(ok_value(Value::Bool(true))),
                        Err(message) => {
                            if message.contains("no record") || message.contains("not found") {
                                Ok(ok_value(Value::Bool(false)))
                            } else {
                                Ok(db_err(message, "NotFound"))
                            }
                        }
                    }
                }
                "delete" => {
                    let (Some(Value::Text(table)), Some(Value::Int(id))) =
                        (args.first(), args.get(1))
                    else {
                        return Some(Err(Signal::Panic(
                            "Database.delete needs a table name and Int id".into(),
                        )));
                    };
                    let mut guard = database.borrow_mut();
                    match guard.store.delete(table, *id) {
                        Ok(deleted) => Ok(ok_value(Value::Bool(deleted))),
                        Err(message) => Ok(db_err(message, "NotFound")),
                    }
                }
                "count" => {
                    let Some(Value::Text(table)) = args.first() else {
                        return Some(Err(Signal::Panic(
                            "Database.count needs a table name".into(),
                        )));
                    };
                    let guard = database.borrow();
                    match guard.store.count(table) {
                        Ok(count) => Ok(ok_value(Value::Int(count))),
                        Err(message) => Ok(db_err(message, "NotFound")),
                    }
                }
                "ids" => {
                    let Some(Value::Text(table)) = args.first() else {
                        return Some(Err(Signal::Panic("Database.ids needs a table name".into())));
                    };
                    let guard = database.borrow();
                    match guard.store.all_ids(table) {
                        Ok(ids) => Ok(ok_value(Value::List(
                            ids.into_iter().map(Value::Int).collect(),
                        ))),
                        Err(message) => Ok(db_err(message, "NotFound")),
                    }
                }
                "toJson" => {
                    let guard = database.borrow();
                    match parse_json(&guard.store.to_json()) {
                        Ok(json) => Ok(Value::Json(json)),
                        Err(message) => Ok(db_err(message, "InvalidInput")),
                    }
                }
                "path" => {
                    let guard = database.borrow();
                    Ok(Value::Text(guard.path.clone().unwrap_or_default()))
                }
                "close" => Ok(Value::Unit),
                "find" => return Some(eval_db_find(interp, values, span)),
                "save" => {
                    let text = database.borrow().store.to_json();
                    let path = database.borrow().path.clone();
                    match path {
                        Some(path) => match host_fs::write_text(&path, &text) {
                            Ok(()) => Ok(ok_value(Value::Unit)),
                            Err(error) => Ok(db_err(error.to_string(), "InvalidInput")),
                        },
                        None => Ok(ok_value(Value::Unit)),
                    }
                }
                _ => return None,
            }
        }
        ("media", name) => return eval_media(name, values, span),
        ("gui", name) => return eval_gui(name, values),
        _ => return None,
    };
    Some(result)
}

fn eval_db_find(interp: &mut Interpreter, values: &[Value], span: Span) -> Result<Value, Signal> {
    let (Some(Value::Database(database)), Some(Value::Text(table)), Some(callback)) =
        (values.first(), values.get(1), values.get(2))
    else {
        return Err(Signal::Panic(
            "Database.find needs a table name and a callback".into(),
        ));
    };
    let rows = {
        let guard = database.borrow();
        match guard.store.all(table) {
            Ok(rows) => rows,
            Err(message) => return Ok(db_error("NotFound", message)),
        }
    };
    let mut matched = Vec::new();
    for row in rows {
        let keep = interp.call_value(callback.clone(), vec![Value::Json(row.clone())], span)?;
        if matches!(keep, Value::Bool(true)) {
            matched.push(Value::Json(row));
        }
    }
    Ok(ok_value(Value::List(matched)))
}

// ---------------------------------------------------------------------------
// std.media
// ---------------------------------------------------------------------------

fn eval_media(name: &str, values: &[Value], _span: Span) -> Option<Eval> {
    let result: Eval = match name {
        "newImage" => {
            let width = match int_at(values, 0, "std.media.newImage") {
                Ok(value) => value,
                Err(signal) => return Some(Err(signal)),
            };
            let height = match int_at(values, 1, "std.media.newImage") {
                Ok(value) => value,
                Err(signal) => return Some(Err(signal)),
            };
            if width < 0 || height < 0 {
                return Some(Ok(media_error(
                    "InvalidInput",
                    "image size must be non-negative",
                )));
            }
            match media_impl::ImageData::new(width as usize, height as usize) {
                Ok(image) => Ok(ok_value(Value::Image(Rc::new(RefCell::new(image))))),
                Err(message) => Ok(media_error("InvalidInput", message)),
            }
        }
        "newImageFilled" => {
            let mut numbers = [0i64; 6];
            for (index, slot) in numbers.iter_mut().enumerate() {
                match int_at(values, index, "std.media.newImageFilled") {
                    Ok(value) => *slot = value,
                    Err(signal) => return Some(Err(signal)),
                }
            }
            let [width, height, r, g, b, a] = numbers;
            if width < 0 || height < 0 {
                return Some(Ok(media_error(
                    "InvalidInput",
                    "image size must be non-negative",
                )));
            }
            let pixel = |value: i64| value.clamp(0, 255) as u8;
            match media_impl::ImageData::new(width as usize, height as usize) {
                Ok(mut image) => {
                    image.fill(pixel(r), pixel(g), pixel(b), pixel(a));
                    Ok(ok_value(Value::Image(Rc::new(RefCell::new(image)))))
                }
                Err(message) => Ok(media_error("InvalidInput", message)),
            }
        }
        "imageFromRgba" => {
            let width = match int_at(values, 0, "std.media.imageFromRgba") {
                Ok(value) => value,
                Err(signal) => return Some(Err(signal)),
            };
            let height = match int_at(values, 1, "std.media.imageFromRgba") {
                Ok(value) => value,
                Err(signal) => return Some(Err(signal)),
            };
            let bytes = match bytes_at(values, 2, "std.media.imageFromRgba") {
                Ok(value) => value,
                Err(signal) => return Some(Err(signal)),
            };
            if width < 0 || height < 0 {
                return Some(Ok(media_error(
                    "InvalidInput",
                    "image size must be non-negative",
                )));
            }
            match media_impl::ImageData::from_rgba(width as usize, height as usize, &bytes) {
                Ok(image) => Ok(ok_value(Value::Image(Rc::new(RefCell::new(image))))),
                Err(message) => Ok(media_error("InvalidInput", message)),
            }
        }
        "imageFromPpm" | "imageFromBmp" => {
            let bytes = match bytes_at(values, 0, &format!("std.media.{name}")) {
                Ok(value) => value,
                Err(signal) => return Some(Err(signal)),
            };
            let decoded = if name == "imageFromPpm" {
                media_impl::ImageData::decode_ppm(&bytes)
            } else {
                media_impl::ImageData::decode_bmp(&bytes)
            };
            match decoded {
                Ok(image) => Ok(ok_value(Value::Image(Rc::new(RefCell::new(image))))),
                Err(message) => Ok(media_error("InvalidInput", message)),
            }
        }
        "loadImage" => {
            let path = match text_at(values, 0, "std.media.loadImage") {
                Ok(path) => path,
                Err(signal) => return Some(Err(signal)),
            };
            let bytes = match host_fs::read_bytes(&path) {
                Ok(bytes) => bytes,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    return Some(Ok(media_error("NotFound", error.to_string())))
                }
                Err(error) => return Some(Ok(media_error("InvalidInput", error.to_string()))),
            };
            let lower = path.to_ascii_lowercase();
            let decoded = if lower.ends_with(".bmp") {
                media_impl::ImageData::decode_bmp(&bytes)
            } else {
                media_impl::ImageData::decode_ppm(&bytes)
            };
            match decoded {
                Ok(image) => Ok(ok_value(Value::Image(Rc::new(RefCell::new(image))))),
                Err(message) => Ok(media_error("InvalidInput", message)),
            }
        }
        "encodeWav" => {
            let Some(Value::List(items)) = values.first() else {
                return Some(Err(Signal::Panic(
                    "std.media.encodeWav needs a List<Float>".into(),
                )));
            };
            let sample_rate = match int_at(values, 1, "std.media.encodeWav") {
                Ok(value) => value,
                Err(signal) => return Some(Err(signal)),
            };
            if sample_rate <= 0 {
                return Some(Ok(media_error(
                    "InvalidInput",
                    "sample rate must be positive",
                )));
            }
            let mut samples = Vec::with_capacity(items.len());
            for item in items {
                let value = match item {
                    Value::Float(value) => *value,
                    Value::Int(value) => *value as f64,
                    _ => {
                        return Some(Ok(media_error(
                            "InvalidInput",
                            "encodeWav samples must be Float values",
                        )))
                    }
                };
                samples.push((value.clamp(-1.0, 1.0) * 32767.0) as i16);
            }
            let data = media_impl::WavData {
                sample_rate: sample_rate as u32,
                channels: 1,
                bits_per_sample: 16,
                samples,
            };
            match media_impl::encode_wav(&data) {
                Ok(bytes) => Ok(ok_value(Value::Bytes(bytes))),
                Err(message) => Ok(media_error("InvalidInput", message)),
            }
        }
        "wavSamples" | "wavSampleRate" | "wavChannels" => {
            let bytes = match bytes_at(values, 0, &format!("std.media.{name}")) {
                Ok(value) => value,
                Err(signal) => return Some(Err(signal)),
            };
            match media_impl::decode_wav(&bytes) {
                Ok(data) => match name {
                    "wavSampleRate" => Ok(ok_value(Value::Int(i64::from(data.sample_rate)))),
                    "wavChannels" => Ok(ok_value(Value::Int(i64::from(data.channels)))),
                    _ => Ok(ok_value(Value::List(
                        data.samples
                            .into_iter()
                            .map(|sample| Value::Float(f64::from(sample) / 32768.0))
                            .collect(),
                    ))),
                },
                Err(message) => Ok(media_error("InvalidInput", message)),
            }
        }
        _ => {
            // Method-style calls on Image are routed here with the image as
            // the first value when the receiver is handled by eval_method.
            return None;
        }
    };
    Some(result)
}

// ---------------------------------------------------------------------------
// std.gui
// ---------------------------------------------------------------------------

fn json_list(items: &[Value], label: &str) -> Result<Vec<JsonValue>, Signal> {
    items
        .iter()
        .map(|item| match item {
            Value::Json(json) => Ok(json.clone()),
            _ => Err(Signal::Panic(format!(
                "{label} needs Json elements, found {}",
                display_value(item)
            ))),
        })
        .collect()
}

fn eval_gui(name: &str, values: &[Value]) -> Option<Eval> {
    let result: Eval = match name {
        "label" => {
            let text = match text_at(values, 0, "std.gui.label") {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(Value::Json(gui_impl::label(&text)))
        }
        "button" | "textField" => {
            let id = match text_at(values, 0, &format!("std.gui.{name}")) {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            let text = match text_at(values, 1, &format!("std.gui.{name}")) {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(Value::Json(if name == "button" {
                gui_impl::button(&id, &text)
            } else {
                gui_impl::text_field(&id, &text)
            }))
        }
        "checkbox" => {
            let id = match text_at(values, 0, "std.gui.checkbox") {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            let checked = match bool_arg(values, 1, "std.gui.checkbox") {
                Ok(flag) => flag,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(Value::Json(gui_impl::checkbox(&id, checked)))
        }
        "column" | "row" | "stack" => {
            let Some(Value::List(items)) = values.first() else {
                return Some(Err(Signal::Panic(format!(
                    "std.gui.{name} needs a List<Json>"
                ))));
            };
            let children = match json_list(items, &format!("std.gui.{name}")) {
                Ok(children) => children,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(Value::Json(match name {
                "column" => gui_impl::column(children),
                "row" => gui_impl::row(children),
                _ => gui_impl::stack(children),
            }))
        }
        "spacer" => Ok(Value::Json(gui_impl::spacer())),
        "divider" => Ok(Value::Json(gui_impl::divider())),
        "padding" | "spacing" | "width" | "height" | "grow" => {
            let Some(Value::Json(node)) = values.first() else {
                return Some(Err(Signal::Panic(format!(
                    "std.gui.{name} needs a Json node"
                ))));
            };
            let amount = match int_at(values, 1, &format!("std.gui.{name}")) {
                Ok(value) => value,
                Err(signal) => return Some(Err(signal)),
            };
            let result = match name {
                "padding" => gui_impl::padding(node.clone(), amount),
                "spacing" => gui_impl::spacing(node.clone(), amount),
                "width" => gui_impl::width(node.clone(), amount),
                "height" => gui_impl::height(node.clone(), amount),
                _ => gui_impl::grow(node.clone(), amount),
            };
            Ok(Value::Json(result))
        }
        "background" => {
            let Some(Value::Json(node)) = values.first() else {
                return Some(Err(Signal::Panic(
                    "std.gui.background needs a Json node".into(),
                )));
            };
            let color = match text_at(values, 1, "std.gui.background") {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(Value::Json(gui_impl::background(node.clone(), &color)))
        }
        "layout" => {
            let Some(Value::Json(root)) = values.first() else {
                return Some(Err(Signal::Panic(
                    "std.gui.layout needs a Json node".into(),
                )));
            };
            let width = match int_at(values, 1, "std.gui.layout") {
                Ok(value) => value,
                Err(signal) => return Some(Err(signal)),
            };
            let height = match int_at(values, 2, "std.gui.layout") {
                Ok(value) => value,
                Err(signal) => return Some(Err(signal)),
            };
            match gui_impl::layout(root, width, height) {
                Ok(layout) => Ok(ok_value(Value::Json(layout))),
                Err(message) => Ok(err_value(parse_error(message))),
            }
        }
        "hitTest" => {
            let Some(Value::Json(layout)) = values.first() else {
                return Some(Err(Signal::Panic(
                    "std.gui.hitTest needs a Json layout".into(),
                )));
            };
            let x = match int_at(values, 1, "std.gui.hitTest") {
                Ok(value) => value,
                Err(signal) => return Some(Err(signal)),
            };
            let y = match int_at(values, 2, "std.gui.hitTest") {
                Ok(value) => value,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(match gui_impl::hit_test(layout, x, y) {
                Some(node) => some_value(Value::Json(node)),
                None => none_value(),
            })
        }
        "dispatch" => {
            let (Some(Value::Json(layout)), Some(Value::Json(event))) =
                (values.first(), values.get(1))
            else {
                return Some(Err(Signal::Panic(
                    "std.gui.dispatch needs a Json layout and a Json event".into(),
                )));
            };
            Ok(Value::Json(gui_impl::dispatch(layout, event)))
        }
        "renderText" => {
            let Some(Value::Json(layout)) = values.first() else {
                return Some(Err(Signal::Panic(
                    "std.gui.renderText needs a Json layout".into(),
                )));
            };
            Ok(Value::Text(gui_impl::render_text(layout)))
        }
        "renderSvg" => {
            let Some(Value::Json(layout)) = values.first() else {
                return Some(Err(Signal::Panic(
                    "std.gui.renderSvg needs a Json layout".into(),
                )));
            };
            let theme = match text_at(values, 1, "std.gui.renderSvg") {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(Value::Text(gui_impl::render_svg(layout, &theme)))
        }
        "theme" => {
            let name = match text_at(values, 0, "std.gui.theme") {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            Ok(Value::Json(gui_impl::theme(&name)))
        }
        _ => return None,
    };
    Some(result)
}

// ---------------------------------------------------------------------------
// Static associated functions, generic calls and methods
// ---------------------------------------------------------------------------

pub(crate) fn eval_static(
    interp: &mut Interpreter,
    type_name: &str,
    name: &str,
    values: &[Value],
    span: Span,
) -> Option<Eval> {
    match (type_name, name) {
        ("Duration", "zero") => Some(Ok(Value::Duration(0))),
        ("Duration", "fromNanos" | "fromMillis" | "fromSeconds" | "fromMinutes" | "fromHours") => {
            eval_time_ext(interp, name, values, span)
        }
        ("DateTime", "now") => eval_time_ext(interp, "now", values, span),
        ("DateTime", "unixEpoch") => eval_time_ext(interp, "unixEpoch", values, span),
        ("DateTime", "fromMillis") => eval_time_ext(interp, "toDateTime", values, span),
        ("DateTime", "parse") => eval_time_ext(interp, "parseDateTime", values, span),
        ("DateTime", "fromParts") => eval_time_ext(interp, "dateTimeFromParts", values, span),
        ("Database", "open") => eval_db(interp, "db", "open", values, span),
        ("Database", "inMemory") => eval_db(interp, "db", "inMemory", values, span),
        ("Image", "new") => eval_media("newImage", values, span),
        ("Image", "fromPpm") => eval_media("imageFromPpm", values, span),
        ("Image", "fromBmp") => eval_media("imageFromBmp", values, span),
        ("AtomicInt", "new") => eval_concurrent(interp, "atomic", values, span),
        ("TaskQueue", "new") => eval_concurrent(interp, "taskQueue", values, span),
        ("BufferedReader", "memory") => eval_io(interp, "memoryReader", values, span),
        ("BufferedWriter", "memory") => eval_io(interp, "memoryWriter", values, span),
        (_, "default") => {
            let implements_default = interp
                .trait_impls
                .get(type_name)
                .is_some_and(|traits| traits.iter().any(|trait_name| trait_name == "Default"));
            if !implements_default {
                return None;
            }
            if let Some(method) = interp
                .methods
                .get(&(type_name.to_string(), "default".to_string()))
                .cloned()
            {
                return Some(interp.call_decl(
                    &method,
                    values.to_vec(),
                    vec![None; method.params.len()],
                ));
            }
            default_value_for_type(interp, type_name).map(Ok)
        }
        _ => None,
    }
}

pub(crate) fn eval_generic_call(
    interp: &mut Interpreter,
    namespace: &str,
    name: &str,
    type_args: &[TypeExpr],
    values: &[Value],
    span: Span,
) -> Option<Eval> {
    match (namespace, name) {
        ("concurrent", "channel") => eval_concurrent(interp, "channel", values, span),
        ("concurrent", "mutex") => eval_concurrent(interp, "mutex", values, span),
        ("concurrent", "parallelMap") => eval_concurrent(interp, "parallelMap", values, span),
        ("data", "serialize") => {
            let Some(value) = values.first() else {
                return Some(Err(Signal::Panic(
                    "std.data.serialize needs a value".into(),
                )));
            };
            match value_to_json(value) {
                Ok(json) => Some(Ok(Value::Text(stringify_json(&json, false, 0)))),
                Err(message) => Some(Ok(err_value(parse_error(message)))),
            }
        }
        ("data", "deserialize") | ("data", "fromJson") => {
            let text = match text_at(values, 0, &format!("std.data.{name}")) {
                Ok(text) => text,
                Err(signal) => return Some(Err(signal)),
            };
            let Some(type_arg) = type_args.first() else {
                return Some(Ok(err_value(parse_error(
                    "deserialize needs a type argument".into(),
                ))));
            };
            let Some(target_ty) = type_expr_to_ty(type_arg) else {
                return Some(Ok(err_value(parse_error(
                    "unsupported deserialize target type".into(),
                ))));
            };
            let json = match parse_json(&text) {
                Ok(json) => json,
                Err(message) => return Some(Ok(err_value(parse_error(message)))),
            };
            match decode_json_value(&json, &target_ty, &interp.structs, &interp.enums) {
                Ok(value) => Some(Ok(ok_value(value))),
                Err((code, message)) => {
                    Some(Ok(err_value(parse_error(format!("{code}: {message}")))))
                }
            }
        }
        ("debug", "assertEq" | "assertNotEqual") => eval_debug(interp, name, values),
        ("test", "assertEqual" | "assertNotEqual") => eval_test(interp, name, values),
        ("bench", "blackBox") => Some(Ok(values.first().cloned().unwrap_or(Value::Unit))),
        _ => None,
    }
}

fn timeout_from_millis(millis: i64) -> Option<std::time::Duration> {
    if millis < 0 {
        None
    } else {
        Some(std::time::Duration::from_millis(millis as u64))
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn net_kind(error: &std::io::Error) -> &'static str {
    match error.kind() {
        std::io::ErrorKind::NotFound => "NotFound",
        std::io::ErrorKind::AlreadyExists | std::io::ErrorKind::AddrInUse => "Conflict",
        std::io::ErrorKind::InvalidInput | std::io::ErrorKind::InvalidData => "InvalidInput",
        _ => "Unsupported",
    }
}

pub(crate) fn eval_method(
    interp: &mut Interpreter,
    receiver: &mut Value,
    name: &str,
    args: &[Value],
    span: Span,
) -> Option<Eval> {
    match receiver.clone() {
        Value::Database(_) => {
            let mut values = vec![receiver.clone()];
            values.extend_from_slice(args);
            eval_db(interp, "db", name, &values, span)
        }
        Value::Image(image) => {
            if name == "width" || name == "height" {
                let guard = image.borrow();
                return Some(Ok(Value::Int(if name == "width" {
                    guard.width() as i64
                } else {
                    guard.height() as i64
                })));
            }
            match name {
                "getPixel" | "pixelAt" => {
                    let x = match int_at(args, 0, &format!("Image.{name}")) {
                        Ok(value) => value,
                        Err(signal) => return Some(Err(signal)),
                    };
                    let y = match int_at(args, 1, &format!("Image.{name}")) {
                        Ok(value) => value,
                        Err(signal) => return Some(Err(signal)),
                    };
                    let pixel = image.borrow().get_pixel(x, y);
                    Some(Ok(match pixel {
                        Some((r, g, b, a)) => some_value(Value::List(vec![
                            Value::Int(i64::from(r)),
                            Value::Int(i64::from(g)),
                            Value::Int(i64::from(b)),
                            Value::Int(i64::from(a)),
                        ])),
                        None => none_value(),
                    }))
                }
                "setPixel" => {
                    let mut numbers = [0i64; 6];
                    for (index, slot) in numbers.iter_mut().enumerate() {
                        match int_at(args, index, "Image.setPixel") {
                            Ok(value) => *slot = value,
                            Err(signal) => return Some(Err(signal)),
                        }
                    }
                    let [x, y, r, g, b, a] = numbers;
                    let pixel = |value: i64| value.clamp(0, 255) as u8;
                    let ok =
                        image
                            .borrow_mut()
                            .set_pixel(x, y, pixel(r), pixel(g), pixel(b), pixel(a));
                    Some(Ok(if ok {
                        ok_value(Value::Unit)
                    } else {
                        media_error("InvalidInput", "pixel coordinates are out of bounds")
                    }))
                }
                "fill" => {
                    let mut numbers = [0i64; 4];
                    for (index, slot) in numbers.iter_mut().enumerate() {
                        match int_at(args, index, "Image.fill") {
                            Ok(value) => *slot = value,
                            Err(signal) => return Some(Err(signal)),
                        }
                    }
                    let [r, g, b, a] = numbers;
                    let pixel = |value: i64| value.clamp(0, 255) as u8;
                    image
                        .borrow_mut()
                        .fill(pixel(r), pixel(g), pixel(b), pixel(a));
                    Some(Ok(Value::Unit))
                }
                "filled" => {
                    let mut numbers = [0i64; 4];
                    for (index, slot) in numbers.iter_mut().enumerate() {
                        match int_at(args, index, "Image.filled") {
                            Ok(value) => *slot = value,
                            Err(signal) => return Some(Err(signal)),
                        }
                    }
                    let [r, g, b, a] = numbers;
                    let pixel = |value: i64| value.clamp(0, 255) as u8;
                    let copy = image.borrow().clone();
                    let mut result = media_impl::ImageData::new(copy.width, copy.height).ok()?;
                    result.fill(pixel(r), pixel(g), pixel(b), pixel(a));
                    Some(Ok(Value::Image(Rc::new(RefCell::new(result)))))
                }
                "blit" | "blitted" => {
                    let Some(Value::Image(other)) = args.first() else {
                        return Some(Err(Signal::Panic(format!("Image.{name} needs an Image"))));
                    };
                    let x = match int_at(args, 1, &format!("Image.{name}")) {
                        Ok(value) => value,
                        Err(signal) => return Some(Err(signal)),
                    };
                    let y = match int_at(args, 2, &format!("Image.{name}")) {
                        Ok(value) => value,
                        Err(signal) => return Some(Err(signal)),
                    };
                    if name == "blit" {
                        image.borrow_mut().blit(&other.borrow(), x, y);
                        Some(Ok(Value::Unit))
                    } else {
                        let mut copy = image.borrow().clone();
                        copy.blit(&other.borrow(), x, y);
                        Some(Ok(Value::Image(Rc::new(RefCell::new(copy)))))
                    }
                }
                "crop" | "cropped" => {
                    let mut numbers = [0i64; 4];
                    for (index, slot) in numbers.iter_mut().enumerate() {
                        match int_at(args, index, &format!("Image.{name}")) {
                            Ok(value) => *slot = value,
                            Err(signal) => return Some(Err(signal)),
                        }
                    }
                    let [x, y, w, h] = numbers;
                    let cropped = image.borrow().crop(x, y, w, h);
                    Some(Ok(match cropped {
                        Ok(cropped) => ok_value(Value::Image(Rc::new(RefCell::new(cropped)))),
                        Err(message) => media_error("InvalidInput", message),
                    }))
                }
                "flipHorizontal" | "flipVertical" | "grayscale" | "invert"
                | "flippedHorizontal" | "flippedVertical" | "grayscaled" | "inverted" => {
                    let mut copy = image.borrow().clone();
                    match name {
                        "flipHorizontal" => image.borrow_mut().flip_horizontal(),
                        "flipVertical" => image.borrow_mut().flip_vertical(),
                        "grayscale" => image.borrow_mut().grayscale(),
                        "invert" => image.borrow_mut().invert(),
                        "flippedHorizontal" => copy.flip_horizontal(),
                        "flippedVertical" => copy.flip_vertical(),
                        "grayscaled" => copy.grayscale(),
                        _ => copy.invert(),
                    }
                    if name.starts_with("flip") || name == "grayscale" || name == "invert" {
                        Some(Ok(Value::Unit))
                    } else {
                        Some(Ok(Value::Image(Rc::new(RefCell::new(copy)))))
                    }
                }
                "toRgba" | "pixels" => {
                    let bytes = image.borrow().to_rgba().to_vec();
                    Some(Ok(Value::Bytes(bytes)))
                }
                "toPpm" => Some(Ok(Value::Bytes(image.borrow().encode_ppm()))),
                "toBmp" => Some(Ok(Value::Bytes(image.borrow().encode_bmp()))),
                "savePpm" | "saveBmp" => {
                    let path = match text_at(args, 0, &format!("Image.{name}")) {
                        Ok(path) => path,
                        Err(signal) => return Some(Err(signal)),
                    };
                    let bytes = if name == "savePpm" {
                        image.borrow().encode_ppm()
                    } else {
                        image.borrow().encode_bmp()
                    };
                    Some(Ok(match host_fs::write_bytes(&path, &bytes) {
                        Ok(()) => ok_value(Value::Unit),
                        Err(error) => media_error("InvalidInput", error.to_string()),
                    }))
                }
                _ => None,
            }
        }
        Value::Duration(nanos) => {
            let value = match name {
                "asNanos" | "toMillis" if name == "asNanos" => Value::Int(nanos),
                "asMillis" => Value::Int(nanos / 1_000_000),
                "asSeconds" | "toSeconds" => Value::Int(nanos / 1_000_000_000),
                "asMinutes" => Value::Int(nanos / 60_000_000_000),
                "asHours" => Value::Int(nanos / 3_600_000_000_000),
                "asDays" => Value::Int(nanos / 86_400_000_000_000),
                "asFloatSeconds" => Value::Float(nanos as f64 / 1_000_000_000.0),
                "isZero" => Value::Bool(nanos == 0),
                "isNegative" => Value::Bool(nanos < 0),
                "abs" => Value::Duration(nanos.saturating_abs()),
                "negate" => Value::Duration(nanos.saturating_neg()),
                "plus" | "minus" => {
                    let Some(Value::Duration(other)) = args.first() else {
                        return Some(Err(Signal::Panic(format!(
                            "Duration.{name} needs a Duration"
                        ))));
                    };
                    if name == "plus" {
                        Value::Duration(nanos.saturating_add(*other))
                    } else {
                        Value::Duration(nanos.saturating_sub(*other))
                    }
                }
                "multipliedBy" => {
                    let factor = match float_arg(args, 0, "Duration.multipliedBy") {
                        Ok(value) => value,
                        Err(signal) => return Some(Err(signal)),
                    };
                    Value::Duration((nanos as f64 * factor) as i64)
                }
                _ => return None,
            };
            Some(Ok(value))
        }
        Value::DateTime {
            millis,
            offset_minutes,
        } => {
            let (year, month, day, hour, minute, second, millisecond, weekday) =
                datetime_local_parts(millis, offset_minutes);
            let value = match name {
                "epochMillis" => Value::Int(millis),
                "epochSeconds" => Value::Int(millis.div_euclid(1000)),
                "year" => Value::Int(year),
                "month" => Value::Int(i64::from(month)),
                "day" => Value::Int(i64::from(day)),
                "hour" => Value::Int(hour),
                "minute" => Value::Int(minute),
                "second" => Value::Int(second),
                "millisecond" => Value::Int(millisecond),
                "weekday" => Value::Int(weekday),
                "dayOfYear" => Value::Int(datetime_day_of_year(millis, offset_minutes)),
                "zoneOffsetMinutes" => Value::Int(i64::from(offset_minutes)),
                "add" | "subtract" => {
                    let Some(Value::Duration(nanos)) = args.first() else {
                        return Some(Err(Signal::Panic(format!(
                            "DateTime.{name} needs a Duration"
                        ))));
                    };
                    let delta = nanos / 1_000_000;
                    Value::DateTime {
                        millis: if name == "add" {
                            millis.saturating_add(delta)
                        } else {
                            millis.saturating_sub(delta)
                        },
                        offset_minutes,
                    }
                }
                "difference" => {
                    let Some(Value::DateTime { millis: other, .. }) = args.first() else {
                        return Some(Err(Signal::Panic(
                            "DateTime.difference needs a DateTime".into(),
                        )));
                    };
                    Value::Duration(millis.saturating_sub(*other).saturating_mul(1_000_000))
                }
                "isBefore" | "isAfter" => {
                    let Some(Value::DateTime { millis: other, .. }) = args.first() else {
                        return Some(Err(Signal::Panic(format!(
                            "DateTime.{name} needs a DateTime"
                        ))));
                    };
                    Value::Bool(if name == "isBefore" {
                        millis < *other
                    } else {
                        millis > *other
                    })
                }
                "formatIso" => Value::Text(format_datetime(millis, offset_minutes, None)),
                "format" => {
                    let pattern = match text_at(args, 0, "DateTime.format") {
                        Ok(text) => text,
                        Err(signal) => return Some(Err(signal)),
                    };
                    Value::Text(format_datetime(millis, offset_minutes, Some(&pattern)))
                }
                "withZoneOffset" => {
                    let offset = match int_at(args, 0, "DateTime.withZoneOffset") {
                        Ok(value) => value,
                        Err(signal) => return Some(Err(signal)),
                    };
                    Value::DateTime {
                        millis,
                        offset_minutes: offset as i32,
                    }
                }
                "toUtc" => Value::DateTime {
                    millis,
                    offset_minutes: 0,
                },
                _ => return None,
            };
            Some(Ok(value))
        }
        Value::Channel(channel) => {
            let mut result = Value::Unit;
            let mut is_result = false;
            match name {
                "send" | "trySend" => {
                    let mut guard = channel.borrow_mut();
                    if guard.closed {
                        result = Value::Bool(false);
                    } else {
                        guard
                            .queue
                            .push_back(args.first().cloned().unwrap_or(Value::Unit));
                        result = Value::Bool(true);
                    }
                    is_result = true;
                }
                "recv" | "tryRecv" => {
                    let popped = channel.borrow_mut().queue.pop_front();
                    result = match popped {
                        Some(value) => some_value(value),
                        None => none_value(),
                    };
                    is_result = true;
                }
                "close" => channel.borrow_mut().closed = true,
                "isClosed" => {
                    result = Value::Bool(channel.borrow().closed);
                    is_result = true;
                }
                "isEmpty" => {
                    result = Value::Bool(channel.borrow().queue.is_empty());
                    is_result = true;
                }
                "len" => {
                    result = Value::Int(channel.borrow().queue.len() as i64);
                    is_result = true;
                }
                _ => return None,
            }
            let _ = is_result;
            Some(Ok(result))
        }
        Value::Mutex(_) => {
            let Value::Mutex(cell) = receiver else {
                return None;
            };
            let cell = cell.clone();
            match name {
                "get" => Some(Ok(cell.borrow().clone())),
                "set" => {
                    *cell.borrow_mut() = args.first().cloned().unwrap_or(Value::Unit);
                    Some(Ok(Value::Unit))
                }
                "replace" => {
                    let old = std::mem::replace(
                        &mut *cell.borrow_mut(),
                        args.first().cloned().unwrap_or(Value::Unit),
                    );
                    Some(Ok(old))
                }
                "update" => {
                    let callback = args.first().cloned().unwrap_or(Value::Unit);
                    let old = cell.borrow().clone();
                    match interp.call_value(callback, vec![old], span) {
                        Ok(updated) => {
                            *cell.borrow_mut() = updated.clone();
                            Some(Ok(updated))
                        }
                        Err(signal) => Some(Err(signal)),
                    }
                }
                _ => None,
            }
        }
        Value::AtomicInt(atomic) => {
            let value = match name {
                "load" => Value::Int(atomic.load(Ordering::SeqCst)),
                "store" => {
                    let value = match int_at(args, 0, "AtomicInt.store") {
                        Ok(value) => value,
                        Err(signal) => return Some(Err(signal)),
                    };
                    atomic.store(value, Ordering::SeqCst);
                    Value::Unit
                }
                "add" | "sub" => {
                    let delta = match int_at(args, 0, &format!("AtomicInt.{name}")) {
                        Ok(value) => value,
                        Err(signal) => return Some(Err(signal)),
                    };
                    let delta = if name == "sub" { -delta } else { delta };
                    Value::Int(
                        atomic
                            .fetch_add(delta, Ordering::SeqCst)
                            .saturating_add(delta),
                    )
                }
                "fetchAdd" => {
                    let delta = match int_at(args, 0, "AtomicInt.fetchAdd") {
                        Ok(value) => value,
                        Err(signal) => return Some(Err(signal)),
                    };
                    Value::Int(atomic.fetch_add(delta, Ordering::SeqCst))
                }
                "exchange" => {
                    let value = match int_at(args, 0, "AtomicInt.exchange") {
                        Ok(value) => value,
                        Err(signal) => return Some(Err(signal)),
                    };
                    Value::Int(atomic.swap(value, Ordering::SeqCst))
                }
                "compareExchange" => {
                    let expected = match int_at(args, 0, "AtomicInt.compareExchange") {
                        Ok(value) => value,
                        Err(signal) => return Some(Err(signal)),
                    };
                    let new_value = match int_at(args, 1, "AtomicInt.compareExchange") {
                        Ok(value) => value,
                        Err(signal) => return Some(Err(signal)),
                    };
                    Value::Bool(
                        atomic
                            .compare_exchange(
                                expected,
                                new_value,
                                Ordering::SeqCst,
                                Ordering::SeqCst,
                            )
                            .is_ok(),
                    )
                }
                _ => return None,
            };
            Some(Ok(value))
        }
        Value::TaskQueue(queue) => match name {
            "push" => {
                let callback = args.first().cloned().unwrap_or(Value::Unit);
                queue.borrow_mut().push_back(callback);
                Some(Ok(Value::Unit))
            }
            "runNext" => {
                let next = queue.borrow_mut().pop_front();
                match next {
                    Some(callback) => match interp.call_value(callback, Vec::new(), span) {
                        Ok(_) => Some(Ok(Value::Bool(true))),
                        Err(signal) => Some(Err(signal)),
                    },
                    None => Some(Ok(Value::Bool(false))),
                }
            }
            "runAll" => {
                let mut ran = 0i64;
                loop {
                    let next = queue.borrow_mut().pop_front();
                    let Some(callback) = next else { break };
                    if let Err(signal) = interp.call_value(callback, Vec::new(), span) {
                        return Some(Err(signal));
                    }
                    ran += 1;
                }
                Some(Ok(Value::Int(ran)))
            }
            "len" => Some(Ok(Value::Int(queue.borrow().len() as i64))),
            "isEmpty" => Some(Ok(Value::Bool(queue.borrow().is_empty()))),
            "clear" => {
                queue.borrow_mut().clear();
                Some(Ok(Value::Unit))
            }
            _ => None,
        },
        Value::BufferedReader(reader) => {
            let reader = reader.clone();
            match name {
                "readLine" => match buffered_read_line(interp, &reader) {
                    Ok(Some(line)) => Some(Ok(ok_value(some_value(Value::Text(line))))),
                    Ok(None) => Some(Ok(ok_value(none_value()))),
                    Err(message) => Some(Ok(io_err(message))),
                },
                "readAll" | "readToEnd" => {
                    let mut text = String::new();
                    loop {
                        match buffered_read_chunk(interp, &reader, 8192) {
                            Ok(chunk) if chunk.is_empty() => break,
                            Ok(chunk) => text.push_str(&String::from_utf8_lossy(&chunk)),
                            Err(message) => return Some(Ok(io_err(message))),
                        }
                    }
                    Some(Ok(ok_value(Value::Text(text))))
                }
                "readChunk" | "readBytes" => {
                    let count = match int_at(args, 0, &format!("BufferedReader.{name}")) {
                        Ok(value) => value,
                        Err(signal) => return Some(Err(signal)),
                    };
                    if count < 0 {
                        return Some(Ok(io_err("read count must be non-negative")));
                    }
                    match buffered_read_chunk(interp, &reader, count as usize) {
                        Ok(chunk) => Some(Ok(ok_value(int_list_from_bytes(&chunk)))),
                        Err(message) => Some(Ok(io_err(message))),
                    }
                }
                "close" => Some(Ok(Value::Unit)),
                _ => None,
            }
        }
        Value::BufferedWriter(writer) => {
            let writer = writer.clone();
            let io_result = |result: Result<Value, String>| -> Option<Eval> {
                Some(Ok(match result {
                    Ok(value) => ok_value(value),
                    Err(message) => io_err(message),
                }))
            };
            match name {
                "write" | "writeLine" => {
                    let mut text = match text_at(args, 0, &format!("BufferedWriter.{name}")) {
                        Ok(text) => text,
                        Err(signal) => return Some(Err(signal)),
                    };
                    if name == "writeLine" {
                        text.push('\n');
                    }
                    io_result(
                        buffered_write(interp, &writer, text.as_bytes())
                            .map(|count| Value::Int(count as i64)),
                    )
                }
                "writeBytes" => {
                    let list = match int_list_arg(args, 0, "BufferedWriter.writeBytes") {
                        Ok(list) => list,
                        Err(signal) => return Some(Err(signal)),
                    };
                    let bytes = bytes_from_list(&list);
                    io_result(
                        buffered_write(interp, &writer, &bytes)
                            .map(|count| Value::Int(count as i64)),
                    )
                }
                "flush" | "close" => {
                    io_result(buffered_flush(interp, &writer).map(|_| Value::Unit))
                }
                "contents" => {
                    let guard = writer.borrow();
                    Some(Ok(match &*guard {
                        BufferedOutput::Memory(buffer) => {
                            Value::Text(String::from_utf8_lossy(buffer).into_owned())
                        }
                        BufferedOutput::File(_) => Value::Text(String::new()),
                    }))
                }
                "byteLen" => {
                    let guard = writer.borrow();
                    Some(Ok(match &*guard {
                        BufferedOutput::Memory(buffer) => Value::Int(buffer.len() as i64),
                        BufferedOutput::File(_) => Value::Int(0),
                    }))
                }
                _ => None,
            }
        }
        Value::TcpStream(stream) => {
            #[cfg(not(target_arch = "wasm32"))]
            {
                use std::io::{BufRead, Read, Write};
                let stream = stream.clone();
                macro_rules! net_try {
                    ($expr:expr) => {
                        match $expr {
                            Ok(value) => value,
                            Err(error) => {
                                return Some(Ok(net_error(net_kind(&error), error.to_string())))
                            }
                        }
                    };
                }
                let result: Eval = match name {
                    "write" => {
                        let text = match text_at(args, 0, "TcpStream.write") {
                            Ok(text) => text,
                            Err(signal) => return Some(Err(signal)),
                        };
                        let mut guard = stream.borrow_mut();
                        net_try!(guard.writer.write_all(text.as_bytes()));
                        net_try!(guard.writer.flush());
                        Ok(ok_value(Value::Int(text.len() as i64)))
                    }
                    "writeBytes" => {
                        let bytes = match bytes_at(args, 0, "TcpStream.writeBytes") {
                            Ok(bytes) => bytes,
                            Err(signal) => return Some(Err(signal)),
                        };
                        let mut guard = stream.borrow_mut();
                        net_try!(guard.writer.write_all(&bytes));
                        net_try!(guard.writer.flush());
                        Ok(ok_value(Value::Int(bytes.len() as i64)))
                    }
                    "read" | "readBytes" => {
                        let count = match int_at(args, 0, &format!("TcpStream.{name}")) {
                            Ok(value) => value,
                            Err(signal) => return Some(Err(signal)),
                        };
                        let mut buffer = vec![0u8; count.max(0) as usize];
                        let read = net_try!(stream.borrow_mut().reader.read(&mut buffer));
                        buffer.truncate(read);
                        Ok(ok_value(if name == "read" {
                            Value::Text(String::from_utf8_lossy(&buffer).into_owned())
                        } else {
                            Value::Bytes(buffer)
                        }))
                    }
                    "readLine" => {
                        let mut line = String::new();
                        let read = net_try!(stream.borrow_mut().reader.read_line(&mut line));
                        if read == 0 {
                            Ok(ok_value(none_value()))
                        } else {
                            while line.ends_with(['\n', '\r']) {
                                line.pop();
                            }
                            Ok(ok_value(some_value(Value::Text(line))))
                        }
                    }
                    "readToEnd" => {
                        let mut text = String::new();
                        net_try!(stream.borrow_mut().reader.read_to_string(&mut text));
                        Ok(ok_value(Value::Text(text)))
                    }
                    "setTimeout" => {
                        let millis = match int_at(args, 0, "TcpStream.setTimeout") {
                            Ok(value) => value,
                            Err(signal) => return Some(Err(signal)),
                        };
                        let timeout = timeout_from_millis(millis);
                        let mut guard = stream.borrow_mut();
                        let _ = guard.reader.get_ref().set_read_timeout(timeout);
                        let _ = guard.writer.set_write_timeout(timeout);
                        Ok(Value::Unit)
                    }
                    "peerAddress" | "localAddress" => {
                        let guard = stream.borrow();
                        let address = if name == "peerAddress" {
                            guard.writer.peer_addr()
                        } else {
                            guard.writer.local_addr()
                        };
                        Ok(ok_value(Value::Text(net_try!(address).to_string())))
                    }
                    "shutdownWrite" => {
                        let guard = stream.borrow();
                        net_try!(guard.writer.shutdown(std::net::Shutdown::Write));
                        Ok(Value::Unit)
                    }
                    "close" => {
                        let guard = stream.borrow();
                        let _ = guard.writer.shutdown(std::net::Shutdown::Both);
                        Ok(Value::Unit)
                    }
                    _ => return None,
                };
                Some(result)
            }
            #[cfg(target_arch = "wasm32")]
            {
                let _ = stream;
                match name {
                    "write" | "writeBytes" | "read" | "readBytes" | "readLine" | "readToEnd" => {
                        Some(Ok(net_error(
                            "Unsupported",
                            "networking is not supported in the browser sandbox",
                        )))
                    }
                    "setTimeout" | "shutdownWrite" | "close" => Some(Ok(Value::Unit)),
                    "peerAddress" | "localAddress" => Some(Ok(net_error(
                        "Unsupported",
                        "networking is not supported in the browser sandbox",
                    ))),
                    _ => None,
                }
            }
        }
        Value::TcpListener(listener) => {
            #[cfg(not(target_arch = "wasm32"))]
            {
                let listener = listener.clone();
                match name {
                    "accept" => {
                        let accepted = listener.borrow().listener.accept();
                        match accepted {
                            Ok((stream, _)) => match stream.try_clone() {
                                Ok(writer) => Some(Ok(ok_value(Value::TcpStream(Rc::new(
                                    RefCell::new(NetStream {
                                        reader: std::io::BufReader::new(stream),
                                        writer,
                                    }),
                                ))))),
                                Err(error) => {
                                    Some(Ok(net_error(net_kind(&error), error.to_string())))
                                }
                            },
                            Err(error) => Some(Ok(net_error(net_kind(&error), error.to_string()))),
                        }
                    }
                    "localPort" => match listener.borrow().listener.local_addr() {
                        Ok(address) => Some(Ok(ok_value(Value::Int(i64::from(address.port()))))),
                        Err(error) => Some(Ok(net_error(net_kind(&error), error.to_string()))),
                    },
                    "setNonblocking" => {
                        let flag = match bool_arg(args, 0, "TcpListener.setNonblocking") {
                            Ok(flag) => flag,
                            Err(signal) => return Some(Err(signal)),
                        };
                        if let Err(error) = listener.borrow().listener.set_nonblocking(flag) {
                            return Some(Ok(net_error(net_kind(&error), error.to_string())));
                        }
                        Some(Ok(Value::Unit))
                    }
                    "close" => Some(Ok(Value::Unit)),
                    _ => None,
                }
            }
            #[cfg(target_arch = "wasm32")]
            {
                let _ = listener;
                match name {
                    "accept" | "localPort" => Some(Ok(net_error(
                        "Unsupported",
                        "networking is not supported in the browser sandbox",
                    ))),
                    "setNonblocking" | "close" => Some(Ok(Value::Unit)),
                    _ => None,
                }
            }
        }
        Value::UdpSocket(socket) => {
            #[cfg(not(target_arch = "wasm32"))]
            {
                let socket = socket.clone();
                match name {
                    "sendTo" | "sendBytesTo" => {
                        let host = match text_at(args, 1, &format!("UdpSocket.{name}")) {
                            Ok(text) => text,
                            Err(signal) => return Some(Err(signal)),
                        };
                        let port = match int_at(args, 2, &format!("UdpSocket.{name}")) {
                            Ok(value) => value,
                            Err(signal) => return Some(Err(signal)),
                        };
                        let bytes = if name == "sendTo" {
                            match text_at(args, 0, "UdpSocket.sendTo") {
                                Ok(text) => text.into_bytes(),
                                Err(signal) => return Some(Err(signal)),
                            }
                        } else {
                            match bytes_at(args, 0, "UdpSocket.sendBytesTo") {
                                Ok(bytes) => bytes,
                                Err(signal) => return Some(Err(signal)),
                            }
                        };
                        let guard = socket.borrow();
                        match guard.socket.send_to(&bytes, (host.as_str(), port as u16)) {
                            Ok(sent) => Some(Ok(ok_value(Value::Int(sent as i64)))),
                            Err(error) => Some(Ok(net_error(net_kind(&error), error.to_string()))),
                        }
                    }
                    "recvFrom" | "recvBytesFrom" => {
                        let count = match int_at(args, 0, &format!("UdpSocket.{name}")) {
                            Ok(value) => value,
                            Err(signal) => return Some(Err(signal)),
                        };
                        let mut buffer = vec![0u8; count.max(0) as usize];
                        let mut guard = socket.borrow_mut();
                        match guard.socket.recv_from(&mut buffer) {
                            Ok((received, peer)) => {
                                buffer.truncate(received);
                                guard.last_peer = Some(peer.to_string());
                                Some(Ok(ok_value(if name == "recvFrom" {
                                    Value::Text(String::from_utf8_lossy(&buffer).into_owned())
                                } else {
                                    Value::Bytes(buffer)
                                })))
                            }
                            Err(error) => Some(Ok(net_error(net_kind(&error), error.to_string()))),
                        }
                    }
                    "lastPeerAddress" => {
                        let guard = socket.borrow();
                        match &guard.last_peer {
                            Some(peer) => Some(Ok(ok_value(Value::Text(peer.clone())))),
                            None => Some(Ok(ok_value(Value::Text(String::new())))),
                        }
                    }
                    "setTimeout" => {
                        let millis = match int_at(args, 0, "UdpSocket.setTimeout") {
                            Ok(value) => value,
                            Err(signal) => return Some(Err(signal)),
                        };
                        let _ = socket
                            .borrow()
                            .socket
                            .set_read_timeout(timeout_from_millis(millis));
                        Some(Ok(Value::Unit))
                    }
                    "close" => Some(Ok(Value::Unit)),
                    _ => None,
                }
            }
            #[cfg(target_arch = "wasm32")]
            {
                let _ = socket;
                match name {
                    "sendTo" | "sendBytesTo" | "recvFrom" | "recvBytesFrom" | "lastPeerAddress" => {
                        Some(Ok(net_error(
                            "Unsupported",
                            "networking is not supported in the browser sandbox",
                        )))
                    }
                    "setTimeout" | "close" => Some(Ok(Value::Unit)),
                    _ => None,
                }
            }
        }
        Value::ChildProcess(child) => {
            #[cfg(not(target_arch = "wasm32"))]
            {
                use std::io::{BufRead, Read, Write};
                let child = child.clone();
                match name {
                    "id" => Some(Ok(Value::Int(child.borrow().child.id() as i64))),
                    "exitCode" | "isRunning" => {
                        let mut guard = child.borrow_mut();
                        if guard.exited.is_none() {
                            match guard.child.try_wait() {
                                Ok(Some(status)) => {
                                    guard.exited = Some(status.code().unwrap_or(-1));
                                }
                                Ok(None) => {}
                                Err(error) => return Some(Ok(io_err(error.to_string()))),
                            }
                        }
                        if name == "exitCode" {
                            // Querying the code of a running child reports -1.
                            Some(Ok(Value::Int(guard.exited.unwrap_or(-1) as i64)))
                        } else {
                            Some(Ok(Value::Bool(guard.exited.is_none())))
                        }
                    }
                    "writeStdin" => {
                        let text = match text_at(args, 0, "Child.writeStdin") {
                            Ok(text) => text,
                            Err(signal) => return Some(Err(signal)),
                        };
                        let mut guard = child.borrow_mut();
                        match guard.stdin.as_mut() {
                            Some(stdin) => {
                                match stdin.write_all(text.as_bytes()).and_then(|_| stdin.flush()) {
                                    Ok(()) => Some(Ok(ok_value(Value::Unit))),
                                    Err(error) => Some(Ok(io_err(error.to_string()))),
                                }
                            }
                            None => Some(Ok(io_err("child stdin is closed"))),
                        }
                    }
                    "closeStdin" => {
                        child.borrow_mut().stdin.take();
                        Some(Ok(ok_value(Value::Unit)))
                    }
                    "readStdout" | "readStderr" => {
                        let mut guard = child.borrow_mut();
                        let mut text = String::new();
                        let read = if name == "readStdout" {
                            match guard.stdout.as_mut() {
                                Some(reader) => reader.read_to_string(&mut text),
                                None => Ok(0),
                            }
                        } else {
                            match guard.stderr.as_mut() {
                                Some(reader) => reader.read_to_string(&mut text),
                                None => Ok(0),
                            }
                        };
                        match read {
                            Ok(_) => Some(Ok(ok_value(Value::Text(text)))),
                            Err(error) => Some(Ok(io_err(error.to_string()))),
                        }
                    }
                    "readLineStdout" => {
                        let mut guard = child.borrow_mut();
                        let mut line = String::new();
                        let read = match guard.stdout.as_mut() {
                            Some(reader) => reader.read_line(&mut line),
                            None => Ok(0),
                        };
                        match read {
                            Ok(0) => Some(Ok(ok_value(none_value()))),
                            Ok(_) => {
                                while line.ends_with(['\n', '\r']) {
                                    line.pop();
                                }
                                Some(Ok(ok_value(some_value(Value::Text(line)))))
                            }
                            Err(error) => Some(Ok(io_err(error.to_string()))),
                        }
                    }
                    "wait" => {
                        let mut guard = child.borrow_mut();
                        if let Some(code) = guard.exited {
                            return Some(Ok(ok_value(Value::Int(code as i64))));
                        }
                        match guard.child.wait() {
                            Ok(status) => {
                                let code = status.code().unwrap_or(-1);
                                guard.exited = Some(code);
                                Some(Ok(ok_value(Value::Int(code as i64))))
                            }
                            Err(error) => Some(Ok(io_err(error.to_string()))),
                        }
                    }
                    "tryWait" => {
                        let mut guard = child.borrow_mut();
                        if let Some(code) = guard.exited {
                            return Some(Ok(ok_value(some_value(Value::Int(code as i64)))));
                        }
                        match guard.child.try_wait() {
                            Ok(Some(status)) => {
                                let code = status.code().unwrap_or(-1);
                                guard.exited = Some(code);
                                Some(Ok(ok_value(some_value(Value::Int(code as i64)))))
                            }
                            Ok(None) => Some(Ok(ok_value(none_value()))),
                            Err(error) => Some(Ok(io_err(error.to_string()))),
                        }
                    }
                    "kill" => {
                        let mut guard = child.borrow_mut();
                        match guard.child.kill() {
                            Ok(()) => Some(Ok(ok_value(Value::Unit))),
                            Err(error) => Some(Ok(io_err(error.to_string()))),
                        }
                    }
                    _ => None,
                }
            }
            #[cfg(target_arch = "wasm32")]
            {
                let _ = child;
                match name {
                    "id" => Some(Ok(Value::Int(0))),
                    "exitCode" => Some(Ok(Value::Int(-1))),
                    "isRunning" => Some(Ok(Value::Bool(false))),
                    _ => Some(Ok(io_err("processes are not supported in the sandbox"))),
                }
            }
        }
        _ => None,
    }
}
