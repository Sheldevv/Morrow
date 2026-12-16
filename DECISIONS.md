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

## D2 — A throwing call produces its plain type

A call to `fn f(...) -> T throws E` has type `T`. Failure is a typed signal: the
interpreter raises it, and the checker requires `E` to be in the caller's
`throws` set or to be handled by an enclosing `catch` (`E022`). `?` on such a
call is a pass-through; it does not manufacture a `Result`. `Result<T, E>`
remains a separate explicit value type for functions that choose to return a
failure as data. `?` on a `Result` unwraps it and checks its error set. `catch`
handles both a raised error and an `Err` value.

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

## D14 — Native execution is real, through C11, for a documented core

`morrow build FILE` emits C11 and drives the system C compiler, producing a
standalone machine-code executable. The backend is not a packaging wrapper: the
program's functions, control flow and arithmetic are lowered to C, and the
generated code carries a small runtime for text, checked integers and printing.
The direct tier covers the scalar core (Int, Float, Bool, Text, functions,
bindings, control flow, ranges, print and assertions). Everything else is
refused with `N001` and a pointer to the fused model; it is never silently
compiled with different semantics. C was chosen over a direct instruction
selector because it is portable, auditable and available on nearly every target;
Cranelift remains the planned second native backend. See `spec/25`.

## D15 — Alias checking is syntactic

`M030` compares the root binding of argument places and write receivers. It
catches `touch(p, p)` and `p.touch(p)`. It is conservative — it can reject two
disjoint fields of the same root — and it does not track aliases created
earlier, aliases through view-returning functions, or aliases across tasks.
Those need the real borrow checker and are documented as incomplete.

## D16 — Multi-error `catch` bindings are opaque

`catch` over `throws A, B` binds a value of type `ErrorSet {A, B}`, but `match`
on it with typed variant patterns is not implemented; the binding can be
printed, compared or passed to a function. A single-error set binds that enum
type and matches normally, as do `Option` and `Result`.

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
receiver. From tightest to loosest the operators are `??`, then `|>`, then
`catch`. `|>` is left-associative.

## D20 — Records convert only at a typed boundary

An anonymous record converts to a declared `type` when the annotation, parameter,
return or field supplies that type and the field sets match exactly. The
conversion is not a cast: there is no runtime choice among types with the same
shape. Methods from `extend Point` also resolve on a structural record with the
same fields; this is method lookup, not nominal identity.

## D21 — Immutable iteration binds copies; `for mut` writes back

`for item in collection` binds an immutable copy. Writes to the binding are
`M020` errors. A change to the collection needs a place such as
`items[index].field = value`. Because the loop holds copies, a structural change
during immutable iteration cannot invalidate it.

`for mut item in collection` is implemented for `List` and fixed arrays. The
iterable must be a mutable place (`var` binding or `mut` parameter). The loop
variable is a mutable place; its value is written back to the element after
every pass, including `continue`, `break`, `return` and error propagation. A
map, range or text is read-only iteration. Writing the collection root while it
is iterated is `M030`; a length change at run time is a panic, because it would
make the index meaningless.

## D22 — `shape` and inline record types are not in v1

The grammar has no `shape` declaration and the parser rejects it. An inline
record type in a signature, such as `fn f() -> { x: Int }`, is also not v0.2
syntax; write a named `type` or let the structural record type be inferred. A
future addition is possible; neither form is a synonym for `type`, and neither
must be documented as implemented.

## D23 — `catch` handles thrown errors and Err results

A call declared `throws` raises a signal on failure and returns its plain value
on success. A call returning `Result` produces a value. `catch` handles both, so
`Int.parse(text) catch { 0 }` and `parse(text) catch (e) { 0 }` agree. `?`
unwraps a `Result`; on `.Err(e)` it raises `e` itself, not the `Result`. It
passes a throwing call's plain value through, because that call has already
raised its own error.

## D24 — JSON is one public type

`Json` is the only public JSON type. `Json.parse`, `Json.stringify`,
`Json.encode`, `Json.decode<T>` and `Json.Null` are the whole construction and
output surface. `encode` and `stringify` share one encoder; the two names make
the intent clear. `Value` is not public and is not used in the specification.
Duplicate keys are rejected by the parser with a `JsonError`; later-wins and
first-wins would make two conforming parsers disagree. Numbers retain their
source lexeme, and a standalone `None` and `Some(Json.Null)` both encode as
`null`, so that representation is deliberately not round-trip injective.

## D25 — Function types carry their error set

`fn(A) -> T throws E` is a complete type. A function value with a subset of the
expected errors is accepted where a wider set is expected (`S-11`); parameters
and return types are invariant in v0.2. Calling through a function value checks
its error set exactly like a direct call. There is no `Into`/`From` automatic
conversion in v0.2: a caller that declares the callee's errors in its own
`throws` list widens the set explicitly.

## D26 — Concise array and map type spellings

`T[]` is sugar for `List<T>`; it names the growable array, which the runtime
already implements. `T[N]` is sugar for the existing fixed array `[T; N]`.
Suffixes bind left to right, so `Int[]?` is `Option<List<Int>>` and `Int?[]` is
`List<Option<Int>>`. `T` can be any type. `{K: V}` in type position is sugar for
`Map<K, V>`; it is not a record.

A braced body after `type Name =` is normally the existing nominal product
declaration. To keep every one-field record valid, the product form wins when
the first field name starts with a lower-case letter (the lowerCamel field
convention). A type-looking first entry selects a map alias, so
`type Index = {Text: Int[]}` means `Map<Text, List<Int>>`. In all non-declaration
type positions, braces always start a map type. A fixed-array length is a
non-negative integer literal in v0.2; named constant lengths are rejected with
`P0007`.

## D27 — Bytecode is a structured checked tree in v0.3

The image contains the checked program as a typed instruction tree, its type
table and its assets, not fixed-width stack or register instructions. This lets
the VM reuse the reference evaluator, so records, enums, closures, JSON and the
error model behave identically in the interpreter and the VM on day one. The
container, checksum, validation and version policy are stable; a fixed-width
lowering is planned and must pass the same conformance suite. Calling the image
"bytecode" is accurate for a portable encoded instruction stream, but this
decision records its present shape so nothing overclaims.

## D28 — A fused executable is the VM host plus a payload footer

`morrow build --fused` copies the running `morrow` executable and appends the
bytecode image, then a 40-byte footer with the payload length, checksum, base
offset and `MORROW-FUSED-1` magic. On startup the host checks the footer and
checksum and, if valid, runs the payload with its own arguments. ELF, PE and
Mach-O loaders ignore trailing bytes. The format gives one-file distribution
without a third execution engine, at the cost of the host's size. The copied
host is stripped of debug information *before* the payload is appended: a debug
`morrow` is about 50 MiB, its stripped copy about 7 MiB (3 MiB for a release
build), and a finished program stays at that size. Stripping afterwards deletes
the program, because `strip`
and `upx` rewrite a file from its sections and drop trailing data. For the same
reason the shipped host carries a `MORROW-FUSE-HOST` marker in its read-only
data: a program that lost its payload reports the loss and exits 1 instead of
starting the compiler CLI. It is not a signature; macOS signing must happen
after the payload is appended. See `spec/25` X-11 to X-14.

## D29 — Embedded resources are a read-only capability

`Assets` is a capability like `Fs`, supplied only to `main`. A build embeds
files with `--asset` or `--assets`; the capability exposes `exists`,
`readText` and `entries`, and never touches the filesystem. Asset names are
relative and normalised; absolute names, `..` segments and NUL bytes are
rejected when the image is validated. This keeps a fused program self-contained
without widening its authority.

## D30 — The native tier refuses rather than guesses

When the native backend meets a construct outside its documented core, it emits
`N001` with the construct's span, the reason, and a pointer to
`morrow build --fused`, and writes no output executable. A partial backend that
compiled the rest approximately would violate the one-semantics rule and would
be harder to detect than a refusal. Coverage grows only when a conformance test
proves the new construct matches the interpreter.

## D31 — serde and bincode are the image encoding

The front end has no compiler framework. Its only external dependency is
`serde`, whose derives let the syntax tree and type table be encoded; the image
payload uses `serde` + `bincode` with fixed-width little-endian encoding and an
explicit format version. The interpreter and VM use the standard library. A hand-written encoder for the whole AST was rejected: a format
bug there is a correctness and security risk, and the crates are widely audited.
The header, not the encoding library, is the compatibility contract. Encoding is
deterministic: no timestamps, and the type table is a sorted map so hash-map
order cannot leak into an image. The payload is the encoded checked tree, so an
AST schema change requires a format version bump; the container is stable, but
the node schema is not frozen.

## D32 — Native float text matches the interpreter, not printf

Generated C follows the interpreter's `Float` display rule. A whole value uses
`%.1f`, which prints the exact binary value with one decimal, as
`format!("{value:.1}")` does. Any other value uses the shortest decimal that
round-trips, expanded to plain notation without an exponent, as `Display` does.
Using `%g` directly would print `1e+300` where Morrow prints the expanded digits.
A native test covers very large, very small, fractional and whole values.


## D33 — `.mpk` is a purpose-built container, not a ZIP

The package format is a versioned header, a TOML manifest, an offset index and
SHA-256 hashes. ZIP was rejected as the package format because its metadata is
platform-dependent, it has no package-level hash, and it cannot express the
nested-or-extracted dependency rule without a second convention layered on top.
A custom container keeps one validation path, deterministic output, per-entry
compression choice and lazy reads. `flate2` supplies DEFLATE; the container
itself is small and testable. The format version is 1.0 and is independent of the
`.mbc` image version.

## D34 — Nested and extracted dependencies are one logical package

A dependency may be stored as `dependencies/name.mpk` or as
`dependencies/name/...`. Both expose the same manifest, entries and hashes, and
one package may mix the two. The nested form is smaller and preserves package
boundaries; the extracted form avoids reopening archives and gives direct
resource access. The reader hides the difference. Storing both forms for the same
dependency is an error, because two copies could drift.

## D35 — Plugins are external commands, not compiler extensions

This reverses the old rule in spec/15 that banned every plugin. Plugins exist
because toolchains such as WASM, Android and custom target builders are open
ended, but the compiler, checker, formatter and language stay closed. The stable
contract is `plugin.toml`, API version 1, an executable entry, arguments, a fixed
environment and an exit code. The CLI never loads plugin code into its process
and never executes code during installation. API and declared permissions are
checked first. The permission check is policy, not an OS sandbox; the OS remains
responsible for enforcement.

## D36 — Headers are generated JSON; declarations are not duplicated

A Morrow header is a machine-readable JSON document (`.mh`) with package
metadata, public item signatures and documentation. Signatures always come from
the checker's AST view; JSDoc and `@doc`/`@param`/`@returns` attributes supply
only prose, tags and types for cross-checking. A conflicting documented type or
an unknown parameter produces `D001`. This avoids a second declaration language
and keeps documentation from drifting away from code. Headers are included in
packages and can be rendered without source. Compiler import of headers and LSP
consumption are future work and are not claimed.

## D37 — Local-first registry, no fake network client

The v0.4 client implements a local registry directory and local path
dependencies. It writes a lockfile and caches validated archives. Hosted
accounts, network fetch, signatures and yanking need servers and key management;
inventing those without infrastructure would produce unsafe or non-reproducible
behaviour. `publish`/`search` work against `--registry` or `MORROW_REGISTRY`;
without one they fail with a clear message. The same `.mpk` bytes are the
contract a future hosted registry must serve.

## D38 — Leniency is a lexical policy on the strict type system

The default stays `strict`; existing programs do not change. Five profiles
(`strict`, `slight`, `lenient`, `dynamic`, `fault-tolerant`) expand to three
independent rule switches (`implicit_casts`, `dynamic_values`,
`recoverable_errors`) with `@leniency` resetting overrides to the profile's
defaults. Project `[syntax]` is the base, and file, declaration/function/struct/
extend/method, block and statement attributes refine it lexically. The checker
records each accepted implicit conversion at the exact expression span; the
interpreter, bytecode VM, fused builds and WebAssembly apply the same map.
`Int -> Float` widening never changes two-`Int` arithmetic, `Float` narrowing
is never implicit, and dynamic values are limited to runtime-checked `Json`
boundaries, not a second dynamic type system. The native direct backend refuses
non-strict programs with `N001` rather than compiling different semantics.

## D39 — Fault isolation is independent of leniency and catches only declared errors

`isolate(|| expr)` returns `Result<T, ErrorSet>` for a closure with a non-empty
declared error set. It is enabled by `recoverable_errors = "isolated"` at any
profile and by `fault-tolerant`; it is a type-checked boundary (`E023` when
disabled, `T030` when the closure cannot fail). It catches only declared
error signals, never panics, assertions, overflow, bounds or limits, and never
fabricates success. `throws`, `?`, `catch` and error sets keep their existing
rules.

## D40 — Official namespace shorthand is one identity resolution step

`@morrow` and `@morrowlang` are official namespaces. Unqualified requests
resolve to the unique official package, fail as ambiguous when both exist, and
fall back to a legacy unqualified package only when neither official package
exists. Explicit qualified names are never rewritten and never fall back.
Resolution lives in `morrow_package::identity`, used by every package command;
manifests written by `add` and lockfiles always store the canonical identity,
duplicate spellings are rejected, existing legacy locks keep their identity,
and cache/registry filenames use a collision-free percent-encoded stem.
Registries split the raw path before percent-decoding each segment so a
qualified name is one route segment over HTTP.
