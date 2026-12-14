# Architecture

## Pipeline

```text
source (UTF-8)
  -> lexer            tokens + spans                crates/morrow-syntax
  -> parser           AST                            crates/morrow-syntax
  -> checker          symbols, types, moves, errors  crates/morrow-semantics
  -> interpreter      values and execution           crates/morrow-interpreter
  -> CLI              diagnostics and exit codes     crates/morrow-cli
```

Every stage is a library function with a plain data result. The CLI is a thin
driver; integration tests call the same binary a user calls.

A future Cranelift backend consumes the checked AST and the expression type map.
The interpreter is the semantic reference: the backend must match it, not the
other way around.

## Crates

| Crate | Responsibility |
|---|---|
| `morrow-diagnostics` | `Span`, `Diagnostic`, severity, source excerpt renderer |
| `morrow-syntax` | lexer, AST, recursive-descent parser |
| `morrow-semantics` | symbol collection, type resolution, checking, expression types |
| `morrow-interpreter` | tree-walking evaluator, built-ins, test runner |
| `morrow-cli` | command dispatch, project creation, rendering |

There are no external dependencies. This keeps the build reproducible and makes
the compiler easy to audit. Crates such as Cranelift will be added when the
native backend starts.

## Invariants

1. **No unchecked execution.** The CLI never interprets a program with error
   diagnostics.
2. **Spans everywhere.** Every item, statement, expression, type and pattern
   carries a byte span.
3. **Types are values.** `Ty` is compared structurally; no string comparison is
   used for type identity.
4. **One error model.** A function declared `fn f(...) -> T throws E` has a
   call of type `T`. Failure is a typed signal, checked against the caller's
   `throws` set. `Result<T, E>` is a separate explicit value type; `?` unwraps
   it and checks its errors. `catch` handles both a signal and an `Err` value.
5. **Authority is a parameter.** A capability can only be obtained from `main`'s
   parameters. No library function can create one.
6. **The interpreter is bounded.** 50 million evaluation steps, 512 nested
   calls, and ranges are capped at ten million elements. These limits are safety
   rails for untrusted input, not language semantics.

## Checking

The checker is two-phase:

1. Register type names, resolve aliases, fill struct and enum fields, then build
   every function and method signature.
2. Check constants, field defaults, contracts, and every body.

Move checking is conservative: a non-`Copy` value passed by value or bound by
`let` is marked moved, and a later read is `M010`. Fields are not partially
moved. Write views require a mutable place (`M020`). Match exhaustiveness is
checked for booleans, `Option`, `Result` and user enums.

Expression types are recorded in a map keyed by the expression's starting byte
offset. The interpreter uses this map for leading-dot variants, which need the
expected enum type, and for `List.new`/`Map.new` with empty values.

## Interpreter

Values are owned trees (`Text`, `List`, `Map`, structs, records, enums).
Assignment copies. `mut` parameters are passed by copy and written back to the
caller's place after the call, including on error or early return. A place is
resolved to a root binding plus field/index accessors; this is also how mutating
built-in methods update a caller's container. `for mut item in list` uses the
same mechanism: the element is written back after every pass, and a change to
the collection's length is rejected at run time.

Control flow uses a private `Signal` type: `Error`, `Panic`, `Return`, `Break`,
`Continue`. `defer` blocks are stored per scope and run in reverse order on
every exit path.

## CLI

`morrow run` prints diagnostics to stderr and program output to stdout.
Compile errors exit 1, panics exit 101, usage errors exit 2, success exits 0.
`morrow test` runs each `@test` function in a fresh interpreter.
