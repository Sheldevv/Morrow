# 27 — Configurable leniency

Status: **normative** for the leniency feature of the v0.5 reference toolchain,
with future work explicitly marked **design-only** in §27.13. The short rules
are in [02 §2.10](02-types.md#210-leniency-profiles-and-conversions) and
[04 §4.10](04-errors.md#410-leniency-and-fault-isolation); this chapter explains
the design, the exact scope model, each conversion, error isolation, diagnostics
and the limits. The practical guide is [`docs/leniency.md`](../docs/leniency.md).

`Number` interoperability with `Int`, `Float` and `Double` is a type-system
rule, not a leniency profile: it works in `strict` and is never widened or
weakened by a profile. `Number` narrowing still needs an explicit cast.


## 27.1 Why leniency exists

Morrow is strictly typed by default. `Int` does not become `Float`, a `Char`
does not become `Text`, a `Json` value does not become an `Int`, and a function
declared `throws E` cannot be called from a function that does not declare `E`
or handle it. Those rules prevent a real class of bugs: hidden truncation,
ambiguous integer division, accidental dynamic data flow and forgotten error
paths.

Strict rules still create friction in some real programs:

- a small script or prototype computes with integers and floats together;
- existing code or teaching material relies on a convenient conversion;
- a JSON-shaped configuration file is read without declaring every field type;
- one unreliable component should fail without stopping unrelated work.

The usual fixes are a second language, a compiler flag that changes meaning
everywhere, or hacks such as unchecked casts. Leniency is a different answer:
an **opt-in, lexically scoped policy** on top of the strict type system. A
program that does not ask for leniency behaves exactly as before.

The design requirements are:

1. **Opt-in.** The built-in default is `strict`. Existing programs need no
   changes and keep all strict diagnostics.
2. **Lexical and visible.** The policy is set in `morrow.toml` or in `@`
   attributes next to the code it affects. A reader can see which conversions
   are allowed at a scope without running the compiler.
3. **Orthogonal axes.** Cast convenience, dynamic JSON conversion and error
   isolation are separate switches. Asking for one does not silently enable
   another.
4. **Same arithmetic.** Leniency never changes the meaning of `+`, `-`, `*`,
   `/` or `%`. In particular, integer division stays integer division.
5. **No weakened safety.** Leniency does not remove bounds checks, overflow
   checks, ownership rules, capabilities, error-set checks or `unsafe`
   confinement.
6. **Honest failure.** A conversion that cannot succeed stops execution with a
   diagnostic. It never invents a default value or reports false success.
7. **One semantics.** The interpreter, bytecode VM, fused executables and
   WebAssembly build use the same checker and conversion map. A backend that
   does not implement leniency refuses the program instead of guessing.

Leniency is not gradual typing and not an exception mechanism. It is also not
a build profile: profiles such as `app`, `script`, `wasm`, `plugin` and `core`
still decide the runtime and allowed effects ([07](07-effects.md)). Leniency
only selects documented conversions and isolation boundaries inside the
language's existing rules.

## 27.2 The five profiles

A profile is a named combination of the three axes. Profiles are cumulative
for casts, with one deliberate exception for `fault-tolerant`.

| Profile | Implicit casts | Dynamic `Json` values | Recoverable errors |
|---|---|---|---|
| `strict` (default) | none | off | explicit only |
| `slight` | `Int -> Float` widening; mixed `Int`/`Float` arithmetic and comparisons | off | explicit only |
| `lenient` | `slight` + `Char -> Text` + `T -> Option<T>` | off | explicit only |
| `dynamic` | `lenient` | on | explicit only |
| `fault-tolerant` | `lenient` casts | **off** | `isolate` boundaries enabled |

What each profile adds:

- **`strict`** is the language without leniency. Every conversion must be
  written with `as` or an explicit method, and all failures are checked through
  `throws`, `?` or `catch`.
- **`slight`** removes the most common numeric friction: an `Int` can stand
  where a `Float` is expected, and a mixed numeric expression or comparison
  widens the `Int` operand. Both operands being `Int` still means integer
  arithmetic.
- **`lenient`** adds two total, lossless conveniences: a `Char` can stand
  where a one-character `Text` is expected, and a `T` can stand where
  `Option<T>` is expected. It does not add `None` or `Option<T> -> T`.
- **`dynamic`** adds runtime-checked conversion between `Json` and supported
  static types. It does not make arbitrary code dynamic, add method lookup or
  narrow `Float` to `Int`.
- **`fault-tolerant`** is `lenient` casts plus the `isolate` boundary for
  declared errors. It intentionally does **not** turn on dynamic JSON values.
  Error isolation is a separate concern and is enabled only by this profile or
  by the `recoverable_errors` rule.

A program can enable any axis independently with a rule attribute or project
setting. For example, `strict` plus `@recoverable_errors("isolated")` allows
`isolate` while keeping every cast strict.

## 27.3 Rule switches

The profile can be refined by three independent rules. Each has the same name
in project configuration and in attributes.

| Rule | Values | Default | Effect |
|---|---|---|---|
| `implicit_casts` | `true`, `false` | profile default | Enables or disables cast conversions for the active profile |
| `dynamic_values` | `true`, `false` | on only for `dynamic` | Enables runtime-checked `Json` conversions |
| `recoverable_errors` | `"explicit"`, `"isolated"` | `"isolated"` only for `fault-tolerant` | Enables `isolate` boundaries when `"isolated"` |

Details that matter:

- `implicit_casts = false` turns off every implicit cast conversion, including
  the numeric widening of `slight` and the extended conversions of `lenient`.
  `dynamic_values` and `recoverable_errors` are independent and keep their own
  values.
- `implicit_casts = true` enables only the conversions the active profile
  permits. Under `strict` that means only `Int -> Float` widening and mixed
  numeric arithmetic/comparisons; the `Char -> Text` and `T -> Option<T>`
  conversions stay gated by the profile.
- `dynamic_values = true` can be combined with `strict`, `slight`, `lenient`
  or `fault-tolerant`. It does not turn on casts or isolation.
- `recoverable_errors = "isolated"` can be combined with any profile. It does
  not turn on casts or dynamic values.
- `@leniency(profile)` **resets** earlier rule overrides to that profile's
  defaults. Attributes in one list apply left to right, so
  `@dynamic_values(true)` followed by `@leniency("strict")` leaves dynamic
  values off. The reverse order leaves dynamic values on.

## 27.4 Scope and precedence

Leniency is resolved in this total order, from least to most specific:

1. Built-in default: `strict`.
2. Project `[syntax]` and `[syntax.rules]` in the nearest `morrow.toml`.
3. File attributes before the first item, in source order.
4. Attributes on an item: function, `type`, `enum`, `const`, `extend` block or
   method, in source order.
5. Attributes on a block, in source order.
6. Attributes on a statement, in source order.

Each scope copies the effective configuration when it is entered. A more
specific scope updates the copy. Leaving the scope restores the saved
configuration. This applies uniformly to nested blocks and to declarations
inside an attributed block.

### Targets and what they cover

| Target | Syntax | Applies to |
|---|---|---|
| Project | `[syntax]` and `[syntax.rules]` in `morrow.toml` | Base configuration for every file in the project |
| File | `@file:leniency("...")` and file rule attributes before the first item | Default for the whole file |
| Function or method | `@leniency("...") fn ...` | Parameter defaults, body and return conversions |
| Record or enum | Attributes on `type` or `enum` | Record field defaults; validated on enums and other declarations even when there is no default to convert |
| `extend` block | Attributes on `extend` | Every method body in the block, unless a method overrides it |
| Method | Attributes on a method inside `extend` | That method only, overriding the enclosing block |
| Constant | Attributes on `const` | Its initialiser |
| Block | `@leniency("...") { ... }` | Statements and tail expression of that block |
| Statement | `@leniency("...")` before one statement | That statement only |

Two boundary rules are easy to miss:

- **The caller chooses call-site conversions.** A conversion of an argument
  happens under the caller's effective policy, not the callee's. A function's
  own attribute governs its body, parameter defaults and return conversions.
- **A statement attribute is not a block tail.** An attributed expression is a
  statement, not the tail value of its surrounding block.

### Nested scopes and restoration

```morrow
fn main() {
    @leniency("lenient") {
        let ok: Text = 'a'
        @leniency("strict") {
            // Strict here: `let bad: Text = 'b'` would be a T030 error.
            let n: Int = 1
        }
        let stillLenient: Text = 'c'
    }
    // Strict again here: `let bad: Text = 'd'` would be a T030 error.
}
```

A function attribute overrides the file default for that function only:

```morrow
@file:leniency("strict")

@leniency("slight")
fn scaled(value: Int) -> Float {
    return value * 1.5
}

fn exact(value: Int) -> Float {
    return value as Float
}
```

File attributes use the qualified `@file:` form and must appear before every
item. A misplaced file attribute is a parse error (`P0016`). A qualified
attribute in a non-file position is `T096`. An invalid profile, missing
argument or invalid rule value is `T095`.

## 27.5 Project configuration

A project manifest can set the base for all its files:

```toml
[syntax]
leniency = "slight"

[syntax.rules]
implicit_casts = true
dynamic_values = false
recoverable_errors = "explicit"
```

- `[syntax]` accepts only `leniency` and `rules`.
- `leniency` is one of `strict`, `slight`, `lenient`, `dynamic` or
  `fault-tolerant`.
- `[syntax.rules]` accepts only `implicit_casts`, `dynamic_values` and
  `recoverable_errors` with the values above.
- Unknown keys, unknown profiles and malformed values are rejected when the
  manifest loads, before compilation starts.
- `morrow run`, `check`, `test`, `build`, `doc` and package builds load these
  settings. A single source file outside a project uses the built-in `strict`
  default.
- A file attribute overrides the project setting for that file and its nested
  scopes; the project setting never overrides an explicit attribute.

Leniency settings must not be used to smuggle a different language through a
project. A package that requires a non-strict default should say so in its
manifest, and a consumer can still override it per file or scope.

## 27.6 Implicit cast conversions

The checker records each implicit conversion at the exact expression span
where it applies. The runtime does not search for conversions or guess from
values. This is why a conversion on a binary expression cannot leak into its
left operand, and why the interpreter, VM, fused and WebAssembly builds agree.

Conversions are inserted where an expected type is known: typed bindings and
assignments, arguments, return values and block tails, record and variant
fields, constants, parameter defaults and the operands of mixed numeric
operators.

### Numeric widening and mixed arithmetic (`slight` and above)

With `implicit_casts` enabled:

- An `Int` becomes a `Float` where a `Float` is expected:
  `let x: Float = 1` gives `1.0`.
- In a mixed `+`, `-`, `*`, `/`, `%` or comparison such as `1 + 2.5` or
  `1.0 == 1`, the `Int` operand is converted to `Float` before the operation.
  `1.0 == 1` is `true`; `1 < 2.5` is `true`.

There is **no** implicit conversion from `Float` to `Int`, between fixed-width
integer types, from `Bool` to `Int`, from `Char` to `Int`, or between nominal
types. Narrowing is never implicit under any profile. An explicit `as` cast or
explicit parse keeps its existing rules.

### Integer division stays integer division

`/` chooses integer or float division from the operand types, never from the
expected result type:

- `score / max` with two `Int` operands is integer division in every profile,
  including `dynamic` and `fault-tolerant`.
- `let ratio: Float = score / max` converts the **result** after division.
  With `score = 5` and `max = 2`, `ratio` is `2.0`, not `2.5`.
- `5 / 2.0` is float division, because one operand is already `Float`. Under
  `slight` the other operand widens first, so the result is `2.5`.
- Precedence is unchanged: `5 / 2 + 0.5` is `2 + 0.5 = 2.5`, while
  `5 / 2.0 + 0.5` is `2.5 + 0.5 = 3.0`.

To get fractional division from two integers, convert before dividing:
`(score as Float) / (max as Float)`. Leniency does not hide this trap.

Checked integer overflow and integer division by zero still panic in every
profile. `1 / 0` is an integer division-by-zero panic even when the result is
later widened to `Float`; it is not floating-point infinity.

### Char and Option convenience (`lenient` and above)

With `extended_casts` enabled (which requires `implicit_casts` and a profile
with extended casts):

- `Char -> Text`: `let s: Text = 'a'` produces the one-character text `"a"`.
- `T -> Option<T>`: `let o: Option<Int> = 3` produces `.Some(3)`. An existing
  `Option<T>` is left unchanged. This does not add a conversion from nothing
  to `None`; write `.None` or produce it from an operation.

These conversions are deterministic, total and lossless. `Option<Option<T>>`
remains ill-formed (`T033`) in every profile, and `Option<T> -> T` is always
rejected.

## 27.7 Dynamic JSON values

With `dynamic_values` enabled, a typed boundary with declared type `Json`
accepts a JSON-encodable value, and a boundary with a supported static target
accepts a `Json` value.

### Encoding to `Json`

A value of a JSON-encodable type converts to `Json`:

- `Unit`, `Int`, `Float`, `Bool`, `Char`, `Text` and `Json`;
- named records and anonymous records;
- tuples, fixed arrays and `List<T>`;
- `Map<K, V>` whose runtime keys are `Text`;
- `Option<T>` and `Result<T, E>`;
- named enums, encoded as an object with a `"tag"` field.

Encoding follows the same rules as `Json.encode`: `Unit` and `None` become
JSON null as standalone values, a record field whose value is `None` is
omitted, a `Char` becomes one-character text, and a non-finite `Float` cannot
be encoded. A map with a non-`Text` runtime key fails the conversion.

### Decoding from `Json`

A `Json` value converts to a supported static target with a runtime shape and
type check. The supported targets are:

- `Int`, `Float`, `Bool`, `Text` and `Json`;
- named records and anonymous records whose fields are supported;
- `Option<T>`, `List<T>` and `Map<Text, V>` with supported element or value
  types.

Decoding checks the runtime shape and types. A missing or wrong-typed value is
not coerced. For a named record, an absent `Option<T>` field becomes `.None`,
an absent field with a literal default takes that default, and an absent
required field fails. JSON null becomes `.None` for an ordinary `Option<T>`
and `.Some(Json.Null)` for `Json?`, so absence and explicit null stay distinct.

If a dynamic conversion cannot be performed, execution stops with a panic that
names the failure, for example `dynamic conversion failed (WrongType): expected
an integer` or `dynamic conversion failed (MissingField): missing field ...`.
The process exits with status 101. It never produces a default value and never
treats a failed conversion as `.Ok`.

```morrow
@leniency("dynamic")
fn main() {
    let raw: Json = 41
    let number: Int = raw
    print(number + 1)
    let text: Json = "hello"
    let message: Text = text
    print(message)
}
```

### What dynamic values do not add

Dynamic conversions are a boundary convenience, not a dynamic type system:

- No runtime method lookup, property lookup or dynamic dispatch is added.
- Unknown fields are not accessible through a typed value.
- `Float -> Int` narrowing and other forbidden casts stay rejected.
- `Json` remains the only dynamic type.
- `Json.decode<T>(text)` remains the checked API that returns
  `Result<T, JsonError>`; use it when a shape mismatch is an expected failure
  that the program should handle, not a bug that should stop execution.

## 27.8 Fault tolerance and error isolation

Fault tolerance changes where a **recoverable declared error** can be handled.
It does not change what an error or a panic is, and it does not catch failures
that the language classifies as bugs.

The `isolate` builtin is available only when the effective
`recoverable_errors` policy is `"isolated"`. Its form is:

```morrow
isolate(|| expression)
```

Rules:

- **Shape.** `isolate` takes one inline closure literal with no parameters.
  A wrong argument count, a non-closure argument or a closure with parameters
  is `T031`.
- **Must be fallible.** The closure must contain at least one declared error:
  a call to a `throws` function, a `throw`, or a `?` that propagates a
  declared error. A closure that cannot fail is a type error (`T030`). There is
  no point isolating code that has no failure to report.
- **Result type.** The call has type `Result<T, ErrorSet>`, where `T` is the
  closure's result type and `ErrorSet` is the set of declared error types the
  closure body can raise. A single error type produces
  `Result<T, E>`; multiple error types produce the error-set form.
- **Catch only declared errors.** A raised recoverable error inside the
  closure becomes `.Err(error)`. A successful result becomes `.Ok(value)`.
  The failure is reported explicitly in the returned value; it is never turned
  into `.Ok`.
- **Do not catch panics.** Panics, failed assertions and contracts, checked
  integer overflow, division by zero, bounds failures, capacity and step
  limits, cancellation and process failures cross the boundary unchanged and
  keep their existing behaviour. `isolate` never catches them.
- **Outside the boundary nothing changes.** A throwing call still needs its
  error in the caller's `throws` set or a `catch` handler (`E022`). `isolate`
  does not suspend, restart or skip unrelated code automatically.
- **Explicit policy refuses it.** Calling `isolate` when the policy is
  `"explicit"` is `E023`, with a message that names the two ways to enable it.

Callers handle the returned `Result` with `match`, `isOk`/`isErr` or
`unwrapOr` for a deliberate fallback. For retries, put the isolated call in a
loop and stop on `.Ok` or a chosen limit. For a single fallback, `catch` and
`??` remain the direct forms.

```morrow
enum LoadError {
    Missing(name: Text)
}

fn load(name: Text) -> Int throws LoadError {
    throw LoadError.Missing(name)
}

@leniency("fault-tolerant")
fn main() {
    let result = isolate(|| load("settings"))
    match result {
        .Ok(value) => print(value)
        .Err(error) => print("component failed: {error}")
    }
    print("other components continue")
}
```

A retry loop that stops after two attempts:

```morrow
@recoverable_errors("isolated")
fn withRetry(name: Text) -> Int {
    var attempt = 0
    while attempt < 2 {
        attempt += 1
        match isolate(|| load(name)) {
            .Ok(value) => return value
            .Err(error) => print("attempt {attempt} failed: {error}")
        }
    }
    return 0
}
```

`fault-tolerant` is therefore not "exceptions enabled". It is an explicit
boundary that turns a declared failure into a value so unrelated work can
continue, while unrecoverable failures stay fatal. The retry helper keeps its
casts strict and enables only isolation with `@recoverable_errors("isolated")`.

## 27.9 Diagnostics

Leniency diagnostics are ordinary compiler diagnostics with stable codes.
The attribute that caused a policy error is the primary span.

| Code | Meaning |
|---|---|
| `T030` | A value has a type not allowed by the current policy; also a disallowed cast conversion or an `isolate` closure with no declared error |
| `T031` | Wrong call shape: `isolate` argument count, non-closure argument, closure with parameters, or an invalid variant/field shape |
| `T033` | Ill-formed type, including `Option<Option<T>>` in every profile |
| `T095` | Invalid leniency attribute: unknown profile, missing or extra argument, invalid Boolean or policy value |
| `T096` | A qualifier on a leniency attribute in a non-file position, such as `@x:leniency` on a function |
| `P0016` | A misplaced `@file:` attribute or another misplaced file qualifier |
| `E022` | A declared error is missing from the caller's error set outside an isolation boundary |
| `E023` | `isolate` is used while `recoverable_errors` is `"explicit"` |
| `N001` | The native direct backend refuses a program with a non-strict leniency setting |

Invalid and misplaced attribute examples:

```morrow
@leniency("extreme")
fn main() {}
```

That is `T095`. `@leniency()` and `@implicit_casts("yes")` are also `T095`.
A file attribute after an item is `P0016`. A non-strict project setting or a
non-strict leniency attribute causes the native direct build to fail with
`N001` before writing an executable.

## 27.10 Guarantees leniency cannot disable

No profile or rule changes any of these:

- Memory safety and the rule that unsafe access stays inside `unsafe`.
- Checked integer overflow and integer division by zero.
- Bounds checks for lists, arrays, maps and text.
- Ownership, view and mutability rules; `view T` still rejects writes
  (`M020`).
- Capability-based authority and the requirement to declare capabilities.
- Error-set checking for `throws` and `?` outside an isolation boundary.
- The distinction between panics and recoverable errors; `isolate` and
  `catch` never catch panics.
- Rejection of narrowing conversions and forbidden nominal conversions.
- Runtime limits such as step count, call depth and collection size.
- The absence of FFI, raw pointers and unchecked indexing from safe code.

A failed dynamic conversion stops execution with a diagnostic; it does not
invent a value. A failed declared error inside `isolate` is returned as
`.Err`; it is not hidden. A panic stays fatal under `fault-tolerant`.

## 27.11 Execution models and compatibility

- The interpreter, bytecode VM, fused executables and WebAssembly build share
  the checker and the conversion map. The checker records conversions by
  expression span, the bytecode image carries the map, and the VM applies the
  same conversions as the interpreter.
- The native direct C backend does **not** implement leniency. It refuses a
  program whose effective project configuration or any attribute asks for a
  non-strict setting with `N001`, writes no executable, and suggests
  `morrow run`, `morrow build --fused` or `morrow build --bytecode`. Strict
  programs keep using the native backend unchanged.
- Existing programs need no changes: the default is `strict`, and strict
  diagnostics (`T030`, numeric literal rules, error-set checking) are
  preserved.
- Settings are checked statically. There is no runtime API to switch leniency,
  change the profile or enable `isolate` from a value.

The standalone [`examples/leniency.morrow`](../examples/leniency.morrow) shows
a file profile, a strict override and a `fault-tolerant` block. Chapter
[17](17-examples.md) adds three complete runnable programs:

- [17.24](17-examples.md#1724-leniency-profiles) — profiles, scopes and
  conversions;
- [17.25](17-examples.md#1725-dynamic-json-conversions) — dynamic JSON values;
- [17.26](17-examples.md#1726-error-isolation) — `isolate`, retries and
  fallbacks.

## 27.12 Using leniency well

- **Use the narrowest scope that needs it.** A block, statement or single
  function is easier to review and audit than a file or project default.
- **Prefer explicit conversions in core logic and public APIs.** Write
  `as Float` or `Int.parse` where the conversion is part of the algorithm's
  meaning. Let leniency help at edges, legacy code or small scripts.
- **Remember integer division.** `let ratio: Float = a / b` with two `Int`
  values truncates before widening. Convert the operands first when you need a
  fractional result.
- **Use `dynamic` at data boundaries.** Convert JSON once into typed records
  and lists, and handle expected shape errors with `Json.decode<T>` rather
  than relying on a panic.
- **Handle the `Result` from `isolate`.** Match both cases, choose a retry
  limit, and do not treat a failed component as a success. Keep `catch` for
  local fallbacks.
- **Do not use `fault-tolerant` as a substitute for fixing bugs.** It handles
  declared errors only; panics and arithmetic failures still stop the program.
- **Review policy changes in diffs.** Attributes are source-visible on
  purpose. A profile change on a shared function or file changes the checks
  for every reader of that scope.

## 27.13 Implementation status and future work

Implemented and tested in the v0.5 reference toolchain:

- all five profiles and the three independent rule switches;
- project `[syntax]` configuration and `@file:`, item, block and statement
  attributes with lexical inheritance and restoration;
- numeric widening, mixed numeric arithmetic and comparisons, `Char -> Text`,
  `T -> Option<T>` and runtime-checked dynamic `Json` conversions;
- `isolate` error boundaries and the typed `Result` they return;
- diagnostics `T030`, `T031`, `T033`, `T095`, `T096`, `P0016`, `E022`, `E023`
  and `N001`;
- identical behavior in the interpreter, bytecode VM, fused executables and
  WebAssembly build, with end-to-end tests in
  `crates/morrow-cli/tests/leniency.rs`.

Limits that remain in v0.5:

- The native direct C backend refuses all non-strict leniency with `N001`.
- There is no implicit narrowing, no implicit conversion between nominal
  types, no implicit `Option<T> -> T`, and no `None` literal conversion.
- A failed dynamic conversion panics; it does not return a `Result`. Use
  `Json.decode<T>` when the failure belongs in normal control flow.
- Dynamic conversions cover `Json` only. There is no general dynamic value
  type, runtime reflection or dynamic dispatch.
- `isolate` requires an inline parameterless closure that contains a declared
  error. It does not catch panics or errors that were not declared.

Future work, **design-only and not implemented**: native direct backend
support for leniency; a checked, non-panicking dynamic conversion form that
returns `Result`; and any extension of isolation to other boundaries. These are
not part of the current language and are listed here only so the boundary
between today's feature and later design is explicit.

## Related documentation

- [Type system §2.10](02-types.md#210-leniency-profiles-and-conversions) —
  conversion rules `L-1` to `L-6`.
- [Errors §4.10](04-errors.md#410-leniency-and-fault-isolation) — isolation
  rules `E-19` to `E-22`.
- [Syntax §1.3](01-syntax.md#attributes) — attribute forms and `@file:`.
- [Effects and profiles §7](07-effects.md) — build profiles are separate from
  leniency profiles.
- [Practical guide](../docs/leniency.md) and [command reference](../docs/cli.md).
