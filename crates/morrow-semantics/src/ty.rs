//! The semantic type model.
//!
//! Types are structural values, not strings. A Morrow type is compared with
//! `==` on this enum, so `List<Int>` and `List<Text>` are different types even
//! though both print with the same constructor name.

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Ty {
    Unit,
    Never,
    Int,
    Float,
    /// Type-erased numeric value that keeps its underlying representation
    /// (`Int` or `Float`). `Int` and `Float` convert to `Number` implicitly,
    /// independent of leniency; `Number` narrows only with an explicit `as`.
    Number,
    Bool,
    Char,
    Text,
    Bytes,
    Range,
    /// A capability token such as `Fs`, `Net` or `Clock`. Values of these types
    /// cannot be constructed in source; the runtime supplies them to `main`.
    Capability(String),
    /// A product type, `distinct` type, or enum declared in the program.
    Named(String),
    /// An anonymous structural record type, such as `{ name: Text, age: Int }`.
    /// Field order is the order in the literal; identity is the field set.
    Record(Vec<(String, Ty)>),
    /// A dynamic JSON value. It is a normal enum at run time, not a universal
    /// value: static code converts through `Json.decode<T>`.
    Json,
    List(Box<Ty>),
    Map(Box<Ty>, Box<Ty>),
    Option(Box<Ty>),
    Result(Box<Ty>, BTreeSet<String>),
    Tuple(Vec<Ty>),
    Array(Box<Ty>, usize),
    Slice(Box<Ty>),
    /// `fn(A, B) -> T throws E`. The error set is part of the type: a
    /// function value that can fail carries its errors with it.
    Function(Vec<Ty>, Box<Ty>, BTreeSet<String>),
    ErrorSet(BTreeSet<String>),
    Unknown,
    /// A set of unique values in insertion order. Equality ignores order.
    Set(Box<Ty>),
    /// A type parameter of a generic function while its body or signature is
    /// checked. Calls substitute a concrete type for each parameter.
    TypeParam(String),
    /// A first-in, first-out queue.
    Queue(Box<Ty>),
    /// A last-in, first-out stack.
    Stack(Box<Ty>),
    /// A double-ended queue.
    Deque(Box<Ty>),
    /// A mutable text builder with amortized linear appends.
    TextBuilder,
    /// A compiled regular expression.
    Regex,
    /// An open buffered file handle returned by the `Fs` capability.
    File,
    /// A lazy sequence of values of one element type. Consuming methods mutate
    /// the iterator cursor and producing methods build a new lazy pipeline.
    Iterator(Box<Ty>),
    /// A mutable command-line argument parser.
    ArgParser,
    /// The result of parsing command-line arguments.
    ParsedArgs,
    /// Captured exit code and output of a child process.
    ProcessOutput,
    /// A user-defined generic type instantiation such as `Pair<Int, Text>`.
    /// The name is the nominal declaration name; arguments are ordered by the
    /// declaration's type parameter list.
    Generic(String, Vec<Ty>),
    /// A fixed-length span of time stored as signed milliseconds.
    Duration,
    /// A point in time stored as milliseconds since the Unix epoch plus a
    /// fixed offset from UTC in minutes.
    DateTime,
    /// A connected TCP stream.
    TcpStream,
    /// A bound TCP listener socket.
    TcpListener,
    /// A bound UDP socket.
    UdpSocket,
    /// A running child process with piped standard streams.
    ChildProcess,
    /// A buffered reader over a `File`.
    BufferedReader,
    /// A buffered writer over a `File`.
    BufferedWriter,
    /// A persistent JSON document database handle.
    Database,
    /// An RGBA image buffer.
    Image,
    /// A bounded channel for concurrent producers and consumers.
    Channel(Box<Ty>),
    /// A mutual-exclusion cell holding a value.
    Mutex(Box<Ty>),
    /// A mutable integer with atomic operations.
    AtomicInt,
    /// A cooperative task queue.
    TaskQueue,
}

impl Ty {
    pub fn list(element: Ty) -> Ty {
        Ty::List(Box::new(element))
    }

    pub fn set(element: Ty) -> Ty {
        Ty::Set(Box::new(element))
    }

    pub fn queue(element: Ty) -> Ty {
        Ty::Queue(Box::new(element))
    }

    pub fn stack(element: Ty) -> Ty {
        Ty::Stack(Box::new(element))
    }

    pub fn deque(element: Ty) -> Ty {
        Ty::Deque(Box::new(element))
    }

    pub fn option(inner: Ty) -> Ty {
        Ty::Option(Box::new(inner))
    }

    pub fn result(inner: Ty, errors: BTreeSet<String>) -> Ty {
        Ty::Result(Box::new(inner), errors)
    }

    /// Copy semantics without a checker context. Scalars, functions,
    /// capabilities, `Text` and COW containers are copyable. A named type is
    /// decided by the checker, which can inspect its fields.
    pub fn is_copy(&self) -> bool {
        match self {
            Ty::Unit
            | Ty::Never
            | Ty::Int
            | Ty::Float
            | Ty::Number
            | Ty::Bool
            | Ty::Char
            | Ty::Text
            | Ty::Bytes
            | Ty::Range
            | Ty::Capability(_)
            | Ty::Function(_, _, _)
            | Ty::ErrorSet(_)
            | Ty::Slice(_)
            | Ty::Json
            | Ty::TypeParam(_)
            | Ty::TextBuilder
            | Ty::Regex
            | Ty::File
            | Ty::ArgParser
            | Ty::ParsedArgs
            | Ty::ProcessOutput
            | Ty::Duration
            | Ty::DateTime
            | Ty::TcpStream
            | Ty::TcpListener
            | Ty::UdpSocket
            | Ty::ChildProcess
            | Ty::BufferedReader
            | Ty::BufferedWriter
            | Ty::Database
            | Ty::Image
            | Ty::AtomicInt
            | Ty::TaskQueue
            | Ty::Unknown => true,
            Ty::Channel(inner) | Ty::Mutex(inner) => inner.is_copy(),
            Ty::Iterator(inner) => inner.is_copy(),
            Ty::List(inner) => inner.is_copy(),
            Ty::Map(key, value) => key.is_copy() && value.is_copy(),
            Ty::Set(inner) => inner.is_copy(),
            Ty::Queue(inner) | Ty::Stack(inner) | Ty::Deque(inner) => inner.is_copy(),
            Ty::Option(inner) => inner.is_copy(),
            Ty::Result(inner, _) => inner.is_copy(),
            Ty::Tuple(items) => items.iter().all(Ty::is_copy),
            Ty::Record(fields) => fields.iter().all(|(_, ty)| ty.is_copy()),
            Ty::Array(inner, _) => inner.is_copy(),
            Ty::Named(_) | Ty::Generic(_, _) => false,
        }
    }

    pub fn is_numeric(&self) -> bool {
        matches!(self, Ty::Int | Ty::Float | Ty::Number)
    }

    pub fn is_integer(&self) -> bool {
        matches!(self, Ty::Int)
    }

    pub fn is_capability(&self) -> bool {
        matches!(self, Ty::Capability(_))
    }

    /// Remove views for matching and member lookup. View modes are checked in
    /// the parameter, not in the type; the interpreter passes values.
    pub fn underlying(&self) -> &Ty {
        self
    }

    pub fn base_name(&self) -> String {
        match self {
            Ty::Unit => "Unit".into(),
            Ty::Never => "Never".into(),
            Ty::Int => "Int".into(),
            Ty::Float => "Float".into(),
            Ty::Number => "Number".into(),
            Ty::Bool => "Bool".into(),
            Ty::Char => "Char".into(),
            Ty::Text => "Text".into(),
            Ty::Bytes => "Bytes".into(),
            Ty::Range => "Range".into(),
            Ty::Capability(name) => name.clone(),
            Ty::Named(name) => name.clone(),
            Ty::Generic(name, _) => name.clone(),
            Ty::Record(_) => "Record".into(),
            Ty::Json => "Json".into(),
            Ty::List(_) => "List".into(),
            Ty::Map(_, _) => "Map".into(),
            Ty::Set(_) => "Set".into(),
            Ty::TypeParam(name) => name.clone(),
            Ty::Queue(_) => "Queue".into(),
            Ty::Stack(_) => "Stack".into(),
            Ty::Deque(_) => "Deque".into(),
            Ty::TextBuilder => "TextBuilder".into(),
            Ty::Regex => "Regex".into(),
            Ty::File => "File".into(),
            Ty::Iterator(_) => "Iterator".into(),
            Ty::ArgParser => "ArgParser".into(),
            Ty::ParsedArgs => "ParsedArgs".into(),
            Ty::ProcessOutput => "ProcessOutput".into(),
            Ty::Duration => "Duration".into(),
            Ty::DateTime => "DateTime".into(),
            Ty::TcpStream => "TcpStream".into(),
            Ty::TcpListener => "TcpListener".into(),
            Ty::UdpSocket => "UdpSocket".into(),
            Ty::ChildProcess => "ChildProcess".into(),
            Ty::BufferedReader => "BufferedReader".into(),
            Ty::BufferedWriter => "BufferedWriter".into(),
            Ty::Database => "Database".into(),
            Ty::Image => "Image".into(),
            Ty::Channel(_) => "Channel".into(),
            Ty::Mutex(_) => "Mutex".into(),
            Ty::AtomicInt => "AtomicInt".into(),
            Ty::TaskQueue => "TaskQueue".into(),
            Ty::Option(_) => "Option".into(),
            Ty::Result(_, _) => "Result".into(),
            Ty::Tuple(_) => "Tuple".into(),
            Ty::Array(_, _) => "Array".into(),
            Ty::Slice(_) => "Slice".into(),
            Ty::Function(_, _, _) => "Fn".into(),
            Ty::ErrorSet(_) => "ErrorSet".into(),
            Ty::Unknown => "?".into(),
        }
    }

    pub fn error_set(&self) -> Option<&BTreeSet<String>> {
        match self {
            Ty::Result(_, errors) => Some(errors),
            Ty::ErrorSet(errors) => Some(errors),
            _ => None,
        }
    }

    pub fn error_binding(&self) -> Option<Ty> {
        match self {
            Ty::Result(_, errors) => {
                if errors.len() == 1 {
                    Some(Ty::Named(errors.iter().next().cloned().unwrap_or_default()))
                } else {
                    Some(Ty::ErrorSet(errors.clone()))
                }
            }
            _ => None,
        }
    }

    pub fn is_ordered(&self) -> bool {
        matches!(
            self,
            Ty::Int | Ty::Float | Ty::Number | Ty::Text | Ty::Char | Ty::Bool
        )
    }
}

impl fmt::Display for Ty {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Ty::Unit => write!(f, "Unit"),
            Ty::Never => write!(f, "Never"),
            Ty::Int => write!(f, "Int"),
            Ty::Float => write!(f, "Float"),
            Ty::Number => write!(f, "Number"),
            Ty::Bool => write!(f, "Bool"),
            Ty::Char => write!(f, "Char"),
            Ty::Text => write!(f, "Text"),
            Ty::Bytes => write!(f, "Bytes"),
            Ty::Range => write!(f, "Range"),
            Ty::Capability(name) | Ty::Named(name) => write!(f, "{name}"),
            Ty::Generic(name, args) => {
                write!(f, "{name}<")?;
                for (index, arg) in args.iter().enumerate() {
                    if index > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{arg}")?;
                }
                write!(f, ">")
            }
            Ty::Duration => write!(f, "Duration"),
            Ty::DateTime => write!(f, "DateTime"),
            Ty::TcpStream => write!(f, "TcpStream"),
            Ty::TcpListener => write!(f, "TcpListener"),
            Ty::UdpSocket => write!(f, "UdpSocket"),
            Ty::ChildProcess => write!(f, "Child"),
            Ty::BufferedReader => write!(f, "BufferedReader"),
            Ty::BufferedWriter => write!(f, "BufferedWriter"),
            Ty::Database => write!(f, "Database"),
            Ty::Image => write!(f, "Image"),
            Ty::Channel(inner) => write!(f, "Channel<{inner}>"),
            Ty::Mutex(inner) => write!(f, "Mutex<{inner}>"),
            Ty::AtomicInt => write!(f, "AtomicInt"),
            Ty::TaskQueue => write!(f, "TaskQueue"),
            Ty::Json => write!(f, "Json"),
            Ty::Record(fields) => {
                write!(f, "{{")?;
                for (index, (name, ty)) in fields.iter().enumerate() {
                    if index > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{name}: {ty}")?;
                }
                write!(f, "}}")
            }
            Ty::List(inner) => write!(f, "List<{inner}>"),
            Ty::Map(key, value) => write!(f, "Map<{key}, {value}>"),
            Ty::Set(inner) => write!(f, "Set<{inner}>"),
            Ty::TypeParam(name) => write!(f, "{name}"),
            Ty::Queue(inner) => write!(f, "Queue<{inner}>"),
            Ty::Stack(inner) => write!(f, "Stack<{inner}>"),
            Ty::Deque(inner) => write!(f, "Deque<{inner}>"),
            Ty::TextBuilder => write!(f, "TextBuilder"),
            Ty::Regex => write!(f, "Regex"),
            Ty::File => write!(f, "File"),
            Ty::Iterator(inner) => write!(f, "Iterator<{inner}>"),
            Ty::ArgParser => write!(f, "ArgParser"),
            Ty::ParsedArgs => write!(f, "ParsedArgs"),
            Ty::ProcessOutput => write!(f, "ProcessOutput"),
            Ty::Option(inner) => write!(f, "Option<{inner}>"),
            Ty::Result(inner, errors) => {
                write!(f, "Result<{inner}, ")?;
                let names = errors.iter().cloned().collect::<Vec<_>>().join(" | ");
                write!(f, "{names}>")
            }
            Ty::Tuple(items) => {
                write!(f, "(")?;
                for (index, item) in items.iter().enumerate() {
                    if index > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{item}")?;
                }
                write!(f, ")")
            }
            Ty::Array(inner, length) => write!(f, "[{inner}; {length}]"),
            Ty::Slice(inner) => write!(f, "[{inner}]"),
            Ty::Function(params, ret, errors) => {
                write!(f, "fn(")?;
                for (index, param) in params.iter().enumerate() {
                    if index > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{param}")?;
                }
                write!(f, ") -> {ret}")?;
                if !errors.is_empty() {
                    write!(f, " throws ")?;
                    let names = errors.iter().cloned().collect::<Vec<_>>().join(", ");
                    write!(f, "{names}")?;
                }
                Ok(())
            }
            Ty::ErrorSet(errors) => {
                write!(
                    f,
                    "{}",
                    errors.iter().cloned().collect::<Vec<_>>().join(" | ")
                )
            }
            Ty::Unknown => write!(f, "?"),
        }
    }
}

/// Capability names that the checker accepts. Membership is closed so a typo is
/// a clear error rather than a new authority.
pub const CAPABILITIES: [&str; 14] = [
    "Fs", "Net", "Clock", "Rng", "Args", "Dyn", "Gpu", "Process", "Assets", "Stdin", "Stdout",
    "Stderr", "Env", "System",
];

pub fn capability(name: &str) -> Option<Ty> {
    if CAPABILITIES.contains(&name) {
        Some(Ty::Capability(name.to_string()))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_distinguishes_generic_arguments() {
        assert_eq!(Ty::list(Ty::Int).to_string(), "List<Int>");
        assert_eq!(Ty::list(Ty::Text).to_string(), "List<Text>");
        assert_ne!(Ty::list(Ty::Int), Ty::list(Ty::Text));
    }

    #[test]
    fn copy_types_are_the_documented_ones() {
        assert!(Ty::Int.is_copy());
        assert!(Ty::Capability("Fs".into()).is_copy());
        // COW containers have value semantics; both names stay usable.
        assert!(Ty::Text.is_copy());
        assert!(Ty::list(Ty::Int).is_copy());
        assert!(Ty::Tuple(vec![Ty::Int, Ty::Bool]).is_copy());
    }
}
