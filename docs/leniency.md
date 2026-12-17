# Configurable leniency

Morrow is strictly typed by default. Configurable leniency lets a project, a
file, a declaration, a block or one statement opt into a documented set of
convenience conversions and, separately, into error isolation. It is a policy
chosen with Morrow's normal `@` attributes and project configuration, not a
second type system or a separate dialect.

Leniency never changes the meaning of arithmetic, removes runtime safety
checks, hides a failed operation, or makes an unsafe operation safe. A program
that does not ask for leniency behaves exactly as it did before this feature.
The `Number` type interoperates with `Int` and `Float` in every profile,
including `strict`; that rule is part of the type system, not a leniency
setting. See [types-and-classes.md](types-and-classes.md).

## Profiles at a glance

| Profile | Implicit casts | Dynamic JSON conversions | Recoverable errors |
|---|---|---|---|
| `strict` (default) | none | off | explicit only |
| `slight` | `Int -> Float` widening and mixed `Int`/`Float` arithmetic | off | explicit only |
| `lenient` | `slight` plus `Char -> Text` and `T -> Option<T>` | off | explicit only |
| `dynamic` | `lenient` plus runtime-checked `Json` conversions | on | explicit only |
| `fault-tolerant` | `lenient` casts | off | `isolate` boundaries enabled |

The profiles are cumulative for casts except that `fault-tolerant` does not
turn on dynamic JSON conversions. Error isolation is independent: it can be
enabled under `strict` with `@recoverable_errors("isolated")` or
`recoverable_errors = "isolated"`.

## Attributes and targets

Leniency uses the existing attribute syntax. Attributes are written above the
target and may be stacked; they are applied left to right, so a later
attribute in the same list wins.

```morrow
@leniency("slight")
fn calculate() {
    let ratio: Float = 5 / 2
    print(ratio)
}

@leniency("dynamic")
type LegacyBox = { value: Float = 1 }

type Point = { x: Float, y: Float }

@leniency("slight")
extend Point {
    fn scaled(self: view Point) -> Float = self.x
}

fn main() {
    @leniency("slight")
    let result: Float = 1

    @leniency("lenient") {
        let ch: Text = 'a'
        print(ch)
    }

    print(calculate())
}
```

A file attribute uses the qualified `@file:` form and must appear before every
item in the file:

```morrow
@file:leniency("slight")

fn main() {
    let score: Int = 5
    let max: Int = 2
    let ratio: Float = score / max
    print(ratio)
}
```

Supported targets:

| Target | Syntax | Applies to |
|---|---|---|
| Project | `[syntax]` and `[syntax.rules]` in `morrow.toml` | The base configuration for every file in the project |
| File | `@file:leniency("...")` and rule attributes before the first item | The default for the whole file |
| Function | `@leniency("...") fn ...` | The signature checking, parameter defaults, body and return conversions |
| OOP declaration | Attributes on `type` (record/product) and `enum`, and on an `extend` block or method | Struct field defaults, and every method body of an `extend` block |
| Block | `@leniency("...") { ... }` | The statements and tail expression of that block |
| Statement | `@leniency("...")` before one statement | That statement only; an attributed expression is a statement, not the tail of its block |
| Constant | Attributes on `const` | Its initialiser |

`@file:` attributes are only valid at the top of a file. A misplaced file
attribute or another qualifier is a parse error (`P0016`). Invalid profiles or
arguments are `T095`; a qualified attribute in a non-file position is `T096`.
Leniency attributes on targets that have no leniency effect (for example an
`enum` with no field defaults) are accepted and validated, but do not change
unrelated declarations.

The leniency attribute family is:

- `@leniency("strict" | "slight" | "lenient" | "dynamic" | "fault-tolerant")`
- `@implicit_casts(true | false)`
- `@dynamic_values(true | false)`
- `@recoverable_errors("explicit" | "isolated")`

`@leniency` resets earlier rule overrides to that profile's defaults. For
example, `@dynamic_values(true)` followed by `@leniency("strict")` leaves
dynamic values off.

## Precedence and nested scopes

Configuration is resolved in this order, from least to most specific:

1. Built-in default: `strict`.
2. Project `[syntax]` and `[syntax.rules]` in the nearest `morrow.toml`.
3. File attributes, in source order.
4. Attributes on an item, function, method, struct or extend declaration, in
   source order (a function's own attributes override the file default).
5. Attributes on a block, in source order.
6. Attributes on a statement, in source order.

Each scope copies the current effective configuration when entered. More
specific attributes update the copy, and leaving the scope restores the saved
configuration. This applies to nested blocks and to statements inside them:

```morrow
fn main() {
    @leniency("lenient") {
        let ok: Text = 'a'
        @leniency("strict") {
            // Strict here: `let bad: Text = 'b'` would be T030.
            let n: Int = 1
        }
        let stillLenient: Text = 'c'
    }
    // Strict again here: `let bad: Text = 'd'` would be T030.
}
```

A declaration checked while an attributed block is active inherits that
block's configuration; a leniency attribute on the declaration itself is more
specific and overrides it for that declaration. A function or method attribute
also establishes the configuration for its body, so a block inside the body
starts from the function's effective configuration rather than the file's.

## Project configuration

```toml
[syntax]
leniency = "slight"

[syntax.rules]
implicit_casts = true
dynamic_values = false
recoverable_errors = "explicit"
```

`[syntax]` accepts only `leniency` and `rules`. Unknown keys, unknown profiles
and malformed rule values are rejected when the manifest is loaded. Rule keys
are independent switches:

- `implicit_casts` (Boolean). Defaults to the profile's setting. `false`
  disables every implicit value conversion, including the extended conversions
  of `lenient`. `true` permits the current profile's conversions; under
  `strict` that means only `Int -> Float` widening and mixed numeric
  arithmetic, because extended casts are gated by the profile.
- `dynamic_values` (Boolean). Defaults to `true` only for `dynamic`. Enables
  runtime-checked conversions between `Json` and supported static types.
- `recoverable_errors` (`"explicit"` or `"isolated"`). Defaults to `"isolated"`
  only for `fault-tolerant`. `"isolated"` enables `isolate` boundaries at any
  profile.

Every rule is optional. A file attribute overrides the project setting for that
file and its nested scopes. The CLI loads `[syntax]` for `morrow run`, `check`,
`test`, `build`, `doc` and package builds. A single source file outside a
project uses the built-in `strict` default.

## Type conversions

### Numeric widening and mixed arithmetic (`slight` and above)

Implicit numeric conversion is widening only:

- `Int` becomes `Float` where a `Float` is expected: `let x: Float = 1`.
- In a mixed `+`, `-`, `*`, `/`, `%` or comparison such as `1 + 2.5`, the
  `Int` operand is converted to `Float` before the operation.

There is no implicit conversion from `Float` to `Int`, no conversion between
fixed-width integer types, and no implicit conversion from `Bool` to `Int`.
Narrowing is never implicit. An explicit conversion uses `as` (for example
`value as Float` or `value as Int`) or an explicit parse such as `Int.parse`.
An implicit profile conversion never truncates a value or changes an explicit
cast into a checked one; explicit casts keep their existing language rules.

### Integer division is not changed by leniency

`/` semantics depend on the operand types, not on the expected result type:

- `score / max` where both operands are `Int` is **always integer division**,
  including under `dynamic` and `fault-tolerant`. Truncation happens first.
- `let ratio: Float = score / max` therefore converts the integer division
  result to `Float` after division. With `score = 5` and `max = 2`, `ratio` is
  `2.0`, not `2.5`.
- If either operand is already `Float`, `slight` converts the other operand to
  `Float` before the operation: `5 / 2.0` is `2.5`. Operator precedence still
  applies, so `5 / 2 + 0.5` is `2.0 + 0.5 = 2.5`, while `5 / 2.0 + 0.5` is
  `2.5 + 0.5 = 3.0`.
- To get fractional division from two integers, write a `Float` operand or
  convert explicitly before dividing, for example
  `(score as Float) / (max as Float)` or by storing the divisor as `Float` at
  its source.

Integer overflow and integer division by zero still panic in every profile,
including when the result of the expression is later widened to `Float`.
`1 / 0` is an integer division-by-zero panic, not floating-point infinity.

### Extended safe casts (`lenient` and above)

- `Char -> Text`: `let s: Text = 'a'` produces the one-character text `"a"`.
- `T -> Option<T>`: `let o: Option<Int> = 3` produces `.Some(3)`. An existing
  `Option<T>` is left unchanged. This does not add `None` coercion; `None`
  must still be written explicitly or produced by an operation.

These conversions are deterministic, total and lossless. They do not apply to
`Option<Option<T>>`, which remains rejected as unrepresentable (`T033`).

### Dynamic JSON conversions (`dynamic`, or `dynamic_values = true`)

When dynamic values are on, a boundary with declared type `Json` accepts
JSON-encodable values, and a boundary with a supported static target accepts a
`Json` value:

- Encoding to `Json` covers `Unit`, `Int`, `Float`, `Bool`, `Char`, `Text`,
  `Json`, named products and records, tuples, arrays, lists, maps with
  JSON-compatible keys, `Option` and `Result`.
- Decoding from `Json` supports `Int`, `Float`, `Bool`, `Text`, `Json`, named
  products and records, `Option<T>`, `List<T>` and `Map<Text, V>` where the
  element and field types are supported. Decoding checks the runtime shape and
  types; a missing or wrong-typed value is not coerced.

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

If a dynamic conversion cannot be performed, execution stops with a panic
(`dynamic conversion failed...`) and exit status 101. It never produces a
default value or treats a failed conversion as successful. Dynamic values do
not add runtime method lookup, unknown-field access, implicit `Float -> Int`
narrowing, or dynamic dispatch; `Json` remains the only dynamic type, and
explicit `Json.decode<T>` remains the checked API that returns
`Result<T, JsonError>`.

## Fault tolerance and error isolation

Fault tolerance changes where a *recoverable declared error* can be handled; it
does not change what an error or a panic is. The `isolate` builtin is available
only when the effective policy is `isolated`:

```morrow
enum LoadError { Missing(name: Text) }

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

Rules:

- `isolate(|| expr)` takes a closure with no parameters. The closure must
  contain at least one declared error (a `throws` call, `throw`, or `?` that
  propagates one); a closure that cannot fail is `T030`.
- The result is `Result<T, ErrorSet>`, where `T` is the closure's result type
  and `ErrorSet` is the declared error set found in the closure.
- A raised recoverable error inside the closure becomes `.Err(error)`. The
  failure is reported explicitly in the returned value; it is never treated as
  `.Ok`.
- `isolate` catches only declared error signals. Panics, failed assertions,
  bounds failures, arithmetic panics, capacity limits, cancellation and process
  failures pass straight through and are never converted to `.Err`.
- Outside `isolate`, a throwing call must still be in the caller's `throws`
  set or handled with `catch` (`E022`). Calling `isolate` when the policy is
  explicit is `E023`.
- The caller handles the returned `Result` with `match`, `isOk`/`isErr`, or
  `unwrapOr` for a deliberate fallback. For retries, put the isolated call in
  a loop and stop on `.Ok` or a chosen policy limit. For a fallback around a
  single call, existing `catch` and `??` remain the direct forms.

`fault-tolerant` is therefore not "exceptions enabled". It is an explicit
boundary that turns a declared failure into a value so unrelated work can
continue, while unrecoverable failures remain fatal.

## Guarantees leniency cannot disable

No profile changes any of these:

- Memory safety and the requirement that unsafe access stay inside `unsafe`.
- Checked integer overflow and integer division by zero.
- List, string, map and array bounds checks.
- Ownership, view and mutability rules; `view T` still rejects writes (`M020`).
- Capability-based authority and the requirement to declare capabilities.
- Error-set checking for `throws` and `?` outside an isolation boundary.
- Panics stay distinguishable from recoverable errors and are never caught by
  `isolate` or `catch`.
- Narrowing conversions stay rejected; a failed dynamic conversion stops
  execution with a diagnostic instead of inventing a value.

Leniency also does not remove the implementation's safety limits (step count,
call depth, collection size) or enable FFI, unsafe constructs or unchecked
indexing.

## Practical comparison

Strict code states each conversion at a typed boundary:

```morrow
@leniency("strict")
fn average(total: Int, count: Int) -> Float {
    let asFloat: Float = total as Float
    let divisor: Float = count as Float
    return asFloat / divisor
}
```

The same calculation with `slight`, keeping the integer-division trap visible:

```morrow
@leniency("slight")
fn ratio(score: Int, max: Int) -> Float {
    let integerRatio: Float = score / max
    print("integer part: {integerRatio}")
    return (score as Float) / (max as Float)
}
```

And a file can opt in at the top while individual functions stay strict:

```morrow
@file:leniency("slight")

@leniency("strict")
fn exact(value: Float) -> Float {
    return value + 1.0
}

fn convenient(score: Int, max: Int) -> Float {
    return score / max
}
```

## Execution models and compatibility

- The interpreter, bytecode VM, fused executables and WebAssembly build all
  use the same checker and conversion map and produce the same behavior.
- The native direct C backend does **not** implement leniency. It refuses a
  program whose effective project configuration or any attribute asks for a
  non-strict setting with `N001`, writes no executable, and suggests
  `morrow run`, `morrow build --fused` or `morrow build --bytecode`. Strict
  programs keep using the native backend unchanged.
- Existing programs and examples need no changes: the built-in default is
  `strict`, and all existing strict diagnostics (`T030`, numeric literal rules,
  error-set checking) are preserved.
- Add leniency at the narrowest scope that needs it. Prefer a block, statement
  or single function over a file or project so the rest of the code keeps
  strict checking. Attributes are source-visible and reviewable in diffs.
- `fault-tolerant` and `recoverable_errors = "isolated"` do not imply each
  other with any cast settings; enable only the axis you need.

## Related documentation

- [Language specification: configurable leniency in depth](../spec/27-leniency.md)
- [Language specification: syntax and attributes](../spec/01-syntax.md)
- [Language specification: types and conversions](../spec/02-types.md)
- [Language specification: errors and isolation](../spec/04-errors.md)
- [Effects, capabilities and profiles](../spec/07-effects.md)
- [Command reference](cli.md)
- [Package names and official shorthand](packages.md)
