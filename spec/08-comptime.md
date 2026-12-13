# 08 — Compile-time programming

Status: **normative** for `comptime` and const generics; **design sketch** for
the reflection API and generated tables.

## 8.1 The rule

> **Compile-time code is the normal language, typed, hygienic, sandboxed and
> deterministic. It produces *typed syntax*, never tokens.**

Every existing macro system fails at least one of these:

- **Token macros** (C, Rust `macro_rules!`) destroy tooling: the IDE cannot
  complete inside a macro, errors point at the macro, and refactoring renames
  inside strings. They are powerful and cheap to implement, which is why they
  keep winning. Morrow refuses them and pays for it in expressiveness.
- **Separate macro languages** (C++ templates, Rust proc macros in a foreign
  crate) split the language in two and make debugging a translation exercise.
- **Runtime reflection** (Java, C#) moves the work to startup, breaks
  tree-shaking, and makes behaviour depend on metadata that the compiler cannot
  see.

Morrow's answer has three layers:

| Layer | Runs | Can produce | Cost |
|---|---|---|---|
| **Const evaluation** | compiler, during type checking | values | folded, zero runtime cost |
| **`comptime fn`** | compiler, after type checking | values of any type (including types) | folded or emitted |
| **Derives** | compiler, with typed reflection | items (impls, functions, tables) | emitted code, inspectable |

## 8.2 Constants and const evaluation

```morrow
const HEADER_SIZE: Int = 16
const MAGIC: [u8; 4] = b"MRRW"
const LOOKUP: [u8; 256] = buildTable()     // evaluated at compile time

const LIMIT: Int = if cfg.debug { 100 } else { 1_000_000 }
```

- **K-1.** A `const` initialiser MUST be evaluable by the compiler: only pure
  operations, no capabilities, no allocation beyond a compile-time budget, no
  `unsafe`. Failure is a compile error with the span of the offending call.
- **K-2.** Constants are inlined at use sites. There is no address, no storage,
  and no initialisation order. A `static` has an address and must be immutable
  or synchronised ([01 §1.3](01-syntax.md#constants-and-statics)).
- **K-3.** Constant evaluation uses the same semantics as runtime evaluation:
  the same integer rules, the same overflow checks, the same float behaviour.
  If a helper function is `pure`, it can be called at compile time without
  redeclaration.

`comptime` marks a call that MUST be evaluated at compile time:

```morrow
const SEED: u64 = comptime hash("morrow")
let table = comptime buildPerfectHash(wordList)   // a List, embedded in the binary
```

**K-4.** A `comptime` call whose value cannot be computed (input not known at
compile time, non-`pure` callee, budget exceeded) is an error, never a silent
runtime call.

## 8.3 `comptime fn`

```morrow
comptime fn factorial(n: Int) -> Int =
    if n <= 1 { 1 } else { n * factorial(n - 1) }

comptime fn alignUp(value: Int, alignment: Int) -> Int =
    (value + alignment - 1) / alignment * alignment

fn alignUp(n: Int) -> Int = comptime alignUp(n, 16)     // error: n not known
```

- A `comptime fn` is a normal function that is *also* callable in compile-time
  contexts. It MUST be `pure` ([07 F-5](07-effects.md#73-the-effect-set)): no
  capabilities, no allocation, no suspension, no panic on a path that can be
  taken, no `unsafe`.
- Its body is checked like any other function. Its runtime version, if used at
  runtime, is compiled normally — there is no "only comptime" mode that hides
  errors until a const is evaluated.
- **K-5. Fuel.** Compile-time evaluation has a step budget (default 10 million
  MIR steps per obligation, `--comptime-fuel=N`), a memory budget (256 MiB
  default), and a recursion depth limit. Exceeding any of them is a normal
  compile error naming the recursive call and the budget, not a compiler crash
  or a hang. This is mandatory: a language whose build can hang is a language
  whose CI cannot be trusted.
- **K-6. Determinism.** Compile-time code cannot read the clock, randomness, the
  environment, the filesystem, or the target's identity except through explicit
  `cfg` values. Two builds of the same source on the same target produce the
  same constants, bit for bit ([20 §20.5](12-modules.md#126-reproducible-builds)).
- **K-7. Caching.** The result of a compile-time obligation is cached by a hash
  of the function's MIR, its arguments, the compiler version and the relevant
  `cfg` values. Changing an unrelated file does not re-evaluate a table.

## 8.4 Const generics

```morrow
fn dot<const N: usize>(a: [f32; N], b: [f32; N]) -> f32 {
    var sum = 0.0
    for i in 0..<N { sum += a[i] * b[i] }
    return sum
}

type Matrix<const R: usize, const C: usize> = { data: [f32; R * C] }

let m: Matrix<4, 4> = Matrix.zeros()
let v = dot([1.0, 2.0, 3.0], [4.0, 5.0, 6.0])   // N inferred as 3
```

- Const parameters may be `Int`, `Bool`, `Char`, or `&'static Text`.
- Arithmetic on `Int` const parameters is allowed in type position and
  normalises (`N * 2` and `2 * N` are the same type). Overflow is a compile
  error.
- **K-8.** Two instantiations that normalise to the same const arguments share
  one monomorphisation. This is what keeps `Matrix<4,4>` from exploding code
  size.
- Const generics deliberately stop short of dependent types: there is no way to
  write a type that depends on a *runtime* value, and no way to quantify over
  types of types. See [02 §2.9](02-types.md#29-type-system-cost-budget).

## 8.5 Typed derives

```morrow
@derive(Eq, Hash, Json, Table)
pub type Particle = {
    position: Vec2
    velocity: Vec2
    life: Float = 1.0
}
```

A derive is a compile-time function `derive(Type) -> List<Item>`, written
against a typed reflection API:

```morrow
comptime fn deriveTable(t: Type) -> List<Item> {
    var fields = List.new()
    for f in t.fields() {
        fields.push(Field.new(
            name: f.name,
            type: List.typeOf(f.type),
            default: Expr.defaultOf(f.type),
        ))
    }
    return [Item.newType(
        name: "{t.name}Table",
        generics: [t.selfParam],
        fields: fields,
        attributes: [Attribute.layout(.soa)],
    )]
}
```

- **K-9. Typed.** `Type`, `Field`, `Expr` and `Item` are compiler-provided types
  with a checked API. You cannot construct ill-typed syntax; the derive's output
  is type-checked before insertion, and an error in generated code points at the
  derive call site *and* at the field that produced it.
- **K-10. Hygienic.** Generated identifiers are resolved in the derive's scope,
  not in the user's; `quote` splices user identifiers explicitly. A derive cannot
  capture a local name by accident.
- **K-11. Inspectable.** `morrow expand --derive` prints the generated items with
  spans, and the debugger can step through a derive as compile-time code. A
  derive that is hard to debug is a derive nobody writes.
- **K-12. Bounded.** A derive runs with the same fuel and memory budgets as
  `comptime`, cannot perform I/O, and cannot be loaded from a plugin. Derives
  ship as source in the package that declares them, and are visible in the
  dependency graph like any other code.

There is no `@derive` on a foreign type, and no negative/conditional derive:
`@derive(Eq)` on a type with a non-`Eq` field is an error naming the field, not a
silent "not derived".

## 8.6 Conditional compilation

```morrow
comptime if target.os == .Linux {
    use std.os.linux.{epoll}
} else if target.os == .MacOS {
    use std.os.darwin.{kqueue}
}

comptime if cfg.feature("gpu") {
    include("src/gpu_backend.morrow")
}
```

- **K-13.** Conditional compilation is an ordinary `comptime if` over a
  compiler-provided `target`/`cfg` record. There is no `#ifdef`, no separate
  preprocessor, and no textual inclusion that the parser cannot see.
- `target` exposes only: `os`, `arch`, `pointerWidth`, `endian`, `profile`,
  `debug`, `features`. Nothing else about the host leaks into the build, which is
  what makes cross-compilation and reproducible builds possible.
- The untaken branch MUST still parse and name-resolve (it may not type-check),
  so a typo is caught even on the other platform. `morrow check --target=...`
  checks every branch.

## 8.7 Build-time generation

For code that needs to read a schema, run a parser generator, or query a
database at build time, Morrow uses a **generator**, not a macro:

```toml
[build]
generators = ["tools/gen_protocol.morrow"]
```

- A generator is a normal Morrow program built for the host and run in a
  sandbox: it may read only the declared inputs, write only under `build/`, and
  has no network or clock access unless granted. Its outputs are ordinary
  `.morrow` files, checked like any other source.
- **K-14.** Generated files are inputs to the build, not a hidden step: they are
  listed in `morrow.lock` with a hash, and the build is reproducible
  ([12 §12.6](12-modules.md#126-reproducible-builds)).
- This is the replacement for build scripts and proc macros. It is less
  convenient for tiny transformations (a derive is better) and more honest for
  large ones (a generator is a program you can run, debug and test).

## 8.8 What compile-time programming cannot do

| Not allowed | Why | Workaround |
|---|---|---|
| Generate a token stream / paste syntax | Destroys tooling, spans and error quality | Typed derives, generators |
| Run at compile time with capabilities | Supply-chain and hermeticity risk | Generate data at build time with a sandboxed generator |
| Infinite loops | Build non-termination | Fuel and depth budgets (K-5) |
| Depend on the environment or clock | Reproducibility | Explicit `cfg` inputs |
| Reflect at run time by default | Tree-shaking, size, predictability | `@reflect` opt-in, `Any` |
| Extend the compiler with a plugin | ABI fragmentation, unsoundness | `morrow bindgen`, derives, generators |
| Change the meaning of an existing item | Surprise at a distance | None; this is a hard rule |

## 8.9 Compilation-time budget

Compile-time code is the largest risk to build speed, so it gets explicit
budgets (design targets, not measurements):

| Scenario | Target |
|---|---|
| 100k lines, no `comptime` heavy code, incremental | < 1 s |
| 100k lines, full check | < 8 s |
| A derive over a 100-field struct | < 20 ms |
| Total compile-time evaluation in a large project | < 15% of build time |
| Cold build of the standard library | < 30 s |

When a budget is exceeded, `morrow build --timings` shows the top obligations by
time and fuel, with the source spans that caused them. A build that is slow
because of a derive is a bug report with a profile attached, not a mystery.
