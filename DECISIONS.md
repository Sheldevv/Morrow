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
are passed by value, and every `mut T` parameter is copied in and written back
to the caller's place on return, early return, contract failure or error. Calls
that pass the same direct root as a write view and another argument are
rejected (`M030`). This is sound for the single-threaded interpreter but is
**not** a full alias analysis: aliases hidden behind other calls or nested
views are not tracked. Listed as incomplete in `IMPLEMENTATION_STATUS.md`.

## D4 — Containers have value semantics by deep copy

`let b = a` copies the value. The specification asks for copy-on-write with O(1)
copies; the interpreter copies eagerly to keep the semantics correct while the
runtime is missing. Because the semantic model is value semantics, `Text`,
`List`, `Map`, and products whose fields are all copyable remain usable after
assignment; the checker follows that rule. Only current types that cannot be
copied are future affine resources, so no user-visible move error exists yet.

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

A function may write `pure` after its return or `throws` clause, before the
body, as the specification examples do. A pure function cannot call `print`,
`eprintln`, `assert`, `panic`, `Fs` methods, or a non-pure user function. Full
effect inference (`alloc`, `suspend`, `block`, `panic`, `unsafe`) is planned.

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

## D15 — Alias checking is syntactic

`M030` compares the root binding of argument places and write receivers. It
catches `touch(p, p)` and `p.touch(p)`. It is conservative — it can reject two
disjoint fields of the same root — and it does not track aliases created
earlier, aliases through view-returning functions, or aliases across tasks.
Those need the real borrow checker and are documented as incomplete.

## D16 — Multi-error `catch` bindings are opaque

`catch` over `throws A, B` binds the error value, but `match` on it with typed
variant patterns is not implemented; the binding can be printed or passed to a
function. Single-error sets and `Option`/`Result` match normally.

## D17 — Object keys are spellings, never a type switch

`{ "a": 1 }` and `{ a: 1 }` are the same record literal. Maps require the
`map { }` prefix. This removes the only rule in revision 1 that made a quote
change the collection kind.

## D18 — Option and JSON null

A record field whose value is `Option.None` is omitted by the encoder.
`Some(Json.Null)` is written as `null`. A standalone `None` is also `null`; that
case loses the difference on purpose, so absence that must survive is encoded
as a record field. Decoding mirrors the rule: a missing field takes its default,
an explicit `null` gives `None` for ordinary option types and
`Some(Json.Null)` for `Json?`. `Option<Option<T>>` is rejected.

## D19 — Pipeline forms

`|>` is sugar in the parser, not a runtime case:

| Form | Meaning |
|---|---|
| `x \|> f` | `f(x)` |
| `x \|> f(a)` | `f(x, a)` |
| `x \|> Mod.f(a)` | `Mod.f(x, a)` |
| `x \|> obj.m` | `obj.m(x)` |
| `x \|> obj.m(a)` | `obj.m(x, a)` |
| `x \|> .m(a)` | `x.m(a)` |

The value is the first argument, except in the leading-dot form, where it is the
receiver. Precedence: `catch` > `|>` > `??`. `|>` is left-associative.

## D20 — Records convert only at a typed boundary

An anonymous record converts to a declared `type` when the annotation, parameter,
return or field supplies that type and the field sets match exactly. The
conversion is not a cast: there is no runtime choice among types with the same
shape. Methods from `extend Point` also resolve on a structural record with the
same fields; this is method lookup, not nominal identity.

## D21 — Iteration binds copies

`for item in collection` binds an immutable copy. Writes to the binding are
`M020` errors. A change to the collection needs a place such as
`items[index].field = value`. Because the loop holds copies, a structural change
during iteration cannot invalidate it.

## D22 — `shape` is not in v1

The grammar has no `shape` declaration and the parser rejects it. Inline
anonymous record types cover the use case. A future addition is possible; it is
not a synonym for `type` and must not be documented as implemented.

## D23 — `catch` handles thrown errors and Err results

A call declared `throws` raises a signal on failure and returns its plain value
on success. A call returning `Result` produces a value. `catch` handles both, so
`Int.parse(text) catch { 0 }` and `parse(text) catch (e) { 0 }` agree. `?`
unwraps a `Result` and passes a plain value through, because a `throws` call has
already raised its error.

## D24 — JSON is one public type

`Json` is the only public JSON type. `Json.parse`, `Json.stringify`,
`Json.encode`, `Json.decode<T>` and `Json.Null` are the whole construction and
output surface. `encode` and `stringify` share one encoder; the two names make
the intent clear. `Value` is not public and is not used in the specification.
