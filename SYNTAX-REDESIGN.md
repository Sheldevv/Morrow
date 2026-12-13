# Morrow — syntax and data system redesign

Status: **design proposal, not a specification change, not implemented.**

This document does not change the language. It studies the current design,
compares three complete syntax directions, and recommends one. Nothing here is
in the compiler. `examples/` was rewritten in the recommended syntax as a
read-through test; the v0.1 programs are kept in `examples/v0.1/`, and the
reference toolchain still parses only v0.1.

How to read this document:

| Part | Question it answers |
|---|---|
| 1 | What does the repository actually contain? |
| 2 | What three syntax directions did I design? |
| 3 | Which direction wins, and on what evidence? |
| 4 | What is the recommended language, category by category? |
| 5 | How does the JSON-inspired data system work? |
| 6 | What do real programs look like in it? |
| 7 | What grammar, parser and compiler changes does it need? |
| 8 | How does a v0.1 program migrate? |
| 9 | What did I reject, and what still needs a test? |

---

## 1. What the repository contains

### 1.1 The design as written

The specification is unusually complete. The parts that matter for syntax:

- One semantics, three proof levels (inferred, checked, ruled). A program at
  level 3 is the same text as at level 1, with annotations added.
- `let` binds immutably, `var` binds mutably, and `mut T` is a **write view**,
  never a mutable variable. This is the best decision in the language.
- Values have value semantics. `Text`, `List`, `Map` copy in O(1) by
  copy-on-write; products copy when every field is copyable.
- `throws E` **is** `Result<T, E>`. One error type, not two.
- Capabilities (`Fs`, `Net`, `Clock`, `Args`) are parameters. Authority cannot
  be forged.
- Effects (`alloc`, `suspend`, `block`, `panic`, `unsafe`) are inferred and can
  be forbidden by a profile.
- Four declarations: `type` (product), `enum` (sum), `trait` (interface),
  `extend` (methods and conformances). No implementation inheritance.
- No `async`/`await`, no `null`, no truthiness, no implicit numeric conversion,
  no assignment as an expression, no token macros.
- Statements end at a newline, with a closed list of continuation rules.
  Semicolons are legal but removed by the formatter.

### 1.2 The design as built

`IMPLEMENTATION_STATUS.md` is honest. The reference toolchain implements a real
but small subset: functions, `let`/`var`, product types, enums, `distinct`,
aliases, `extend`, `Option`/`Result`, `List`/`Map`, closures, patterns, ranges,
`pure`, capabilities, contracts, `defer`, typed errors. It does not implement
traits, user generics, modules, concurrency, regions, FFI or native code.

The consequence for this proposal: **syntax that the compiler cannot run is not
free, but it is not fake either.** A proposal that only exercises implemented
features would not be a redesign of Morrow; it would be a redesign of the
subset. I use the full design as the target and say which parts are far away.

### 1.3 What actually hurts a beginner today

I read all nine examples and the twenty-three programs in
`spec/17-examples.md`. Five constructs carry most of the avoidable weight.

| Construct | Why it costs a beginner | Example from the repository |
|---|---|---|
| `&T` | One glyph, two meanings to learn (address of, and "read only"), and it appears in most signatures | `fn total(prices: &List<Money>)` |
| `List.of(...)` / `Map.new()` | A constructor call for the most common data in programming | `let shapes: List<Shape> = List.of(...)` |
| Type annotation to create an empty container | The annotation exists only to feed inference | `var counts: Map<Text, Int> = Map.new()` |
| Four spellings of "make a value" | `Point { x: 1 }`, `Shape.Circle(1.0)`, `Port(3)`, `List.of(1)` | `spec/17` §17.6, §17.7, §17.10 |
| `.collect()` after every lazy call | The beginner learns a word that means "now, really" | `people.filter(..).collect()` |

The last one is not a data-model problem. It is a pipeline problem, and the
recommended direction fixes it by making list operations eager and by adding one
pipe operator.

### 1.4 The opportunity

The specification says `List.of` and `Map.of` exist because there was no better
literal. There is a better literal, and every language that adopted one — Python,
JavaScript, Ruby, Swift, Go, Kotlin, Rust, Elixir — kept it. JSON-shaped data is
the most widely read data notation in the world. A language that can read and
write it natively removes a translation step that beginners pay for every day.

But JSON alone is not a data model. JSON has no types, no methods, no
distinction between "record with known fields" and "map with unknown keys", and
one number type. A design that stops at "JavaScript objects" would weaken
Morrow's central promise: a signature tells the truth.

So the redesign has one question to answer, and it is the question this document
spends most of its length on:

> Can one literal syntax serve a typed record, a dynamic map, and a JSON value
> without making them the same thing?

My answer is yes, with three rules:

1. **Shape comes from the keys.** Unquoted identifier keys make a **record**
   with known field types. Quoted keys make a **map** with one value type.
2. **Access is uniform.** `x.name` and `x["name"]` both work on both, so the
   beginner's first guess is right.
3. **JSON is a type, not the type system.** `Json` is a normal enum with
   constructors, methods and a decode path into static types.

---

## 2. Three complete directions

Each direction below is a coherent language, not a skin. The same feature set is
shown in all three, so the comparison is about syntax and not about power. Every
direction keeps: static typing, inference, capabilities, effects, typed errors,
views, structured concurrency, comptime and FFI.

### 2.1 Direction A — Plain

Priorities: the fewest symbols on screen, indentation blocks, no braces, no
semicolons, sentence-like declarations.

Rules:

- Blocks by indentation after `:`.
- `func` for a function, `let`/`var`, `type`/`record` for data.
- Data literals `[]` and `{}` (JSON rules from §5).
- Views: `read T` and `write T` (no glyphs at all).
- Option: `T?`.
- Errors: `throws`, `?`, `catch (e) { }`.
- Closures: `(x) => x * 2`.
- No statement terminator of any kind.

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
tax, and every editor must be trusted to keep indentation exact. This direction
is the easiest to read and the hardest to keep honest in diffs, generated code
and mixed-tab teams. It also costs a second parser mode, or the deletion of the
brace form that the current formatter and tests assume.

### 2.2 Direction B — Expressive

Priorities: density, pipelines, one-line programs, maximum composition, trailing
closures, optional chaining.

Rules:

- Brace blocks, expression bodies everywhere, `=>` for short functions.
- Data literals `[]` and `{}`.
- Views: `&T` / `mut T` (unchanged).
- Option: `T?`, with `?.` safe access and `a ?? b`.
- Errors: `throws`, `?`, `catch`.
- Pipe: `value |> f`, method shorthand `|> .len`.
- Trailing closure: `items.filter { |x| x > 0 }`.
- Type ascription `x as T`, destructuring in every binding.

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
    let admitted = guests
        |> .filter { |g| g.age >= 18 }
        |> .map { |g| "welcome, {g.name}" }
    admitted.each { |m| print(m) }
    print("{admitted.len()} of {guests.len()} admitted")
}
```

Reading: dense and fast for an expert. Writing: delightful, until you meet a
line you cannot scan. `?.`, `?`, `=>` and `|>` are four glyph operators with
different jobs, and two of them (`?` and `?.`) differ by one character with
unrelated meanings. This is the direction that most improves a 300-line file and
most hurts a 30-line one.

### 2.3 Direction C — Balanced (recommended)

Priorities: JSON-shaped ordinary data, braces and newline termination as today,
`var`/`let`/`mut` unchanged in meaning, one new glyph (`|>`), and a view keyword
that removes `&`.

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

Reading: the braces give the eye a strong frame, the data is JSON with types,
and the control flow is the same shape the specification already has. Writing:
almost the same keystrokes as B, with none of the glyph overload. The cost is
that it is not as terse as B and not as clean as A.

**Recommendation: C.** §3 gives the scores and §4 the rules.

---

## 3. Evaluation

Scores are 1 (poor) to 5 (excellent), judged against eleven criteria from the
brief. "v0.1" is the current language, kept as a baseline.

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

Why each score:

- **A loses on tooling.** Indentation needs a second token transform, a
  formatter that cannot be wrong, and generated-code and merge handling that
  editors get wrong. The specification already lists this as experimental for
  exactly this reason.
- **A loses on precision.** With `read T`/`write T` and no visible copy marker,
  the reader cannot see when a value is copied. C keeps `mut T` and adds
  `view T`, so the write case still looks different from the read case.
- **B loses on learnability.** `?` means "propagate" and `?.` means "ignore
  absence"; `!` means "assert" in other languages and must not exist here. The
  density is real, but a beginner cannot guess it.
- **B loses on predictability.** A pipe is only readable if every stage is a
  function of one argument, which pushes the whole standard library toward
  curried forms. That is a semantics change hidden in a syntax decision.
- **C loses on conciseness** to both, because it keeps `return`, braces and
  explicit `let`. It wins on the two criteria that decide whether a language is
  adopted at all: a beginner can read it, and a formatter can be exact.
- **v0.1 loses on learnability** because of `&T`, `List.of` and the annotation
  needed before `Map.new()`.

### 3.1 Where each direction is genuinely better

| Task | Best | Why |
|---|---|---|
| First ten minutes | A | No glyphs except `{}` and `[]` |
| A 200-line data pipeline | B | Pipes and trailing closures read top to bottom |
| Reviewing a diff | C | Braces survive reindentation and merge tools |
| Reading someone else's code | A, C | Keywords carry the meaning |
| Teaching views | C | `view T` and `mut T` are two words, one contrast |
| Teaching errors | A, C | `throws` and `catch` stay explicit |
| Generated code | C | Braces are unambiguous without indentation |

The decisive fact: A's advantage is real but it is a *formatting* advantage, and
C can adopt it later as an optional style, exactly as the current specification
plans (`style = "indent"`). C's advantages cannot be retrofitted onto A without
turning A into C.

---

## 4. The recommended language

This section walks every category in the brief and gives the rule for Direction
C. Rules marked **semantic** change meaning and are called out; everything else
is pure syntax.

### 4.1 Comments and source

Unchanged.

```morrow
// line comment
/// documentation for the next item
//! documentation for this module
/* block /* nested */ comment */
```

Source is UTF-8, LF on disk, no byte-order mark. The formatter writes four
spaces, no tabs, 100 columns, one statement per line.

### 4.2 Names and keywords

`let`, `var`, `mut`, `view`, `fn`, `type`, `enum`, `trait`, `extend`, `match`,
`if`, `else`, `for`, `while`, `loop`, `return`, `break`, `continue`, `throw`,
`throws`, `catch`, `defer`, `region`, `scope`, `spawn`, `use`, `pub`, `const`,
`static`, `comptime`, `unsafe`, `extern`, `distinct`, `dyn`, `pure`, `where`,
`requires`, `ensures`, `as`, `in`, `is`, `move`, `self`, `Self`, `true`, `false`.

Keyword changes from v0.1: **add** `view`; **remove** none. `mut` keeps both its
meanings (`var` for rebinding, `mut T` for a write view) and that distinction is
kept on purpose. 48 reserved words.

### 4.3 Variables and constants

```morrow
let name = "Alice"          // immutable binding
var score = 0               // mutable binding
score += 10

const MAX_SCORE = 100       // compile-time constant, type inferred
const TIMEOUT: Duration = Duration.seconds(30)
static VERSION: Text = "1.0"
```

Changes: the type annotation on `const` becomes optional (inferred from the
initialiser), because the initialiser is a literal in almost every case.
`static` rules are unchanged: immutable or synchronised.

Shadowing is allowed in an inner scope. Rebinding a `let` is an error with a
fix-it that swaps the keyword.

**Semantic note:** none.

### 4.4 Primitive values and text

Unchanged, except two additions.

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

Additions: `\{}` and `\}` escape a brace, and a format spec may use a name in
front of the colon for readability, `{price:.2f}` staying identical.

There is still no `String`/`str` split, no `null`, no truthiness, and no
implicit numeric conversion. Those are strengths.

### 4.5 Operators and assignment

Precedence is unchanged except for the new pipe. Tightest first:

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
| 11 | `==` `!=` `<` `<=` `>` `>=` `is` |
| 12 | `&&` |
| 13 | `\|\|` |
| 14 | `??` |
| 15 | `\|>` (left, lowest) |
| 16 | `catch` (postfix) |

Changes:

- **Ranges lose a glyph.** `0..<n` becomes `0..n` (exclusive); `0..=n` stays
  (inclusive). One less punctuation mark on the most common loop in the
  language, and it matches Python slicing and Rust's start-exclusive `Range`.
- **One pipe.** `x |> f` is `f(x)`. It exists because method chains cover "call
  on this value" but not "send this value into the next step", and because the
  alternative (`?.`, `!`, `.collect()`) is worse. The pipe takes exactly one
  call on its right, and the call must have one argument hole. Detail in §7.4.
- **`is` becomes the type test**, unchanged in meaning.
- Assignment stays a statement. `=` and its compounds are unchanged.

`&`, `^`, `|` stay unambiguous because unary `&` does not exist.

### 4.6 Blocks, statements and termination

Unchanged: newline-terminated statements, `;` accepted and removed, a closed
continuation list. Braces are the normative form. The indentation style stays an
optional project setting, and the redesign makes the transform easier because
`:` is no longer used for type ascription in expression position.

Two additions:

- A **trailing comma** is allowed in every list: parameters, arguments, fields,
  array items, match arms. The formatter inserts it in multi-line lists.
- A block whose last expression has a non-`Unit` type used as a statement gets
  `unused-value` unless written `_ = expr`. Unchanged from v0.1.

### 4.7 Types

```morrow
// A named record. Fields can have defaults; `pub` controls visibility.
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

// A structural type used inline. No declaration needed.
fn distance(a: { x: Float, y: Float }, b: { x: Float, y: Float }) -> Float =
    ((a.x - b.x) ** 2.0 + (a.y - b.y) ** 2.0).sqrt()
```

Rules:

- A record type is written `{ field: Type, ... }` and is **structural**. Two
  record types with the same fields are the same type. `type User = { ... }`
  gives that shape a name and a place to hang methods, but does not make it
  nominal.
- **Nominal identity comes from `distinct`.** That is the tool for "a `UserId`
  is not an `Int`" and "this `Port` is validated". The current design already
  has this tool; the redesign stops using nominal records for the beginner path
  and reserves nominality for the case where it protects an invariant.
- **Width subtyping, one way.** `{ name, age, admin }` is assignable to
  `{ name, age }` when the target is a read parameter or a `let`. This is what
  makes "pass a bigger object to a function that needs less" work, and it is
  what every dynamically typed language gives for free. It is restricted to
  positions where no write can occur, so a function cannot add a field the
  caller does not have.
- Records are `Copy` when every field is `Copy`, and copy-on-write otherwise.
  Order of fields is irrelevant for typing and fixed for layout.
- `Int`, `Float`, `Bool`, `Char`, `Text`, `Unit`, `Never`, tuples, fixed arrays
  `[T; N]`, slices behind a view, function types, `dyn Trait`, `Any` are
  unchanged.
- `Option<T>` gains the postfix sugar `T?`: `Text?` is `Option<Text>`. The sugar
  is a second spelling of the same type, printed as `Text?` by the formatter
  when it is short. There is still no `null` and no `?.` operator.
- Unions in a `throws` clause stay a comma list. `throws A, B` reads as a set,
  which is what it is.

**Semantic change:** records become structural. This is the one change in the
proposal that alters type identity, and §8 treats it as the migration risk it is.

### 4.8 Enums

Unchanged in shape.

```morrow
pub enum Shape {
    Circle(radius: Float)
    Rect { width: Float, height: Float }
    Empty
}
```

- Variants are namespaced: `Shape.Circle(1.0)` in value position, `.Circle(r)`
  when the expected type is known.
- Payloads are positional with names for documentation, or named fields.
- One change: a variant with one unnamed payload may also be constructed with
  the record form when the payload is a record, `Shape.Rect { width: 2.0,
  height: 3.0 }`, which is already the case in v0.1. No change.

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

// Named arguments, once the first one appears, all the rest are named.
let page = http.get(url, net, timeout: Duration.seconds(2))
```

Changes:

- **`view T` replaces `&T`.** A read view is the most common parameter type in
  a systems language, and it should not be a punctuation mark the reader has to
  decode. `view` is short, it is a word, and it pairs with `mut`:
  `view Text`, `mut Text`. The receiver rules follow: `self: view Point`,
  `self: mut Point`, `self: Point` (consuming).
- Parameters stay typed. Return types stay optional with a lint on public
  functions.
- `= expr` is still sugar for `{ return expr }`.
- Defaults, variadics and named arguments are unchanged.

**Semantic note:** none; `view` is a rename of `&`.

### 4.10 Closures and pipelines

```morrow
let double = |x| x * 2
let add = |a: Int, b: Int| -> Int { a + b }
let counter = || {
    var n = 0
    move || { n += 1, n }
}

let adults = people.filter(|p| p.age >= 18)
let names = people.map(|p| p.name)
let total = prices |> sum
```

Changes:

- **List operations are eager and return lists.** `.filter`, `.map`,
  `.sortedBy` return `List<T>`. There is no `.collect()` and no iterator type in
  the beginner path; the lazy iterator protocol still exists for `for` and for
  advanced code, but it is not required to read a pipeline. The compiler fuses
  a chain internally (a loop, one allocation), so the visible form is also the
  fast form.
- **The pipe `|>` sends a value into a one-argument call.** `x |> f` is `f(x)`,
  and `xs |> List.sum` is `List.sum(xs)`. It exists so that a name in the
  standard library can be a step without making every function a method.
- Capture rules, `move`, coercion to `fn`, and `dyn Fn` are unchanged.

**Semantic note:** eagerness is a performance and semantics change, recorded in
§8.

### 4.11 Objects, methods, traits

```morrow
type Counter = { count: Int, step: Int = 1 }

extend Counter {
    fn increment(self: mut Counter) {
        self.count += self.step
    }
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
code), `extend` for both inherent methods and conformances, orphan rule,
`dyn Trait` explicit.

One addition: a record may satisfy a trait structurally only through an
explicit `extend`, as today. Structural typing applies to data, not behaviour,
so the reader never has to ask "where is this method defined?".

### 4.12 Memory and views

```morrow
fn total(prices: view List<Money>) -> Money { ... }      // read view
fn push(item: Item, queue: mut List<Item>) { ... }       // write view
fn consume(self: Buffer) -> Bytes { ... }                 // ownership transfer

region scratch {
    var table: Map<Text, Int> = Map.new()
    // one bulk free at the closing brace
}

unsafe {
    // SAFETY: `header` points into a validated 16-byte mapping.
    let magic = Ptr.read(header)
}
```

Changes:

- `&T` becomes `view T`, as in §4.9.
- A **view is written where it is created** as well as in signatures, so a
  beginner can see the difference between a copy and a look: `let n =
  numbers.len()` (the receiver is borrowed for the call) versus
  `let first = numbers[0]` (a copy). The language service shows the inserted
  view as an inlay hint, as today.
- `region r { }`, arenas, unsafe blocks and the `SAFETY` comment rule are
  unchanged.

**Semantic note:** none. This is the current model with a readable spelling.

### 4.13 Errors

```morrow
type Port = distinct Int requires 1..=65535

fn parsePort(text: view Text) -> Port throws ParseError {
    let n = Int.parse(text)?
    if n < 1 || n > 65535 { throw ParseError("port out of range") }
    return Port(n)
}

fn main(fs: Fs) throws IOError {
    let text = fs.readText("config.txt")?
    let port = parsePort(text.trim()) catch (e) {
        print("bad port: {e}")
        return
    }
    print("listening on {port}")
}
```

Unchanged: `throws`, `?`, `throw`, `catch (e) { }`, `Option`, `Result`,
exhaustive `match`, panic for bugs only.

One addition: `catch` may omit the binding, `expr catch { fallback }`, when the
error is not needed. One word saved on the most common recovery path.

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

loop {
    let packet = socket.receive()?
    if packet.isFinal { break packet }
}

'outer: for row in grid {
    for cell in row {
        if cell.isBlocked { continue 'outer }
    }
}
```

Changes: `0..n` is exclusive (one glyph fewer). Everything else is unchanged:
`if` must be `Bool`, `match` must be exhaustive, `if let` and `while let` only,
labels with `'name`, `loop` may break with a value.

### 4.15 Pattern matching

```morrow
let description = match event {
    .KeyPress { key: 'q', modifiers } if modifiers.ctrl => "quit"
    .KeyPress { key, .. } => "key {key}"
    .MouseMove { x: 0..10, y } => "left edge at {y}"
    .MouseMove { .. } => "elsewhere"
    .Quit => "bye"
}

// Structural record pattern: no type name needed.
match user {
    { name, age: 0..18 } => "{name} is a minor"
    { name, age } => "{name} is {age}"
}
```

Changes: a record pattern without a type name is allowed because records are
structural. `..` ignores the remaining fields. Enum patterns are unchanged. A
match on `Json` uses its variants `.Null`, `.Bool`, `.Number`, `.Text`,
`.Array`, `.Object`. A nameless `{ .. }` arm is the exhaustive default only for
records, and it is a lint in a `Json` match because it hides a shape.

### 4.16 Modules and imports

Unchanged.

```morrow
use std.io
use std.fs.{Dir, File}
use std.http.Client as HttpClient
use crate.db.pool
pub use crate.db.pool.Pool
```

The file system is the module system, `use` imports names, `pub` exports them.
No `mod`, no `namespace`, no wildcard import in the beginner path.

### 4.17 Concurrency

Unchanged syntax, one readability addition.

```morrow
fn fetchAll(net: Net, urls: List<Text>) -> List<Page> throws HttpError {
    scope {
        let tasks = urls.map(|url| spawn { fetchOne(net, url) })
        var pages: List<Page> = []
        for task in tasks {
            pages.push(task.value()?)
        }
        pages
    }
}
```

`scope`, `spawn`, `par.map`, channels, `select` and cancellation keep their
current spelling. There is still no `async` and no `await`; suspension is an
inferred effect.

### 4.18 Compile-time programming

Unchanged in shape.

```morrow
comptime fn tabulate(n: Int) -> List<Int> = (0..n).map(|i| i * i)

@derive(Eq, Hash, Json, Debug)
type User = { id: UserId, name: Text }

@test
fn addWorks() {
    assert(add(2, 3) == 5, "2 + 3 must be 5")
}
```

Change: `@derive(Json)` is the same mechanism that `Json.decode<T>` uses, so a
type is serialisable by annotation or by the structural default. A record with
only JSON-representable fields needs no annotation at all.

### 4.19 What the syntax still refuses

| Refused | Because |
|---|---|
| `null`, `undefined` | `Option<T>` and `T?` already say it |
| `?.` and `!` | They hide control flow; `??`, `if let` and `match` are explicit |
| Truthiness | A condition is `Bool` |
| Implicit numeric conversion | The conversion is the bug |
| Assignment as an expression | One statement, one effect |
| Properties that run code on `.` | Field access stays free |
| Token macros | Tooling and errors degrade; typed derives cover the real uses |
| `static mut` | Data races by construction |
| Implicit conversion to `Json` from a variable | Only literals convert, and only when the expected type is `Json` |

---

## 5. The JSON-inspired data system

This is the heart of the proposal. The goal: ordinary data looks like JSON,
stays statically typed, and does not collapse into one untyped blob.

### 5.1 The four data concepts and how they differ

| Concept | Literal | Type | Keys | Field types | Grows | Typical use |
|---|---|---|---|---|---|---|
| **Array** | `[1, 2, 3]` | `List<Int>` | integer index | one type | yes | sequences |
| **Record** | `{ name: "Ada", age: 36 }` | `{ name: Text, age: Int }` | identifiers, fixed | per field | no | typed data, config, state |
| **Map** | `{ "ada": 36, "grace": 45 }` | `Map<Text, Int>` | any `Text` or `Int` | one type | yes | lookup tables |
| **JSON** | `Json.parse(text)` | `Json` | any string | dynamic | yes | external data, boundaries |

They are related in exactly three ways, and each relation is one rule:

1. **Shape comes from the keys.** Identifier keys make a record. Quoted keys
   make a map. A literal with mixed keys is an error with two fix-its (quote all
   keys, or name the record type).
2. **Access is uniform.** `x.name` is a field read on a record, and sugar for
   `x["name"]` on a map and on a JSON object. `x["name"]` is a field read on a
   record when the key is a literal and a map lookup otherwise. Both are total:
   a record field always exists at compile time, a map lookup panics only when
   the key is missing (and `.get` returns `Option`), a JSON lookup returns
   `.Null` for a missing key.
3. **Conversion is explicit, one way.** `Json.from(value)` converts any
   JSON-representable value. `Json.decode<T>(text)` converts text to a static
   type with a checked error. Nothing converts `Json` back to `T` implicitly.

The important consequence: **a record is not a map.** `{ name: "Ada" }` has type
`{ name: Text }`, `{ "name": "Ada" }` has type `Map<Text, Text>`. They print the
same and index the same, so a beginner's mental model is one idea ("an object"),
while the type checker keeps two facts ("known fields" and "unknown keys"). That
is the whole trick, and it is why the design does not need `Dynamic` in ordinary
code.

### 5.2 Arrays

```morrow
let numbers = [1, 2, 3, 4]        // List<Int>
var scores = [10, 20, 30]         // List<Int>
scores.push(40)
print(numbers[0])                  // 1
print(numbers.len())               // 4
print(numbers[0..2])               // [1, 2]  (a copy)
print(numbers.view(0..2))          // a read view, no copy
```

Rules:

- The literal is `List<T>`. `List.of(...)` stays available for the rare case
  where a call reads better, and `List.new()` is still how you ask for an empty
  list **with an annotation**: `var xs: List<Int> = []` is now the idiom, and
  `var xs = []` is the error `cannot infer element type` with the fix-it that
  writes the annotation.
- Element types must unify. `[1, "a"]` is an error with three fix-its:
  `List<Json>` (with literal conversion), a record type, or an enum.
- Fixed arrays keep their type `[T; N]` and their repeat literal `[0u8; 1024]`.
  The literal `[1, 2, 3]` takes the expected type: `[Int; 3]` where a fixed
  array is expected, `List<Int>` otherwise. This is context-directed, not
  coercing; the rule is "the literal has the type the context asks for, or
  `List` if it asks for nothing".
- Nested arrays are ordinary: `[[1, 2], [3, 4]]` is `List<List<Int>>`.
  Multidimensional indexing is `grid[1][0]`, left to right. A single
  `grid[1, 0]` is not syntax; one index, one element.
- Indexing checks bounds and panics with the index and the length in the
  message. `get(i)` returns `Option<T>`.
- Slicing `xs[a..b]` copies; `xs.view(a..b)` borrows. The two spellings make the
  cost visible, which is the point of the design.
- Iteration borrows. `for x in xs` does not copy the list, and `x` is a read
  view of each element in v0.2 (`Item` under `par`).
- Resizing: `push`, `pop`, `insert`, `remove`, `resize`, `clear`, `truncate`.
  All are amortised O(1) except `insert`/`remove` at the front, which are O(n)
  and documented as such.
- Representation: a `List<T>` is a header `(ptr, len, cap)` plus a heap buffer,
  copy-on-write. Passing it costs a header copy; the first write after a shared
  copy costs one O(n) reallocation. `--explain=cost` names that write.

`add` is **not** an alias for `push`. One verb per idea is the rule that keeps
the standard library learnable, and two names for one operation is the first
step toward a library where nothing can be found. A project that prefers `add`
writes three lines:

```morrow
extend List<T> {
    fn add(self: mut List<T>, item: T) { self.push(item) }
}
```

That is the right amount of friction: the alias is possible, local, and visible.

### 5.3 Records

```morrow
let user = {
    name: "Sheldi",
    age: 13,
    active: true
}

print(user.name)        // Sheldi
print(user["name"])     // Sheldi
print(user.age + 1)     // 14
```

Type: `{ name: Text, age: Int, active: Bool }`.

Rules:

- Fields are identifiers, separated by commas or newlines. A trailing comma is
  allowed. Field order is kept for layout, printing and JSON output; it is not
  part of the type.
- The type is inferred exactly: every field gets the type of its initialiser, and
  nothing is widened. `age: 13` is `Int`, not `Float` and not `Json`.
- A value can be given a type: `let user: User = { name: "Bob", age: 25 }`.
  Fields not listed take their declared default, or the literal is an error
  naming the missing field. A default makes the field optional in the literal,
  which is the readable way to express "optional property" without `null`.
- Mutation is field assignment on a `var`: `user.age += 1`. On a `let`, the
  assignment is an error with the fix-it that changes `let` to `var`.
- A nested object is a record inside a record:
  `{ name: "x", settings: { fullscreen: true, volume: 0.8 } }`.
- Copy: records copy by value when every field copies; otherwise they copy the
  copyable fields and share the copy-on-write ones. `let b = a` never aliases
  mutable data.
- A record with an unknown field at a typed position is an error listing the
  fields the type declares. That is the difference from JSON, and it is the
  reason a typed record is worth declaring.
- Access on an `Option<T>` is not sugar: `user.email.len()` is an error;
  `user.email?.len()` is not syntax. Write `match` or `if let` or `??`. This is
  deliberate and unchanged from v0.1.

**Semantic note:** a record type is structural, so a record value can be passed
where a shape is expected. Two consequences to state honestly: error messages
print the whole shape, which can be long, and adding a field to a public record
is a compatible change rather than a breaking one. Both are acceptable, and §9
records the mitigation (a `type` name is printed instead of the shape when the
value came from a declared type).

### 5.4 Maps and sets

```morrow
var ages = { "ada": 36, "grace": 45 }     // Map<Text, Int>
ages["linus"] = 17
ages.insert("barbara", 47)
print(ages["ada"])                         // 36
print(ages.get("nobody") ?? 0)             // 0
print(ages.len())                          // 4

for (name, age) in ages {
    print("{name} is {age}")
}

var ids: Map<Int, Text> = {}               // empty map, annotation required
var seen: Set<Text> = {}
```

Rules:

- Quoted keys make a map. Keys are `Text` or any integer type. Values unify.
- An empty `{}` is ambiguous, so an annotation or `Map.new()` is required; the
  error text says which.
- `m[k]` reads and panics on a missing key; `m.get(k)` returns `Option<V>`;
  `m.getOr(k, default)` returns `V`; `m[k] = v` inserts or replaces.
- Iteration yields `(key, value)` pairs in unspecified order. `m.sorted()` makes
  it deterministic, and the `--deterministic` profile makes the order
  insertion-based.
- `Map` is copy-on-write with value semantics, like `List`.
- A `Set<T>` uses the same literal `{}`? **No.** An empty `{}` cannot tell a map
  from a set, and guessing is exactly the class of rule this design avoids.
  `Set` is built with `Set.of(...)` or `Set.new()`, printed as `{...}` only in
  debug output. This is one place where the literal stops, and saying so is
  better than a special case.

### 5.5 JSON as a first-class type

```morrow
enum Json {
    Null
    Bool(value: Bool)
    Number(value: Float)
    Text(value: Text)
    Array(items: List<Json>)
    Object(fields: Map<Text, Json>)
}
```

`Json` is a normal enum with a normal API:

| Call | Result | Notes |
|---|---|---|
| `Json.parse(text)` | `Json throws JsonError` | one pass, no allocation per scalar |
| `Json.stringify(value, pretty: false)` | `Text` | compact by default |
| `json["name"]` | `Json` | `.Null` when missing; JSON semantics |
| `json.name` | `Json` | same, key sugar |
| `json.asText()` | `Text?` | checked conversion |
| `json.asInt()` | `Int?` | exact only when integral |
| `json.asFloat()` | `Float?` | |
| `json.asBool()` | `Bool?` | |
| `json.asList()` | `List<Json>?` | |
| `json.asMap()` | `Map<Text, Json>?` | |
| `json.has("name")` | `Bool` | presence, not truthiness |
| `json.require("name")` | `Json throws JsonError` | strict form |
| `Json.decode<User>(text)` | `User throws JsonError` | checked mapping to a static type |
| `Json.encode(user)` | `Text throws JsonError` | any `@derive(Json)` record |

Design decisions:

- **`json["name"]` on a missing key returns `.Null`.** That is the JSON
  behaviour, it keeps the beginner example working, and it is honest: a missing
  key and a null value are the same thing in JSON. Code that cares calls
  `.has` or decodes into a type, and the decoder reports the missing path.
- **`Json.decode<T>` reports a path.** `JsonError.MissingField(path: "user.email")`
  is the difference between a usable error and "invalid JSON". The decoder
  checks every field, reports the first failure with its path, and offers the
  fix-it that adds `= .None` or `= default`.
- **Numbers.** `Json` holds a `Float`, because that is what JSON specifies. A
  `Json` number that is integral decodes to `Int` exactly. Encoding an `Int`
  outside ±2^53 is `JsonError.NumberOutOfRange` unless the call asks for exact
  text (`Json.stringify(value, exactNumbers: true)`), which writes the integer
  digits. Silent precision loss is not allowed.
- **Unknown fields.** Decoding into a record is strict by default; unknown
  fields are an error listing them. `@json(ignoreUnknown)` opts out per type,
  `@json(name: "x")` renames a field, `@json(default)` uses the field default.
- **Serialisation of native records** needs no annotation when every field is
  JSON-representable: `Bool`, integers, `Float`, `Text`, `Option`, `List`,
  `Map<Text, _>`, records of those, and `Json` itself. A type with a capability,
  a view, or a function field is not serialisable, and the error names the
  field.
- **Performance.** Parsing allocates one buffer for the text and one node per
  composite value; strings are slices of the input when the input is a `view
  Text`, otherwise owned. Encoding writes into a reused buffer. `Json` is not a
  universal runtime value: it costs an enum tag and one allocation per
  composite, and `--explain=cost` reports it.

### 5.6 Decoding into typed records

```morrow
type User = {
    name: Text,
    age: Int,
    email: Text? = .None
}

fn loadUser(text: view Text) -> User throws JsonError {
    return Json.decode<User>(text)
}

fn main() throws JsonError {
    let user = loadUser("""{ "name": "Ada", "age": 36 }""")
    print("{user.name} is {user.age}")
    let again = Json.encode(user)
    print(again)
}
```

What happens inside `decode<User>`:

1. The decoder reads the record's fields in declaration order.
2. For each field, it looks up the JSON key (or the `@json` name), checks the
   variant, converts, and recurses for nested records.
3. A missing field with a default uses the default. A missing field without one
   is `JsonError.MissingField(path)`.
4. A wrong variant is `JsonError.WrongType(path, expected, found)`.
5. Extra keys are `JsonError.UnknownField(path)` unless the type opts out.

`decode` is generated at compile time from the type (a typed derive), so there
is no reflection and no runtime schema.

### 5.7 The literal conversion to `Json`

This is the one place where the design accepts a conversion, and the rule is
narrow on purpose.

```morrow
let config: Json = {
    name: "Morrow",
    version: 1,
    tags: ["language", "systems"],
    settings: { fullscreen: true, volume: 0.8 }
}

let mixed: List<Json> = [1, "two", true, { ok: false }]
```

Rule: **a literal** may have type `Json` (or `List<Json>` / `Map<Text, Json>`)
when the expected type asks for it. Each part is converted with `Json.from`.
No variable converts implicitly, so `let n = 1; let j: Json = n` is an error
with the fix-it `Json.from(n)`. The reason for the exception: without it, writing
a JSON document in Morrow needs a constructor on every node, and the most common
JSON-shaped program becomes unreadable. The reason for the restriction: a
literal has no identity or behaviour to lose, so the conversion cannot hide a
bug.

The alternative — `Dynamic`, `Any`, or untyped map literals — is rejected in §9.

### 5.8 When to use which

| The data is... | Use | Why |
|---|---|---|
| A sequence of one type | `List<T>` | Index, iterate, grow |
| A fixed set of named fields you control | record | Typed fields, defaults, methods |
| Keys chosen at run time | `Map<Text, V>` | Arbitrary keys, one value type |
| An invariant on a scalar | `distinct` | No accidental mixing |
| A case with different payloads | `enum` | Exhaustive match |
| Data from outside the program | `Json` | Validate at the boundary |
| Configuration or an API response | `Json.decode<T>` at the edge, records inside | One checked step |

The rule of thumb to teach: **parse at the edge, then use types.** `Json` lives
in the function that reads the file or the socket. The rest of the program uses
records and lists, where the compiler can help.

---

## 6. Real programs

All programs below are written in Direction C. They replace the programs in
`spec/17-examples.md` one for one. Files in `examples/` match the first ten.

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

    print(numbers[0])                 // 1
    print("first two: {numbers[0..2]}")
    print("total: {numbers.sum()}")

    for number in numbers {
        if number % 2 == 0 { print("{number} is even") }
    }

    var grid = [[1, 2], [3, 4]]
    grid[1][0] = 9
    print(grid[1][0])                 // 9

    var empty: List<Int> = []
    empty.push(1)
}
```

### 6.5 Objects and nested objects

```morrow
fn main() {
    let user = {
        name: "Alice",
        age: 20,
        active: true
    }
    print("Hello, {user.name}!")
    print(user["name"])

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
    if game.settings.fullscreen {
        print("fullscreen at volume {game.settings.volume}")
    }
}
```

### 6.6 JSON parsing and serialisation

```morrow
fn main() throws JsonError {
    let text = """
        { "name": "Morrow", "version": 1, "released": false,
          "tags": ["language", "systems"] }
    """

    let data = Json.parse(text)?
    print(data["name"].asText() ?? "?")
    print(data["tags"].asList()?.len() ?? 0)

    let output = Json.stringify(data, pretty: true)
    print(output)

    let config = { port: 8080, host: "localhost" }
    print(Json.encode(config))
}
```

### 6.7 Typed records

```morrow
type User = {
    name: Text,
    age: Int,
    email: Text? = .None
}

fn describe(user: User) -> Text = "{user.name} ({user.age})"

fn main() {
    let person: User = { name: "Bob", age: 25 }
    let inferred = { name: "Ada", age: 36 }

    print(describe(person))
    print(describe(inferred))       // the shape matches, so this is allowed

    var edited = person
    edited.age += 1
    print("{describe(edited)}, email {edited.email ?? "unknown"}")

    let admin = { name: "Grace", age: 45, role: "admin" }
    print(describe(admin))          // extra fields are allowed at a read position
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
        print("using default: {e}")
        -1
    }
    print("{good} {bad}")
}
```

### 6.13 Filesystem capability

```morrow
fn countWords(text: view Text) -> Map<Text, Int> {
    var counts: Map<Text, Int> = {}
    for word in text.splitWhitespace() {
        let clean = word.trim().toLower()
        if clean.len() == 0 { continue }
        counts[clean] = (counts.get(clean) ?? 0) + 1
    }
    return counts
}

fn main(fs: Fs) throws IOError {
    let text = fs.readText("examples/words.txt")?
    let counts = countWords(text)
    print("distinct words: {counts.len()}")
    print("morrow appears {counts.get(\"morrow\") ?? 0} times")

    for (word, count) in counts.sortedBy(|entry| entry.value).take(3) {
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

`morrow-gui` is a design sketch; the API is shown in shape only.

```morrow
use gui.{App, Button, Column, Element, Label, TextField}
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

`morrow-gfx` is a design sketch; the API is shown in shape only.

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
        // SAFETY: raylib owns the window; `InitWindow` is called once before any draw.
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
type User = {
    id: Int,
    name: Text
}

fn main() {
    print("{TABLE[7]}")          // 49
    print(Json.encode(User { id: 1, name: "Ada" }))
}
```

### 6.21 A realistic application

A reading-list CLI. It uses records, arrays, a map, JSON persistence, typed
errors, a capability, a match and tests. It is the program the curriculum in
`spec/19-learning.md` ends with, in the new syntax.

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

fn finish(library: mut Library, title: view Text) -> Int throws LibraryError {
    for book in library.books {
        if book.title == title {
            book.finished = true
            return 0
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

Written in v0.1, the same program needs: a nominal `Book` type, a nominal
`Library` type, `List.of`, a typed empty list, `.collect()` on the filtered
iteration, and `Json.encode` with a derive that must be declared on both types.
The new version has 36 fewer lines and no annotation that exists only for
inference.

### 6.22 The same program in Directions A and B

For a fair comparison, here is `main` from §6.21 in the other two directions.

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
    library
        |> .books
        |> .push({ title: "The Pragmatic Programmer", author: "Hunt", pages: 352 })

    finish(library, "The Pragmatic Programmer") catch { |e| print("could not finish: {e}") }

    let summary = stats(library)
    echo "{summary.finished}/{summary.total} books, {summary.pages} pages"
    save(fs, "library.json", library)?
}
```

The A version is the clearest. The B version compresses two lines into four and
introduces a method-reference form (`|> .books`) that needs its own explanation.
The C version is the middle, and it is the only one that is one edit away from
v0.1.

---

## 7. Grammar and implementation

### 7.1 Updated EBNF (changed rules)

This is the delta against `spec/grammar.ebnf`. Unlisted rules are unchanged.

```ebnf
(* ---------- types ---------- *)

type           = type_atom [ "?" ] ;                  (* T? = Option<T> *)
type_atom      = "view" type
               | "mut" type
               | "dyn" bounds
               | "fn" "(" [ type { "," type } ] ")" [ "->" type ]
                 [ "throws" type { "," type } ] [ "pure" ]
               | "(" [ type { "," type } ] ")"
               | "[" type ";" expr "]"
               | "[" type "]"                          (* slice, behind a view *)
               | "{" [ record_field { "," record_field } ] "}"   (* structural record *)
               | path [ "<" type_args ">" ] ;
record_field   = { attribute } visibility? ident ":" type [ "=" expr ] ;

(* ---------- functions ---------- *)

param          = [ "move" ] ident ":" param_type
               | "..." ident ":" type
               | "..." type ;
param_type     = type | "mut" type ;                   (* "view T" is a type_atom *)

(* ---------- statements ---------- *)

let_stmt       = "let" pattern [ ":" type ] "=" expr ;

(* ---------- expressions ---------- *)

expr           = pipe_expr ;
pipe_expr      = catch_expr { "|>" call_expr } ;
catch_expr     = coalesce_expr { "catch" [ "(" ident [ ":" type ] ")" ] block } ;
coalesce_expr  = or_expr { "??" or_expr } ;
(* ... and_expr, cmp_expr, bitor_expr, bitxor_expr, bitand_expr, shift_expr
   unchanged ... *)
range_expr     = additive [ ( ".." | "..=" ) additive ] ;
(* ... multiplicative, cast_expr, unary unchanged ... *)

postfix        = primary { call_suffix | index_suffix | field_suffix | "?" } ;
call_suffix    = "(" [ args ] ")" ;
index_suffix   = "[" expr "]" ;                        (* ranges allowed inside *)
field_suffix   = "." ident [ "(" [ args ] ")" ] ;
args           = arg { "," arg } [ "," ] ;
arg            = [ ident ":" ] expr ;

primary        = literal
               | "(" [ expr { "," expr } ] ")"
               | "[" [ expr { "," expr } [ "," ] ] "]"          (* list literal *)
               | "[" expr ";" expr "]"                          (* repeat literal *)
               | "{" [ field_init { "," field_init } [ "," ] ] "}"   (* record *)
               | "{" [ map_init { "," map_init } [ "," ] ] "}"      (* map *)
               | path [ "{" [ field_init { "," field_init } ] "}" ]
               | path [ "<" type_args ">" ] "(" [ args ] ")"    (* explicit type args *)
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

field_init     = ident [ ":" expr ] ;                  (* shorthand: { name } *)
map_init       = ( string | expr ) ":" expr ;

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

### 7.2 Tokenization

| New token | Notes |
|---|---|
| `\|>` | two characters, one token; `\|` followed by `>` |
| `view` | keyword (48 reserved words) |
| nothing else | `[]`, `{}`, `T?`, `..` already exist or are punctuation |

Removals: `..<` is no longer produced. The lexer maps it to `..` with a
deprecation diagnostic in edition 2027 and an error in edition 2030.

`T?` needs no lexer work: `?` is already a token, and type position decides
meaning.

### 7.3 Parsing and ambiguity

The design adds five ambiguities. Each has a deterministic rule, and each rule
is one function in the parser.

| Ambiguity | Rule | Lookahead | Failure mode |
|---|---|---|---|
| `{` record vs block | In a value position, `{` starts a record when the next two tokens are `ident :` or the next token is `}`; otherwise it starts a block | 2 | none; both forms are legal and distinguishable |
| `{}` empty record vs empty map vs empty block | In a value position, `{}` needs an expected type; the checker reports `cannot infer` with a fix-it | 0 | clear error, no silent choice |
| `{ "k": v }` map vs block | Same rule as records: a value position plus `string :` starts a map | 2 | none |
| `<` type arguments vs comparison | Type arguments are allowed only on a call path whose first segment is `UpperCamel` (a type or module name). `a < b` stays a comparison | 2 | `Foo<Bar>(x)` parses as a call; `a < b > (c)` stays a comparison |
| `..` range vs pattern rest | Context: pattern position binds a rest, expression position is a range | 0 | none |
| `.field` on a map | Not an ambiguity; the checker resolves by receiver type. A receiver whose type is `Any` or a type variable without a bound is an error naming both options | 0 | clear error |

The type-argument rule deserves the detail because v0.1 forbids explicit type
arguments at call sites. The redesign allows them **only** in the
`Type.function<T>(...)` shape, because that is where they carry information the
caller cannot otherwise supply (`Json.decode<User>`). Everywhere else the rule
stays: annotate the binding. The uppercase head makes the decision before the
parser sees the `<`, so no backtracking is needed.

Statement termination: unchanged. Record and map literals are bracketed, so a
newline inside them is already ignored by the existing depth rule. This is one
of the reasons to keep braces in the recommended direction: indentation plus
multi-line literals would need a second rule.

### 7.4 Operator precedence and the pipe

The pipe is the lowest-precedence binary operator, above only postfix `catch`.
It is left-associative and takes exactly one call on its right:

- `x |> f` is `f(x)`.
- `x |> f(a)` is `f(x, a)`: the value is the **first** argument.
- `x |> obj.m` is `obj.m(x)`.
- `xs |> .map(|x| x + 1)` is **not** syntax in the recommended direction.
  Method-reference shorthands need a placeholder rule, and placeholder rules
  are where pipelines become unreadable. Write `xs |> List.map(|x| x + 1)` or
  `xs.map(|x| x + 1)`.
- `a |> f |> g` is `g(f(a))`.
- `x |> f ?? d` parses as `(x |> f) ?? d`; `??` binds tighter than the pipe.

### 7.5 Formatting

- Four spaces, no tabs, 100 columns, LF.
- A list, record or map literal stays on one line when it fits in 100 columns and
  has at most five items; otherwise one item per line with a trailing comma.
- A record literal with more than three fields is always vertical. This is a
  formatter rule, not a language rule, and it makes diffs readable.
- `fn` bodies with one expression and no statement may use `=`, and the
  formatter converts `{ return x }` to `= x` when the body is one expression.
- Binary operators break **before** the operator; chains break before `.`.
- `|>` chains break before `|>` and align at the first pipe.
- The formatter never changes meaning and never changes a type annotation. It is
  the same tree in both the brace and indent styles.

### 7.6 Type inference

| Construct | Rule |
|---|---|
| `let x = [1, 2]` | `List<Int>` |
| `let x: List<u8> = [1, 2]` | elements check against `u8` |
| `let x = []` | error `cannot infer element type`, fix-it writes the annotation |
| `let x = { name: "a" }` | `{ name: Text }` |
| `let x: User = { name: "a", age: 1 }` | fields checked, defaults filled, missing field is an error |
| `let x = {}` | error `cannot infer`, fix-it offers `Map<Text, T>` with a hole |
| `let x = { "a": 1 }` | `Map<Text, Int>` |
| `[1, "a"]` | error; fix-its: `List<Json>`, record, enum |
| `f({ ... })` where `f` takes `User` | literal is checked against `User` (bidirectional) |
| `Json` expected | literal is converted node by node, §5.7 |
| `T?` sugar | printed as `Option<T>` in errors, accepted in source |

The algorithm is unchanged: bidirectional checking with local unification
variables, deferred defaults per statement, expected-type propagation. Two
additions: record-literal elaboration (infer field types, then unify with the
expected row) and literal-to-`Json` conversion, which is a typing rule, not a
coercion at run time.

### 7.7 Representation

| Value | Layout | Copy | Cost of first mutation after a copy |
|---|---|---|---|
| `List<T>` | `(ptr, len, cap)`, element stride | header copy, COW buffer | one O(n) reallocation |
| record | fields in declaration order, no tag | field-wise, COW for heap fields | one O(n) copy per shared heap field |
| `Map<K, V>` | open addressing, power-of-two capacity, 0.75 load | header copy, COW table | one O(n) rehash |
| `Json` | tag + 8-byte payload union; `Text` and collections are pointers | pointer copy, COW | one copy of the touched composite |
| `Set<T>` | map with unit values | same as map | same |
| `distinct T` | the representation of `T` | as `T` | as `T` |

Nothing here needs a garbage collector, and nothing here is hidden: the header
size is three words, and `--explain=cost` prints the COW check at the mutation
site. A native backend can keep this layout without a change to the language.

### 7.8 JSON interoperability semantics

| Direction | Rule | Error |
|---|---|---|
| Text to `Json` | `Json.parse` accepts strict RFC 8259; rejects trailing commas, comments, and `NaN` | `JsonError.InvalidSyntax(at, message)` |
| `Json` to text | `stringify` emits compact unless `pretty`; escapes control characters and quotes; keeps key order | `JsonError.NumberOutOfRange` for a non-exact integer |
| `Json` to record | `Json.decode<T>` checks every field, fills defaults, reports a path | `MissingField`, `WrongType`, `UnknownField` |
| Record to `Json` | `Json.encode` is generated from the type; `@json(name)` renames; `Option` maps to null or omission | `JsonError.NotSerializable(field)` |
| Number | stored as `Float`; integral values decode to `Int` exactly | out-of-range is an error, never a truncation |
| Null | `Json.Null`; `Option<T>` maps `None` to null on encode and null to `None` on decode | — |
| Duplicate keys | last one wins, and `--strict-json` makes it an error | `JsonError.DuplicateKey` |

### 7.9 What changes in the compiler

The estimates are relative sizing (S under a day, M a few days, L a week or
more), based on the current file sizes: parser 2.9k lines, checker 3.3k,
interpreter 2.6k.

| Layer | Change | Size |
|---|---|---|
| Lexer | add `view` keyword and `\|>`; map `..<` to `..` with a diagnostic | S |
| AST | record literal, map literal, structural record type, `view` type, `T?`, first-class pipe, optional `catch` binding | M |
| Parser | the six rules in §7.3; explicit type arguments on a path call; ranges | M |
| Formatter | literal layout, pipe alignment, `= expr` normalisation | M |
| Checker | structural rows with width subtyping; record-literal elaboration; map/record access resolution; `Json` built-ins; literal-to-`Json`; views renamed | L |
| Interpreter | record values as ordered fields; map literals; `Json` value with codec; `view` as the parameter mode | M |
| Runtime | COW buffers for `List`/`Map`/`Text` (already planned); JSON codec without reflection | L |
| Cranelift backend | layout of records and `Json`; no new language feature, but every new type needs a lowering | M |
| Diagnostics | new codes for the inference cases in §7.6; messages that print a record name instead of its shape | M |
| Docs and spec | chapters 01, 02, 05, 14, 17, 18, 19 and the grammar | M |

The single largest risk is not parsing. It is the checker: structural rows touch
unification, error rendering, coherence and separate compilation. That is why
§8 offers a nominal escape hatch and §9 lists the experiment that decides it.

---

## 8. Compatibility and migration

### 8.1 What stays exactly the same

`let`/`var`/`mut T`, `fn` and `= expr` bodies, `->`, type declarations with
`type X = { ... }`, `enum` and variants, `match` and patterns, `if`/`for`/
`while`/`loop`, `throw`/`throws`/`?`/`catch`, `Option`/`Result`, `region`,
`scope`/`spawn`, `pure`, capabilities, `defer`, contracts, attributes, strings,
interpolation, numbers, operators (except the pipe and `..`), comments,
newlines, modules, and every refusal in §4.19.

About 80% of a v0.1 program's lines are unchanged. The other 20% are mechanical.

### 8.2 What changes

| v0.1 | v0.2 | Kind | Automatic? |
|---|---|---|---|
| `&T` | `view T` | syntax | yes |
| `0..<n` | `0..n` | syntax | yes |
| `List.of(a, b)` | `[a, b]` | syntax | yes, when arguments are simple |
| `Map.of("a": 1)` | `{ "a": 1 }` | syntax | yes |
| `var m: Map<Text, Int> = Map.new()` | `var m: Map<Text, Int> = {}` | syntax | optional; `Map.new()` still works |
| `.collect()` after `filter`/`map` | removed | semantics | no; the call is deleted, and the type is already `List` |
| `Point { x: 1 }` on a record type | `{ x: 1 }` or `Point { x: 1 }` | both allowed | no change needed |
| record type identity is nominal | structural | semantics | no; a project may keep nominality with `distinct` |
| `&[T]` | `view List<T>` | syntax | yes |
| `fn f(self: &T)` | `fn f(self: view T)` | syntax | yes |
| `throws A, B` | unchanged | — | — |

### 8.3 What becomes unnecessary

`&` as a type constructor, `..<`, `List.of` for the common case, the typed empty
list annotation for `List` and `Map`, `.collect()` on eager operations, and
`@derive(Json)` on a record whose fields are all JSON-representable.

### 8.4 What needs new semantics

Four things, and they are the real work:

1. **Structural record types.** Unification, width subtyping, printing, and
   coherence need a row-based representation.
2. **Eager list operations.** `filter` and `map` return `List`, which changes
   inference for every chain. Lazy iteration stays available for `for` and
   `Iterator`, but the default changes.
3. **`Json` as a built-in type** with a codec generated from a type, including
   the number and null rules in §7.8.
4. **Literal-to-`Json` conversion.** One narrow coercion, deliberately limited
   to literals.

### 8.5 Migration strategy

- The change ships as **edition 2027**, opt-in per package in `morrow.toml`.
  Edition 2024 (the current one) keeps parsing v0.1 and gets the new syntax
  available for new files.
- `morrow fix --edition 2027` performs the mechanical rewrites in §8.2, marks
  each changed line in the diff, and refuses the two that need a decision
  (`.collect()` removal when the receiver is not a list, and structural widening
  in a public API).
- A `--compat=syntax` lint warns on v0.1 syntax in edition 2027, and
  `--compat=none` stops parsing v0.1 syntax entirely. The compiler supports the
  previous edition, as chapter 20 requires.
- Libraries that expose records in public APIs keep their field names; only the
  type identity changes, and the migration lint lists the call sites where a
  shape now matches a different type.

### 8.6 What remains for advanced users

Everything the beginner does not touch: `dyn Trait`, regions and arenas,
`Fn` types, variadics, `@layout(c)`, `unsafe`, `extern`, `distinct` with
`requires`, comptime, manual `Ptr`, and explicit `Map.new()`/`Set.of()`.

---

## 9. Trade-offs, rejected ideas, and what needs a test

### 9.1 The unavoidable trade-offs

1. **Structural records make error messages long.** Mitigation: print the
   declared type name when the value has one, and print at most three fields
   plus "and N more". Rust spent years on this problem; the proposal must be
   tested against the error corpus in `spec/15-tooling.md`.
2. **Structural records make API evolution quiet.** Adding a field to a record
   is compatible, so a consumer cannot rely on "no extra fields". Mitigation:
   `@closed` on a type that forbids extra fields at a typed position, and the
   JSON decoder stays strict by default.
3. **Two literals that look alike.** `{ name: "a" }` and `{ "name": "a" }` print
   the same but have different types. Mitigation: the incompatibility error
   shows both types side by side, and the formatter keeps the quotes, so the
   difference stays visible in source. This is the design's main readability
   risk and §9.4 is how to test it.
4. **Eager list operations allocate at each step.** Mitigation: the compiler
   fuses adjacent `map`/`filter` into one loop; the tooling reports the fused
   cost. If fusion fails, the program is correct but slower, never wrong.
5. **`view` is a breaking rename of `&`.** Mitigation: it is mechanical, it is
   an edition, and it removes the most-complained-about glyph.
6. **One narrow implicit conversion exists (`Json` literals).** Mitigation: it
   is literal-only, and the error for a variable is explicit.

### 9.2 Rejected: one untyped `Map<Text, Any>` object model

Why it is tempting: one object type, everything works, no annotations. Why it is
wrong for Morrow: a signature that says `{ ... }` would tell the reader nothing,
every field access would be a runtime check, `Json` and records would collapse,
and the language's central promise ("a signature tells the truth") would be
false. The four-concept model costs one paragraph to learn and keeps static
typing.

### 9.3 Rejected: `add` as an alias for `push`

Two names for one operation violates the one-idea-one-word rule, and the alias
would spread to every collection. `extend` gives the same convenience locally,
visibly and without a standard-library decision.

### 9.4 Rejected: `?.`, `!` and implicit null

They hide control flow, they make the `?` error operator ambiguous to a
beginner, and `Option` plus `match`/`if let`/`??` already covers every use. The
`T?` type sugar is kept because it is a type, not an operator, and it removes
`Option<Option<T>>` noise from signatures.

### 9.5 Rejected: making `Json` the universal value type

A language whose `Any` is JSON cannot represent functions, capabilities, views,
regions or resources, and every call would become dynamic. `Json` stays at the
boundary; records and enums do the work inside.

### 9.6 Rejected: indentation as the only style

It is the best-reading option (Direction A) and the worst to tool (mixed
indentation, generated code, merge conflicts). The current spec already makes it
an optional project setting, and this proposal keeps that. If the formatter
proves lossless over two years, the default can flip; the language does not
change.

### 9.7 Rejected: keeping `.collect()`

A word that means "now" is a word the beginner must learn before their first
pipeline works. Eager operations remove it. The cost is one allocation per step
in unfused code, which is measurable and fixable, unlike a concept the beginner
cannot unlearn.

### 9.8 What still needs experimentation

| Question | Experiment | Decision it unblocks |
|---|---|---|
| Do structural records produce acceptable errors? | Port 5,000 lines of examples, count errors over 20 lines | Structural vs nominal records |
| Does the record/map distinction confuse beginners? | 20 learners, read 20 snippets, ask "what is the type?" | Whether quoted keys should be required at all |
| Is eager `map`/`filter` fast enough? | Benchmark 50 fused and unfused pipelines against a loop | Whether a `.collect()`-free API is viable |
| Is `view T` better than `&T` in practice? | A/B a 500-line program with 10 readers | Keep or revert the rename |
| Is `json["missing"]` returning `.Null` safe? | Count the bugs in a 2,000-line JSON app with and without `.has` | `.Null` vs `Option` on JSON index |
| Does the pipe earn its glyph? | Count pipes in 10,000 lines of rewritten code; remove and remeasure | Keep or drop `\|>` |

These are the falsifiable risks. The proposal should not ship to a compiler
before the first four have answers.

---

## 10. Recommendation

**Adopt Direction C.**

1. **It is the strongest overall.** It scores highest on the eleven criteria
   because it never trades readability for density. Its closest rival, A, wins
   readability by a small margin and loses tooling and precision by a large one.
2. **It is easier for beginners** because the three things they meet first —
   arrays, objects, and JSON — are spelled the way every other source they have
   read spells them, and because `&T`, `List.of` and "annotate to infer" are
   gone.
3. **It is effective for experienced developers** because nothing was removed:
   views, regions, capabilities, typed errors, `dyn`, comptime, FFI and profiles
   all remain, with `view T` and `|>` as the only new reading habits.
4. **The data system fits because it separates four ideas without making them
   four languages.** A literal is a list, a record, a map or JSON. Access is one
   syntax. Conversion is explicit, with one narrow exception for literals. Static
   types survive, so a signature still tells the truth.
5. **Constructs that should change:** `&T` to `view T`, `..<` to `..`,
   `List.of`/`Map.of` to literals, ranges, `.collect()`, the typed empty
   container annotation, and record type identity (nominal to structural).
6. **Constructs that should remain:** `let`/`var`/`mut`, `throws`/`?`/`catch`,
   `match`, `extend`, `region`, `scope`/`spawn`, `pure`, capabilities, `unsafe`,
   attributes, newline termination, and every refusal in §4.19.
7. **The unavoidable trade-offs** are long error types for structural records,
   quieter API evolution, two similar object literals, one allocation per
   unfused pipeline step, and one edition of migration pain.
8. **What needs experimentation** is listed in §9.8. The first four determine
   whether the design is viable at all.

The shortest statement of the redesign:

> **Data looks like JSON. Types stay static. A signature still tells the truth.**
