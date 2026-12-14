//! Name resolution and type checking for Morrow.
//!
//! The checker is the semantic authority for the interpreter. It builds a
//! symbol table, resolves every declaration, and checks every function body.
//! It also records the type of each expression, keyed by its source offset, so
//! the interpreter can resolve constructs that need an expected type (leading
//! dot variants and empty containers).

pub mod check;
pub mod ty;

pub use check::{check, check_library, CheckResult};
pub use ty::{capability, Ty, CAPABILITIES};
