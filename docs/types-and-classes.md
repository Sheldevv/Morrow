# Numbers, aliases, classes and struct attributes

This guide describes the `Number` type, transparent type aliases, the unified
class declaration styles and the `@struct` / `@cstruct` attributes. It states
what the reference toolchain does today and what is not implemented.

## `Number`: a numeric value that keeps its representation

`Number` is a built-in numeric type. A `Number` holds either an `Int` (64-bit
signed integer) or a `Float` (64-bit IEEE-754 binary float). It is not
`Dynamic`, and it never forces an integer into a float.

```morrow
fn calculate(a: Number, b: Number) -> Number {
    return a + b
}

fn main() {
    let x: Int = 10
    let y: Double = 2.5
    let result: Number = calculate(x, y)
    print(result)                 // 12.5
    let count: Number = 10
    print(count)                  // 10, still an Int
    print(count / 2)              // 5, integer division
    print(count / 4)              // 2
    print(result as Int)          // 12, truncates toward zero
    print(count as Double)        // 10.0
}
```

`Double` is a built-in alias of `Float`. `Int`, `Float` and `Double` convert to
`Number` implicitly in every leniency mode, including the default `strict`
mode. A `Number` narrows to `Int` or `Float` only with an explicit `as` cast.
Unannotated mixed literals such as `1 + 2.5` stay a strict-mode error; write a
`Number` annotation or use leniency when direct mixed arithmetic is wanted.

### Arithmetic, promotion and precision

| Left | Right | Operator result | Notes |
|---|---|---|---|
| `Int` | `Int` | `Int` | Checked overflow; `/` and `%` stay integer operations |
| `Float` | `Float` | `Float` | IEEE-754 binary64 |
| `Int` | `Float` (or reverse) | `Float` | Allowed when either side is `Number`; the `Int` is converted to binary64 first |
| `Number` | `Number` | `Number` | If both values are Int the result is Int; otherwise Float |

`Int` to `Float` conversion for mixed arithmetic can lose precision above
2^53. Comparisons between an `Int` and a `Float` (or two `Number` values)
compare as binary64, so very large integers compare by their nearest binary64
value. Integer division by zero and signed overflow still panic. Floating
point follows IEEE-754 rules (`1.0 / 0.0` is infinity). No decimal arithmetic
type exists.

### Comparisons, conversions and collections

- `==`, `!=`, `<`, `<=`, `>`, `>=` work across `Int`, `Float` and `Number`
  when a `Number` operand or annotation permits the pair.
- `as Int` on a `Number` truncates a float toward zero and keeps an int.
  `as Float` or `as Double` converts an int to binary64 and keeps a float.
  `as Number` is the identity on an `Int` or `Float`.
- `List<Number>`, `Number[]`, `Number[N]`, `{Text: Number}`, `Number?`,
  `Result<Number, E>` and record fields accept `Int` and `Float` elements.
  The element type is invariant: a `List<Int>` value does not implicitly
  become a `List<Number>`.
- `[1, 2.5]` without an expected element type infers `List<Number>`.
  With an expected `Number[]` or `List<Number>` it is a numeric collection.
- `Number?` can hold `.Some(1)` or `.Some(2.5)`.
- `Json.decode<Number>` keeps an integer JSON number as `Int` and a
  fractional or exponent form as `Float`.
- Printing, interpolation and JSON encoding use the underlying representation:
  an integer-backed `Number` prints without a decimal point, a float-backed
  `Number` prints as `Float` does.

### Execution models

The interpreter, the structured bytecode VM, fused executables and the
WebAssembly playground share one evaluator and agree on all `Number` rules.
The native direct backend does not implement `Number` yet; `morrow build FILE`
refuses a program that uses it with `N001` and points to `--fused` or
`--bytecode`. That refusal is explicit and never miscompiles.

## Transparent type aliases

`alias Name = Type` and `type Name = Type` both declare a transparent alias.
An alias is the exact same type as its target; it does not create a nominal
type, a wrapper or a runtime representation.

```morrow
alias String = Text
alias Integer = Int
alias Decimal = Double          // binary Double, not decimal arithmetic
alias StringList = Text[]
type User = { name: String, age: Integer }
alias UserMap = {String: User}
alias UserID = Int

let id: UserID = 42
let count: Int = id             // same type
```

- Aliases work for primitives, records, enums, distinct types, arrays, maps,
  optionals, tuples, function types and compound generic types.
- An alias may name another alias; chains resolve in any declaration order.
- A circular alias chain reports `T015` and prints the cycle.
- Built-in aliases are `String` = `Text`, `Integer` = `Int`,
  `Boolean` = `Bool` and `Double` = `Float`.
- `Decimal` is **not** a built-in alias. Using it reports `T017` because
  Morrow has no decimal floating-point arithmetic; `Double` is binary64.
  A user can still declare `alias Decimal = Double`, but the name then means
  binary floating point.
- `type Name = { ... }` after `=` is a record when the first entry's name is
  not a known type name. It is the concise map type when its entry begins
  with a known type name (a built-in, or any `type`, `class`, `enum` or
  `alias` declared in the file). Capitalization is never used. `alias Name =
  {K: V}` is always a map type. Example: `type Index = {Text: Int[]}` is a map
  alias; `type Pair = { Name: Int, Count: Int }` is a record with fields
  `Name` and `Count`.
- A product type alias can be used with its target's constructor or literal:
  `alias P = Point` allows `P(1, 2)` and `P { x: 1, y: 2 }`; the value has
  type `Point`.
- Aliases are exported by packages like other type declarations and appear in
  LSP symbols and completion.

## Unified class declaration styles

`class`, `data class`, `type` records and `extend` use one product-type model
with value semantics. Morrow still has **no implementation inheritance**,
subtyping, `override`, `super` or `new`; `class` is a convenient spelling for
fields, constructors and methods, not a second type system.

### Custom constructor

```morrow
class Counter {
    value: Int = 0
    constructor(start: Int) {
        self.value = start
    }
    fn get() -> Int { self.value }
    fn add(self: mut Counter, amount: Int) {
        self.value += amount
    }
}
```

A `constructor(...)` body runs with a mutable `self` and must assign every
field that has no default (`T034`). A class with a `constructor` cannot be
built with a struct literal (`T034`); call `Counter(5)` instead.

### Automatic constructor and property initialization

```morrow
class Rectangle(width: Float, height: Float) {
    area: Float = 0.0
    init {
        self.area = self.width * self.height
    }
    fn scaled(factor: Float) -> Float { self.area * factor }
}

class Basket(items: Int)       // body is optional when parameters exist
data class Tag(label: Text)    // `data class` is the same value type
```

Parameters in the class header become fields in order and are the automatic
constructor's parameters. They can have defaults (`health: Health = 10`).
A call such as `Rectangle(2.0, 3.0)` checks the arguments, assigns the
parameter fields, evaluates declared field defaults in declaration order, then
runs `init` once before returning the value. A class body can have at most one
`init` block.

### Initialization order and delegation

1. All fields exist with their declared defaults; fields without a default
   start as uninitialized (`Unit`) until assigned.
2. For a custom constructor: parameter bindings are created, `self` is bound
   as a mutable local, and the constructor body runs. Name arguments are
   supported by the normal call rules.
3. For an automatic constructor: arguments are bound to the header parameters
   and assigned to the matching fields.
4. The `init` block runs once with a mutable `self`.
5. The finished value is returned.

Constructor delegation (`this(...)` inside a constructor) is **not**
implemented. Constructors can call helper functions and `Type(...)` of other
types, but a constructor cannot call another constructor of the same type.

### Properties, methods, visibility and extensions

- Fields are read with `x.field` or `x["field"]`. There are no computed
  property getters; a computed value is a method.
- Methods are declared in the class body or in `extend Type { ... }` and share
  one method table. Extensions add methods only; they cannot add fields or
  change layout.
- A method may omit the receiver parameter. The implicit receiver is
  `self: view Type` (read-only). Declare `fn f(self: mut Type, ...)` to mutate
  fields; calling a mutating method needs a mutable place (`M020` otherwise).
- Class and extension methods follow the same `pub` / `pub(package)` /
  private visibility rules as other declarations when exported from a package.
- A class without a custom or automatic constructor keeps the ordinary product
  constructor and literal rules: `Point(1, 2)` and `Point { x: 1, y: 2 }`.
- `data class` is accepted as the same declaration as `class`; both have value
  semantics and eager copying in the reference interpreter.

## `@struct`, `@cstruct` and `extern c type`

`@struct` and `@cstruct` are attributes on a product type declaration. They do
not create a separate kind of type.

```morrow
@struct
type Vec2 = { x: Number, y: Number }

@cstruct("Vector2")
extern c type Vector2 = { x: Float, y: Float }

@cstruct
type PointF = { x: Float, y: Float }
```

### What `@struct` guarantees

- **Layout:** fields are stored in declaration order with no hidden fields,
  and no hidden header. The interpreter keeps the field list in that order.
- **Value semantics:** assignment and argument passing copy the value.
  Mutating a copy never changes the original. The reference interpreter
  copies eagerly; this is the same observable rule as other Morrow product
  types.
- **Representation and copying:** there is no boxing, no identity and no
  reference count exposed to the language. `@struct` does not change the
  existing value semantics; it states the intent explicitly.
- **Optimization and stack eligibility:** these are potential optimizations for
  a future native struct backend, not promises of this toolchain. The native
  direct backend still refuses records with `N001`, so no native layout,
  padding or stack-allocation claim is made today.
- **FFI compatibility:** `@struct` alone is not a C ABI declaration. Use
  `@cstruct` or `extern c type` for that intent.
- `@struct` applies only to product types (`type`, `class`, `extern c type`).
  It is rejected on aliases, distinct types and functions with `P0025`.

### What `@cstruct` and `extern c type` guarantee

- `@cstruct("Vector2")` states that the type is intended to match a C struct
  named `Vector2`; `@cstruct` without an argument uses the Morrow name.
  `extern c type Vector2 = { ... }` is shorthand for `@cstruct("Vector2")`
  with the same fields. `extern c type` without a C name uses the type name.
- `@cstruct` implies `@struct`. Writing `@struct` together with `@cstruct` or
  `extern c type` is rejected as redundant (`P0025`).
- Fields must be C-compatible: `Int` (`int64_t`), `Float` (`double`), `Bool`
  (`bool`), `Char` (`char`) or another `@cstruct` type. Other field types
  report `T016`. Field order is the declared order. No padding or ABI offsets
  are emitted because the native backend does not support records yet.
- C function calls are **not** implemented. A `@cstruct` type is a checked
  Morrow value type and a declaration of FFI intent; it does not call C or
  generate a C header in this release. `.mh` and C headers for dependencies
  remain the supported way to read foreign declarations (see
  [libraries.md](libraries.md)).

### Custom conversion hooks (unresolved design)

Morrow has no `override` keyword because it has no inheritance. A conversion
hook would therefore have to be a named declaration rather than an override.
The current design direction is an explicit `extend` function such as
`fn from(other: Other) -> Self` or a checked `as` implementation, but no hook
syntax or semantics is implemented yet. Implicit conversions remain limited to
`Number` widening and the documented leniency profiles; `@struct` and
`@cstruct` add no implicit conversions. This is an open design decision and
will be specified before any semantics are committed.

## Generic functions and methods

Functions and `extend` methods may declare type parameters with angle brackets.
Type parameters work with built-in generic types, records, enums, closures and
collections.

```morrow
fn identity<T>(value: T) -> T pure {
    return value
}

fn apply<A, B>(value: A, f: fn(A) -> B) -> B {
    return f(value)
}

fn firstOr<T>(items: List<T>, fallback: T) -> T {
    return items.first().unwrapOr(fallback)
}

type Holder = { values: List<Int> }

extend Holder {
    fn replaceWith<T>(self: view Holder, value: T) -> (List<Int>, T) {
        return (self.values, value)
    }
}

fn main() {
    print(identity(42))
    print(identity<Text>("explicit"))
    print(apply(5, |x| x * 2))
    print(firstOr([1, 2], 0))
    let holder = Holder { values: [1, 2] }
    print(holder.replaceWith("done"))
    print(holder.replaceWith<Text>("method"))
}
```

Rules:

- Type parameters are checked by substitution. A call infers type arguments
  from non-closure arguments first, then from closure parameters and return
  types, then from variadic arguments and spreads, and finally from the
  expected return type. Conflicting bindings report `T030`; a type parameter
  that still has no binding reports `T033`; the wrong explicit type-argument
  count reports `T008`; passing explicit type arguments to a non-generic
  function or method reports `T011`.
- Explicit type arguments use `f<Int>(value)` or `obj.method<Text>(value)`.
  A lowercase name directly followed by `<` is parsed as type arguments only
  when it is adjacent to the name (`identity<Text>(...)`); otherwise `<` is a
  comparison.
- Generic variadic parameters work (`fn pickFirst<T>(fallback: T, items: T...)`)
  and spreads infer `T` from the list or array element type. Generic callbacks
  and closures can be forwarded through generic functions.
- Recursion needs explicit type arguments when the recursive call has no
  non-generic argument that can drive inference, for example
  `countDown<T>(value, count - 1)`.
- Generic functions and methods work in interpreter, bytecode VM, standalone
  VM, fused executables and WebAssembly; the direct native C backend refuses
  them with `N001`.
- Generic functions cannot be used as first-class function values (`T092`).
  Type parameters have no trait or type constraints, no const generics and no
  user generic types or aliases yet; a generic body can use equality, printing,
  collection operations and other operations valid for every `T`, while an
  operation such as `x + x` on an unconstrained `T` reports `T030`.

## Variadic parameters and spread

A trailing ellipsis makes the last parameter variadic. The canonical spelling
is `name: Type...`; the legacy spelling `...name: Type` has the same meaning.
Inside the function the parameter is a `List<Type>`.

```morrow
fn sum(numbers: Number...) -> Number {
    var total: Number = 0
    for number in numbers {
        total += number
    }
    return total
}

let values = [1, 2, 3]
print(sum())            // 0
print(sum(1, 2, 3))     // 6
print(sum(...values))   // 6
```

Rules:

- The variadic parameter must be last. It cannot have a default value or a
  `view`/`mut` mode. Variadic parameters in constructors and class header
  parameters are rejected with `T092`.
- A call accepts zero or more individual arguments for the variadic tail. Mix
  fixed and named fixed arguments with ordinary and spread variadic arguments:
  `label(prefix: "x", ...words, "tail")` is allowed.
- `...values` expands a `List<T>` or a fixed array of the element type in source
  order. It cannot fill a fixed parameter, cannot be named, and no fixed or
  named argument may follow a spread.
- Arrays are never unpacked implicitly. Passing a `List<T>` or array without
  `...` to a variadic parameter reports `T094` with a hint to add the spread.
  A function with an ordinary `values: Int[]` parameter still takes the array
  itself.
- Spread requires an `Int[]` or `Float[]` for a `Number...` parameter; `Number`
  keeps the original element values.
- Variadic functions cannot be used as first-class function values (`T092`).
  Closures do not accept variadic parameters. Imported C variadic functions
  remain unsupported in the runtime FFI.
- The interpreter, bytecode VM, standalone VM, fused executables and
  WebAssembly share the semantics. The direct native C backend refuses
  variadic parameters and spread with `N001`.

## Packages, modules and leniency

- Project organization (`project`, `file`, `hybrid` OOP modes, logical
  packages, file/package/glob imports) is unchanged and works with classes,
  aliases and attributes. See [modules.md](modules.md).
- Attribute scopes, inheritance rules and the five leniency profiles are
  described in [leniency.md](leniency.md). `Number` interoperability is a type
  rule, not a leniency profile, and works in `strict` mode.
- Official package shorthand (`import raylib` resolving to `@morrow/raylib` or
  `@morrowlang/raylib`) is described in [packages.md](packages.md).

## Diagnostics added in this release

| Code | Meaning |
|---|---|
| `T015` | Circular type alias chain |
| `T016` | Field type not allowed in a `@cstruct` |
| `T017` | `Decimal` used as a built-in type name |
| `T034` | Constructor does not initialize a field, or a class with a constructor was built with a literal |
| `T092` | Invalid variadic declaration, generic or variadic function used as a value |
| `T094` | Invalid spread or a collection passed where individual variadic arguments are required |
| `P0012` | Variadic marker is not three dots, or is written twice |
| `P0025` | Invalid, redundant or misplaced `@struct` / `@cstruct` attribute |
| `P0026` | A spread argument was named |

## Limits

- `Number` is rejected by the native direct backend with `N001`; the
  interpreter, bytecode VM, fused executables and WebAssembly use the full
  semantics.
- Constructor delegation (`this(...)`) is not implemented.
- `@cstruct` does not emit C layout or make foreign calls; FFI remains
  unsupported.
- Custom conversion hooks are an unresolved design, documented above.
- User generic functions and generic methods are implemented, but user generic
  types, generic classes and generic aliases are still refused with `T090`;
  traits, trait bounds and const generics are not implemented. Built-in
  `List`, `Map`, `Set`, `Queue`, `Stack`, `Deque`, `Option` and `Result` work
  with generic functions, aliases and `Number`.
