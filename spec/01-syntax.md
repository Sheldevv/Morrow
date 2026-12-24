# 01 — Syntax

Status: **normative** for the redesigned syntax. The companion EBNF is
[grammar.ebnf](grammar.ebnf). Where this chapter and the grammar disagree, the
grammar is the tie-breaker for parsing questions and this chapter is the
tie-breaker for meaning. `&T` and `..<` are accepted only as legacy v0.1
spellings; new code uses `view T`, `T?` and `..`.

[SYNTAX-REDESIGN.md](../SYNTAX-REDESIGN.md) holds the rationale for the change.
[IMPLEMENTATION_STATUS.md](../IMPLEMENTATION_STATUS.md) says which parts the
reference compiler implements today. This chapter is normative for 0.3 and
marks design-only parts where they appear. The reference interpreter implements
the brace form, records, maps, `view`/`mut`, `T?`, ranges, pipelines, `for mut`,
`Result` and typed failure propagation. Traits, user generic types, regions, multi-file
FFI and the indent form are not implemented.

## 1.1 Source form

- Source is UTF-8. A single file is a **module** (§1.9).
- Line endings are LF, CRLF or CR; the formatter writes LF.
- No byte-order mark. No shebang except `#!/usr/bin/env morrow`, which is
  allowed on line 1 and ignored.
- Comments: `//` to end of line; `///` documents the next item; `//!` documents
  the enclosing module; `/* ... */` nests.
- Every declaration and statement has a stable span, including macro-generated
  code. Spans are the basis of diagnostics ([09 §9.9](09-compiler.md#99-diagnostics)).

### Identifiers and naming

```ebnf
ident      = XID_Start { XID_Continue } | "_" { XID_Continue } ;
type_ident = ident ;      (* convention: UpperCamel, enforced by the linter *)
```

Case is **not** semantic; `Foo` and `foo` may both exist, and the linter warns.
Conventions (checked by `morrow lint`, not by the compiler):

| Kind | Convention | Example |
|---|---|---|
| type, trait, enum, variant | `UpperCamel` | `HttpError`, `.NotFound` |
| value, function, field, module | `lowerCamel` | `readConfig`, `userId` |
| constant, static | `SCREAMING_SNAKE` | `MAX_RETRIES` |
| type parameter | single uppercase or `UpperCamel` | `T`, `Key` |
| region parameter | `'lower` | `'scratch` |

### Separators: newline or semicolon

Morrow uses **newline-terminated statements**, with `;` accepted as an explicit
separator. The formatter removes `;` and never needs one.

A newline does **not** end a statement when any of these hold:

1. The last token on the line is an infix or prefix operator, `,`, `.`, `=`,
   `=>`, `->`, `(`, `[`, `{`, or `?`.
2. The next non-blank line begins with `.`, `)`, `]`, `}`, `??`, `catch`,
   `throws`, `where`, `requires`, or `ensures`.
3. The statement is incomplete by the grammar.

Rule 1 and 2 are the whole mechanism. There is no automatic-semicolon-insertion
guesswork: the list is closed, printed in the manual, and implemented in one
function shared by the parser, the formatter and the LSP.

```morrow
let total = price * quantity
          + shipping
let name = user
    .displayName()
    .trim()
```

Two statements on one line are a syntax error unless separated by `;`. This
keeps stack traces and debugger stepping honest.

### Integer and float literals

```morrow
42          0xff    0o755    0b1011_0100    1_000_000
3.5         1.0e9   6.02e23  1_000.000_1
42i8        42u32   42u8     1.5f32         1.5f64
```

- Defaults: `Int` (64-bit signed) and `Float` (64-bit IEEE-754).
- Suffixes: `i8 i16 i32 i64 i128`, `u8 u16 u32 u64 u128`, `isize usize`,
  `f32 f64`.
- An integer literal has the type required by context, and MUST be
  representable in it. `let x: u8 = 300` is a compile error, not a truncation.
- There are no octal-looking leading zeros: `0755` is a compile error with the
  fix-it `0o755`. This kills a class of octal bugs.

### Text, characters, bytes

```morrow
"plain"
"Hello, {name}! You have {count} new messages."
"escaped braces: \{ \}  tab: \t  quote: \"  backslash: \\  unicode: \u{1F600}"
r"raw text, no escapes, \{stays literal}"
"""
    multi-line text
    keeps indentation relative to the closing delimiter
"""
'a'      '\n'     '\u{1F600}'
b"bytes" b"\x00\xff"
```

- `Text` is immutable UTF-8. String literals are `Text`.
- `{expr}` interpolates. The expression may be any expression; `{` and `}` are
  escaped as `\{` and `\}`. Nesting is permitted: `"{list.len()}"`.
- A format specification follows a colon inside the braces:
  `{value:>10.2f}`, `{id:#06x}`, `{name:?}`, `{ratio:.1%}`. The grammar is
  `[fill][<^>][width][.precision][kind]` with
  `kind ∈ d x X b o e E f g s ? %`. This is the only formatting mechanism; there
  is no separate `format!` macro language.
- Raw strings `r"..."` take no escapes and no interpolation. Multi-line strings
  strip the common indentation of the closing delimiter.
- Byte strings have type `view [u8; N]` and are used for FFI and binary protocols.

### 1.2 Keywords

Reserved and unqualified (44 words):

```text
as      break    catch    comptime  const     continue  defer    distinct
dyn     else     enum     ensures   extend    extern    false    fn
for     if       in       let       loop      match     move     mut
pub     pure     region   requires  return    scope     self     Self
static  throw    throws   trait     true      type      unsafe   use
var     where    while    Unit
```

`Unit` is an ordinary name in the type namespace, listed here only because it is
predeclared. `Json` is a predeclared nominal type, not a keyword. There are 43
reserved words; the language has no contextual keywords. `map` is contextual:
it starts a map literal only when `{` follows.

`class` and `data class` declare the same nominal product type as `type`
(see [05](05-objects.md)); `alias` declares a transparent type alias. There is
no separate `struct` keyword: `@struct`, `@cstruct` and `extern c type` mark
product declarations with layout intent.

Not in the language, by design: `interface`, `record`, `async`, `await`,
`yield`, `null`, `nil`, `try`, `finally`, `macro`, `impl`, `override`,
`virtual`, `new`, `delete`, `goto`, `operator`, `template`.

`is`, `spawn` and `shape` are **not** in 0.3. Use `match` instead of `is`; use
`type` for a named product instead of `shape`. `static` is reserved, but the
reference parser reports it as unsupported rather than accepting a declaration
it cannot check.

Each absence is defended in [21](21-tradeoffs.md). `impl` in particular is
replaced by `extend`, because one conformance verb covers both adding methods
and implementing traits, and `extend T : Trait { }` reads as a sentence.

## 1.3 Declarations

### Predeclared functions

These functions are in scope everywhere, with no import and no allocation
beyond what is stated:

| Function | Behaviour | Profiles |
|---|---|---|
| `print<T: Display>(value: T)` | writes `value` and a newline to stdout | `app`, `script`, `wasm` (with stdout imported) |
| `println<T: Display>(value: T)` / `writeln<T: Display>(value: T)` | aliases of `print` | same as `print` |
| `write<T: Display>(value: T)` | writes `value` to stdout without a newline | same as `print` |
| `writeLine<T: Display>(value: T)` | writes `value` and a newline to stdout | same as `print` |
| `eprintln<T: Display>(value: T)` | writes `value` and a newline to stderr | same as `print` |
| `eprint<T: Display>(value: T)` | writes `value` to stderr without a newline | same as `print` |
| `flush()` | flushes buffered stdout and stderr | same as `print` |
| `input(prompt: Text = "") -> Text` | writes `prompt`, flushes stdout, reads one line from stdin and strips its line ending; panics at end of input | same as `print` |
| `readLine() -> Text?` | reads one line from stdin and strips its line ending; `.None` at end of input | same as `print` |
| `readAll() -> Text` | reads all remaining stdin | same as `print` |
| `panic(message: view Text) -> Never` | aborts or unwinds ([04 §4.5](04-errors.md#45-panic-bugs-not-failures)) | all, but forbidden in `realtime` |
| `assert(condition: Bool, message: view Text)` | panics when false | same as `panic` |

These I/O helpers belong to `std.io`; they are predeclared for direct use and
can also be called qualified as `std.io.input(...)` and so on. Everything else
comes from `core`, `alloc` or `std`. There are no other implicitly imported
names, and no prelude that changes between editions.

### Functions

```ebnf
fn_decl = { attribute } [ "pub" [ "(" "package" ")" ] ] [ "unsafe" ] [ "comptime" ]
          "fn" ident [ "<" generic_params ">" ]
          "(" [ params ] ")"
          [ "->" type ]
          [ "throws" type { "," type } ]
          [ "where" bound { "," bound } ]
          { "requires" expr } { "ensures" expr }
          ( block | "=" expr ) ;
```

```morrow
fn distance(a: Point, b: Point) -> Float {
    let dx = b.x - a.x
    let dy = b.y - a.y
    return (dx * dx + dy * dy).sqrt()
}

fn square(x: Float) -> Float = x * x

pub fn parsePort(text: view Text) -> Port throws ParseError {
    let n = Int.parse(text.trim())?
    if n < 1 || n > 65535 { throw ParseError("port out of range") }
    return Port(n)
}
```

- Parameter types are mandatory. Return types may be omitted in private
  functions (inferred); a public function without a return type gets a lint, and
  `morrow doc` renders the inferred type.
- `= expr` is a shorthand body. It is not a second semantics: it is
  `{ return expr }`.
- `self` is an ordinary parameter name. The receiver is the parameter named
  `self`; see §1.6.
- Contracts (`requires`, `ensures`) come after `where` and before the body; see
  [04](04-errors.md#46-contracts). They run at the function boundary.
- Generic functions and `extend` methods are implemented: `fn f<T>(x: T) -> T`
  and `fn m<T>(self: view Type, x: T) -> T` check by type-parameter
  substitution and infer arguments from calls, closures, variadics, spreads and
  the expected return type. Explicit calls use `f<Int>(x)` and
  `obj.m<Text>(x)`. Generic function values report `T092`. User generic types,
  aliases and classes remain refused with `T090`; bounds, traits and const
  generics are design-only. The built-in `List`, `Map`, `Set`, `Queue`, `Stack`,
  `Deque`, `Option` and `Result` are the generic types that work.

### Constants and statics

```morrow
const MAX_USERS: Int = 10_000
const TIMEOUT: Duration = Duration.seconds(30)

static VERSION: Text = "1.0"                 // immutable, no initialisation code
static VISITS: Atomic<u64> = Atomic(0)       // interior-mutable, synchronised
```

`const` initialisers are evaluated at compile time and inlined. The `static`
design below is **not implemented in 0.3**: the parser reports `static` as
unsupported. A `static` is a single allocation with a fixed address; it MUST be
either immutable or a synchronised interior-mutability type (`Atomic`, `Mutex`,
`Once`). A mutable static without synchronisation is a compile error, and there
is no way to opt out except `unsafe`. This removes a whole class of data races by
construction.

### Types

`type` has exactly three forms.

```morrow
// 1. Product type: nominal, value semantics.
pub type Point = {
    pub x: Float
    pub y: Float
    label: Text = ""          // private field with a default
}

// 2. Newtype: zero cost, distinct identity, no implicit conversion.
type UserId = distinct Int
type Metres = distinct Float

// 3. Alias: no new type, only another name.
type Handler = fn(Request) -> Response
type Predicate<T> = fn(view T) -> Bool
```

- `{ }` after `=` declares a **nominal** product type. Fields are separated by
  newlines or commas. `pub` marks a field visible outside the module; default is
  private. A braced body is a record when the first entry's name is not a known
  type name. It is the concise map type when the first entry begins with a
  known type name (a built-in, or a type/class/enum/alias declared in the
  file). Capitalisation is never consulted: `type Index = {Text: Int[]}` is a
  map alias, while `type Pair = { Name: Int, Count: Int }` is a record.
  `alias Name = {K: V}` is always a map type.
- `T[]` is the concise spelling of `List<T>`. `T[N]` is the concise spelling of
  `[T; N]`; in 0.3, `N` is a non-negative integer literal. Suffixes bind left
  to right: `Int?[]` is `List<Option<Int>>`, and `Int[]?` is
  `Option<List<Int>>`. `T` can be any type.
- `{K: V}` in type position is the concise spelling of `Map<K, V>`. It is a map
  type, not a record type: keys are values and lookup happens at run time.
- A record literal with no declared type, such as `{ x: 1, y: 2 }`, has an
  **anonymous structural record type**. It converts to a declared product type
  only at a typed boundary and only when the field sets and field types match
  exactly. The conversion creates the nominal value; it is not a cast, and the
  anonymous value never gains nominal identity on its own.
- A record type cannot be written inline in a signature. Braces in a type
  position name a map type, so `fn f() -> { x: Int }` is not a record; declare
  `type Point = { x: Int }` and write `-> Point`. Inline anonymous record types
  are design-only and are not in the grammar.
- `T?` is the readable spelling of `Option<T>`: `let port: Int? = .None`.
  `Option<Option<T>>` is rejected instead of collapsing two absences into one.
- `distinct T` declares a newtype with the same representation as `T` and no
  implicit conversion in either direction. `UserId(3)` constructs it **only
  inside the defining module**; other modules use a declared constructor. This
  is how validation is enforced (`Port`, `Email`, `NonEmpty`).
- Anything else after `=` is an alias.
- Product types have value semantics: assignment copies. The target design
  copies `Text` and `List` in O(1) with copy-on-write; the reference interpreter
  copies eagerly, with the same observable value semantics ([03 §3.4](03-memory.md#34-copy-on-write-and-value-semantics)).
- A product type with a field of a non-`Copy` type is itself non-`Copy`.

### Number and type aliases

`Number` is a built-in numeric type holding either an `Int` or a `Float`
without converting an integer to a float. `Int`, `Float` and `Double` convert
to `Number` implicitly in every leniency profile, including `strict`. A
`Number` narrows only with an explicit `as Int` or `as Float`. Two `Int`
operands keep integer arithmetic; when either value is a float the operation
uses binary64. The native direct backend does not implement `Number` yet and
reports `N001`; all other execution models share the rules in
[02](02-types.md#number-and-numeric-interoperability).

`alias Name = Type` and `type Name = Type` both declare a transparent alias
that is identical to its target. Chains resolve on demand and cycles report
`T015`. Built-in aliases are `String` = `Text`, `Integer` = `Int`,
`Boolean` = `Bool` and `Double` = `Float`. `Decimal` is not built in and
reports `T017` because Morrow has no decimal arithmetic; `Double` is binary64.

### Classes

```morrow
class Counter(start: Int) {
    value: Int = 0
    init { self.value = start }
    fn get() -> Int { self.value }
    fn add(self: mut Counter, amount: Int) { self.value += amount }
}

class Service {
    port: Int
    constructor(port: Int) { self.port = port }
}

data class Tag(label: Text)
type Vec2 = { x: Number, y: Number }
```

These are conveniences over one product-type model with value semantics and
no implementation inheritance. Header parameters become public fields and
automatic constructor parameters. Fields and defaults are initialized first,
then header parameters are set, then `init` runs once. A custom `constructor`
must assign every field without a default (`T034`). A class with a constructor
cannot be built with a struct literal (`T034`). Constructor delegation is not
implemented. `extend` adds methods only; class and extension methods may omit
the receiver, which is an implicit read-only `self: view Target`; mutation
requires an explicit `mut self`. `@struct` asserts declaration-order layout and
value semantics. `@cstruct("Name")` and `extern c type Name = { ... }` imply
`@struct` and restrict fields to C-compatible types (`T016`); FFI calls remain
unimplemented. See [05](05-objects.md#53-constructors-classes-and-invariants)
and [docs/types-and-classes.md](../docs/types-and-classes.md).

### Enums

```morrow
pub enum Shape {
    Circle(radius: Float)
    Rect { width: Float, height: Float }
    Empty
}
```

Variants are namespaced: `Shape.Circle(1.0)` in expression position, `.Circle(r)`
when the expected type is known (in a `match` arm, or a typed `let`).

A payload has two forms:

- **Positional**: `Code(Int, Text)`, constructed `Message.Code(7, "seven")` and
  matched `.Code(number, label)`. A name in parentheses such as
  `Circle(radius: Float)` documents a positional field and is matched by
  position or by that name.
- **Named**: `User { name: Text, age: Int }`, constructed
  `Message.User { name: "Ada", age: 36 }` and matched
  `.User { name, age }`.

Commas are optional between variants and required between inline fields.

### Traits

```morrow
pub trait Shape {
    fn area(self: view Self) -> Float
    fn perimeter(self: view Self) -> Float
    fn describe(self: view Self) -> Text { "a shape with area {self.area():.2}" }
}

pub trait Repository {
    type Entity
    const VERSION: Int = 1
    fn find(self: view Self, id: Int) -> Option<Self.Entity>
    fn save(self: mut Self, entity: Self.Entity) throws StoreError
}
```

Traits hold method signatures, default bodies, associated types and associated
constants. They hold no fields. See [05](05-objects.md). Trait declarations and
conformance are **parsed but rejected** in 0.3 with P0102; `dyn` produces
T091, and user generic types or generic classes produce T090. Generic functions
and generic methods without trait bounds are implemented; the trait bodies
above and bounds remain design-only.

### Extensions and conformances

```morrow
extend Point {
    fn length(self: view Point) -> Float = (self.x * self.x + self.y * self.y).sqrt()
    fn shift(self: mut Point, dx: Float, dy: Float) {
        self.x += dx
        self.y += dy
    }
}

extend Circle : Shape {
    fn area(self: view Circle) -> Float = 3.14159 * self.radius * self.radius
    fn perimeter(self: view Circle) -> Float = 6.28318 * self.radius
}
```

`extend T { }` adds inherent methods. It works on named types and, by structural
method lookup, on a record whose fields match a declared type. A method may
omit its receiver parameter; the parser supplies `self: view T`, so mutation
still needs an explicit `mut` receiver. `extend T : A, B
{ }` declares trait conformance; it is **parsed but rejected** in 0.3 with
P0102. Coherence is design-only: a conformance would be legal only if the trait
or the type is local to the current package (the orphan rule), and it must live
in the module that defines the type or the trait. Extensions on foreign types
would add methods but cannot change layout or add state.

### Modules and imports

```morrow
use std.io
import std.time.Duration
import entities.player
import entities.{player, enemy}
import game.entities as entities
import game.entities.{Player, Enemy}
import game.entities.*
import game.{entities, systems}.*
import game.entities.SubType as Alias
```

Modules are derived from file paths (§1.9). `use` and `import` are synonyms.
Logical `package a.b` declarations organize declarations in project and hybrid
modes; file mode uses explicit file imports only. A namespace alias uses
`entities.Player`; selected declarations, package contents and globs use the
rules in [12 §12.2](12-modules.md#122-modules-oop-modes-and-logical-packages).
There is no `class` keyword: use `type` records and `extend` methods.

### Attributes

```morrow
@derive(Eq, Hash, Json)
type User = { id: UserId, name: Text }

@deprecated(since: "0.4", use: "connectAsync")
fn connect(addr: Text) -> Connection

@layout(c)
type Header = { magic: u32, version: u16, flags: u16 }

@test
fn parsesEmptyInput() { expect(Parser.parse("").isOk()) }

@link("raylib")
extern c "raylib.h" as rl { ... }
```

Attributes are `@name` or `@name(arguments)`. Names are resolved in a closed
namespace owned by the compiler and the standard library's derive registry.
**User-defined attributes are not procedural macros**; they may only be
registered derive names, and their expansion is typed ([08 §8.4](08-comptime.md#85-typed-derives)).
An unknown attribute is an error with a list of the valid ones. This is
deliberate: attribute-driven frameworks are the main way language tooling loses
the ability to explain code.

Attributes are allowed on items, including functions, `type` and `enum`
declarations, `extend` blocks and their methods; on statements; and on block
scopes (`@name(...) { ... }`). A file attribute uses the qualified form
`@file:name(...)` and must appear before every item in the file; any other
qualifier or a misplaced file attribute is `P0016`:

```morrow
@file:leniency("slight")

@leniency("strict")
fn exact(value: Float) -> Float {
    return value
}
```

The leniency attribute family is part of the closed attribute namespace:
`@leniency(profile)`, `@implicit_casts(true|false)`,
`@dynamic_values(true|false)` and `@recoverable_errors("explicit"|"isolated")`,
with profiles `strict`, `slight`, `lenient`, `dynamic` and `fault-tolerant`.
Their typing and error semantics are in [02 §2.10](02-types.md#210-leniency-profiles-and-conversions)
and [04 §4.10](04-errors.md#410-leniency-and-fault-isolation), and the guide is
[`docs/leniency.md`](../docs/leniency.md). Statement and block attributes apply
to their scope only; an attributed expression is a statement, not the tail of
its block.

Inside an `extern` block, `type Name` without `=` declares an **opaque foreign
type**: a name for a C struct the compiler never sees. It can only appear behind
`Foreign<T>` or `Ptr<T>` ([11](11-ffi.md)).

## 1.4 Statements

```ebnf
statement = { attribute } ( let_stmt | var_stmt | defer_stmt | assignment
          | expr_stmt | region_stmt | item ) ;

(* An attribute on a statement applies only to that statement. Attributes
 * before `{ ... }` apply to that block scope. *)
```

```morrow
let x = 1                       // immutable binding, type inferred
var count: Int = 0              // mutable binding
let (a, b) = pair               // destructuring
let Point { x, y } = p          // field destructuring
var [first, ..rest] = list      // list pattern, `rest` is a List

count += 1                      // compound assignment: += -= *= /= %= &= |= ^= <<= >>=
count = 10
```

- `let` binds immutably; `var` binds mutably. Rebinding a `let` is an error.
- `mut` never appears on a binding. `mut` is a *type*: `mut T` is a write view
  ([03 §3.3](03-memory.md#33-views)). `var score = 0` and `mut List<Int>` never
  mean the same thing, and this is the single most important syntax decision in
  the language.
- Shadowing is allowed in an inner scope and discouraged by `shadowed-binding`
  lint in the same scope.
- `defer { ... }` runs the block when the enclosing scope exits, in reverse
  order, on every exit path (return, throw, cancellation, panic unwinding).
- Assignment is a statement, never an expression. `if (x = 1)` cannot happen.

### Blocks and expressions

Every block is an expression; its value is its last expression, or the `return`
value. `if`, `match`, `loop` and `{ }` are expressions.

```morrow
let label = if score >= 100 { "winner" } else { "keep going" }
let code = match status { .Ok => 0, .NotFound => 404, .Error(e) => 500 + e.code }
```

A block used as a statement discards its value; a non-`Unit` value discarded
this way triggers `unused-value` lint unless prefixed with `_ =`.

## 1.5 Expressions

### Literals

```morrow
42                  // Int, or the integer type required by context
"text"              // Text
'c'                 // Char
b"bytes"            // immutable byte string
(1, "two")          // tuple
[1, 2, 3]           // List<Int>, or [Int; 3] when the expected type is an array
[0u8; 1024]         // [u8; 1024], repeated value
{ name: "Ada", age: 36 }        // anonymous record, fields may differ in type
map { "a": 1, "b": 2 }          // Map<Text, Int>
```

Object literals use `key: value` or `"key": value`; the quotes are only a
spelling and do not change the kind of value. A bare name without `:` is field
shorthand, so `let name = "Ada"` makes `{ name, age: 36 }` equal to
`{ name: name, age: 36 }`. A quoted key always needs `:`. A record is not a map:
use `map { ... }` when the key is computed at run time. `{}`, `map {}` and `[]`
are valid empty literals, but they need an expected type; the diagnostic is
`cannot infer type` with a fix-it that adds the annotation. A record type cannot
be written inline: `-> { x: Int }` is not 0.3 syntax.

### Calls, fields, methods

```morrow
compute(1, 2)
user.name
items.len()
items.push(3)
matrix[0][1]                  // nested index; a multi-index is not implemented
text.view(0..5)              // read view of a range (design-only; see 03)
Config.parse(text)
Shape.Circle(1.0)
```

- Named arguments: `connect(host: "localhost", port: 8080)`. Names are part of
  the call, not the type; renaming a parameter is a semver-minor change with a
  deprecation period ([20 §20.3](20-evolution.md#203-semver-for-a-language-with-effects)).
- Default parameter values are allowed: `fn connect(host: Text, port: Int = 80)`.
- Variadic parameters use a trailing ellipsis: `fn log(level: Level, parts: Text...)`.
  The legacy spelling `...parts: Text` is also accepted. A variadic parameter
  must be last, has no default and no view mode, and binds inside the function
  as `List<Text>`. Calls may pass zero or more values of the element type.
- `...values` in a call argument explicitly spreads a `List<T>` or fixed array
  into a trailing variadic parameter. It is not implicit: `log(level, values)`
  passes an ordinary argument (a type error for `Text...`, with a hint to write
  `log(level, ...values)`). Spread cannot fill fixed parameters, cannot be named,
  and no named or positional fixed argument may follow it. Variadic function
  values are rejected with `T092`. Imported C variadic functions and the native
  direct backend remain unsupported (`N001`).
- No overload sets. A name resolves to exactly one function. Named and positional
  arguments may be mixed; each name must match one parameter. Positional
  arguments cannot follow named arguments (a spread after fixed named arguments
  is allowed).

**Explicit type arguments** work on type-qualified calls such as
`Json.decode<User>(text)`, `List<Int>.new()`, `List<Text>.of("a")`,
`Map<Text, Int>.new()`, `Set<Int>.new()` / `Set<Int>.of(1)`, `Queue<Int>.new()`,
`Stack<Int>.of(1, 2)`, `Deque<Int>.new()` and generic function or method calls:
`identity<Int>(x)` and `obj.replaceWith<Text>(x)`. A lowercase function or
method name directly followed by `<` with no space is parsed as explicit type
arguments when it forms a call. Otherwise `<` after a value expression is a
comparison, so a typed binding remains the usual way to supply an inferred
type:

```morrow
let scores: Map<Text, Int> = Map.new()
let table: Table<Particle> = Table.withCapacity(10_000)
```

When inference has nothing to go on, the error is `cannot infer T`, and the
fix-it inserts the annotation on the binding.

### Pipelines

`|>` passes the value on its left as the **first** argument of the call on its
right. The right side is a call target, not an arbitrary expression.

```morrow
let total = values |> sum                 // sum(values)
let positive = values |> filter(|v| v > 0)
print(total |> double)                     // double(total)

let labelled = values
    |> normalize(1)
    |> join(", ")
```

The steps run left to right, one at a time, and collection calls are eager. The
pipeline does not unwrap a `Result`; write `value |> parse catch (e) { ... }` or
`(value |> parse)?`. Method form inserts after the receiver:
`x |> obj.m(a)` is `obj.m(x, a)`. A bare `x |> f` is allowed; its meaning is
`f(x)`.

### Operators

Precedence, tightest first. All binary operators are left-associative except
`??` (right) and `..`/`..=` (non-associative, cannot chain). `|>` is
left-associative and binds tighter than `catch` and looser than `??`.

| Level | Operators | Notes |
|---|---|---|
| 1 | `x()` `x[]` `x.field` `x?` | postfix |
| 2 | `as` | explicit conversion, not implicit |
| 3 | `-` `!` `~` | prefix; `!` is logical, `~` is bitwise |
| 4 | `*` `/` `%` | integer `/` truncates toward zero; `%` has sign of dividend |
| 5 | `+` `-` | checked in dev, wrapping only via `.wrappingAdd` |
| 6 | `<<` `>>` | shift amount MUST be < bit width; otherwise it panics in every profile ([04 §4.6](04-errors.md#45-panic-bugs-not-failures)) |
| 7 | `&` | bitwise and |
| 8 | `^` | bitwise xor |
| 9 | `\|` | bitwise or |
| 10 | `..` `..=` | range; non-associative |
| 11 | `==` `!=` `<` `<=` `>` `>=` | non-associative: `a < b < c` is an error |
| 12 | `&&` | short-circuits |
| 13 | `\|\|` | short-circuits |
| 14 | `??` | `Option` default, right-associative |
| 15 | `\|>` | pipeline, left-associative; right side is a call target |
| 16 | `catch` | postfix on an expression or block |

Assignment is not an operator; `=` and its compounds are statements at the
lowest level. There is no comma operator, no ternary `?:`, and no user-defined
precedence.

`&`, `^`, `|` are unambiguous because unary `&` does not exist: you never take
the address of a value with an operator. Views are created by type ascription or
by the compiler at call sites ([03 §3.3](03-memory.md#33-views)), and raw pointers
come from named functions (`Ptr.of`, `x.address`).

### Conditionals, loops and ranges

```morrow
if flag { ... } else if other { ... } else { ... }

for item in items { ... }
for mut item in items { item.value += 1 }   // writes back to items
for i in 0..items.len() { ... }
for i in 0..=10 { ... }

'outer: for row in grid {
    for cell in row {
        if cell.isBlocked { continue 'outer }
        if cell.isGoal { break 'outer }
    }
}
```

- `0..n` is exclusive, `0..=n` is inclusive. Two forms, no `step`. `..<` is
  accepted as a legacy spelling of `..` and the formatter rewrites it.
  Iterating a range of integers is the only C-style loop the language has.
- Labels are written `'name:` and used as `break 'name` / `continue 'name`.
- `loop` is implemented, but `break value` is **not** in 0.3; bind a `var` and
  assign it instead. The `loop` expression has type `Unit`.
- `if let PATTERN = expr { }` is implemented. `while let` is design-only and is
  not accepted by the parser. There is no `unless`, no `elif`, no truthiness:
  the condition MUST be `Bool`.
- `for item in items` binds an immutable copy of each element. `for mut item in
  items` is implemented for `List` and fixed arrays: it requires a mutable place
  and writes the element back after every pass, including `continue`, `break`,
  `return` and an error. `Map`, `Range` and `Text` iteration is read-only.
  Changing the iterated collection's structure is rejected (M030), and a length
  change at runtime panics.

### Closures

```morrow
let double = |x: Int| x * 2
let add = |a: Int, b: Int| -> Int { a + b }
let makeCounter = || {
    let n = 0
    move || n + 1      // capture `n` by move; capture is read-only
}
let counter = makeCounter()

items.filter(|x| x > 0).map(|x| x * x)
```

- Parameter and return types are inferred from context; annotate when ambiguous.
- The reference interpreter captures **all visible bindings by value**. Per-field,
  minimal capture by read view, write view or move is the design target (D7 in
  [DECISIONS.md](../DECISIONS.md)) and is design-only. `move |..|` is accepted but
  does not change the current capture rule.
- `dyn Fn(A) -> B`, closure-to-`fn` coercion and generic closure parameters are
  design-only. The checker has function values (`fn(..) -> T throws E`) and
  closures with inferred parameter types.
- There is no `return` from a closure that would return from the enclosing
  function; `return` inside a closure returns from the closure.
- No placeholder syntax such as `.field` or `_`. Write `|u| u.name`; five extra
  characters buy an unambiguous grammar.

### `match`

```morrow
let description = match event {
    .KeyPress { key: 'q', modifiers } if modifiers.ctrl => "quit"
    .KeyPress { key, .. } => "key {key}"
    .MouseMove { x: 0..10, y } => "left edge at {y}"
    .MouseMove { .. } => "elsewhere"
    .Quit => "bye"
}

match value {
    0 => "zero"
    n @ 1..=9 => "digit {n}"
    _ => "other"
}
```

Patterns:

```ebnf
pattern = "_"
        | literal | range_pattern
        | ident [ "@" pattern ]
        | "." variant [ "(" pattern { "," pattern } ")" ]
        | type "." variant [ "(" pattern { "," pattern } ")" ]
        | "(" pattern { "," pattern } ")"
        | "[" pattern { "," pattern } [ "," ".." ident ] "]"
        | type "{" [ field_pattern { "," field_pattern } ] "}"
        | ident "(" pattern { "," pattern } ")"        (* single-variant newtype *)
```

- Matching MUST be exhaustive. Missing arms are a compile error that lists them;
  the fix-it inserts the missing patterns.
- `..` in record patterns ignores remaining fields; in list patterns it binds
  the rest as a `List<T>`.
- Guards are `if expr` after the pattern. A guarded arm does not count toward
  exhaustiveness.
- `match` on `Bool`, integers, enums, tuples, records, lists and `Text`
  is allowed. On `Text`, matching is exact string comparison, not regex.
- Bindings in patterns are immutable; `mut` is not allowed in a pattern. To
  mutate, use a `var` binding or `for mut`. Iterating a collection with `for
  item in items` binds an immutable copy of each element, so `for item in items
  { item.value += 1 }` changes only the copy. Use `for mut item in items` to
  write each element back, or assign through a place: `items[0].value += 1`.

### Ranges and indexing

```morrow
let first = list[0]             // bounds checked, panics with the length in the message
let maybe = list.get(0)         // Option<T>, no panic
for i in 1..list.len() { print(list[i]) }
```

An index must be `Int`; bounds are checked against the length. `len()` returns
`Int`, so `list[i]` is idiomatic. A range is a value for `for` loops; slice
views over a range are design-only and are not part of the implemented syntax.

### Error propagation and catching

```morrow
let cfg = readConfig(path)?                          // propagate the error
let raw = fs.readText(path) catch (e) { return .None }
let page = http.get(url, net) catch (e) { retry(url)? }
```

- A call to a function declared `throws E` has its ordinary return type `T`.
  Failure is a propagated signal, not a `Result` value. The call is allowed only
  when `E` is in the enclosing function's `throws` set or the call is inside a
  `catch`; otherwise the checker reports E022.
- `?` unwraps an explicit `Result<T, E>` and checks that `E` is declared. On a
  call declared `throws`, the call already propagates its failure, so `?` is a
  redundant pass-through. `?` on `Option` is not implemented (T050).
- `expr catch (binding) { ... }` catches a raised error from `expr` and also an
  `Err` value from a `Result` expression. The binding's type is the error set of
  `expr`; a single error binds that enum directly. There is no typed catch arm.
  In 0.3 a multi-error binding is opaque for matching; use a single-error
  function or match the error at the source.
- There is **no** automatic `Into`/`From` conversion in 0.3. To widen an error,
  declare the wider set (`throws A, B`) and throw or return the wider value
  explicitly. Do not assume a wrapping conversion.
- `catch` binds looser than `|>` and `??`, so `x() catch (e) { d } ?? fallback`
  parses as `(x() catch (e) { d }) ?? fallback`, and `x |> parse catch (e) { d }`
  parses as `(x |> parse) catch (e) { d }`.

## 1.6 Methods and receivers

A method is a function whose first parameter is named `self` and whose type is
the receiver type. The receiver mode is written in the type, not in the
parameter name:

| Receiver | Meaning | Call site |
|---|---|---|
| `self: view T` | read view: cannot mutate, callers may share | `x.m()` |
| `self: mut T` | write view: exclusive access, may mutate | `x.m()` requires `x` to be a mutable place |
| `self: T` | consuming: takes ownership | `x.m()` moves `x` |

```morrow
extend Text {
    fn len(self: view Text) -> Int
    fn push(self: mut Text, ch: Char)
    fn intoBytes(self: Text) -> List<u8>
}
```

Method calls are sugar for the free function: `x.push('a')` is
`Text.push(x, 'a')`. There is no autoderef and no implicit conversion of the
receiver; if a method needs a view and you have a value, the compiler inserts
the view (that is the only implicit borrow in the language), and it tells you in
the language server when it does.

`self` may be omitted from the call only; it is always written in the
declaration. This is why every signature documents its cost.

## 1.7 `unsafe`

```morrow
unsafe fn readRegister(address: usize) -> u32 { ... }

fn peek(address: usize) -> u32 {
    // SAFETY: `address` is a mapped MMIO register in the range documented by
    // the board support package; the caller has masked it (see `Mapper`).
    unsafe { readRegister(address) }
}
```

- `unsafe fn` and `unsafe { ... }` are parsed. The reference interpreter treats
  the block as an ordinary block; the unsafe rules below are design-only.
- `unsafe { ... }` is a block expression. Inside it, the eight unsafe operations
  of [03 M-24](03-memory.md#38-unsafe) are permitted: raw pointer read/write,
  calling an `unsafe fn`, accessing a `union` field, `reinterpret`, implementing
  an `unsafe trait`, `Ptr.fromAddress`, reading `MaybeUninit`, and declaring a
  `@layout(c)` type that breaks C layout rules.
- Every `unsafe` block MUST carry a `// SAFETY:` comment, or `morrow lint`
  fails the build (`missing-safety-comment`). This is enforced, not suggested.
- `unsafe` is also an effect: it appears in inferred effect sets and can be
  forbidden by a profile ([07 §7.6](07-effects.md#76-profiles)).

## 1.8 Optional indentation syntax

The target design parses two surface forms into the same AST. The reference
compiler implements the brace form only; the indent form below is design-only:

- **Brace form** (default): blocks delimited by `{ }`.
- **Indent form** (option): blocks opened by `:` at end of line and delimited by
  indentation.

The choice is **per project**, set in `morrow.toml`:

```toml
[syntax]
style = "indent"       # or "braces" (default)
```

One style per project, not per file, because a project that mixes both has two
readability conventions, two formatter modes and two sets of diffs. The
requirement in the brief is that the two styles have identical semantics; a
per-project switch satisfies it without the failure mode of a mixed codebase.

```morrow
fn main():
    let name = "Alice"
    var score = 0

    if score >= 100:
        print("Winner!")
    else:
        print("Keep going!")
```

Implementation: a **token-stream transform**, not a second parser.

1. The lexer emits a virtual `COLON` for a `:` that ends a line whose first
   token begins a block header (`fn`, `if`, `else`, `for`, `while`, `loop`,
   `match`, `trait`, `extend`, `type`, `enum`, `scope`, `region`, `defer`,
   `unsafe`, `extern`).
2. After the colon, the transform emits `LBRACE`; each consistent increase in
   indentation emits nothing; a decrease emits one `RBRACE` per level; end of
   file closes the rest.
3. Blocks MUST be non-empty; a trailing `:` with no indented body is an error
   with a fix-it.
4. Continuation lines are those the brace form would continue (§1.2) and MUST be
   indented deeper than the statement start.
5. The transform runs before parsing and keeps a source map, so every
   diagnostic, span, and formatter operation is identical in both styles.

Because the transform is shared with the formatter, `morrow fmt --style indent`
and `--style braces` are lossless conversions of one AST. There are no
indent-only constructs (`:` type ascription still exists; the transform only
fires at end-of-line block headers).

Status: **design-only**. The reference compiler parses the brace form only. The
indent form is specified here so a future implementation has one semantics, not
two; do not present it as working today.

## 1.9 Modules on disk

```text
myapp/
  morrow.toml
  src/
    main.morrow             -> module main                    (application root)
    lib.morrow              -> module lib                     (library root)
    net/
      http/
        client.morrow       -> module net.http.client
  tests/
    client_test.morrow      -> module tests.client_test
```

- The file module path is the path below `src/`, with `/` → `.` and `.morrow`
  removed. There is no `mod` declaration, so a file module cannot lie about its
  path.
- A project selects one organization mode in `morrow.toml`:

  ```toml
  [language]
  oop_mode = "hybrid"   # "project", "file" or "hybrid" (default)
  ```

  `project` discovers exported declarations project-wide and supports logical
  packages. `file` requires explicit file imports, rejects `package` (T014) and
  supports file braces and globs. `hybrid` (default) combines discovery,
  packages and explicit imports. See
  [12 §12.2](12-modules.md#122-modules-oop-modes-and-logical-packages).
- A file can declare one `package a.b` before its items. Packages are logical
  names and can span files; they do not have to match directories.
- `use` and `import` are synonyms. Exact module/package imports expose visible
  declarations unqualified; `as alias` creates a namespace alias; a trailing
  `.Member` selects one declaration; `.{}` groups items; `.*` imports package
  contents or direct child files. File globs match direct `.morrow` children
  only and exclude the importing file.
- Every file is private by default; `pub` exports from its file/package API and
  `pub(package)` exports only within the logical package. See
  [05 §5.7](05-objects.md#57-visibility).
- `std` imports are accepted and ignored for compatibility; `crate` imports are
  an error (M010).
- Cyclic imports inside one logical package are legal. Cycles between distinct
  packages are error M-1 and print the cycle. File mode has no packages; mutual
  file imports are allowed there. Project-wide discovery adds no implicit import
  edges.
- Multi-file project check, run, test, language-server analysis and native,
  bytecode and fused builds are implemented. Bytecode and fused builds run the
  full module semantics; direct native builds resolve multi-file project types,
  constants and unqualified functions inside the native core and report `N001`
  outside it. Native builds link C libraries, fused builds for C-library
  programs use the native standalone executable and select each dependency's
  library for the requested target, and bytecode builds reject C-library
  imports with an explicit message. Pure-Morrow
  `--fused --target NAME`/`--target all` builds fuse with prebuilt MorrowVM
  runtimes.

## 1.10 What the syntax refuses to do

| Not allowed | Because |
|---|---|
| Semicolon-optional ambiguity resolved by a heuristic | Errors would depend on line breaks in ways the manual cannot state |
| `a < b < c` | Silently wrong in C-family languages; write `&&` |
| Implicit `Int` ↔ `Float` conversion | The conversion is the bug; a fix-it teaches |
| Truthiness (`if 1`, `if "x"`) | One type for conditions |
| Assignment as an expression | `if (x = 1)` class of bugs |
| `?.` and `!` unwrap operators | They hide control flow and complicate type errors; patterns and `??` cover it |
| Properties that run code on `.` | Field access must be free |
| Token macros | Tooling, errors and refactoring all degrade; typed derives cover the real uses |
| `static mut` | Data races by construction |
| Octal with a leading zero | `0755` is a bug, not a permission |
