# Implementation decisions

These record where the implementation had to choose an interpretation. Each is
consistent with `spec/`; none silently changes a normative rule.

## D1 — A line starting with `.` continues only when indented deeper

`spec/01` allows a newline before `.` to continue the previous expression. That
rule conflicts with a `match` arm that starts with `.Variant`, because the arm
is also a line starting with `.`. The parser continues the expression only when
the dot line is indented deeper than the line the expression started on. A match
arm at the same indentation starts a new arm. Regression tests:
`parses_struct_enum_and_match`, all example programs.

## D2 — `throws` calls produce `Result` values

A call to a function whose signature has `throws E` has type `Result<T, E>`
inside the checker. `?` unwraps it and checks that `E` is declared by the
caller. `catch` binds the error. This follows `spec/04 E-1` ("they are the same
type") and makes `match f() { .Ok(v) => ... }` work. A function whose `throws`
set is empty returns `T` directly.

## D3 — Views are parameter modes in 0.1

There is no unary `&` in Morrow, so views enter a program only through parameter
types and method receivers. Until a real borrow checker exists, `&T` parameters
are checked for immutability and passed by value, and `mut T` parameters are
copied in and written back. This is sound for the single-threaded interpreter
and does **not** claim to implement aliasing analysis. Listed as incomplete in
`IMPLEMENTATION_STATUS.md`.

## D4 — Containers have value semantics by deep copy

`let b = a` copies the value. The specification asks for copy-on-write with O(1)
copies; the interpreter copies eagerly to keep the semantics correct while the
runtime is missing. Behaviour is observationally the same for the supported
programs; performance is not.

## D5 — One file is one module

`use std.*` is accepted and ignored (all supported names are predeclared).
`use crate.*` and other modules are a clear error (`M010`). Multi-file modules
need the package resolver, which is planned.

## D6 — Generics are parsed, not monomorphised

User generic functions and types produce `T090`. Built-in containers are generic
in the checker and interpreter. This is visible and tested.

## D7 — Closures capture all visible bindings by value

The specification asks for minimal per-field capture with views. The
interpreter snapshots the visible environment. This is correct for the examples
and documented as incomplete.

## D8 — The runtime grants capabilities only to `main`

`main(fs: Fs, args: Args)` receives zero-sized capability values. No expression
can construct one, so authority cannot be forged. `Fs` maps to real file I/O;
`Args` maps to process arguments; `Clock` maps to wall-clock milliseconds.
Other capability names are accepted by the type checker but have no methods yet.

## D9 — `Option` and `Result` are built-in enums

They behave like user enums for matching and methods (`isSome`, `unwrapOr`,
`isOk`, `isErr`). This lets the core error model exist before the standard
library is built.

## D10 — Runtime safety limits

The reference interpreter caps steps (50,000,000), call depth (512), and range
length (10,000,000). These prevent a bug or hostile input from hanging the
process. They are implementation limits, not language rules.

## D11 — Purity is a conservative subset

`pure` rejects `print`, `eprintln`, `assert`, `panic`, `Fs` methods, and calls to
non-pure user functions. Full effect inference (`alloc`, `suspend`, `block`,
`panic`, `unsafe`) is planned.

## D12 — Contracts run at the boundary

`requires` is checked on entry; `ensures` is checked on successful exit with a
`result` binding. Failure is a panic. Static verification is not implemented.

## D13 — `@test` is a function attribute

A `@test` function takes no parameters and is run by `morrow test` in a fresh
interpreter. A file with tests and no `main` is valid for `morrow test`; it is
not a runnable program.

## D14 — Native execution is not claimed

No native code generator exists yet. `morrow run` executes the interpreter.
There is no executable that pretends to be native. Cranelift is the next
milestone.
