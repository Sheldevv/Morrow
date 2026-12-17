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
}

impl Ty {
    pub fn list(element: Ty) -> Ty {
        Ty::List(Box::new(element))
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
            | Ty::Unknown => true,
            Ty::List(inner) => inner.is_copy(),
            Ty::Map(key, value) => key.is_copy() && value.is_copy(),
            Ty::Option(inner) => inner.is_copy(),
            Ty::Result(inner, _) => inner.is_copy(),
            Ty::Tuple(items) => items.iter().all(Ty::is_copy),
            Ty::Record(fields) => fields.iter().all(|(_, ty)| ty.is_copy()),
            Ty::Array(inner, _) => inner.is_copy(),
            Ty::Named(_) => false,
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
            Ty::Record(_) => "Record".into(),
            Ty::Json => "Json".into(),
            Ty::List(_) => "List".into(),
            Ty::Map(_, _) => "Map".into(),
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
pub const CAPABILITIES: [&str; 12] = [
    "Fs", "Net", "Clock", "Rng", "Args", "Dyn", "Gpu", "Process", "Assets", "Stdin", "Stdout",
    "Stderr",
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
