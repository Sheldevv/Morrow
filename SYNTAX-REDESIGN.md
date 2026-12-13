# Morrow — syntax and data system redesign

Status: **design proposal, revision 2.** Not a specification change. Not
implemented.

Revision 2 corrects the data model, the nominal/structural question, JSON
missing-value semantics, JSON error propagation, `Option` serialisation, the
grammar delta, JSON number precision, pipeline semantics and the repository
notes. §11 lists every correction and why it was needed.

What this document is not:

- It is not the language. `spec/` still describes v0.1, and the compiler still
  parses only v0.1.
- It is not a claim of support. Programs in this document do not run today.
  The runnable examples are `examples/`; the proposed ones are
  `examples/proposed/`, and they are labelled as proposals.

---

## 1. What the repository contains

### 1.1 The design as written

The specification is unusually complete. The parts that matter for syntax:

- One semantics, three proof levels (inferred, checked, ruled).
- `let` binds immutably, `var` binds mutably, and `mut T` is a **write view**,
  never a mutable variable. This is the best decision in the language.
- Value semantics. `Text`, `List`, `Map` copy in O(1) by copy-on-write;
  products copy when every field is copyable.
- `throws E` **is** `Result<T, E>`. One error type, not two.
- Capabilities (`Fs`, `Net`, `Clock`, `Args`) are parameters. Authority cannot
  be forged.
- Effects (`alloc`, `suspend`, `block`, `panic`, `unsafe`) are inferred and can
  be forbidden by a profile.
- Four declarations: `type` (product), `enum` (sum), `trait` (interface),
  `extend` (methods and conformances). No implementation inheritance.
- No `async`/`await`, no `null`, no truthiness, no implicit numeric conversion,
  no assignment as an expression, no token macros.
- Statements end at a newline, with a closed continuation rule.

### 1.2 The design as built

`IMPLEMENTATION_STATUS.md` is honest. The toolchain implements functions,
`let`/`var`, product types, enums, `distinct`, aliases, `extend`,
`Option`/`Result`, `List`/`Map`, closures, patterns, ranges, `pure`,
capabilities, contracts, `defer` and typed errors. It does not implement traits,
user generics, modules, concurrency, regions, FFI or native code.

### 1.3 What actually hurts a beginner today

| Construct | Why it costs a beginner | Example from the repository |
|---|---|---|
| `&T` | One glyph, two meanings to learn, in most signatures | `fn total(prices: &List<Money>)` |
| `List.of(...)` / `Map.new()` | A constructor call for the most common data in programming | `let shapes: List<Shape> = List.of(...)` |
| Annotation to create an empty container | The annotation exists only to feed inference | `var counts: Map<Text, Int> = Map.new()` |
| Four spellings of "make a value" | `Point { x: 1 }`, `Shape.Circle(1)`, `Port(3)`, `List.of(1)` | `spec/17` |
| `.collect()` after every lazy call | The beginner learns a word that means "now" | `people.filter(..).collect()` |

### 1.4 The opportunity and the risk

JSON-shaped data is the most widely read data notation in the world. A language
that reads and writes it natively removes a translation step that beginners pay
for every day.

The risk is that "JSON-shaped" becomes "untyped". Revision 1 of this document
made two mistakes in that direction, and revision 2 corrects both:

1. Quotation marks changed the type of an object. `{ name: "Ada" }` was a
   record; `{ "name": "Ada" }` was a map. No reader can see why.
2. JSON object access returned `.Null` for a missing key, so `{}` and
   `{"name": null}` became indistinguishable.

The corrected design keeps one promise: **data looks like JSON, types stay
static, and a signature tells the truth.**

---

## 2. Three complete directions

Each direction is a coherent language, not a skin. Every direction keeps static
typing, inference, capabilities, effects, typed errors, views, structured
concurrency, comptime and FFI. The examples use the corrected data model, so the
comparison is about syntax, not power.

### 2.1 Direction A — Plain

Indentation blocks, no braces, no semicolons, sentence-like declarations.

```morrow
# A guest list: data, a function, an error and a loop.
type Guest = {
    name: Text,
    age: Int
}

enum PartyError {
    NotInvited(name: Text)
    TooYoung(name: Text, age: Int)
}

func admit(guest: Guest, minimum: Int) -> Text throws PartyError:
    if guest.age < minimum:
        throw PartyError.TooYoung(guest.name, guest.age)
    return "welcome, {guest.name}"

func main():
    let guests = [
        { name: "Alice", age: 31 },
        { name: "Bob", age: 12 }
    ]
    var admitted = 0
    for guest in guests:
        let message = admit(guest, 18) catch (e):
            print("no entry: {e}")
            continue
        print(message)
        admitted += 1
    print("{admitted} of {guests.len()} admitted")
```

Reading: excellent. The eye sees words, not tokens. Writing: the `:` is a small
tax, and every editor must be trusted to keep indentation exact. It costs a
second parser mode, and the current formatter and tests assume braces.

### 2.2 Direction B — Expressive

Density, pipelines, one-line programs, trailing closures.

```morrow
type Guest = { name: Text, age: Int }

enum PartyError {
    NotInvited(name: Text)
    TooYoung(name: Text, age: Int)
}

fn admit(guest: Guest, minimum: Int) -> Text throws PartyError =>
    guest.age < minimum
        ? throw PartyError.TooYoung(guest.name, guest.age)
        : "welcome, {guest.name}"

fn main() {
    let guests = [
        { name: "Alice", age: 31 },
        { name: "Bob", age: 12 },
    ]
    guests
        |> .filter { |g| g.age >= 18 }
        |> .map { |g| "welcome, {g.name}" }
        |> .each { |m| print(m) }
    print("{guests.len()} guests")
}
```

Reading: dense and fast for an expert. Writing: delightful, until you meet a
line you cannot scan. `?`, `?.`, `=>` and `|>` are four glyph operators with
different jobs, and two of them differ by one character with unrelated meanings.

### 2.3 Direction C — Balanced (recommended)

JSON-shaped literals, braces and newline termination as today, `var`/`let`/
`mut` unchanged in meaning, `view T` instead of `&T`, one pipe.

```morrow
type Guest = {
    name: Text,
    age: Int
}

enum PartyError {
    NotInvited(name: Text)
    TooYoung(name: Text, age: Int)
}

fn admit(guest: Guest, minimum: Int) -> Text throws PartyError {
    if guest.age < minimum {
        throw PartyError.TooYoung(guest.name, guest.age)
    }
    return "welcome, {guest.name}"
}

fn main() {
    let guests = [
        { name: "Alice", age: 31 },
        { name: "Bob", age: 12 },
    ]

    var admitted = 0
    for guest in guests {
        let message = admit(guest, 18) catch (e) {
            print("no entry: {e}")
            continue
        }
        print(message)
        admitted += 1
    }
    print("{admitted} of {guests.len()} admitted")
}
```

Reading: braces give the eye a frame, the data is JSON with types, and control
flow has the shape the specification already uses. Writing: almost the same
keystrokes as B, with none of the glyph overload.

**Recommendation: C.**

---

## 3. Evaluation

Scores 1 (poor) to 5 (excellent). "v0.1" is the current language, as a baseline.

| Criterion | A Plain | B Expressive | C Balanced | v0.1 |
|---|---|---|---|---|
| Readability | 5 | 3 | 5 | 3 |
| Learnability | 5 | 3 | 4 | 2 |
| Consistency | 4 | 4 | 5 | 4 |
| Predictability | 4 | 3 | 5 | 4 |
| Conciseness | 5 | 5 | 4 | 2 |
| Precision (semantics visible) | 3 | 3 | 4 | 4 |
| Scalability | 4 | 4 | 5 | 4 |
| Composability | 4 | 5 | 4 | 3 |
| Tooling | 2 | 3 | 5 | 5 |
| Performance transparency | 4 | 3 | 4 | 4 |
| Migration cost (higher is cheaper) | 1 | 3 | 4 | 5 |
| **Total** | **41** | **39** | **49** | **40** |

- **A loses on tooling.** Indentation needs a token transform, a formatter that
  cannot be wrong, and merge handling that editors get wrong.
- **A loses on precision.** With `read T`/`write T` and no copy marker, the
  reader cannot see when a value is copied. C keeps `mut T` and adds `view T`.
- **B loses on learnability.** `?` means "propagate" and `?.` means "ignore
  absence"; the density is real, but a beginner cannot guess it.
- **B loses on predictability.** A pipe is only readable if every stage takes
  one argument, which pushes the standard library toward curried forms. That is
  a semantics change hidden in a syntax decision.
- **C loses on conciseness** to both because it keeps `return` and braces. It
  wins the two criteria that decide adoption: a beginner can read it, and a
  formatter can be exact.

---

## 4. The recommended language

Rules marked **semantic** change meaning. Everything else is syntax.

### 4.1 Comments and source

Unchanged.

```morrow
// line comment
/// documentation for the next item
//! documentation for this module
/* block /* nested */ comment */
```

UTF-8, LF on disk, no byte-order mark. The formatter writes four spaces, no
tabs, 100 columns, one statement per line.

### 4.2 Names and keywords

`let`, `var`, `mut`, `view`, `fn`, `type`, `enum`, `trait`, `extend`, `match`,
`if`, `else`, `for`, `while`, `loop`, `return`, `break`, `continue`, `throw`,
`throws`, `catch`, `defer`, `region`, `scope`, `spawn`, `use`, `pub`, `const`,
`static`, `comptime`, `unsafe`, `extern`, `distinct`, `dyn`, `pure`, `where`,
`requires`, `ensures`, `as`, `in`, `is`, `move`, `self`, `Self`, `true`, `false`.

Changes: **add** `view` and `map` (as a literal prefix, not a full keyword use);
**remove** none. `mut` keeps both meanings (`var` for rebinding, `mut T` for a
write view). 49 reserved words.

### 4.3 Variables and constants

```morrow
let name = "Alice"
var score = 0
score += 10

const MAX_SCORE = 100
const TIMEOUT: Duration = Duration.seconds(30)
static VERSION: Text = "1.0"
```

Change: the annotation on `const` is optional, because the initialiser is
almost always a literal. `static` rules are unchanged: immutable or
synchronised.

### 4.4 Primitive values and text

Unchanged.

```morrow
42   0xff   0o755   0b1011   1_000_000   3.5   1.0e9   42u8   1.5f32
"plain text"
"Hello, {name}! You have {count} new messages."
"format spec: {ratio:.2%}  {id:#06x}  {name:?}"
r"raw text, no escapes"
"""
    multi-line text
    keeps indentation relative to the closing quote
"""
'a'   '\n'   '\u{1F600}'
b"bytes"   b"\x00\xff"
```

There is no `String`/`str` split, no `null`, no truthiness and no implicit
numeric conversion.

### 4.5 Operators and assignment

Tightest first:

| Level | Operators |
|---|---|
| 1 | `x()` `x[]` `x.field` `x?` |
| 2 | `as` |
| 3 | prefix `-` `!` `~` `*` |
| 4 | `*` `/` `%` |
| 5 | `+` `-` |
| 6 | `<<` `>>` |
| 7 | `&` |
| 8 | `^` |
| 9 | `\|` |
| 10 | `..` `..=` |
| 11 | `==` `!=` `<` `<=` `>` `>=` |
| 12 | `&&` |
| 13 | `\|\|` |
| 14 | `??` |
| 15 | `\|>` (left) |
| 16 | `catch` (postfix, lowest) |

Changes:

- **Ranges lose a glyph.** `0..<n` becomes `0..n` (exclusive); `0..=n` stays.
- **One pipe.** `x |> f` is `f(x)`. Its rules are in §9.3.
- `is` is not in v1 (revision 3): the grammar and parser have no type-test operator. Assignment stays a statement.

### 4.6 Blocks, statements and termination

Unchanged: newline-terminated statements, `;` accepted and removed, a closed
continuation list, braces normative, indentation style an optional project
setting. Trailing commas are allowed everywhere and inserted by the formatter in
multi-line lists.

### 4.7 Declarations and types

```morrow
// A nominal record: a new type with a name, fields and methods.
pub type User = {
    name: Text,
    age: Int,
    email: Text? = .None
}

// A newtype: same representation, distinct identity.
type UserId = distinct Int
type Metres = distinct Float

// An alias: no new type.
type Handler = fn(Request) -> Response

```

Rules:

- **`type X = { ... }` is nominal.** `User` and `Admin` with identical fields
  are different types. This is the existing rule and revision 2 keeps it (§5.2).
- **An object literal has a structural type.** It is not a `User` until it is
  used where a `User` is expected; see the conversion rule in §5.2.
- **`distinct T`** gives nominal identity to a scalar. Unchanged.
- **`type X = Y`** aliases. Unchanged.
- **`shape X = { ... }`** was removed from v1; write the fields inline or use a
  nominal `type`. See §10.4 and §11.7 F. It is not parsed.
- `Option<T>` gains the postfix sugar `T?`.
- `throws` stays a comma list, because it is a set.

### 4.8 Enums

Unchanged.

```morrow
pub enum Shape {
    Circle(radius: Float)
    Rect { width: Float, height: Float }
    Empty
}
```

Variants are namespaced (`Shape.Circle(1.0)`) or leading-dot when the expected
type is known (`.Circle(r)`).

### 4.9 Functions

```morrow
fn distance(a: Point, b: Point) -> Float {
    let dx = b.x - a.x
    let dy = b.y - a.y
    return (dx * dx + dy * dy).sqrt()
}

fn square(x: Float) -> Float = x * x

fn greet(name: view Text, punctuation: Text = "!") -> Text = "Hello, {name}{punctuation}"

fn sum(numbers: ...Int) -> Int {
    var total = 0
    for n in numbers { total += n }
    return total
}
```

Change: **`view T` replaces `&T`.** A read view is the most common parameter
type, and it should not be a glyph the reader has to decode. It pairs with
`mut`: `view Text`, `mut Text`. Receivers follow: `self: view Point`,
`self: mut Point`, `self: Point`.

Parameters stay typed; return types stay optional with a lint on public
functions; `= expr` is still sugar for `{ return expr }`. Defaults, variadics
and named arguments are unchanged.

### 4.10 Closures and collection operations

```morrow
let double = |x| x * 2
let add = |a: Int, b: Int| -> Int { a + b }

let adults = people.filter(|p| p.age >= 18)
let names = people.map(|p| p.name)
let total = prices |> sum
```

Change: **`.filter`, `.map`, `.sortedBy` return `List<T>`.** There is no
`.collect()` in the beginner path. The order is defined in §9.4, and the
compiler may fuse the chain because the order is defined.

### 4.11 Objects, methods, traits

```morrow
type Counter = { count: Int, step: Int = 1 }

extend Counter {
    fn increment(self: mut Counter) { self.count += self.step }
    fn value(self: view Counter) -> Int = self.count
}

trait Shape {
    fn area(self: view Self) -> Float
    fn name(self: view Self) -> Text = "shape"
}

extend Circle : Shape {
    fn area(self: view Circle) -> Float = 3.14159 * self.radius * self.radius
}
```

Unchanged: no implementation inheritance, no properties (`.field` never runs
code), `extend` for inherent methods and conformances, orphan rule, explicit
`dyn Trait`. Only nominal types can be extended; an anonymous shape cannot, and
the error says to declare a `type`.

### 4.12 Memory and views

```morrow
fn total(prices: view List<Money>) -> Money { ... }
fn push(item: Item, queue: mut List<Item>) { ... }
fn consume(self: Buffer) -> Bytes { ... }

region scratch {
    var table: Map<Text, Int> = map {}
}

unsafe {
    // SAFETY: `header` points into a validated 16-byte mapping.
    let magic = Ptr.read(header)
}
```

`&T` becomes `view T`. `region`, arenas, unsafe blocks and the `SAFETY` comment
rule are unchanged.

### 4.13 Errors

```morrow
fn parsePort(text: view Text) -> Int throws ParseError {
    let n = Int.parse(text)?
    if n < 1 || n > 65535 { throw ParseError("port out of range") }
    return n
}

fn main(fs: Fs) throws IOError, ParseError {
    let text = fs.readText("config.txt")?
    let port = parsePort(text.trim()) catch (e) {
        print("bad port: {e}")
        return
    }
    print("listening on {port}")
}
```

Unchanged: `throws`, `?`, `throw`, `catch (e) { }`, `Option`, `Result`,
exhaustive `match`, panic for bugs. Addition: `catch` may omit the binding when
the error is not needed: `expr catch { fallback }`.

### 4.14 Control flow

```morrow
if score >= 100 { print("winner") } else { print("keep going") }

for number in numbers {
    print(number)
}

for (index, item) in items.enumerate() {
    print("{index}: {item}")
}

for i in 0..items.len() { ... }          // exclusive
for i in 0..=10 { ... }                  // inclusive

while let .Some(item) = queue.pop() {
    consume(item)
}

'outer: for row in grid {
    for cell in row {
        if cell.isBlocked { continue 'outer }
    }
}
```

Change: `0..n` is exclusive. Everything else is unchanged.

### 4.15 Pattern matching

```morrow
let description = match event {
    .KeyPress { key: 'q', modifiers } if modifiers.ctrl => "quit"
    .KeyPress { key, .. } => "key {key}"
    .MouseMove { x: 0..10, y } => "left edge at {y}"
    .MouseMove { .. } => "elsewhere"
    .Quit => "bye"
}
```

Unchanged, plus one addition: a record pattern without a type name is allowed
for anonymous shapes, `{ width, height } => ...`.

### 4.16 Modules, concurrency and compile time

Unchanged in shape.

```morrow
use std.fs.{Dir, File}
use std.http.Client as HttpClient

fn fetchAll(net: Net, urls: List<Text>) -> List<Page> throws HttpError {
    return scope {
        let tasks = urls.map(|url| spawn { fetchOne(net, url) })
        var pages: List<Page> = []
        for task in tasks { pages.push(task.value()?) }
        pages
    }
}

comptime fn squares(n: Int) -> List<Int> = (0..n).map(|i| i * i)

@derive(Eq, Hash, Json, Debug)
type User = { id: UserId, name: Text }
```

There is still no `async` and no `await`; suspension is an inferred effect.

---

## 5. The data model

This section replaces §5 of revision 1 in full. It is the corrected model.

### 5.1 One object literal, one kind

An object literal always creates a **record**. Quotation marks are a spelling,
not a type:

```morrow
let a = { name: "Ada", age: 36 }
let b = { "name": "Ada", "age": 36 }

// a and b have the same type: { name: Text, age: 36 style Int }
print(a.name)
print(b["name"])
```

Rules:

- A key is an identifier or a string literal that spells a valid identifier.
  Bare and quoted forms are the same field, in the same position, with the same
  type.
- A string key that is not a valid identifier (`"first name"`, `"x-y"`) is an
  error in an object literal, with the fix-it to use a map: `map { "first name": ... }`.
- A quoted key that is a keyword (`"type": "admin"`) is allowed; the field is
  reachable only as `obj["type"]`.
- Mixing the two spellings in one literal is allowed and means nothing special.
- The literal is a **record with independent field types**, so it can hold a
  `Text`, an `Int` and a `Bool` at once. Heterogeneity is the normal case:

```morrow
let user = {
    "name": "Sheldi",
    "age": 13,
    "active": true
}

print(user.name)       // Sheldi
print(user["age"])     // 13
print(user.active)     // true
```

This is the example revision 1 could not express, and it is the reason for the
change.

### 5.2 Records: anonymous shape, declared type

| Value | Type | Identity |
|---|---|---|
| `{ name: "Ada", age: 36 }` | `{ name: Text, age: Int }` | structural |
| `let u: User = { name: "Ada", age: 36 }` | `User` | nominal |
| `User { name: "Ada", age: 36 }` | `User` | nominal |
| `{ name: "Ada", age: 36, role: "admin" }` | a wider anonymous shape | structural |

The conversion rule, in one paragraph:

> An anonymous shape converts to a declared record type when the field sets
> **match exactly** (same names, same types) and the target type is known from
> context — a typed binding, an argument, a return, or a field initialiser.
> The conversion constructs the declared type. It never happens between two
> declared types, and it never happens from a value that was stored in a
> variable and then widened.

```morrow
type User = { name: Text, age: Int }
type Admin = { name: Text, age: Int }

let anon = { name: "Ada", age: 36 }
let u: User = anon        // allowed: exact shape, typed boundary
let a: Admin = u          // error: User is not Admin
let b: Admin = anon       // allowed: exact shape, typed boundary
```

Why this rule:

- `User` and `Admin` stay distinct, so a domain model cannot be mixed by
  accident, and `extend User` stays unambiguous.
- `let user: User = { ... }` and `f({ ... })` stay short, which is the whole
  point of the literal.
- The conversion is visible in the type annotation or the call, and costs one
  field-wise construction with the same layout. There is no hidden allocation
  for copyable fields.

Consequences to state honestly:

- Adding a field to `User` breaks every stored anonymous value that is later
  converted. That is a compile error at the boundary, which is the warning you
  want, but it is a breaking change for libraries.
- A shape with an extra field does **not** convert to a narrower declared type.
  Write `User { name: x, age: y }` instead. Width subtyping is not applied to
  conversion, because it would let a typo disappear.
- Structural values are compared and printed by field name, so an error message
  shows `{ name: Text, age: Int }` when no declared type is in context. That is
  long. The checker prints a declared type name when the value came from one.

Declared types accept a literal directly (`User { ... }`), and also accept an
anonymous literal at a typed boundary, as above.

### 5.3 Access, and what a missing key means

Access is one syntax with three meanings, decided by the receiver's type. This
table is normative for the proposal:

| Receiver | `x.name` | `x["name"]` (literal key) | `x[key]` (runtime key) | Missing key |
|---|---|---|---|---|
| record | field, type is the field type | same field | **compile error** | cannot happen |
| `Map<Text, V>` | sugar for `x["name"]` | `Option<V>` | `Option<V>` | `None`; `x[key] ?? fallback` is the short form |
| `Json` | sugar for `x["name"]` | `Json?` | `Json?` | `None` |

The reasons:

- A record has a fixed field set, so a key that is not a literal cannot be
  checked. The error names the fields and suggests a map or `Json`.
- A map lookup with a runtime key is a real operation that can miss. The
  language already panics on an out-of-bounds list index; `m[k]` follows that
  rule, and `m.get(k)` is the checked form.
- A JSON lookup is a boundary operation. Missing is expected, not exceptional,
  so it returns `Option` and never panics.

### 5.4 Maps

A map is an explicit collection with one value type and arbitrary keys. It has
its own literal prefix, so nobody has to guess what a brace means:

```morrow
var ages = map { "ada": 36, "grace": 45 }       // Map<Text, Int>
ages["linus"] = 17
ages.insert("barbara", 47)

print(ages["ada"])            // 36, panics if absent
print(ages.get("nobody"))     // .None
print(ages.get("ada") ?? 0)   // 36
print(ages.len())             // 4

var byId = map { 1: "one", 2: "two" }           // Map<Int, Text>
var empty: Map<Text, Int> = map {}
```

Rules:

- Keys are string literals or integer literals. The key type is `Text` or an
  integer type, inferred from the first key. The grammar permits exactly those
  two forms (§7.2); revision 1 allowed more than the prose described.
- Values unify to one type. A map with mixed value types is an error whose
  fix-it offers `Map<Text, Json>`.
- `map {}` is the empty map and needs an expected type.
- `m[k]` reads and panics when missing, with the key in the message.
  `m.get(k)` returns `Option<V>`. `m[k] = v` inserts or replaces.
  `m.insert(k, v)` returns `Option<V>` of the previous value.
- Iteration yields `(key, value)` in unspecified order; `m.sorted()` makes it
  deterministic; `--deterministic` makes insertion order the rule.
- `Map` has value semantics with copy-on-write, like `List`.
- `Set` has no literal, because `{}` cannot say "set". Use `Set.of(...)` or
  `Set.new()`.

### 5.5 Empty object literals

`{}` is the only genuinely ambiguous literal, and the design resolves it without
a guess:

| Where | `{}` means | If the context does not say |
|---|---|---|
| value position, expected type is a record | an object with no fields, legal only when the record declares no field without a default | — |
| value position, expected type is `Json` | `Json.Object(map {})` | — |
| value position, no expected type | **error** `cannot infer type of {}` | fix-it offers `map {}`, a typed binding, or `Json` |
| statement position | an empty block | — |

`map {}` is the empty map and needs a type. `Json` has its own constructor,
`Json.object(fields)`, so no literal is needed.

```morrow
let nobody: { } = {}                 // the empty record, rarely useful
var counts: Map<Text, Int> = map {}  // the empty map
let config: Json = {}                // the empty JSON object
```

### 5.6 Nested data

```morrow
let game = {
    title: "Morrow Quest",
    players: [
        { name: "Alice", score: 100 },
        { name: "Bob", score: 85 }
    ],
    settings: {
        fullscreen: true,
        volume: 0.8
    }
}

print(game.title)
print(game["settings"]["volume"])        // 0.8, two literal keys
print(game.players[0].name)              // Alice
print(game["players"][1]["score"])       // 85
```

Nested literals are records all the way down, so every field is statically
typed. `game.settings` has type `{ fullscreen: Bool, volume: Float }`, and
`game.players` has type `List<{ name: Text, score: Int }>`.

### 5.7 `Json` as a first-class type

```morrow
enum Json {
    Null
    Bool(value: Bool)
    Number(literal: Text)        // the exact lexeme, see §5.9
    Text(value: Text)
    Array(items: List<Json>)
    Object(fields: Map<Text, Json>)
}
```

`Json` is an enum with a normal API. Throwing calls are marked **throws**:

| Call | Result | Throws? |
|---|---|---|
| `Json.parse(text)` | `Json` | yes, `JsonError` |
| `Json.decode<T>(text)` | `T` | yes, `JsonError` |
| `Json.encode(value)` | `Text` | yes, `JsonError` |
| `Json.stringify(json, pretty: false)` | `Text` | yes, `JsonError` |
| `json.require("path")` | `Json` | yes, `JsonError` |
| `json["name"]`, `json.name` | `Json?` | no |
| `json[0]` on an array | `Json?` | no |
| `json.has("name")` | `Bool` | no |
| `json.at("/a/b/0")` | `Json?` | no |
| `json.asText()`, `json.asInt()`, `json.asFloat()`, `json.asBool()`, `json.asList()`, `json.asObject()` | `T?` | no |
| `json.text("name")`, `json.int("name")`, `json.bool("name")`, `json.float("name")`, `json.array("name")`, `json.object("name")` | `T?` | no |

Two families, one rule each: `asX()` converts **a value**, `xX(key)` looks up
**a key and converts**. Both return `Option`, so nothing panics on data.

### 5.8 Missing is not null

This is the correction to revision 1.

```morrow
let empty = Json.parse("{}")?
let explicit = Json.parse("""{ "name": null }""")?

print(empty["name"])           // .None
print(explicit["name"])        // .Some(Json.Null)
print(empty.has("name"))       // false
print(explicit.has("name"))    // true

print(empty["name"] ?? Json.Null)      // Json.Null
print(explicit["name"] ?? Json.Null)   // Json.Null
```

- **Missing property** → `None`. The key is not in the object.
- **Explicit null** → `Some(Json.Null)`. The key is there and its value is null.
- **Present value** → `Some(value)`.
- **Wrong value type** → `json.int("name")` on a text is `None`.
- **Invalid array index** (`json[99]` on a two-element array, or a negative
  index) → `None`. A JSON array index is always an integer literal or an `Int`.
- **Nested access** uses `at` with an RFC 6901 pointer:
  `json.at("/user/name")` returns `Json?`, and `json.at("/items/0")` is the
  first item. A malformed pointer is a compile error when it is a literal, and
  a panic when it is built at run time — it is a programming error, not data.
- **Existence** is `has`, which is true for a key whose value is `Json.Null`.
  This is the only way to tell `{"name": null}` from `{}` without matching.

Beginner path stays short:

```morrow
let data = Json.parse(text)?
let name = data.text("name") ?? "unknown"
let port = data.int("port") ?? 8080
```

Strict path:

```morrow
let name = data.require("/name")?.asText() ?? throw JsonError.MissingField("/name")
```

The typed path is `Json.decode<User>`, which reports the path (§5.10).

### 5.9 Numbers

Revision 1 stored JSON numbers as `Float`, which silently loses large integers
and exact decimals. The corrected model stores the **lexeme**:

- `Json.Number(literal: Text)` holds the exact characters from the input,
  validated against the JSON number grammar.
- `asInt()` parses exactly and returns `None` if the lexeme is not an integer or
  does not fit `Int`.
- `asFloat()` parses to IEEE-754 binary64 and returns `None` for a non-finite
  result. The rounding is documented, not hidden.
- `asDecimal()` returns the exact decimal type from `std.decimal` when that
  module is present.
- `Json.parse` never rounds, never truncates and never rejects a valid JSON
  number.
- `Json.stringify` writes the stored lexeme unchanged, so a round trip is
  byte-identical for numbers.
- Encoding an `Int` writes its digits. Encoding a `Float` writes the shortest
  text that round-trips, and rejects `NaN` and infinity with
  `JsonError.NotFiniteNumber`. A float that is integral writes `1.0`, not `1`.
- Equality of `Json.Number` is numeric, not textual: `1.0` equals `1.00`.
  `toText()` returns the stored spelling.

**Semantic cost:** JSON arithmetic is not available on `Json`. Read the value
into `Int`, `Float` or `Decimal` first. That is the honest trade: exactness at
the boundary, ordinary types inside.

### 5.10 Decoding into typed records

```morrow
type User = {
    name: Text,
    age: Int,
    email: Text? = .None
}

fn loadUser(text: view Text) -> User throws JsonError {
    return Json.decode<User>(text)?
}

fn main() throws JsonError {
    let user = loadUser("""{ "name": "Ada", "age": 36 }""")
    print("{user.name} is {user.age}")
    print(Json.encode(user)?)
}
```

Note the `?` after `decode` and after `encode`. Both can fail, and a throwing
call produces a `Result` value that must be propagated or caught. Revision 1
wrote `return Json.decode<User>(text)` without it, which would return a
`Result` where `User` was promised.

Sequence inside `decode<User>`:

1. Read the record's fields in declaration order.
2. Look up the JSON key, or the `@json(name:)` name.
3. Check the variant, convert, recurse for nested records.
4. A missing field uses its default. A missing `Option` field is `.None`.
5. A missing field with no default is `JsonError.MissingField(path)`.
6. A wrong variant is `JsonError.WrongType(path, expected, found)`.
7. An extra key is `JsonError.UnknownField(path)` unless the type opts out.
8. `null` decodes to `.None` for `Option<T>` and to `Json.Null` for `Json`.
   `null` for any other type is `WrongType`.

`decode` is generated from the type, so there is no reflection at run time.

### 5.11 `Option` and JSON, one rule

Revision 1 said both "omitted or null" and "null". The rule is now one sentence:

> **`None` in a record field is omitted; `Some(Json.Null)` is written as
> `null`. A standalone `None` is also `null` (see §11.7 C).**

| Source | Encoded | Decoded back |
|---|---|---|
| `Some(1)` on `Int?` | `1` | `Some(1)` |
| `None` in a record field | omitted | default, or `.None` |
| standalone `None` | `null` | `None` (absence is not recoverable) |
| `Some(Json.Null)` | `null` | `Some(Json.Null)` |
| `Json.Null` in a `Json` field | `null` | `Json.Null` |
| field missing from input | — | default, or `.None` |
| `T` (not optional) | the value | `WrongType` if null |

Attributes:

- `@json(omitIfNone)` on a field writes nothing when the value is `None`.
  Reading it back gives `.None`, so encode/decode stay compatible.
- `@json(name: "display_name")` renames.
- `@json(ignoreUnknown)` on a type accepts extra keys.
- `@json(default)` on a field uses the field default for a missing key. It is
  the default behaviour already, so the attribute is only needed to be
  explicit.

Nested optionals: `Option<Option<T>>` is **not representable** in JSON, because
`Some(None)` and `None` both encode as `null`. The encoder rejects it with
`JsonError.NotSerializable("nested Option")`. Use an enum or `Json` if the three
cases must be distinguished. This is stated in the type system, not discovered
in production.

`Json.Null` is not an absent field. A record field of type `Json` that is
`.Null` encodes as `null` and decodes as `.Null`. A record field of type
`Option<T>` that is `.None` encodes as `null` and decodes as `.None`.

### 5.12 The literal conversion to `Json`

One narrow exception to "no implicit conversion":

```morrow
let config: Json = {
    name: "Morrow",
    version: 1,
    tags: ["language", "systems"],
    settings: { fullscreen: true, volume: 0.8 }
}

let mixed: List<Json> = [1, "two", true, { ok: false }]
```

Rule: **a literal** may have type `Json`, `List<Json>` or `Map<Text, Json>`
when the expected type asks for it. Each part converts with `Json.from`. A
variable never converts: `let n = 1; let j: Json = n` is an error with the
fix-it `Json.from(n)`. A literal has no identity to lose, so the conversion
cannot hide a bug.

### 5.13 When to use which

| The data is... | Use | Why |
|---|---|---|
| A sequence of one type | `List<T>` | Index, iterate, grow |
| Named fields you control | `type` + record | Nominal, methods, defaults |
| The same field set in several places | `shape` (optional) | Short signatures, structural |
| Keys chosen at run time, one value type | `map { }` / `Map<K, V>` | Arbitrary keys |
| An invariant on a scalar | `distinct` | No accidental mixing |
| Cases with different payloads | `enum` | Exhaustive match |
| Data from outside the program | `Json` | Validate at the boundary |
| Configuration or an API response | `Json.decode<T>` at the edge | One checked step |

The rule to teach: **parse at the edge, then use types.**

---

## 6. Real programs

Every program below is Direction C with the corrected model. They do not run
today; they are the read-through target. `examples/proposed/` holds the files.

### 6.1 Hello, world

```morrow
fn main() {
    print("Hello, world!")
}
```

### 6.2 Variables and constants

```morrow
const MAX_SCORE = 100
const GREETING = "Hello"

fn main() {
    let name = "Alice"
    var score = 0
    score += 10

    let ratio = score.toFloat() / MAX_SCORE.toFloat()
    print("{GREETING}, {name}. Score {score}/{MAX_SCORE} ({ratio:.0%})")

    let (x, y) = (1, 2)
    let point = { x: 3, y: 4 }
    print("tuple {x},{y}; point {point.x},{point.y}")
}
```

### 6.3 Functions

```morrow
fn hypotenuse(a: Float, b: Float) -> Float = (a * a + b * b).sqrt()

fn clamp(x: Int, lo: Int, hi: Int) -> Int
    requires lo <= hi
{
    if x < lo { return lo }
    if x > hi { return hi }
    return x
}

fn greet(name: view Text, punctuation: Text = "!") -> Text {
    return "Hello, {name}{punctuation}"
}

fn sum(numbers: ...Int) -> Int {
    var total = 0
    for n in numbers { total += n }
    return total
}

fn main() {
    print("{hypotenuse(3.0, 4.0)}")
    print("{clamp(120, 0, 100)}")
    print(greet("Ada"))
    print("{sum(1, 2, 3, 4)}")
}
```

### 6.4 Arrays

```morrow
fn main() {
    let numbers = [1, 2, 3, 4]
    var scores = [10, 20, 30]
    scores.push(40)

    print(numbers[0])
    print("first two: {numbers[0..2]}")
    print("total: {numbers.sum()}")

    for number in numbers {
        if number % 2 == 0 { print("{number} is even") }
    }

    var grid = [[1, 2], [3, 4]]
    grid[1][0] = 9
    print(grid[1][0])

    var empty: List<Int> = []
    empty.push(1)
}
```

### 6.5 Objects and nested objects

```morrow
fn main() {
    let user = {
        "name": "Sheldi",
        "age": 13,
        "active": true
    }
    print("Hello, {user.name}!")
    print(user["name"])
    print("age {user.age}, active {user.active}")

    let game = {
        title: "Morrow Quest",
        players: [
            { name: "Alice", score: 100 },
            { name: "Bob", score: 85 }
        ],
        settings: {
            fullscreen: true,
            volume: 0.8
        }
    }

    print("{game.title}: {game.players.len()} players")
    for player in game.players {
        print("{player.name}: {player.score}")
    }
    print("volume {game.settings.volume}")
}
```

Both spellings above are records, so the object holds `Text`, `Int` and `Bool`
without an annotation.

### 6.6 JSON parsing and serialisation

```morrow
fn main() throws JsonError {
    let text = """
        { "name": "Morrow", "version": 1, "released": false,
          "tags": ["language", "systems"] }
    """

    let data = Json.parse(text)
    print(data.text("name") ?? "?")
    print(data.has("released"))
    print(data.array("tags")?.len() ?? 0)

    let output = Json.stringify(data, pretty: true)
    print(output)

    let config = { port: 8080, host: "localhost" }
    print(Json.encode(config))
}
```

`parse` throws, so the call is inside a function that declares
`throws JsonError`, and a failure propagates from `main`. `stringify` and
`encode` throw too; the calls above are in the same function, so the error
travels out. A call that must not fail uses `catch`.

### 6.7 Typed records

```morrow
type User = {
    name: Text,
    age: Int,
    email: Text? = .None
}

fn describe(user: view User) -> Text = "{user.name} ({user.age})"

fn main() {
    let person: User = { name: "Bob", age: 25 }
    let inferred = { name: "Ada", age: 36 }

    print(describe(person))
    print(describe(inferred))       // exact shape, typed boundary

    var edited = person
    edited.age += 1
    print("{describe(edited)}, email {edited.email ?? "unknown"}")
}
```

### 6.8 Enums

```morrow
enum Shape {
    Circle(radius: Float)
    Rect { width: Float, height: Float }
    Empty
}

fn area(shape: Shape) -> Float {
    return match shape {
        .Circle(radius) => 3.14159 * radius * radius
        .Rect { width, height } => width * height
        .Empty => 0.0
    }
}

fn main() {
    let shapes = [
        Shape.Circle(1.0),
        Shape.Rect { width: 2.0, height: 3.0 },
        Shape.Empty
    ]
    for shape in shapes {
        print("{area(shape):.2}")
    }
}
```

### 6.9 Pattern matching

```morrow
enum Token {
    Number(value: Int)
    Plus
    Minus
}

fn evaluate(tokens: view List<Token>) -> Int {
    var total = 0
    for token in tokens {
        total += match token {
            .Number(value) => value
            .Plus => 1
            .Minus => -1
        }
    }
    return total
}

fn classify(person: { name: Text, age: Int }) -> Text {
    return match person {
        { name, age: 0..18 } => "{name} is a minor"
        { name, age } if age >= 65 => "{name} is retired"
        { name, age } => "{name} is {age}"
    }
}

fn main() {
    let tokens = [Token.Number(10), Token.Plus, Token.Minus]
    print(evaluate(tokens))
    print(classify({ name: "Ada", age: 36 }))
}
```

### 6.10 Generics

```morrow
fn largest<T: Ord>(items: view List<T>) -> T? {
    var best: T? = .None
    for item in items {
        if best is .None || item > best.unwrap() {
            best = .Some(item)
        }
    }
    return best
}

type Stack<T> = { items: List<T> }

extend Stack<T> {
    fn new() -> Stack<T> = Stack { items: [] }
    fn push(self: mut Stack<T>, item: T) { self.items.push(item) }
    fn pop(self: mut Stack<T>) -> T? = self.items.pop()
    fn len(self: view Stack<T>) -> Int = self.items.len()
}

fn main() {
    var stack: Stack<Int> = Stack.new()
    stack.push(1)
    stack.push(2)
    print(stack.pop() ?? 0)

    let numbers = [3, 9, 4]
    print(largest(numbers) ?? 0)
}
```

### 6.11 Closures

```morrow
fn main() {
    let people = [
        { name: "Ada", age: 36 },
        { name: "Grace", age: 45 },
        { name: "Linus", age: 17 }
    ]

    let names = people.map(|p| p.name)
    let adults = people.filter(|p| p.age >= 18)
    let byAge = people.sortedBy(|p| p.age)

    print(names.join(", "))
    print("{adults.len()} adults")
    print("oldest: {byAge.last().name}")

    let threshold = 40
    let seniors = people.filter(|p| p.age > threshold)
    print("{seniors.len()} people over {threshold}")

    let total = people.map(|p| p.age) |> sum
    print("total age: {total}")
}
```

### 6.12 Typed errors

```morrow
enum ConfigError {
    MissingPort
    BadPort(text: Text)
}

fn parsePort(text: view Text) -> Int throws ConfigError {
    let parsed = Int.parse(text) catch (e) {
        throw ConfigError.BadPort(text)
    }
    if parsed < 1 || parsed > 65535 {
        throw ConfigError.BadPort(text)
    }
    return parsed
}

fn loadPort(text: Text?) -> Int throws ConfigError {
    let raw = text ?? throw ConfigError.MissingPort
    return parsePort(raw)?
}

fn main() {
    let good = loadPort(.Some("8080")) catch { 0 }
    let bad = loadPort(.None) catch (e) {
        print("using default after {e}")
        -1
    }
    print("{good} {bad}")
}
```

### 6.13 Filesystem capability

```morrow
fn countWords(text: view Text) -> Map<Text, Int> {
    var counts: Map<Text, Int> = map {}

    for raw in text.splitWhitespace() {
        let word = raw.trim().toLower()
        if word.len() == 0 { continue }
        counts[word] = (counts.get(word) ?? 0) + 1
    }

    return counts
}

fn main(fs: Fs) throws IOError {
    let path = "examples/words.txt"
    let text = fs.readText(path)?

    let counts = countWords(text)
    print("read {path}")
    print("distinct words: {counts.len()}")

    let morrow = counts.get("morrow") ?? 0
    print("the word 'morrow' appears {morrow} times")

    for (word, count) in counts.sortedBy(|entry| entry.key) {
        print("{word}: {count}")
    }
}
```

### 6.14 HTTP

```morrow
use std.http
use std.net.Net

enum ApiError {
    Http(HttpError)
    Shape(JsonError)
}

type Release = {
    tag: Text,
    publishedAt: Text
}

fn latestRelease(net: Net, repo: view Text) -> Release throws ApiError {
    let url = "https://api.example.com/repos/{repo}/releases/latest"
    let response = http.get(url, net)?.requireStatus(200)?
    return Json.decode<Release>(response.body)
        catch (e) { throw ApiError.Shape(e) }
}

fn main(net: Net) throws ApiError {
    let release = latestRelease(net, "morrow-lang/morrow")?
    print("{release.tag} published {release.publishedAt}")
}
```

### 6.15 Structured concurrency

```morrow
use std.http
use std.net.Net
use std.task.withDeadline

type Page = { url: Text, bytes: Int }

fn fetchOne(net: Net, url: Text) -> Page throws HttpError {
    let response = http.get(url, net)?
    return Page { url: url, bytes: response.body.len() }
}

fn fetchAll(net: Net, urls: List<Text>) -> List<Page> throws HttpError {
    return scope {
        let tasks = urls.map(|url| spawn { fetchOne(net, url) })
        var pages: List<Page> = []
        for task in tasks {
            pages.push(task.value()?)
        }
        pages
    }
}

fn main(net: Net) throws HttpError, Timeout {
    let urls = ["https://example.com", "https://example.org"]
    let pages = withDeadline(Duration.seconds(2), || fetchAll(net, urls))?
    for page in pages {
        print("{page.url}: {page.bytes} bytes")
    }
}
```

### 6.16 GUI

`morrow-gui` is a design sketch.

```morrow
use gui.{Column, Element, Label, TextField}
use gui.run

type Counter = { count: Int, name: Text }

enum Msg {
    Increment
    Rename(text: Text)
}

fn view(state: view Counter, send: fn(Msg) -> Unit) -> Element {
    return Column.new(spacing: 8.0, children: [
        Label.new("Hello, {state.name}"),
        Label.new("Count: {state.count}"),
        Button.new("Increment", onPress: || send(.Increment)),
        TextField.new(value: state.name, onEdit: |text| send(.Rename(text)))
    ])
}

fn update(state: mut Counter, msg: Msg) {
    match msg {
        .Increment => state.count += 1
        .Rename(text) => state.name = text
    }
}

fn main() {
    run({ count: 0, name: "world" }, view, update)
}
```

### 6.17 Game

`morrow-gfx` is a design sketch.

```morrow
use gfx.{Renderer, Vec2}
use std.rand.Rng

type Player = { pos: Vec2, vel: Vec2, health: Int }
type Bullet = { pos: Vec2, vel: Vec2, ttl: Float }

type World = {
    player: Player,
    bullets: List<Bullet>,
    score: Int
}

fn updateWorld(world: mut World, input: view Input, dt: Float, random: view Rng) {
    world.player.vel = input.axis(.Left, .Right, .Up, .Down) * 300.0
    world.player.pos += world.player.vel * dt

    if input.pressed(.Space) {
        world.bullets.push({
            pos: world.player.pos,
            vel: Vec2 { x: 0.0, y: -600.0 },
            ttl: 2.0
        })
    }

    for bullet in world.bullets {
        bullet.pos += bullet.vel * dt
        bullet.ttl -= dt
    }
    world.bullets.retain(|b| b.ttl > 0.0)
    world.score += random.int(0..=1)
}

fn main() {
    var world = {
        player: { pos: Vec2 { x: 0.0, y: 0.0 }, vel: Vec2 { x: 0.0, y: 0.0 }, health: 100 },
        bullets: [],
        score: 0
    }

    Renderer.run(60, |dt| {
        updateWorld(world, input, dt, rng)
        frame.clear(.Black)
        frame.circle(world.player.pos, 12.0, .Green)
        frame.text(Vec2 { x: 10.0, y: 10.0 }, "score {world.score}")
    })
}
```

### 6.18 C interoperability

```morrow
@link("raylib")
extern c "raylib.h" as rl {
    type Window
    fn InitWindow(width: Int, height: Int, title: view Text)
    fn BeginDrawing()
    fn EndDrawing()
    fn CloseWindow()
    fn WindowShouldClose() -> Bool
}

fn main() {
    unsafe {
        // SAFETY: raylib owns the window; InitWindow is called once before any draw.
        rl.InitWindow(800, 600, "Morrow")
        while !rl.WindowShouldClose() {
            rl.BeginDrawing()
            rl.EndDrawing()
        }
        rl.CloseWindow()
    }
}
```

### 6.19 Manual memory

```morrow
use std.fs.{Fs, MappedFile}
use std.hash.FxHasher

fn main(fs: Fs) throws IOError {
    let mapping = MappedFile.open(fs, "logs/today.log")?
    let bytes = mapping.bytes()

    region scratch {
        var counts: Map<view Text, Int, FxHasher> = Map.in(scratch)

        for span in bytes.wordSpans() {
            if span.len() < 2 { continue }
            let word = Text.fromUtf8(span) catch { continue }
            counts[word] = (counts.get(word) ?? 0) + 1
        }

        var top: List<(Text, Int)> = []
        for (word, count) in counts {
            top.push((word, count))
            if top.len() > 10 {
                top.sortBy(|entry| entry.1)
                top.remove(0)
            }
        }
        for (word, count) in top {
            print("{word}: {count}")
        }
    }
}
```

### 6.20 Compile-time programming

```morrow
comptime fn squares(n: Int) -> List<Int> {
    var result: List<Int> = []
    for i in 0..n { result.push(i * i) }
    return result
}

const TABLE: [Int; 8] = squares(8)

@derive(Eq, Hash, Json, Debug)
type User = { id: Int, name: Text }

fn main() throws JsonError {
    print("{TABLE[7]}")          // 49
    print(Json.encode(User { id: 1, name: "Ada" })?)
}
```

### 6.21 A realistic application

```morrow
use std.fs.Fs

type Book = {
    title: Text,
    author: Text,
    pages: Int,
    finished: Bool = false
}

type Library = {
    name: Text,
    books: List<Book>
}

enum LibraryError {
    Io(IOError),
    BadData(JsonError),
    NoSuchBook(title: Text)
}

fn load(fs: Fs, path: view Text) -> Library throws LibraryError {
    if !fs.exists(path) {
        return Library { name: "my library", books: [] }
    }
    let text = fs.readText(path)?
    return Json.decode<Library>(text) catch (e) { throw LibraryError.BadData(e) }
}

fn save(fs: Fs, path: view Text, library: view Library) throws LibraryError {
    let text = Json.encode(library) catch (e) { throw LibraryError.BadData(e) }
    fs.writeText(path, text)?
}

fn add(library: mut Library, book: Book) {
    library.books.push(book)
}

fn finish(library: mut Library, title: view Text) -> Unit throws LibraryError {
    for book in library.books {
        if book.title == title {
            book.finished = true
            return
        }
    }
    throw LibraryError.NoSuchBook(title)
}

fn stats(library: view Library) -> { total: Int, finished: Int, pages: Int } {
    var finished = 0
    var pages = 0
    for book in library.books {
        pages += book.pages
        if book.finished { finished += 1 }
    }
    return { total: library.books.len(), finished: finished, pages: pages }
}

fn main(fs: Fs) throws LibraryError {
    var library = load(fs, "library.json")?
    add(library, { title: "The Pragmatic Programmer", author: "Hunt", pages: 352 })
    add(library, { title: "Structure and Interpretation", author: "Abelson", pages: 657 })

    finish(library, "The Pragmatic Programmer") catch (e) {
        print("could not finish: {e}")
    }

    let summary = stats(library)
    print("{summary.finished}/{summary.total} books, {summary.pages} pages")
    save(fs, "library.json", library)?
}

@test
fn addingABookIncreasesTheCount() {
    var library = Library { name: "test", books: [] }
    add(library, { title: "Dune", author: "Herbert", pages: 412 })
    assert(library.books.len() == 1, "one book must be present")
}
```

### 6.22 The same program in Directions A and B

Direction A:

```morrow
func main(fs: Fs) throws LibraryError:
    var library = load(fs, "library.json")?
    add(library, { title: "The Pragmatic Programmer", author: "Hunt", pages: 352 })
    add(library, { title: "Structure and Interpretation", author: "Abelson", pages: 657 })

    finish(library, "The Pragmatic Programmer") catch (e):
        print("could not finish: {e}")

    let summary = stats(library)
    print("{summary.finished}/{summary.total} books, {summary.pages} pages")
    save(fs, "library.json", library)?
```

Direction B:

```morrow
fn main(fs: Fs) throws LibraryError {
    var library = load(fs, "library.json")?
    library.books.push({ title: "The Pragmatic Programmer", author: "Hunt", pages: 352 })

    finish(library, "The Pragmatic Programmer") catch { |e| print("cannot finish: {e}") }

    let summary = stats(library)
    print("{summary.finished}/{summary.total} books, {summary.pages} pages")
    save(fs, "library.json", library)?
}
```

The A version reads best. The B version compresses and adds a trailing-closure
form that needs its own rule. C stays one edit away from v0.1.

---

## 7. Grammar

### 7.1 Scope of this delta

This is a delta against `spec/grammar.ebnf`. Every production below is either
new, changed, or listed as inherited. Nothing refers to an undefined name.
Inherited unchanged: `program`, `item`, `visibility`, `attribute`, `use_decl`,
`const_decl`, `enum_decl`, `variant`, `trait_decl`, `extend_decl`, `block`,
`block_body`, `if_expr` (written inline in `primary`), `closure`,
`closure_param`, `literal`, `ident`, `INT`, `FLOAT`, `STRING`.

### 7.2 The delta

```ebnf
(* ---------- declarations ---------- *)

type_decl      = "type" ident [ "<" generic_params ">" ] "=" type_body ;
type_body      = record_type                          (* nominal product *)
               | "distinct" type
               | type ;

record_type    = "{" [ field { "," field } [ "," ] ] "}" ;
field          = { attribute } visibility? ident ":" type [ "=" expr ] ;

(* ---------- types ---------- *)

type           = type_atom [ "?" ] ;                  (* T? is Option<T> *)

type_atom      = "view" type
               | "mut" type
               | "dyn" bounds
               | "fn" "(" [ type { "," type } ] ")" [ "->" type ]
                 [ "throws" type { "," type } ] [ "pure" ]
               | "(" [ type { "," type } ] ")"
               | "[" type ";" expr "]"
               | "[" type "]"                          (* slice, behind a view *)
               | record_type                           (* anonymous shape *)
               | path [ "<" type_args ">" ] ;

(* ---------- parameters ---------- *)

param          = [ "move" ] ident ":" param_type
               | "..." ident ":" type
               | "..." type ;
param_type     = type | "mut" type ;                  (* "view T" is a type_atom *)

(* ---------- expressions ---------- *)

expr           = catch_expr ;

catch_expr     = pipe_expr { "catch" [ "(" ident [ ":" type ] ")" ] block } ;

pipe_expr      = coalesce_expr { "|>" pipe_target } ;   (* left-associative *)

pipe_target    = path [ "<" type_args ">" ] [ "(" [ args ] ")" ]   (* f, f(a), Mod.f(a) *)
               | path "." ident [ "(" [ args ] ")" ]               (* obj.m, obj.m(a) *)
               | "." ident [ "(" [ args ] ")" ] ;                  (* .m(a): method on the value *)

coalesce_expr  = or_expr [ "??" or_expr ] ;            (* right-associative *)
or_expr        = and_expr { "||" and_expr } ;
and_expr       = cmp_expr { "&&" cmp_expr } ;
cmp_expr       = bitor_expr [ ( "==" | "!=" | "<" | "<=" | ">" | ">=" | "is" ) bitor_expr ] ;
bitor_expr     = bitxor_expr { "|" bitxor_expr } ;
bitxor_expr    = bitand_expr { "^" bitand_expr } ;
bitand_expr    = shift_expr { "&" shift_expr } ;
shift_expr     = range_expr { ( "<<" | ">>" ) range_expr } ;
range_expr     = additive [ ( ".." | "..=" ) additive ] ;
additive       = multiplicative { ( "+" | "-" ) multiplicative } ;
multiplicative = cast_expr { ( "*" | "/" | "%" ) cast_expr } ;
cast_expr      = unary { "as" type } ;
unary          = ( "-" | "!" | "~" | "*" ) unary | postfix ;
postfix        = primary { call_suffix | index_suffix | field_suffix | "?" } ;

call_suffix    = "(" [ args ] ")" ;
index_suffix   = "[" expr "]" ;
field_suffix   = "." ident [ "(" [ args ] ")" ] ;
args           = arg { "," arg } [ "," ] ;
arg            = [ ident ":" ] expr ;

primary        = literal
               | "(" [ expr { "," expr } ] ")"
               | list_literal
               | repeat_literal
               | object_literal
               | map_literal
               | path [ "<" type_args ">" ] "(" [ args ] ")"
               | path object_literal
               | "." ident [ "(" [ args ] ")" ]
               | closure
               | "if" [ "let" pattern "=" ] expr block [ "else" ( block | if_expr ) ]
               | "match" expr "{" { match_arm } "}"
               | "loop" block
               | "while" [ "let" pattern "=" ] expr block
               | "for" pattern "in" expr block
               | "scope" [ ident ] block
               | "spawn" block
               | "region" ident block
               | "unsafe" block
               | "return" [ expr ]
               | "throw" expr
               | "break" [ "'" ident ] [ expr ]
               | "continue" [ "'" ident ]
               | block ;

list_literal   = "[" [ expr { "," expr } [ "," ] ] "]" ;
repeat_literal = "[" expr ";" expr "]" ;

object_literal = "{" [ field_init { "," field_init } [ "," ] ] "}" ;
field_init     = object_key ":" expr ;
object_key     = ident | STRING ;

map_literal    = "map" "{" [ map_entry { "," map_entry } [ "," ] ] "}" ;
map_entry      = map_key ":" expr ;
map_key        = STRING | INT ;

index_suffix   = "[" expr "]" ;                        (* expr may be a range *)

match_arm      = pattern [ "if" expr ] "=>" ( expr | block ) [ "," ] ;

pattern        = "_"
               | literal | range_pattern
               | ident [ "@" pattern ]
               | "." ident [ "(" [ pattern { "," pattern } ] ")" ]
               | path "." ident [ "(" [ pattern { "," pattern } ] ")" ]
               | "(" pattern { "," pattern } ")"
               | "[" [ pattern { "," pattern } ] [ "," ".." [ ident ] ] "]"
               | "{" [ field_pattern { "," field_pattern } ] [ "," ".." ] "}"
               | path "{" [ field_pattern { "," field_pattern } ] [ "," ".." ] "}"
               | path "(" [ pattern { "," pattern } ] ")" ;
field_pattern  = ident [ ":" pattern ] ;
range_pattern  = literal ( ".." | "..=" ) literal ;
```

Item kinds do not gain `shape_decl`; revision 3 removed `shape` from v1. `type_decl` keeps the nominal meaning.

### 7.3 Object literal versus block

The two uses of `{` are decided by position and two tokens of lookahead:

| Position | Next tokens after `{` | Parse as |
|---|---|---|
| value position | `}` | empty object literal |
| value position | `ident` `:` or `STRING` `:` | object literal |
| value position | anything else | block expression |
| statement position | any | block |

"Value position" means after `=`, `(`, `,`, `return`, `=>`, `:` in a field, an
array element, an argument, and similar. A leading `{` at the start of a
statement is always a block. This removes the ambiguity completely, and it is
why the proposal gives up the `{ name }` shorthand: it would need a third rule.
Write `{ name: name }`.

`path object_literal` (`Point { x: 1 }`) is the declared-type construction, and
it is distinguished by the path before the brace, as in v0.1.

### 7.4 Map literal versus object literal

A `map` prefix is required, so there is no ambiguity at all. `map` is not an
identifier in expression position after this change; a user function named
`map` must be called as `map(...)`, which stays legal because the literal form
requires `map` followed by `{`. The parser decides on two tokens.

### 7.5 Empty literals

`{}` is an object literal with no fields. `map {}` is a map literal with no
entries. `[]` is a list literal with no elements. All three need an expected
type; the checker reports `cannot infer type` with a fix-it when there is none.
No literal silently becomes another kind.

### 7.6 Pipe precedence, associativity and order

- `|>` binds tighter than `catch` and looser than `??`.
- It is left-associative: `a |> f |> g` is `g(f(a))`.
- The right side must be a call target from `pipe_target`. `x |> a + b` is a
  parse error, not a guess.
- The piped value is inserted as the **first** argument:
  `x |> f(a)` is `f(x, a)`, and `x |> obj.m(a)` is `obj.m(x, a)`.
- Evaluation order is left to right: the left operand, then the right target's
  receiver, then its other arguments, then the call. A pipeline's steps are
  evaluated in written order, one at a time.
- A step that throws returns a `Result` value; the pipe does not propagate it.
  Write `x |> parse catch (e) { ... }`, or `(x |> parse)?`.

### 7.7 Operator table

Unchanged from §4.5. `..` replaces `..<`.

### 7.8 What the grammar deliberately cannot express

| Not syntax | Because |
|---|---|
| `x |> .map(...)` | Allowed by revision 3: the piped value is the method receiver, not an extra argument |
| `map { 1.5: "a" }` | Map keys are `Text` or integer; document the limit |
| `{ name }` shorthand | It would make `{` ambiguous with a block |
| `[1, "a"]` without a type | The element type must unify; use `Json` or an enum |
| `obj[runtimeKey]` on a record | A record has no runtime field set |

---

## 8. Implementation impact

Sizing is relative (S under a day, M a few days, L a week or more), based on
the current file sizes: parser 2.9k lines, checker 3.3k, interpreter 2.6k.

| Layer | Change | Size |
|---|---|---|
| Lexer | `view` keyword, `map` prefix, `\|>`; map `..<` to `..` with a diagnostic | S |
| AST | object literal, map literal, anonymous record type, `shape`, `view` type, `T?`, pipe, optional `catch` binding | M |
| Parser | the rules in §7.3–§7.6; explicit type arguments on a path call | M |
| Checker | structural shapes, exact-shape conversion, nominal declared types, map/record access resolution, `Json` built-ins, literal-to-`Json`, views renamed | L |
| Interpreter | record values as ordered fields, map literals, `Json` value and codec, `view` as the parameter mode | M |
| Runtime | COW buffers, JSON codec with lexeme numbers | L |
| Cranelift backend | layout for records and `Json` | M |
| Diagnostics | `cannot infer`, conversion mismatch, record index with a runtime key | M |
| Docs and spec | chapters 01, 02, 05, 14, 17, 18, 19 and the grammar | M |

The largest risk is the checker, not the parser: exact-shape conversion touches
unification, error rendering and separate compilation. §10 keeps the decisions
that must be tested before any code is written.

---

## 9. Pipelines and collections

### 9.1 What the proposal asks of a pipeline

`values |> sum` is attractive because it reads as a sentence. It is dangerous
because every language that added a pipe also added a placeholder, a partial
application or a curried standard library, and those are three new concepts.

The proposal keeps the pipe and refuses all three: the right side is a call,
the value is its first argument, and nothing is curried.

### 9.2 Pipe versus a call

| Form | Reads as | Use when |
|---|---|---|
| `f(x)` | a call | the function is the subject |
| `x.f()` | a method on the subject | the subject is the subject |
| `x |> f` | step after step | a chain of free functions |

A chain that mixes all three is legal but a lint (`mixed-pipeline`) suggests one
style per chain. This is a style rule, not a semantic one.

### 9.3 Evaluation and errors

- Steps run left to right, one at a time.
- A throwing step yields a `Result`; the pipe does not unwrap it. `x |> parse`
  has type `Result<T, E>`, and `?` or `catch` is written where it belongs.
- A panic inside a step ends the pipeline, like any other call.
- No step runs after a step that panicked, and no step runs twice.

### 9.4 Eager collection operations and fusion

`.map`, `.filter` and `.sortedBy` on a `List` return a new `List`. Order:

> Each element passes through the whole chain before the next element starts.

So `xs.filter(p).map(f)` runs `p(x0)`, `f(x0)`, `p(x1)`, `f(x1)`, and so on.
This is a semantic rule, not an optimisation detail, and it is what makes
fusion legal: a fused loop and an unfused two-list version must produce the
same observable order of user code (prints, counters, panics). The only
difference is one intermediate allocation, which is not observable.

Why eager by default:

- The beginner never meets an iterator type or `.collect()`.
- A list is what the next `for` loop expects.
- The cost is one allocation per unfused step, and the compiler reports it
  under `--explain=cost`.

Why lazy still exists: `Iterator` remains for infinite or streaming sources,
and `for` uses it internally. It is an advanced tool, not the default surface.

---

## 10. Alternatives, unresolved decisions, and risks

### 10.1 Quoting changes the kind — rejected

Revision 1 made `{ "a": 1 }` a map. Rejected because no reader can see why a
quote changes the type, and because a heterogeneous object was impossible. The
corrected model: object literals are always records; maps have `map { }`.

### 10.2 Fully structural records — rejected

Alternatives compared:

| Model | `User` vs `Admin` | Beginner cost | API safety |
|---|---|---|---|
| Fully nominal (v0.1) | distinct | must write `User { .. }` always | strong |
| Fully structural | interchangeable | lowest | weak: a typo-like match compiles |
| **Hybrid (chosen)** | distinct; anonymous converts to either on exact shape | literal is short, annotation optional | strong; conversion is at a named boundary |

Fully structural is rejected because a function that takes `User` would accept
an `Admin`, and any object with the same fields. That is exactly the class of
bug a static type system exists to catch, and it makes `extend User` ambiguous
with `extend Admin`. Fully nominal is rejected because it forces
`User { ... }` everywhere, which revision 1's brief called out as the cost to
remove.

The hybrid keeps both: the literal is short, and the declared name means
something.

### 10.3 Anonymous shape in a signature — not in v1

Revision 3 does not accept an inline record type in a signature: write
`type Size = { width: Int, height: Int }` and use `Size`. Anonymous record
*literals* still have structural types and convert at a typed boundary. This
keeps the parser, checker and grammar honest; an inline type annotation can be
added later without changing the value rules.

### 10.4 `shape` — removed from v1 (decided)

A named structural shape (`shape Size = { width: Int, height: Int }`) adds a
declaration kind and a rule about where it may be used. Revision 3 removes it
from v1: write the field set inline at a signature, or declare a nominal `type`
when the name should mean something. The grammar has no `shape_decl`; adding it
later is a compatible extension if field trials show a need. Revisit after the
beginner study in §10.10.

### 10.5 Map key types — accepted, with a limit

Keys are `Text` or an integer type. Other hashable types are a future item; the
grammar and the prose now agree on the limit.

### 10.6 JSON missing versus null — accepted

`Option<Json>` on index is the only model that keeps `{}` and `{"name": null}`
distinct. It costs one `??` or `match` at the use site. The typed accessors
(`text(key)`, `int(key)`) keep the beginner path short.

### 10.7 JSON numbers as lexemes — accepted

Exactness beats convenience: no silent rounding, byte-identical round trips, and
explicit conversion. The cost is no arithmetic on `Json`.

### 10.8 Option as null by default — accepted

One default, one attribute to omit. Nested `Option<Option<T>>` is rejected with
an error instead of silently collapsing.

### 10.9 Pipe — accepted, forms fixed by revision 3

No placeholders and no partial application. The right side is one of: a bare
function or method reference, a call, or a leading-dot method call. Bare
references are sugar: `x |> f` is `f(x)` and `x |> obj.m` is `obj.m(x)`. The
piped value is always the first argument, except in the leading-dot form where
it is the receiver. See §11.7 for the authoritative rules.

### 10.10 What still needs a measurement

| Question | Experiment | Decision it unblocks |
|---|---|---|
| Do structural shapes produce acceptable errors? | Port 5,000 lines, count errors over 20 lines | Inline shapes vs `shape` |
| Does exact-shape conversion confuse beginners? | 20 learners, 20 snippets, "what is the type?" | Hybrid vs nominal |
| Is eager `map`/`filter` fast enough? | 50 pipelines against a hand-written loop | Eager default |
| Is `view T` better than `&T`? | A/B a 500-line program with 10 readers | Keep or revert the rename |
| Does `json[key]` returning `Option` annoy beginners? | A 2,000-line JSON app with and without typed accessors | Index vs accessor as the taught form |
| Does the pipe earn its glyph? | Count pipes in 10,000 rewritten lines | Keep or drop `\|>` |

---

## 11. Changelog and review report

### 11.1 What revision 2 corrected

| # | Issue | Correction |
|---|---|---|
| 1 | Quotation marks changed the object's kind | Object literals are always records; `map { }` is the explicit map literal; heterogeneous fields are the normal case |
| 2 | A heterogeneous object could not be written | Fixed by 1; the example from the brief is now §5.1 and §6.5 |
| 3 | Structural records replaced nominal types | Hybrid: `type` stays nominal, anonymous shapes are structural, exact-shape conversion at a typed boundary; alternatives scored in §10.2 |
| 4 | Map grammar allowed more keys than the prose | Grammar and prose now both allow `Text` and integer keys, and nothing else |
| 5 | Missing JSON property equalled null | Index returns `Json?`; `has` distinguishes; typed accessors added |
| 6 | `Json.decode` was not propagated in examples | Contracts table added; every call now uses `?`, `catch` or a `throws` signature |
| 7 | `Option` serialisation said two things | Revision 3: `None` record fields omitted, `Some(Json.Null)` written as null, standalone `None` null, nested optionals rejected; see §11.7 C |
| 8 | `call_expr` was undefined in the grammar | Full delta with `pipe_target`, `object_literal`, `map_literal` and every production defined |
| 9 | JSON numbers lost precision | Numbers store the lexeme; conversion is explicit and checked |
| 10 | Pipe and eager-collection semantics were unstated | Precedence, associativity, insertion rule, evaluation order, error behaviour and the fusion rule are now specified |
| 11 | Docs mixed proposed and runnable examples | `examples/` is v0.1 and runs; `examples/proposed/` is labelled and does not; commands in §11.3 were run |
| 12 | Test count disagreed between two places | One number, taken from an actual run (§11.3) |
| 13 | Unknown consequences were stated as settled | §10 lists six decisions that still need a decision or a measurement |

### 11.2 Decisions recommended for adoption

1. Object literals are records; quoting is a spelling.
2. `map { ... }` for maps; one value type; keys are `Text` or integer.
3. Hybrid typing: `type` nominal, anonymous structural, exact-shape conversion.
4. `Json` index returns `Json?`; `has` and typed accessors; `require` for strict.
5. JSON numbers store the lexeme; conversion is explicit.
6. `None` record fields are omitted; `Some(Json.Null)` stays explicit.
7. `view T` for read views, `mut T` for write views.
8. Ranges: `..` exclusive, `..=` inclusive.
9. Eager list operations with a defined per-element order.
10. One pipe, call-only, first argument, no placeholders.

### 11.3 Repository state and commands (revision 3)

Revision 3 is implemented in the reference interpreter. The commands below were
run from the repository root:

```bash
cargo build
cargo test
./target/debug/morrow run examples/hello.morrow
./target/debug/morrow run examples/wordcount.morrow
./target/debug/morrow test examples/tests.morrow
python3 tools/check_spec.py
```

`examples/` uses the redesigned syntax and runs. `examples/v0.1/` keeps the old
programs as history. `examples/proposed/` holds programs that show later design
work; each one says it is a proposal. The exact results are in
`IMPLEMENTATION_STATUS.md`.

### 11.4 Unresolved decisions

| # | Question | Options | Current lean |
|---|---|---|---|
| U1 | Named structural shapes (`shape`) | adopt / attribute / inline only | inline only for v1 |
| U2 | Map key types beyond `Text` and integers | add / keep the limit | keep the limit |
| U3 | `T?` sugar for `Option<T>` | keep / one spelling only | keep, formatter prints `T?` |
| U4 | Pipe | keep / drop | keep with the call-only rule |
| U5 | Exact-shape conversion | keep / require `User { .. }` | keep, measure in week one |
| U6 | JSON index as the taught form | `json[key]` vs `json.text(key)` | teach `text`/`int`, allow index |
| U7 | `Json.Decimal` | ship `std.decimal` now / later | later, `asDecimal` returns `Option` |
| U8 | Trailing closure for `spawn` | `spawn { }` vs `spawn \|-> \|` | keep `spawn { }` |

### 11.5 Review report

**What I changed.** The object model (records only, `map { }` for maps), the
typing model (nominal `type`, structural anonymous shapes, exact-shape
conversion), JSON access (`Json?`, `has`, typed accessors, `require`), JSON error
propagation (contracts plus `?` in every example), `Option` serialisation (null
by default, omission opt-in), the grammar (complete delta, no undefined
production), JSON numbers (lexemes, explicit conversion), pipeline semantics
(precedence, insertion, order, errors, fusion), and the repository notes
(`examples/` back to v0.1, `examples/proposed/` labelled, test count checked).

**Why.** Revision 1 let a quotation mark change a type, made a heterogeneous
object impossible, replaced nominal types without weighing it, mixed up missing
and null, under-specified the grammar, and lost numeric precision. Each of
those breaks the principle that intuitive code must stay precise.

**Recommend adopting** the ten items in §11.2.

**Still needs discussion** the eight items in §11.4, especially U1 (`shape`) and
U5 (exact-shape conversion).

**Not resolved confidently.** Whether structural shapes produce readable error
messages at scale; whether beginners find the record/map split natural; whether
`json[key]` returning `Option` is teachable at stage 4 of the curriculum. These
are measurable and must be measured before implementation.

### 11.6 The shortest statement of the redesign

> **Data looks like JSON. Types stay static. A signature still tells the truth.**

### 11.7 Revision 3: consistency corrections (authoritative)

The sections below resolve the contradictions found in review. Where an earlier
sentence disagrees with this section, this section wins. Every rule here is
implemented and covered by a test in `crates/morrow-interpreter/src/lib.rs`.

#### A. Pipeline forms and bare references

| Form | Meaning |
|---|---|
| `x \|> f` | `f(x)` |
| `x \|> f(a)` | `f(x, a)` |
| `x \|> Mod.f(a)` | `Mod.f(x, a)` (module-qualified function) |
| `x \|> obj.m` | `obj.m(x)` |
| `x \|> obj.m(a)` | `obj.m(x, a)` |
| `x \|> .m(a)` | `x.m(a)`; the piped value is the receiver |

Precedence: `catch` (loosest) > `|>` > `??` > `||` > `&&` > comparison >
bitwise > shift > range > additive > multiplicative > cast > unary > postfix.
`|>` is left-associative. `??` is right-associative. The right side is a
reference or a call; `x |> a + b` is a parse error. The pipe is sugar: the
parser builds an ordinary call or method call, so the interpreter has no pipe
case. Evaluation is left to right: the left operand once, then the receiver
(for the method form), then the written arguments. Collection calls stay eager.

#### B. Record conversion and nominal identity

An anonymous record converts to a declared `type` only at a typed boundary
(annotation, parameter, return, field with a declared type) and only when the
field names and field types match exactly. Order does not matter. Extra or
missing fields are errors. A converted value keeps the nominal type from then
on; the conversion is not a cast and cannot pick a type by field shape at
runtime. Methods declared with `extend Point` also work on a structural record
whose fields match `Point`, because method resolution looks at the field set;
this does not give the value Point's nominal identity for assignment. Fields are
public in v1; there is no `private` rule to reason about yet.

#### C. Option and JSON null

- `Option.None` in a **record field** is omitted by the encoder.
- `Some(Json.Null)` is written as JSON `null`.
- A standalone `Option.None` is written as JSON `null`; information is lost by
design, so encode a record when absence must survive.
- Decoding a **missing** field uses the declared default (`.None` by default).
- Decoding an explicit `null` gives `None` for ordinary option types, but
  `Some(Json.Null)` for `Json?`, because there it is data.
- `Option<Option<T>>` is rejected. Encoding and decoding are symmetric for
  every case above; `Json.stringify` is not a second policy.

#### D. One JSON API

Public surface: `Json` (type), `Json.Null`, `Json.parse`, `Json.stringify`,
`Json.encode`, `Json.decode<T>`, and the accessors `has`, `text`, `int`,
`float`, `bool`, `array`, `object`, `at`, `require`, `asText`, `asInt`,
`asFloat`, `asBool`, `asArray`, `asObject`, `len`. Index and `at` return
`Option<Json>`. `encode` and `stringify` share one encoder; `encode` names the
intent, `stringify` names the output. `Value` is not a public type and the
lowercase `json.parse` API is removed. Numbers keep their source lexeme and are
never rounded; conversion is explicit.

#### E. Iteration and mutation

`for item in collection` binds an immutable copy of each element. A write to
the binding is a checker error (`M020`); a write to a nested field of the copy
is also an error. To change an element, use a place:
`items[index].field += 1`. Structural changes during a loop do not affect the
iteration sequence, which is fixed when the loop starts. Map iteration yields
`(key, value)` copies in unspecified order; `sorted()` gives key order. There is
no iterator invalidation because the loop holds copies.

#### F. `shape`

Removed from v1. It is not in the grammar, not parsed, and not mentioned as an
implemented feature. Inline anonymous record types are the v1 structural tool.
`shape` is a possible later addition, not a synonym for `type`.

#### G. Precedence and associativity

The table in §A is carried by `spec/grammar.ebnf` and the parser. `??` recurses
on the right, so `a ?? b ?? c` is `a ?? (b ?? c)`. `|>` loops on the left, so
`a |> f |> g` is `g(f(a))`. `?` is a postfix operator and binds tighter than any
binary operator. Comparison is non-associative: `a < b < c` is a parse error.
Unary operators are right-associative and bind tighter than `*`.

#### H. Enum payloads

Both forms are legal and may be mixed across variants, not within one variant:

```morrow
enum Shape {
    Circle(Float)                    // positional
    Rect { width: Float, height: Float }  // named
    Named(label: Text, size: Float)  // named inside parentheses
    Empty
}
```

A positional payload binds by position: `.Circle(radius) => ...`. A named
payload binds by field: `.Rect { width, height } => ...`. Named fields inside
`()` bind by position in a positional pattern and by name in a record pattern;
the checker uses the field order for the former. Construction mirrors the
declaration: `Shape.Circle(1.0)`, `Shape.Rect { width: 1.0, height: 2.0 }`,
`Shape.Named(label: "a", size: 1.0)`.

#### Implementation status

Implemented and tested: pipeline forms and precedence, record conversion and
structural methods, Option/JSON null policy, one JSON API, iteration copies,
enum payload forms, `view` parameter modes and read-view write rejection. Not
implemented: `shape`, traits, monomorphised generic functions, region/lifetime
checking, and the native backends. See `IMPLEMENTATION_STATUS.md`.
