# 02 — Type system

Status: **normative** except where marked unresolved. Rule identifiers (`T-1`,
`T-2`, …) are referenced from later chapters and from compiler tests.

The redesigned type system is normative here: anonymous records are structural,
`type` stays nominal, `T?` is `Option<T>`, and `Json` is a predeclared dynamic
type. [SYNTAX-REDESIGN.md](../SYNTAX-REDESIGN.md) gives the rationale;
[IMPLEMENTATION_STATUS.md](../IMPLEMENTATION_STATUS.md) says which rules the
reference compiler enforces today.

The reference checker implements structural records with exact-field conversion,
`Option`, `Result`, built-in generic collections, views as parameter modes, and
function values whose type carries a `throws` error set. Trait objects, user
generics, const generics, regions and refinements remain design-only below and
are marked where they appear. A call to a function declared `throws E` has the
ordinary return type `T`; failure is a propagated signal, not a `Result` value.
`Result<T, E>` is a separate explicit value type, so a function can choose to
return either convention.

## 2.1 What the type system is for

A type system earns its complexity in three currencies: it must **prevent
errors**, it must **explain itself**, and it must **compile quickly**. Morrow
sets a hard budget for each:

| Budget | Limit | Why |
|---|---|---|
| Inference time | Linear in program size for a single function; no whole-program inference | Editors must type-check a file in milliseconds |
| Error comprehension | Every type error fits in 20 lines with one primary cause | A type system nobody can debug is a type system nobody uses |
| Annotation load | Zero type annotations in the body of a function; parameters annotated; return types optional | The beginner writes `fn area(r: Float) -> Float` and nothing else |
| Feature count | No feature that cannot be explained in one paragraph | Complexity is a cost paid by every user forever |

**T-0 (principle).** A feature is admitted only if a real program in
[17](17-examples.md) needs it and no combination of simpler features covers it.

## 2.2 The type universe

```text
Type ::= Int | UInt | i8..i128 | u8..u128 | isize | usize
              | Float | f32 | f64 | Number
              | Bool | Char | Text | Unit | Json | Never
       | [T; N] | T[N]               fixed array
       | T[]                         dynamic array, same as List<T>
       | List<T> | Map<K, V> | Set<T> | Queue<T> | Stack<T> | Deque<T>
                                      generic collections
       | {K: V}                     map type, same as Map<K, V>
       | { f: T, g: U }              anonymous structural record
       | (T, U, ...)                 tuple
       | view T | mut T              views
       | fn(T, ...) -> U [throws E] [pure]   function value
       | dyn Trait (+ Auto)*         dynamic trait value
       | TypeName<Args>              nominal type
       | 'r                          region label (kind: Region)
       | N                           const value (kind: Int or Bool)
```

Primitive representations are fixed by the specification:

| Type | Representation | Notes |
|---|---|---|
| `Bool` | 1 byte, only `0` or `1` | `transmute` of other bytes is UB |
| `Int` | `i64` on **every** target | Predictability over native width; `isize` is pointer width |
| `UInt` | `u64` on every target | |
| `iN`/`uN` | two's complement, exact width | Overflow is *checked*, see [04 §4.6](04-errors.md#45-panic-bugs-not-failures) |
| `Float` | IEEE-754 binary64 | `f32` binary32; `Float16` in the GPU and SIMD modules |
| `Number` | tagged runtime value: `Int` (i64) or `Float` (binary64) | Not a synonym for `Double`; interoperation does not depend on leniency |
| `Char` | 32-bit Unicode scalar value | Cannot hold a surrogate |
| `Text` | `{ ptr: Ptr<u8>, len: usize, cap: usize }` (COW is the target; the interpreter copies) | UTF-8, immutable API |
| `Unit` | zero size | The type of `()` and of statements |
| `Never` | zero size, uninhabited | Type of `return`, `throw`, `break`, `panic()` |

`Int` being 64-bit on 32-bit targets is a deliberate trade: it removes a class of
"works on my laptop" overflow bugs and makes integer literals stable across
targets. The cost is 8 bytes per `Int` on 32-bit embedded targets; such code uses
`isize`/`i32` explicitly, and the `int-on-32bit` lint suggests it when the target
is 32-bit.

## 2.3 Composition

### Products and sums

```morrow
type Point = { x: Float, y: Float }
enum Shape { Circle(radius: Float), Rect { width: Float, height: Float } }
```

Products are nominal and have value semantics. Sums are nominal, and the
compiler guarantees an exhaustive match (`T-1`). A sum with one variant is the
idiom for a newtype with a private constructor.

A record literal with no declared type has an **anonymous structural record
type**: `{ x: 1, y: 2 }` has type `{ x: Int, y: Int }`. Field shorthand is part
of the literal: `{ name, age: 36 }` is `{ name: name, age: 36 }`. Quoted and bare
keys are the same field. The value has no name, no nominal identity and no
implicit conversion to a nominal type. It converts only at a typed boundary
(binding, argument, return, field) and only when the field sets and field types
match exactly; the result is a value of the declared type, not a cast. A
structural value can use an `extend` method when the method's receiver type has
exactly the same fields. Nominal types keep their identity: `type Point = { x:
Float, y: Float }` and `type Vec2 = { x: Float, y: Float }` are different types
even though both accept the same literal.

A record type is only written as the body of `type Name = { ... }`. Inline
record types in signatures (`fn f() -> { x: Int }`) are not v0.3 syntax. Braces
in a signature are a map type, not a record type.

Both forms use braces, so the parser disambiguates after `type Name =` without
consulting capitalisation. A braced body is a record when the first entry's
name is not a known type name. It is the concise map type when the first entry
begins with a known type name: a built-in type, or a type, class, enum or alias
declared in the file. Thus `type Counter = { value: Int }` is a record,
`type Pair = { Name: Int, Count: Int }` is also a record, and
`type Index = {Text: Int[]}` is a map alias. `alias Name = {K: V}` is always a
map type. `{K: V}` in any other type position is always `Map<K, V>` and never a
record. See `DECISIONS.md` D26 and `docs/types-and-classes.md`.

### Number and numeric interoperability

`Number` is a first-class built-in numeric type. Its run-time value is either
an `Int` or a `Float`; an integer is never forced into binary64 by storing it
as a `Number`.

- `Int`, `Float` and `Double` convert to `Number` implicitly in every leniency
  profile, including `strict`. A `Number` narrows to `Int` or `Float` only by
  an explicit `as` cast.
- `Number` is a valid element, field, parameter, return and type-argument
  type. `List<Number>`, `Number[]`, `Number[N]`, `{Text: Number}`, `Number?`
  and `Result<Number, E>` accept `Int` and `Float` elements. Generic type
  arguments remain invariant: `List<Int>` is not a `List<Number>`.
- Arithmetic with two `Int` operands yields `Int` and keeps integer division
  and remainder. Two `Float` operands yield `Float`. When either operand is a
  float and the pair is accepted through a `Number` annotation, the `Int`
  operand is converted to binary64 and the result is `Float`. A `Number`
  operation whose runtime operands are both `Int` yields an `Int`; otherwise
  it promotes to binary64 and yields a `Float`.
- `Int` to binary64 conversion can lose precision above 2^53. Mixed and
  `Number` comparisons compare as binary64 when either side is a float.
  Integer division by zero and signed overflow still panic; floating-point
  arithmetic follows IEEE-754.
- `as Int` truncates a float-backed `Number` toward zero and keeps an
  integer-backed one. `as Float` or `as Double` converts an integer-backed
  value to binary64. `as Number` is the identity on `Int` or `Float`.
- `[1, 2.5]` with no expected type infers `List<Number>`; a typed numeric
  collection accepts both representations. Printed and encoded JSON numbers
  keep their underlying representation.
- The interpreter, bytecode VM, fused executables and WebAssembly use the same
  evaluator and agree. The native direct backend does not implement `Number`
  and refuses such a program with `N001`.

### Type aliases

`alias Name = Type` and `type Name = Type` both declare a transparent alias.
An alias is identical to its target type for checking, construction, pattern
matching, printing and layout; it creates no nominal type. Aliases may name
primitives, records, enums, distinct types, arrays, maps, optionals, tuples,
function types, generic instances and other aliases.

Alias chains resolve on demand in any declaration order. A circular chain
reports `T015` and prints the cycle. `Decimal` is reserved as a diagnostic
name: using it as a built-in type reports `T017` because Morrow has no decimal
arithmetic. Built-in aliases are `String` = `Text`, `Integer` = `Int`,
`Boolean` = `Bool` and `Double` = `Float`. A user may still declare
`alias Decimal = Double`, which means binary64.

### Arrays, slices, tuples

- `[T; N]` is inline storage, fixed length, `N` a const expression. `T[N]` is
  the same type with a suffix. Arrays are `Copy` when `T` is. The reference
  parser accepts a non-negative integer literal for `N`.
- `T[]` is the concise spelling of `List<T>`, the growable array. `List<T>`
  remains valid. Suffixes bind left to right: `Int?[]` is
  `List<Option<Int>>`, and `Int[]?` is `Option<List<Int>>`.
- `{K: V}` in type position is the concise spelling of `Map<K, V>`. The key and
  value can be any type. This is a map type: it has no fields, and a lookup
  returns `Option<V>`. It is not an anonymous record.
- Views of collections are written `view List<T>`; slices and range views are
  design-only.
- Tuples are structural, up to 12 elements, and are for local plumbing only. A
  tuple in a public API is a lint (`public-tuple`): name the fields instead.

### Option and `T?`

`T?` is exactly `Option<T>`, the built-in sum type `Some(T) | None`.
`Option<Option<T>>` is rejected with an error rather than silently collapsing
two different absences. `??` supplies a default and is right-associative;
`match` handles both variants when the two cases differ. `?` on `Option` is not
implemented in 0.3 (T050); use `??` or `match`.

`Result<T, E>` is a built-in enum, not the type of a `throws` call. `?` unwraps
an explicit `Result` and checks `E` against the caller's error set; `catch`
handles an `Err` value and a raised error alike.

### Views

`view T` is a read view; `mut T` is a write view. Both are [03](03-memory.md)'s
subject. In the type system they matter because:

- `view T` is `Copy` and **covariant** in `T`.
- `mut T` is affine (not `Copy`) and **invariant** in `T`.
- In the reference compiler a view is a parameter mode: `view T` forbids writes
  through the parameter, `mut T` allows them and writes back to the caller. Full
  region and lifetime checking is design-only (`03`), not implemented.
- A view of a view is not a type; the compiler treats it as the same view
  (`T-2`). This removes a whole family of confusing signatures.

### Function types

```morrow
fn(Int, Int) -> Int                      // function pointer, no captures
fn(Text) -> Config throws IOError        // a function that can fail
fn(Int) -> Int pure                      // pure variant
dyn Fn(Int) -> Int                       // boxed closure, one indirect call
dyn Fn(Int) -> Int + Shareable           // boxed closure that may cross threads
```

- `fn` types are `Copy` and never null; use `Option<fn(..)>` for an absent
  callback.
- **Design-only closure coercions.** A capture-free closure coerces to `fn`. A
  capturing closure coerces to `dyn Fn` by allocation, or is passed generically
  (`F: Fn(Int) -> Int`) with no allocation and static dispatch. The reference
  checker does not implement these coercions.
- **Failure is part of the function type.** `fn(..) -> T throws E` is a function
  value that may fail with `E`; a function declared `throws E` has that type. A
  call yields `T`; failure propagates as a signal. The error set is part of type
  identity, and a function with fewer errors is usable where a wider set is
  expected (`S-11`). Parameters and results stay invariant in 0.3. Passing a
  throwing function where a non-throwing one is expected is an error. A closure
  currently has the empty error set; a `throw` in its body is checked against the
  enclosing function, not against a closure type.
- There is **no** automatic `Into`/`From` conversion of errors in 0.3. Widen at
  the call site by declaring the same or a wider `throws` set, or handle the
  error with `catch`. Designs that mention a wrapping conversion are future work.
- Closure-to-`fn` coercion, `dyn Fn`, generic function parameters and `pure`
  function types are design-only; the checker accepts explicit function types
  and function values but does not implement the closure coercions.
- Effects on function types: only `throws E` and `pure` may be written. All
  other effects are inferred and unified at the call site; see
  [07 §7.4](07-effects.md#74-inference-and-its-limits) for the limitation this
  creates and why it is acceptable in this version.

### Traits and dynamic dispatch

```morrow
trait Draw { fn draw(self: view Self, canvas: mut Canvas) }
let shapes: List<dyn Draw> = ...
```

A bare trait name in type position is an **error** (`T-3`), with a fix-it
offering `dyn Draw` (indirect call, one pointer pair) or a generic parameter
`<T: Draw>` (static, monomorphised). This is the only place where Morrow
deliberately makes the programmer type one extra keyword: the cost of dispatch
should be visible in the type, and beginners learn the difference from the error
message rather than from a performance talk.

`dyn Trait` is a fat pointer `(data, vtable)`, 16 bytes on 64-bit targets. It is
`Copy` if the trait declares `Copy` as a supertrait; otherwise it is affine.

Object safety (`T-4`): a trait is object-safe unless it has generic methods, a
method returning `Self` by value, a method with `self: Self` receiver, or an
associated constant used in a signature. Non-object-safe traits are still usable
as bounds. The diagnostic names the method that blocks object safety.

### `Json` and dynamic data

`Json` is the one dynamic type. It holds a JSON value exactly: object, array,
string, number, Boolean or null. It exists so JSON can be read and written
without turning the whole language dynamic.

```morrow
let data = Json.parse(text)?
let name = data.text("name") ?? "unknown"
print(data.has("name"))
let user = Json.decode<User>(text)?      // typed at the boundary
```

- Indexing a `Json` returns `Option<Json>`: a missing key is `.None`, and an
  explicit JSON null is `.Some(Json.Null)`. That distinction is the whole point.
- `text(key)`, `int(key)`, `float(key)`, `bool(key)`, `array(key)` and
  `object(key)` return `Option<T>` and never throw on a wrong type.
- Numbers are stored as their source lexeme, so a round trip does not round.
  Convert explicitly with `asInt()` / `asFloat()` when arithmetic is needed.
- **Static code cannot silently degrade.** Under the default `strict` profile,
  passing `Json` where `Int` is expected is a compile error. The opt-in
  `dynamic` profile allows runtime-checked conversions described in §2.10 and
  panics on a shape mismatch; `Json.decode<T>` remains the checked boundary
  that returns `Result<T, JsonError>`.

`Json` requires allocation on the heap in every profile that offers it. There is
no public `Value` type; `Json` is the only name for dynamic data.

## 2.4 Inference

**T-6.** Inference is *local and bidirectional*. Each function body is checked
with its declared parameter types; expression types flow inward (expected type)
and outward (synthesised type). There is no Hindley–Milner generalisation across
function boundaries and no global constraint solving.

What this buys: a type error is always localised to one expression, inference
never diverges, and separate compilation is exact. What it costs: a generic
function's parameters must be inferable from the arguments or stated explicitly.
When they are not, the error is `cannot infer T` with the candidates and a
fix-it that adds the turbofish-free annotation (`let xs: List<Int> = List.new()`).

Rules:

- **T-7.** Parameter types are mandatory; return types are optional (inferred,
  but a public function without one gets the `missing-return-type` lint).
- **T-8.** A recursive function without a return type is an error: inference has
  no base case. The fix-it writes the type from the first `return`.
- **T-9.** Integer literals are polymorphic until constrained; float literals
  default to `Float`; unconstrained integer literals default to `Int`. Defaults
  apply only at the end of checking a statement, so `let x = 1` is `Int` but
  `let x: u8 = 1` is `u8`.
- **T-10.** Closures infer from the expected function type. A closure with no
  expected type must annotate its parameters.
- **T-11.** No implicit numeric conversion in either direction under the default
  `strict` profile, and no implicit conversion between `Text` and `view Text`
  in a *generic* position (views are inserted only at direct call boundaries).
  The opt-in leniency profiles add only the widening and convenience
  conversions listed in §2.10; narrowing is never implicit. Both rules exist
  to keep inference and error messages tractable.
- **T-12.** An interface file records every inferred type, so downstream
  compilation never re-infers an upstream body.

The inference algorithm (implementers' summary): bidirectional checking with
unification variables local to a body, deferred defaults per statement,
expected-type propagation into literals, closures, `match` arms and `if`
branches, and a final "unify or report" pass per statement. Expected types
propagate through blocks; the type of a block is the type of its tail expression
(or `Unit`).

## 2.5 Generics

```morrow
fn largest<T: Ord>(items: view List<T>) -> Option<view T> { ... }

type Cache<K: Hash + Eq, V> = { entries: Map<K, V>, capacity: usize }

fn dot<const N: usize>(a: [f32; N], b: [f32; N]) -> f32 { ... }

fn firstWord<'r>(text: view Text@'r) -> Option<view Text@'r> { ... }
```

Three parameter kinds are designed: type (`T`), const (`const N: usize`), region
(`'r`). Type parameters on functions and `extend` methods are implemented
without bounds: calls infer type arguments from non-closure arguments,
closures, variadic arguments and spreads, and the expected return type;
explicit calls use `f<Int>(x)` or `obj.m<Text>(x)`. Generic function values
report `T092`. User generic types, generic aliases and generic classes remain
parsed and rejected with `T090`; only `List`, `Map`, `Set`, `Queue`, `Stack`,
`Deque`, `Option` and `Result` are generic types. Traits, bounds, const
generics, regions and the rules described as design-only below are not
implemented.

- **T-13. Monomorphisation (execute in the shared runtime).** The reference
  checker substitutes type parameters for checking; the interpreter, bytecode
  VM, fused executables and WebAssembly share one polymorphic runtime
  evaluator, so generic functions and methods work without separate machine
  code. The direct native C backend refuses generic definitions and calls with
  `N001`. Compile-time monomorphisation in a separate native backend remains
  design-only.
- **T-14. Bounds are checked at the definition**, not at instantiation. A generic
  body may use only what its bounds promise. This is what keeps error messages
  local and monomorphisation cheap.
- **T-15. No higher-kinded types.** Abstraction over containers is expressed with
  associated types (`trait Iterator { type Item }`) or with concrete types. The
  limitation is real: a `Functor`-style trait cannot be written. It is listed in
  [22](22-limitations.md#224-no-higher-kinded-types).
- **T-16. No variance annotations.** User generic types are invariant in their
  parameters. Covariance is available where it is sound without annotation:
  read views (`view T`), `dyn Trait` upcasting to a supertrait, and tuples of
  covariant components. Invariance avoids the variance-annotation puzzle and the
  unsoundness of inferred variance across separate compilation.
- **T-17. Coherence.** A conformance is legal only if the type or the trait is
  local to the package, and only in the module that defines either. Two
  conformances for the same (type, trait) pair are a duplicate-definition error.
- **T-18. Specialisation** of a blanket conformance is permitted only for
  `@specialize`-marked implementations, which must be provably disjoint by a
  simple "more specific type" check (no overlap search). Default method
  specialisation is not supported in v1. This keeps coherence and compilation
  time predictable; the cost is that some library designs need `dyn`.

Const generics are restricted to `Int`, `Bool`, `Char`, and `&'static Text`
values, with arithmetic on `Int` const parameters allowed in array lengths and
type equality. That is enough for fixed buffers, SIMD widths, matrices and unit
vectors, and not enough to be a dependently typed language.

## 2.6 Subtyping

Morrow's subtyping is intentionally small:

| Rule | Statement |
|---|---|
| `S-1` | `T <: T` (reflexive) and transitive |
| `S-2` | `view T <: view U` if `T <: U` (covariant read view) |
| `S-3` | `mut T <: mut U` never, unless `T = U` (invariant write view) |
| `S-4` | `dyn Sub <: dyn Super` for trait supertraits |
| `S-5` | `fn(A) -> B <: fn(A') -> B'` when `A' <: A` and `B <: B'` (contravariant in arguments). Function pointers are not subtyped in practice; this rule exists for trait upcasting |
| `S-6` | `Never <: T` for every `T` |
| `S-7` | No numeric, collection, `Text` or `Json` subtyping; no implicit `T -> dyn Trait` coercion except at an explicit ascription or argument position with expected type `dyn Trait`. Opt-in leniency conversions (§2.10) are explicit policy conversions, not subtyping |
| `S-8` | (Design-only.) `[T; N]` would convert to `List<T>` where a list is expected, by copying. 0.3 implements no implicit array-to-list conversion; annotate the literal as a list or copy explicitly. No array-to-slice view exists. |
| `S-9` | A view of a view is the same view; field access works through a view (no user code, no `Deref` trait) |
| `S-10` | An anonymous record converts to a declared product type at a typed boundary when the field sets and types match exactly; the conversion is not a subtype relation. Implemented. |
| `S-11` | `fn(A) -> B throws E1 <: fn(A) -> B throws E2` when `E1 ⊆ E2` (a function that fails with fewer errors is usable where more are allowed). In 0.3 this is checked for function values with equal parameter and result types; general `S-5` variance is design-only. |

Values otherwise coerce by **view insertion only**: at a call, `T` becomes `view T`
or `mut T` when the parameter asks for it. The exact-shape record conversion of
`S-10` is the other implicit step, and it happens only at a typed boundary, never
between two nominal types. With the opt-in leniency profiles of §2.10, the
checker additionally records one of the listed widening or checked `Json`
conversions at the expression span where it applies; these are never subtype
relations and never convert between two nominal types.

## 2.7 Numeric and text details that prevent real bugs

- **Checked arithmetic.** `+ - * /` on integers panic on overflow in every
  profile except when built with `--overflow=wrap`; `.wrappingAdd`,
  `.saturatingAdd`, `.checkedAdd` make intent explicit. See
  [04 §4.6](04-errors.md#45-panic-bugs-not-failures) for the cost discussion.
- **Division by zero** panics for integers, produces IEEE inf/NaN for floats,
  always. There is no profile where `1/0` silently traps in hardware.
- **No implicit numeric conversion in `strict`**, including literal adaptation:
  an `Int` literal stays `Int` where a `Float` is expected. Use an explicit
  `as` cast or a `Float` literal. The opt-in leniency profiles add only
  `Int -> Float` widening and mixed `Int`/`Float` arithmetic as specified in
  §2.10; they never add implicit narrowing. Explicit casts keep their own
  rules; lossy-cast lints are design-only.
- **`Text` is not indexable by integer.** `text[0]` is an error: it suggests
  `text.chars().next()` or a `for` loop over `text.chars()`. This prevents the
  classic UTF-8 slicing panic class.
- **`Map` iteration order is unspecified.** To get determinism, use
  `SortedMap` or `--deterministic` (which makes `Map` insertion-ordered and
  reproducible; [06 §6.7](06-concurrency.md#67-determinism)).
- **Units of measurement** are a library type, not a special form:
  `Quantity<T, Dim>` with a const-generic dimension vector in `std.units`.
  `100.0 * km / h` has type `Quantity<Float, Dim(l: 1, t: -1)>`. Ordinary
  operators do the dimensional checking; no unit literal syntax exists, and
  therefore no parser ambiguity.

## 2.8 Contracts and refinements

Morrow designs **checked refinements**, not dependent types. Function contracts
are implemented as runtime checks at the call boundary; `distinct` refinements
and static verification are design-only:

```morrow
type Port = distinct Int requires 1..=65535

fn withdraw(self: mut Account, amount: Money) -> Money
    requires amount <= self.balance
    ensures result == self.balance
{
    self.balance -= amount
    return self.balance
}
```

- `requires`/`ensures` run at the function boundary in the interpreter: a false
  `requires` or `ensures` is a panic. `morrow verify` and static discharge are
  design-only. The `distinct ... requires` syntax above is not parsed in 0.3.
- A `distinct` type with `requires` is a **refinement**: construction outside the
  defining module is impossible, and the condition MUST hold at every
  constructor and every `mut` view boundary where the field could be changed.
- Static discharge is limited to constant folding, interval analysis and linear
  arithmetic; everything else becomes a retained runtime check. There is no SMT
  solver in v1 (see [07 §7.7](07-effects.md#77-verification) for the intended
  budget). A `verify` report marks each obligation **proved**, **checked at
  runtime**, or **assumed**.
- **Why not dependent types:** indexed types that mention arbitrary values make
  inference undecidable in practice, error messages incomprehensible, and
  compilation unpredictable. The 90% use case — non-empty strings, valid ports,
  sorted sequences, bounded indices — is covered by refinements plus smart
  constructors. The remaining 10% is covered by tests and `unsafe` proofs.

## 2.9 Type-system cost budget

| Feature | Compile-time cost | Error-message cost | Verdict |
|---|---|---|---|
| Local bidirectional inference | Low | Low | **In** |
| HM generalisation | Low | Medium | **Out** (surprising polymorphism) |
| Monomorphisation | Medium (code size) | Low | **In**, with size opt-out |
| Associated types | Low | Medium | **In** |
| Higher-kinded types | High | High | **Out** for v1 |
| Dependent types | Very high | Very high | **Out** |
| Refinements via contracts | Medium | Low | **In**, limited |
| Full gradual typing | Low | High | **Out**; `Json` instead |
| Row-polymorphic effects | Medium | Medium | **Partial** ([07](07-effects.md)) |
| Structural records | Low | Medium | **In**, anonymous only, exact conversion |
| Variance annotations | Low | High | **Out** (invariance) |

The rule that follows from this table: **when a feature makes the error message
worse, it must buy a guarantee that no cheaper feature buys.** HKT and dependent
types buy expressiveness, not safety; refinements buy safety at a bounded cost.
That is why one is in and the others are out.

## 2.10 Leniency profiles and conversions

Leniency is an opt-in, lexically scoped policy on top of the strict type system.
It never disables subtyping rules, runtime checks or safety guarantees. The
built-in default is `strict`. Project configuration `[syntax]` supplies a file's
base configuration, and attributes refine it in this total order:
project < file < declaration/function/struct/extend/method < block < statement.
A more specific scope inherits the enclosing effective configuration; leaving a
scope restores the saved configuration. Attributes in one list apply left to
right, and `@leniency(profile)` resets rule overrides to that profile's defaults.

| Profile | Implicit casts | Dynamic `Json` values | Recoverable errors |
|---|---|---|---|
| `strict` | none | off | explicit |
| `slight` | `Int -> Float` widening; mixed `Int`/`Float` arithmetic | off | explicit |
| `lenient` | `slight` + `Char -> Text` + `T -> Option<T>` | off | explicit |
| `dynamic` | `lenient` | on | explicit |
| `fault-tolerant` | `lenient` | off | isolated |

Rule overrides are independent of the profile: `implicit_casts`, `dynamic_values`
and `recoverable_errors` (`"explicit"` or `"isolated"`). `implicit_casts = false`
disables every implicit value conversion; `true` enables only the conversions
allowed by the active profile (`strict` permits only numeric widening and mixed
numeric arithmetic). `fault-tolerant` is `lenient` casts plus isolated error
handling; it does not enable dynamic values. Isolation can be enabled under any
profile with `recoverable_errors = "isolated"` or
`@recoverable_errors("isolated")`.

Conversion rules (recorded by the checker at the exact expression span, never
inserted silently at runtime):

- **L-1.** With `implicit_casts` enabled, `Int -> Float` is allowed where
  `Float` is expected, and a binary numeric operator or comparison with one
  `Int` and one `Float` operand widens the `Int` operand to `Float`. `+ - * /`
  on two `Int` operands remains integer arithmetic in every profile; `/` still
  truncates integer division before any expected-type widening of the result.
  A mixed expression such as `5 / 2.0` is float division.
- **L-2.** With `extended_casts` enabled (`lenient`, `dynamic`,
  `fault-tolerant` when `implicit_casts` is on), `Char -> Text` and
  `T -> Option<T>` are allowed where the target is expected. An existing
  `Option<T>` is unchanged by `T -> Option<T>`.
- **L-3.** No profile allows implicit narrowing (`Float -> Int`, fixed-width
  integer narrowing), `Bool -> Int`, `Option<T> -> T`, or a conversion between
  nominal types. `Option<Option<T>>` remains ill-formed (`T033`). Explicit
  `as` casts and explicit parsing keep their existing rules.
- **L-4.** With `dynamic_values` enabled, a value of a JSON-encodable type
  converts to `Json` where `Json` is expected. A `Json` value converts to a
  supported static target (`Int`, `Float`, `Bool`, `Text`, `Json`, named
  product/record, `Option<T>`, `List<T>`, `Map<Text, V>` recursively) with a
  runtime shape/type check. Failure of that check is a panic, never a default
  value or a fake success. Dynamic values add no runtime method lookup,
  dispatch or implicit narrowing.
- **L-5.** Conversions are visible to the checker and carried into bytecode and
  the VM; interpreter, VM, fused and WebAssembly builds agree. The native
  direct backend refuses any program whose effective configuration uses
  non-strict leniency with `N001` instead of compiling different semantics.
- **L-6.** Attribute validation is `T095` for an invalid profile/argument and
  `T096` for a misplaced qualified attribute; misplaced `@file:` is `P0016`.
  `isolate` and error isolation are specified in [04 §4.10](04-errors.md#410-leniency-and-fault-isolation).
  [27](27-leniency.md) explains the whole feature in depth.
