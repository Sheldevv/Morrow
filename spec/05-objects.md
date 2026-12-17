# 05 — Objects, data and polymorphism

Status: **normative**. This chapter answers one question: what is the best way
to model a domain in a language that must serve beginners and systems
programmers alike? The answer is four declarations and no inheritance.

Records have a hybrid model. A record literal with no annotation is structural:
`{ x: 1, y: 2 }` has the anonymous type `{ x: Int, y: Int }`. `type Point = {
... }` declares a **nominal** product type. The anonymous value converts to
`Point` at a typed boundary only when every field matches exactly, and the
conversion is not a cast or a subtype. Traits, `dyn` and inheritance below are
design-only unless [IMPLEMENTATION_STATUS.md](../IMPLEMENTATION_STATUS.md) says
they are implemented.

## 5.1 The four declarations

| Declaration | Kind | Semantics | Cost |
|---|---|---|---|
| `type X = { }` | product | nominal, value, inline | layout only |
| `enum X { }` | sum | nominal, value, tagged | tag + payload |
| `trait X { }` | interface | nominal, open, no state | vtable if `dyn` |
| `extend X : T { }` | conformance | adds methods / implements a trait | static |

Everything else in object-oriented programming is built from these four. The
deliberate absence is **implementation inheritance**.

### 5.1.1 Anonymous records, nominal types and methods

```morrow
type Point = { x: Int, y: Int }

let raw = { x: 3, y: 4 }          // type: { x: Int, y: Int }
let point: Point = raw            // exact match: converts at the typed boundary

// let bad: Point = { x: 3 }      // error: missing `y`
// let worse: Point = { x: 3, y: 4, z: 5 }  // error: extra `z`
```

- A literal field may be written `x: 1`, `"x": 1`, or `x` (shorthand for
  `x: x`). The quotes are a spelling; both produce a record, never a map.
  Only a bare name can be shorthand, and `{ name }` is a record in expression
  position; a block used as an expression is written with a statement inside.
- Dot access `point.x` and a **fixed** text key `point["x"]` reach a field. A
  runtime key is an error on a record; use `Map` for that.
- A record type is written only as the body of `type Name = { ... }`. An inline
  structural type in a signature (`fn f() -> { x: Int }`) is **not** 0.3
  syntax; give the type a name. Braces in a type position start a map type:
  `{Text: Int}` means `Map<Text, Int>`. A one-field record keeps its product
  meaning when its field name is lowerCamel, as in `type Counter = { value: Int }`.
- `type Index = {Text: Int[]}` aliases `Map<Text, List<Int>>`. Use a record when
  the field names are fixed in the source, and a map when keys are values.
- An `extend` method applies to a structural value when the receiver's field set
  matches the method's receiver type exactly. The method does not make the value
  nominal.
- Two declared types with the same fields stay distinct. Passing a `Point` where
  `Vec2` is expected is an error even if the layout is identical.
- A record with no expected type keeps its structural type; printing or storing
  it never guesses a declared name.
- JSON-shaped data uses the predeclared `Json` type, not a record and not a map.
  `Json.parse` returns `Result<Json, JsonError>`; use `?` or `catch`. Indexing a
  `Json` returns `Option<Json>`, where a missing key is `.None` and an explicit
  JSON null is `.Some(Json.Null)`. There is no public `Value` type. See
  [14](14-stdlib.md#146-json-the-worked-example).

```morrow
pub type Vec2 = { pub x: Float, pub y: Float }

pub enum Event {
    Click { at: Vec2, button: Button }
    Key { code: KeyCode, pressed: Bool }
    Close
}

pub trait Widget {
    fn measure(self: view Self, available: Vec2) -> Vec2
    fn draw(self: view Self, canvas: mut Canvas)
    fn children(self: view Self) -> view List<dyn Widget> { [] }
    fn onEvent(self: mut Self, event: view Event) -> Handled { .Ignored }
}
```

`dyn Widget` costs two pointers and one indirect call per method, which is the
same cost as a C++ virtual call and the same cost as a Java interface call. The
difference is that the programmer wrote `dyn` and the compiler can tell them the
cost.

## 5.2 Why there is no implementation inheritance

This is the largest thing Morrow refuses, so it gets the longest argument.

**The problem.** Implementation inheritance bundles four independent decisions
into one keyword: layout reuse, behaviour override, subtyping, and construction
chaining. Each has a different correct answer.

**Option A: classical inheritance** (`class Dog extends Animal`). Familiar.
Enables framework-style reuse. Costs: the fragile base class problem (a base
class change silently breaks subclasses), diamond ambiguity with multiple
inheritance, constructor and destructor ordering puzzles, `super` calls that
make control flow non-local, and a semver trap: adding a method to a base class
can break a subclass that already had that name. It also makes devirtualisation
and layout optimisation hard because the layout is open.

**Option B: single inheritance of implementation, multiple of interface**
(Java, C#, Swift, Kotlin). Removes the diamond. Keeps the fragile base class,
the `super` chain, and the semver trap. Kotlin and Swift both ended up telling
users to prefer composition and protocols; the language still has to support the
inheritance it shipped.

**Option C (chosen): no implementation inheritance.** Reuse comes from three
cheaper mechanisms:

1. **Default methods on traits** — shared behaviour without shared state, and
   without a fragile base class: a default method can be overridden but cannot
   reach into subclass state.
2. **Composition plus explicit forwarding** — a wrapper holds the inner value
   and forwards the methods it wants. Three lines per method, and every
   delegation is visible in the source.
3. **Sum types** — the cases of a domain are enumerated, not subclassed.
   Adding a case is a compile error at every `match`, which is exactly the
   review you want.

The cost is real and stated plainly: some framework designs (deep widget
hierarchies, template-method patterns, ORM base classes) need mechanical
forwarding that inheritance would write for you. [21 §21.4](21-tradeoffs.md#214-no-implementation-inheritance)
weighs this and names the alternative we would adopt if the ecosystem proves us
wrong: a `delegate` clause in `extend` blocks, not inheritance.

```morrow
// Composition, the Morrow way.
pub type Padded = { inner: Button, padding: Float }

extend Padded : Widget {
    fn measure(self: view Padded, available: Vec2) -> Vec2 {
        let inner = self.inner.measure(available - Vec2(padding, padding) * 2.0)
        return inner + Vec2(self.padding, self.padding) * 2.0
    }
    fn draw(self: view Padded, canvas: mut Canvas) {
        canvas.save()
        canvas.translate(self.padding, self.padding)
        self.inner.draw(canvas)
        canvas.restore()
    }
    fn onEvent(self: mut Padded, event: view Event) -> Handled {
        return self.inner.onEvent(event)      // explicit forwarding, one line
    }
}
```

Notice what the reader learns: `Padded` has exactly the behaviour written here.
There is no hidden base class, no `super` call reaching an ancestor three levels
up, and no question about initialization order.

## 5.3 Constructors, classes and invariants

There is no `new` keyword. A product type can be constructed with a literal,
with a `class` header's automatic constructor, or with a declared
`constructor` or `init` block. `class`, `data class` and `type` share one
nominal product model with value semantics; `class` is a declaration style,
not a separate type category. Validation can still live in a named function:

```morrow
pub type Email = distinct Text

extend Email {
    pub fn parse(text: view Text) -> Email throws ValidationError {
        let trimmed = text.trim()
        if !trimmed.contains('@') { throw ValidationError.missingAt(trimmed) }
        return Email(trimmed)               // legal here: same module
    }
}

class Account(owner: Text, balance: Int = 0) {
    history: List<Int> = []
    init {
        if self.balance < 0 { panic("negative balance") }
    }
    fn canWithdraw(amount: Int) -> Bool { self.balance >= amount }
    fn deposit(self: mut Account, amount: Int) {
        self.balance += amount
        self.history.push(amount)
    }
}

class Session {
    token: Text
    constructor(token: Text) {
        self.token = token
    }
}
```

The declaration styles have one meaning:

- **Type-style** (`type Vec2 = { x: Number, y: Number }`) declares fields and
  keeps literal construction. `extend Vec2 { ... }` adds methods only; it
  cannot add fields or change layout.
- **Automatic constructor** (`class Rectangle(width: Float, height: Float)`)
  turns header parameters into public fields in order and into the automatic
  constructor's parameters. Defaults are allowed. The trailing body is
  optional.
- **Automatic constructor with `init`** runs field defaults in declaration
  order, assigns the header parameters, then runs `init` once with a mutable
  `self`.
- **Custom constructor** (`class { constructor(...) { ... } }`) binds
  parameters, binds `self` as a mutable place, and runs the body. Every field
  without a default must be assigned on every path (`T034`). A class with a
  `constructor` cannot be built with a struct literal (`T034`).
- **`data class`** is a synonym for `class`.
- **Methods** declared in a class body or an `extend` body share one method
  table. A method may omit its receiver parameter; the receiver is then an
  implicit read-only `self: view Target`. Mutation needs an explicit
  `fn f(self: mut Target, ...)` receiver and a mutable place at the call site.
- **Constructor delegation** (`this(...)` inside a constructor) is not
  implemented. Constructors can call helper functions and constructors of other
  types.

`@struct` and `@cstruct` are attributes on product declarations, not a separate
declaration category. `@struct` asserts declaration-order fields and value
semantics. `@cstruct("CName")` and `extern c type CName = { ... }` imply
`@struct`, restrict fields to C-compatible types (`T016`), and record C ABI
intent; writing `@struct` with either reports `P0025`. FFI calls are not
implemented and the native backend does not emit layouts yet, so no padding or
ABI offset is promised. Custom conversion hooks are an unresolved design and
none is implemented (see `docs/types-and-classes.md`).

- **O-1.** A `distinct` type's constructor is visible only in its defining module.
  This is how validation is enforced structurally rather than by convention.
- **O-2.** A product type with all-`pub` fields can be built with a literal from
  anywhere, unless it declares a `constructor`. If a field is private,
  external code must use a declared constructor or `Default`.
- **O-3.** Field defaults (`label: Text = ""`) make `Type { x: 1, .. }` legal;
  all non-defaulted fields are required. A missing field is an error listing the
  missing names.
- **O-4.** No field is ever read by calling code: `p.x` is a load, not a getter.
  This is why there are no properties. A computed value is a method and looks
  like one.
- **O-5.** Construction of a product type whose fields are all private is
  impossible outside the module, even with a literal. Libraries expose
  `Type.new(..)`, `Type.parse(..)`, or a declared `constructor` and can keep
  invariants.

Mutating methods take `mut Self` and therefore require a mutable place at the
call site:

```morrow
var account = Account.open(owner)?
account.deposit(100)      // deposit(self: mut Account, amount: Money)
let closed = account.close()   // close(self: Account) consumes
// account.deposit(1)          // error: `account` was moved
```

## 5.4 Polymorphism, and what each kind costs

Generic **types** (`List<T>`, `Map<Text, Int>`, nested combinations) work in the
reference compiler. Generic **functions** with type parameters are parsed and
checked syntactically, but monomorphisation is not implemented; a generic
function body is reported as not yet supported. Trait objects (`dyn`) remain
design-only. Do not read the static-dispatch row below as a working feature.

| Form | Syntax | Dispatch | Code size | Use when |
|---|---|---|---|---|
| Generic (static) | `fn f<T: Draw>(x: T)` | none, monomorphised | grows per type | hot paths, no shared code needed |
| Trait object | `dyn Draw` | vtable, indirect | one copy | heterogeneous collections, plugins |
| Sum type | `enum Shape` | tag switch | one copy, branch | closed set of cases |
| Closure | `dyn Fn` or `<F: Fn>` | indirect or none | one copy | callbacks |
| Dynamic data | `Json` | checked accessors | one copy | JSON, configuration, scripts |

**O-6.** The choice is always visible in the type. The compiler never silently
boxes a generic into a trait object, never silently monomorphises a `dyn`, and
never inserts a dynamic check.

**O-7 (devirtualisation).** When the concrete type of a `dyn Trait` is provable
at the call site (a local construction, a `dyn` created and used in the same
function, a profile-guided single-implementation site), the optimiser replaces
the indirect call with a direct one and, if all methods are visible, may remove
the vtable allocation. This is an optimisation, reported by
`--explain=devirtualize`, never a semantic promise.

### Trait details

```morrow
pub trait Iterator {
    type Item
    fn next(self: mut Self) -> Option<Self.Item>

    fn map<B, F: Fn(Self.Item) -> B>(self: Self, f: F) -> Map<Self, F>
        where Self: Sized
    { Map { inner: self, f: f } }
}
```

- **O-8 (supertraits).** `trait Draw : Widget + Debug` requires implementors to
  implement the supertraits. Upcasting `dyn Draw` to `dyn Widget` is allowed
  (`S-4`).
- **O-9 (associated types)** are the only form of type-level abstraction over
  the implementor. They are preferred to extra type parameters, because they
  keep call sites readable and inference local.
- **O-10 (sealed traits).** `@sealed` on a trait means conformance is allowed
  only inside the defining package. Used for exhaustive extension points, where
  a downstream implementor would break exhaustiveness.
- **O-11 (object safety).** Generic methods and `Self`-returning methods block
  `dyn`. The error names the offending method and offers two fixes: make the
  method generic-free, or use a generic parameter instead of `dyn`.
- **O-12 (no negative reasoning).** There are no negative impls and no
  "this type is not X" bounds. Adding a conformance must never silently change
  the meaning of existing code, and negative bounds break that.
- **O-13 (coherence and orphans).** A conformance lives with the type or the
  trait, in the same package. This is what makes separate compilation and
  inference predictable, and what makes "which impl applies?" answerable without
  scanning the world.

### Operators are traits, and only traits

| Operator | Trait | Required law |
|---|---|---|
| `a + b` | `Add<Rhs>` | associative if documented as a monoid |
| `a - b` | `Sub<Rhs>` | inverse of `Add` |
| `-a` | `Neg` | `-(-a) == a` |
| `a * b` | `Mul<Rhs>` | associative if documented |
| `a / b` | `Div<Rhs>` | `a / b * b + a % b == a` for integers |
| `a[i]` | `Index<I>` / `IndexMut<I>` | bounds check or documented proof |
| `a == b` | `Eq` | reflexive, symmetric, transitive |
| `a < b` | `Ord` | total order consistent with `Eq` |
| `for x in a` | `IntoIterator` | iteration order documented |
| `format("{a}")` | `Display` | no side effects |

**O-14.** Operator overloading is allowed only by implementing these traits;
there is no `operator+` declaration, no custom precedence, and no overloading of
`=` or `&&`/`||`. Assignment is a statement, not an operator, so it cannot be
overloaded at all.

**O-15.** There is no `Deref` coercion. A value does not silently become another
type through a chain of user-defined derefs at a call site. Views are inserted only at call
boundaries and only from the same type (`T` → `view T`/`mut T`, `02 S-7`). A
function that reads a list takes `view List<T>`; there is no slice coercion.

### Derives

```morrow
@derive(Eq, Hash, Show, Clone, Default, Json)
pub type User = {
    pub id: UserId
    pub name: Text
    @json(name: "created_at")
    pub createdAt: Timestamp
}
```

- `Eq`, `Ord`, `Hash`, `Clone`, `Copy`, `Default`, `Debug`, `Show`, `Display`,
  `Json`, `Error`, `Iterator` are built-in derives with specified expansions.
- **O-16.** Derives are typed, hygienic and inspectable: `morrow expand` prints
  the generated code with source spans, and errors in a derive point at the field
  that caused them. User-defined derives exist ([08 §8.4](08-comptime.md#85-typed-derives))
  and produce typed AST, never tokens.
- `Debug` is for developers (`Type { field: 1 }`), `Display` for users
  (`Error: file not found`). Deriving both is allowed; deriving `Display` for a
  product type is a lint, because user-facing text should be written, not
  generated.

## 5.5 Identity and reference semantics

Morrow has no reference types and no implementation inheritance (`class` is a
product declaration style). Identity is a *handle*, and the
handle says what it costs:

```morrow
// Shared identity, garbage collected, thread-safe if the node is Shareable.
let root = Shared.new(Folder { name: "root", entries: List.new() })
let child = Shared.new(Folder { name: "docs", entries: List.new() })
root.entries.push(.Folder(child))

// Single-threaded identity with deterministic destruction.
let cache = Rc.new(Cache.new())
let a = cache.clone()          // refcount +1, no data copy

// A unique object with no sharing at all.
let buffer = Box.new(Buffer.withCapacity(4096))
```

- **O-17.** `Shared<T>` and `Rc<T>` are copyable handles; copying the handle
  does not copy the value. `ptrEq(other)` compares identity, `==` compares
  values if `T: Eq`.
- **O-18.** Mutation through a shared handle requires the *inside* to be a
  synchronised or checked cell: `Shared<Mutex<State>>`, `Rc<Cell<State>>`. A
  `Shared<T>` where `T` is plain data is read-only. This is the same uniqueness
  rule as [03 M-4](03-memory.md#the-borrow-rules), lifted to the heap.
- **O-19.** No general-purpose `Weak` in `Rc`; a `Weak` exists only in std for
  `Rc` (not `Shared`) and is documented as a cycle-breaking tool. Cycles in
  `Shared` are collected by the GC, which is the recommended structure for
  parent pointers.

The honest trade-off: an object graph in Morrow needs `Shared<Mutex<...>>`
where C# would write `class` and one lock. The Morrow version names the lock and
the sharing, which is more typing and strictly more information. Chapter
[22 §22.3](22-limitations.md#223-object-oriented-ergonomics) records this as the cost of removing
inheritance and implicit references.

## 5.6 Data-oriented programming

Data-oriented design is not a paradigm bolted on; it is what the type system
already wants.

```morrow
@derive(Table)
type Particle = {
    position: Vec2
    velocity: Vec2
    life: Float
}

let particles = Table<Particle>.withCapacity(10_000)
particles.position[0] = Vec2(10, 20)     // struct-of-arrays column
for i in particles.rows() {              // index-based, no aliasing
    particles.velocity[i] += gravity * dt
}
```

- `@derive(Table)` is a built-in derive that generates a companion struct-of-
  arrays type with one `List<Field>` per field and a `rows()` index range. It is
  a design sketch in v0.1: the generated shape is specified, the exact API is
  not frozen.
- Layout control: `@layout(c)` (C-compatible, specified in [11](11-ffi.md)),
  `@layout(packed)`, `@layout(align(N))`, `@layout(soa)` (arrays of fields for
  SIMD-friendly access).
- Arrays of product types are contiguous; iterating `for p in particles` gives
  `view Particle` values in order, which is the cache-friendly default.

## 5.7 Visibility

| Declaration | Visible in |
|---|---|
| (none) | the current file only |
| `pub(package)` | the current logical package, or the current file's default package when no `package` declaration is present |
| `pub` | everyone who can import the file, package or dependency |

Package APIs export `pub` and `pub(package)`; external dependencies export
`pub` only. Using a hidden declaration through a file import, package import,
namespace alias, qualified path or glob reports `T012`. A namespace alias never
bypasses visibility. Project-wide discovery in `project` and `hybrid` modes
also respects visibility. The organization modes and package identity rules are
in [12 §12.2](12-modules.md#122-modules-oop-modes-and-logical-packages).

**O-20.** There is no `protected`, no `friend`, no `internal` keyword, and no
visibility that depends on inheritance. Three levels cover every case the review
of real codebases found; a fourth is a sign the module boundary is wrong.

## 5.8 The "class" question, answered

A reader coming from Java asks: "Where is my class?"

A class in Java bundles state, behaviour, identity, subtyping and construction.
Morrow unbundles them:

| Java class feature | Morrow |
|---|---|
| fields | `type` fields or `class` header/properties |
| methods | class body or `extend` |
| interface | `trait` |
| `extends` | composition + forwarding |
| `implements` | `extend T : Trait` |
| identity | `Shared<T>` / `Rc<T>` |
| `new` | `Type { .. }`, `Type(...)` or a `constructor`/`init` block |
| `private` fields | unmarked fields |
| `final` class | `@sealed` trait or no `dyn` |
| `static` members | module-level `fn`/`const` |
| anonymous class | closure or `dyn` object with a local type |
| `instanceof` | `match` on an enum, or a checked `Json` accessor |

The `class` and `data class` forms bundle fields, constructors and methods as
syntax over the same four declarations; they add no inheritance or reference
identity. Every row is a smaller concept than a Java class, and the whole table
is four declarations. The cost is verbosity in designs that lean on inheritance for
code reuse; §5.2 and [21](21-tradeoffs.md#214-no-implementation-inheritance) accept that cost openly.
