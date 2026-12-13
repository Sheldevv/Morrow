# Morrow implementation status

Version 0.1.0 — 13 December 2026.

This file is the honest account of what the repository actually does. The
language specification in `spec/` is the authority; this implementation is the
first reference toolchain, not the finished language.

## Designed, not implemented: syntax and data redesign

[SYNTAX-REDESIGN.md](SYNTAX-REDESIGN.md) proposes a new surface syntax and a
JSON-inspired data system. **None of it is in the compiler.** The current binary
parses v0.1 only.

The proposal adds: list literals `[1, 2, 3]`, record literals
`{ name: "Ada", age: 36 }` with structural types, map literals
`{ "ada": 36 }`, a first-class `Json` type with `parse`/`stringify`/`decode`,
`view T` in place of `&T`, `T?` for `Option<T>`, `0..n` exclusive ranges, eager
list operations without `.collect()`, and one pipe operator `|>`.

`examples/` is rewritten in that syntax as a read-through test. The toolchain
does not accept those files, so the CLI example tests fail until the redesign is
implemented or `examples/` is restored from `examples/v0.1/`. That failure is
intended and visible; no compiler code was changed for this proposal.

## How to check the claims

```bash
cargo build                 # builds the `morrow` binary
cargo test                  # 50 tests
./target/debug/morrow run examples/hello.morrow
./target/debug/morrow test examples/tests.morrow
```

A feature is listed as **implemented and tested** only when a test executes it.
Parsing a construct is not support.

## Implemented and tested

| Area | What works | Where |
|---|---|---|
| Lexer | identifiers, all 47 keywords, integer/float/char/text/byte/raw literals, nested block comments, lifetimes, attributes, newlines, spans | `crates/morrow-syntax/src/lexer.rs` |
| Text | escape sequences, `{expr}` interpolation, format specs (`:.2`, `:x`, `:?`, width) | lexer/parser/interpreter |
| Parser | functions, `const`, product types, `distinct`, aliases, enums, `extend`, `use`, attributes, blocks, `let`/`var`, assignment, `if`/`if let`, `while`, `for`, `loop`, `match`, closures, ranges, `?`, `catch`, `throws`, `return`/`throw`/`break`/`continue`, `defer`, `region`/`scope`, `unsafe` blocks, contract clauses | `parser.rs` |
| Newline rule | statement terminators, trailing operators, `else`/`catch`/`.` continuation with an indentation check | `parser.rs` |
| Diagnostics | stable codes, source span, caret excerpt, notes and help | `morrow-diagnostics` |
| Types | `Int`, `Float`, `Bool`, `Char`, `Text`, `Bytes`, `Unit`, tuples, arrays, slices, `List<T>`, `Map<K,V>`, `Option<T>`, `Result<T,E>`, functions, named structs/enums, `distinct`, aliases | `morrow-semantics` |
| Type checking | nominal type identity, generics for built-in containers, field/variant checks, call and method resolution, named arguments, defaults, contract typing, exhaustiveness for booleans and enums | `check.rs` |
| Copy semantics | scalars and COW values (`Text`, `List`, `Map`) stay usable after assignment; products and enums are copyable when every field is; move infrastructure (`M010`) awaits affine resource types | `check.rs` |
| Views | `&T` read and `mut T` write parameters, write-back for every `mut` parameter and receiver, no assignment through a read view, direct-root alias rejection for calls and method receivers (`M030`) | `check.rs`, interpreter |
| Errors | `throws` sets, `throw`, `?` widening rules, `catch`, `Result`/`Option` values and matching; matching a catch binding from a multi-type set is not implemented | checker + interpreter |
| Capabilities | `Fs`, `Args`, `Clock` values supplied by the runtime to `main`; source cannot create one (`T033`); `Fs` file read/write/exists | interpreter |
| Purity | `pure` is parsed and enforced; pure functions cannot call effectful functions or built-ins | `parser.rs`, `check.rs` |
| Interpreter | functions, recursion, closures, structs, enums, methods, mutation through `mut`, patterns, lists/maps, `defer`, `??`, interpolation, contracts at run time | `morrow-interpreter` |
| Test runner | `@test` functions run in a fresh interpreter; pass/fail summary | interpreter + CLI |
| CLI | `new`, `init`, `run`, `check`, `test`, `doc`, `audit`, `clean`, `help`, `version` | `morrow-cli` |
| Examples | nine executable example programs, plus a test file | `examples/` |
| Tests | 58 unit and CLI integration tests | `cargo test` |

## Implemented but incomplete

| Area | Current behaviour | Missing |
|---|---|---|
| Value semantics | deep copies on assignment; lists and maps are copied, not shared | copy-on-write, uniqueness elision, O(1) copy |
| Views | parameter modes only; a `mut` parameter copies in and writes back; alias checks compare direct roots | first-class views, full borrow checking, view-returning functions |
| Regions | `region`/`scope` are lexical blocks | arena allocation, region labels in types, escape checking |
| Capabilities | `Fs`, `Args`, `Clock`; other names bind but have no methods | sandbox policy derived from the set |
| Effects | `pure` rejects obvious effectful calls | `alloc`, `suspend`, `block`, `panic`, `unsafe` effect inference and profiles |
| Integer overflow | checked arithmetic panics (`+`, `-`, `*`, `/`, `%`, unary `-`) | overflow semantics per sized integer type |
| Contracts | `requires`/`ensures` are checked at run time | static verification |
| `unsafe` | parsed and executed as a normal block | the eight unsafe operations, `SAFETY` lint, pointer types |
| Modules | one file; `std.*` imports are accepted and ignored | multi-file modules, packages, manifests, resolver |
| Closures | capture every visible binding by value | minimal per-field capture, views, `move` distinction |
| Integers | one 64-bit `Int`; suffixes are accepted | `i8`…`u128`, sized overflow rules |
| Formatting | common specs only | the complete format grammar |
| Diagnostics | codes, spans, help for some errors | machine-applicable fix-its |

## Parsed but not semantically supported

These produce an explicit diagnostic and are listed here rather than claimed:

- traits and trait conformance (`P0102`, `T091`);
- generic functions and generic user types (`T090`);
- `dyn` trait objects (`T091`);
- `extern` blocks and C FFI (`P0100`);
- `static` items (`P0101`);
- `Set` (`T091`);
- variadic parameters (`T092`);
- `break` with a value (`T093`);
- slice patterns (`P0018`);
- multi-dimensional indexing (`P0010`);
- `crate` imports and multi-file modules (`M010`);
- multi-line `"""` text literals.

## Planned

1. Cranelift native backend with interpreter/native equivalence tests.
2. Copy-on-write containers and a real view/borrow checker.
3. Region arenas and escape checking.
4. Multi-file modules, `morrow.toml` resolution, packages.
5. Effect inference and profiles (`core`, `realtime`, `system`, `app`).
6. Structured concurrency: scopes, tasks, cancellation, channels.
7. Standard library tiers and C FFI.
8. Formatter, linter, LSP, REPL.
9. WebAssembly backend.

## Blocked

Nothing in the current milestone is blocked. Later phases that need decisions
from the specification are tracked in `spec/22-limitations.md` (`U1`–`U14`).

## Explicitly unsupported (by design)

Implementation inheritance, token macros, implicit numeric conversion,
truthiness, assignment as an expression, `static mut`, and stable language ABI
are absent from Morrow by design, not by omission.
