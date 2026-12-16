# 17 — Code examples

Status: **illustrative**. Chapters 01–08 define the language; this chapter shows
how it reads in practice. All four execution models use the reference checker
in `crates/morrow-semantics`; the interpreter is the semantic reference. The
toolchain supports the core syntax and data system but not traits,
monomorphised generic functions, `comptime`, `@derive`, regions, `spawn`, FFI or
the package APIs below.

**Classification.** A block marked **Current v0.3** is valid for the reference
toolchain in this repository. A block without that mark is an **illustrative
design sketch** or an **API sketch**, not an executable example, even when parts
of it are valid today. The 31 current programs are in `examples/`; all 31 are
listed in [`examples/manifest.tsv`](../examples/manifest.tsv); 29 run with
expected output and `python3 tools/check_examples.py` checks them.
`examples/models.morrow` is the shared-core conformance program.
`examples/assets.morrow` is type-checked there and built with an embedded asset
in the CLI tests. This
chapter does not claim that all of its blocks run.

All Morrow blocks are checked by `tools/check_spec.py` for forbidden constructs
(`&mut`, `impl`, `async`/`await`, `Vec`, `String`, `::`, `pub struct`, semicolons)
and for balanced delimiters. That is a syntax hygiene check, not a compile or run
of the chapter.

Two conventions used throughout:

- Views are created by the compiler at call boundaries, so no `&` appears at a
  call site. `f(x)` passes a read view if `f` takes `view T`, and a write view if it
  takes `mut T`.
- Capabilities (`Fs`, `Net`, `Clock`, `Args`, `Dyn`, `Assets`, `Stdin`, `Stdout`, `Stderr`) are `Copy` handles
  passed by value. Copying a handle copies permission, not authority beyond its scope.

---

> **Redesigned syntax.** The core examples use the syntax implemented today:
> `view T`, `T?`, `..` and `..=`, `|>`, list literals, object literals, map
> literals and `Json`. Programs that use traits, generics, `comptime`, regions,
> `spawn`, FFI or package APIs are design sketches for later phases, as their
> text says. Runnable examples live in [`examples/`](../examples).

## 17.1 Hello, world

**Current v0.3** (the same program as `examples/hello.morrow`).

```morrow
fn main() {
    print("Hello, world!")
}
```

`print` writes a line to `Stdout`, granted by default in `app` and `script`. In
`profile core` there is no stdout and `print` is not in scope.

## 17.2 Variables and constants

```morrow
const MAX_SCORE: Int = 100
const GREETING: Text = "Hello"

type Point = { x: Int, y: Int }

fn main() {
    let name = "Alice"           // immutable binding, type Text
    var score = 0                // mutable binding, type Int
    score += 10

    let ratio = (score as Float) / (MAX_SCORE as Float)
    print("{GREETING}, {name}. Score {score}/{MAX_SCORE} ({ratio:.0%})")

    let (x, y) = (1, 2)
    let Point { x: px, y: py } = Point { x: 3, y: 4 }
    print("tuple {x},{y}; point {px},{py}")
}
```

No implicit numeric conversion by default: `score / MAX_SCORE` is integer
division. Write an explicit `as Float` conversion or enable a leniency profile
when widening is intended.

## 17.3 Functions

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
    print("{hypotenuse(3.0, 4.0)}")             // 5
    print("{clamp(120, 0, 100)}")               // 100
    print(greet("Ada"))
    print("{sum(1, 2, 3, 4)}")                  // 10
}
```

`hypotenuse` uses the expression body. `clamp` has a precondition, checked in
debug and proved when the arguments are constant. Inside `sum`, `numbers` has
type `view List<Int>`.

## 17.4 Closures

```morrow
type Person = { name: Text, age: Int }

fn main() {
    let people = [
        Person { name: "Ada", age: 36 },
        Person { name: "Grace", age: 45 },
        Person { name: "Linus", age: 17 },
    ]

    let byAge = people.sortedBy(|p| p.age)
    let adults: List<Person> = people.filter(|p| p.age >= 18)
    let names: List<Text> = people.map(|p| p.name)

    print(names.join(", "))
    print("oldest: {byAge.last().unwrap().name}")

    let threshold = 40
    let seniors: List<Person> = people.filter(|p| p.age > threshold)
    print("{seniors.len()} people over {threshold}")
}
```

The closures capture `p` (a parameter) and `threshold` (a read view) with no
annotation. A closure that stored or returned `threshold` would need `move`.

## 17.5 Collections

**Design sketch.** `Set`, `Deque` and `Map.update` are not in 0.3. `Map.keys()`
and `Map.entries()` are eager `List` results, so no `.collect()` is written.

```morrow
fn main() {
    var scores: Map<Text, Int> = Map.new()
    scores.insert("Ada", 98)
    scores.insert("Grace", 95)

    let ada = scores.get("Ada") ?? 0
    let keys: List<Text> = scores.keys()
    print("{keys.sorted().join(", ")}; Ada = {ada}")

    var seen: Set<Int> = Set.new()
    for n in [1, 2, 2, 3, 3, 3] {
        if seen.insert(n) { print("{n} is new") }
    }

    var queue = Deque.of(1, 2, 3)
    queue.pushBack(4)
    let list: List<Int> = [3, 1, 2].sorted()
    print("{list}; queue has {queue.len()}")
}
```

`Map` iteration order is unspecified; `sorted()` makes the output deterministic.
`Set.insert` returns `true` when the value was new. `[3, 1, 2]` is a list literal
because the expected type is `List<Int>`.

## 17.6 Pattern matching

```morrow
enum Expr {
    Number(value: Float)
    Add(left: Box<Expr>, right: Box<Expr>)
    Mul(left: Box<Expr>, right: Box<Expr>)
    Neg(inner: Box<Expr>)
}

fn eval(e: view Expr) -> Float {
    match e {
        .Number(v) => v
        .Add(l, r) => eval(l.get()) + eval(r.get())
        .Mul(l, r) => eval(l.get()) * eval(r.get())
        .Neg(x) => -eval(x.get())
    }
}

fn describe(value: Int?) -> Text {
    match value {
        .None => "nothing"
        .Some(0) => "zero"
        .Some(n @ 1..=9) => "digit {n}"
        .Some(n) if n < 0 => "negative"
        .Some(n) => "number {n}"
    }
}

fn main() {
    let e = Expr.Add(
        Box.new(Expr.Number(1.5)),
        Box.new(Expr.Mul(Box.new(Expr.Number(2.0)), Box.new(Expr.Number(3.0)))),
    )
    print("{eval(e)}")                        // 7.5
    print(describe(.Some(7)))
}
```

Recursive sum types need indirection: `Box<Expr>` here. There is no implicit
dereference, so `l.get()` is written out — the pointer chase is visible. `match`
is exhaustive; deleting the `.Mul` arm produces an error that lists the missing
case and inserts it.

## 17.7 Generics

```morrow
fn largest<T: Ord>(items: view List<T>) -> T? {
    var best: T? = .None
    for item in items {
        match best {
            .None => best = .Some(item)
            .Some(current) if item > current => best = .Some(item)
            _ => {}
        }
    }
    return best
}

type Stack<T> = { items: List<T> }

extend Stack<T> {
    fn new() -> Stack<T> = Stack { items: List.new() }
    fn push(self: mut Stack<T>, item: T) { self.items.push(item) }
    fn pop(self: mut Stack<T>) -> T? = self.items.pop()
    fn len(self: view Stack<T>) -> Int = self.items.len()
}

fn dot<const N: Int>(a: [Float; N], b: [Float; N]) -> Float {
    var total = 0.0
    for i in 0..N { total += a[i] * b[i] }
    return total
}

fn main() {
    var stack: Stack<Int> = Stack.new()
    stack.push(1)
    stack.push(2)
    print("{stack.pop() ?? 0}")                     // 2

    let numbers = [3, 9, 4]
    print("{largest(numbers).unwrap()}")            // 9
    print("{dot([1.0, 2.0], [3.0, 4.0])}")          // 11
}
```

Design-only: `largest` is monomorphised per `T`, `dot` per `N`; the reference interpreter does not monomorphise generic functions. A generic body may use only
what its bounds promise, so `largest` cannot call a method that `Ord` does not
declare.

## 17.8 Classes and interfaces

Morrow has no `class`. A type with methods plus a trait conformance is the
equivalent, and identity is an explicit handle
([05 §5.8](05-objects.md#58-the-class-question-answered)).

```morrow
trait Shape {
    fn area(self: view Self) -> Float
    fn name(self: view Self) -> Text { "shape" }
}

type Circle = { radius: Float }
type Rect = { width: Float, height: Float }

extend Circle : Shape {
    fn area(self: view Circle) -> Float = 3.14159265 * self.radius * self.radius
    fn name(self: view Circle) -> Text = "circle"
}

extend Rect : Shape {
    fn area(self: view Rect) -> Float = self.width * self.height
    fn name(self: view Rect) -> Text = "rectangle"
}

fn totalArea(shapes: view List<dyn Shape>) -> Float {
    var total = 0.0
    for shape in shapes { total += shape.area() }
    return total
}

fn main() {
    let shapes: List<dyn Shape> = [
        Circle { radius: 2.0 },
        Rect { width: 3.0, height: 4.0 },
    ]
    print("total {totalArea(shapes):.2}")
    for s in shapes { print("{s.name()}: {s.area():.2}") }
}
```

`dyn Shape` is the interface: two pointers per value, one indirect call per
method. A generic `fn totalArea<S: Shape>(shapes: view List<S>)` removes the indirect
call, and the `T2011` lint suggests it in hot code.

## 17.9 Data-oriented programming

```morrow
type Vec2 = { x: Float, y: Float }

@derive(Table)
type Particle = {
    position: Vec2
    velocity: Vec2
    life: Float
}

fn step(particles: mut Table<Particle>, dt: Float, gravity: Vec2) {
    for i in particles.rows() {
        particles.velocity[i] += gravity * dt
        particles.position[i] += particles.velocity[i] * dt
        particles.life[i] -= dt
    }
}

fn main() {
    var particles: Table<Particle> = Table.withCapacity(10_000)
    for i in 0..1_000 {
        particles.push(Particle {
            position: Vec2 { x: i as Float, y: 0.0 },
            velocity: Vec2 { x: 0.0, y: 0.0 },
            life: 5.0,
        })
    }
    step(particles, 0.016, Vec2 { x: 0.0, y: -9.81 })
    print("{particles.len()} particles, first at {particles.position[0].y:.3}")
}
```

`@derive(Table)` generates a struct-of-arrays: one contiguous column per field.
`rows()` yields indices, not references, so the loop mutates columns with no
aliasing question. This is the data-oriented shape the type system is built to
make natural.

## 17.10 Error handling

```morrow
use std.io.IOError

type Port = distinct Int requires 1..=65535

extend Port {
    fn parse(text: view Text) -> Port throws ParseError {
        let n = Int.parse(text)?
        return Port(n)                 // `requires 1..=65535` checks the range
    }
}

enum ConfigError {
    Read(IOError)
    Missing(key: Text)
    Invalid { key: Text, reason: Text }
}

extend ConfigError : Error {
    fn message(self: view ConfigError) -> Text {
        match self {
            .Read(e) => "could not read the config: {e.message()}"
            .Missing(key) => "missing key `{key}`"
            .Invalid { key, reason } => "invalid value for `{key}`: {reason}"
        }
    }

    fn source(self: view ConfigError) -> dyn Error? {
        match self {
            .Read(e) => .Some(e)
            _ => .None
        }
    }
}

extend ConfigError : From<IOError> {
    fn from(e: IOError) -> ConfigError = .Read(e)
}

type Config = { host: Text, port: Port }

fn findKey(text: view Text, key: view Text) -> Text? {
    for line in text.lines() {
        let trimmed = line.trim()
        if trimmed.startsWith(key) {
            let rest = trimmed.view(key.len()..trimmed.len()).trim()
            if rest.startsWith("=") {
                return .Some(rest.view(1..rest.len()).trim())
            }
        }
    }
    return .None
}

fn load(fs: Fs, path: view Text) -> Config throws ConfigError {
    let text = fs.readText(path)?
    let host = findKey(text, "host") ?? throw ConfigError.Missing("host")
    let portText = findKey(text, "port") ?? throw ConfigError.Missing("port")
    let port = Port.parse(portText)
        catch (e) { throw ConfigError.Invalid { key: "port", reason: e.message() } }
    return Config { host: host.clone(), port }
}

fn main(fs: Fs) throws ConfigError {
    match load(fs, "app.toml") {
        .Ok(config) => print("listening on {config.host}:{config.port}")
        .Err(e) => {
            eprintln("error: {e.message()}")
            throw e
        }
    }
}
```

Design-only: `?` widens `IOError` into `ConfigError` through the planned `From`
conformance, and a `findKey` that returned a view would need a region label on
its result. `throw` has type `Never`, so `?? throw …` is a valid default.

## 17.11 File operations

```morrow
use std.fs.{Dir, File}

fn copyAll(fs: Fs, source: view Text, destination: view Text) -> Int throws IOError {
    let src = Dir.open(fs, source)?
    let dst = Dir.createAll(fs, destination)?
    var copied = 0

    for entry in src.entries() {
        if !entry.isFile { continue }
        let data = File.readAll(fs, entry.path)?
        File.writeAll(fs, dst.join(entry.name), data)?
        copied += 1
    }
    return copied
}

fn main(fs: Fs) throws IOError {
    let n = copyAll(fs, "input", "output")?
    print("copied {n} files")
}
```

`File` values close on drop; `defer file.close()` is equally valid. The `Fs`
capability bounds where any of this can happen: `fs.restrict("input")` would make
the source readable and the destination impossible.

## 17.12 JSON serialisation

```morrow

@derive(Json, Eq, Debug)
type User = {
    id: Int
    @json(name: "display_name")
    name: Text
    email: Text? = .None
    roles: List<Text> = List.new()
}

fn main() throws JsonError {
    let text = "\{ \"id\": 7, \"display_name\": \"Ada\", \"roles\": [\"admin\", \"dev\"] \}"
    var user = Json.decode<User>(text)?
    print("{user.name} has {user.roles.len()} roles")

    user.email = .Some("ada@example.com")
    let encoded = Json.encode(user)?
    print(encoded)

    let value = Json.parse(text)?
    let name = value.text("display_name") ?? "?"
    print("dynamic name: {name}")
}
```

Design-only: `@derive` and `@json` are not implemented, and the reference
`Json.parse` copies text instead of borrowing it. The implemented API is
`Json.parse(text)`, `Json.decode<T>(text)`, `Json.stringify(value)`,
`Json.encode(value)` and `Json.Null`.

## 17.13 HTTP requests

```morrow
use std.http
use std.net.Net

enum ApiError { Http(HttpError), Shape(JsonError) }

extend ApiError : Error {
    fn message(self: view ApiError) -> Text {
        match self {
            .Http(e) => "request failed: {e.message()}"
            .Shape(e) => "bad payload: {e.message()}"
        }
    }
}

@derive(Json)
type Release = { tag: Text, publishedAt: Text }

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

`http.get` returns `Response throws HttpError`; `requireStatus` turns a non-200
into a typed error. The `Net` capability decides which hosts are reachable; the
URL is checked against the grant, not against a global allow-list.

## 17.14 Async programming

**Design sketch.** `scope`, `spawn`, `Task` and `withDeadline` are not in 0.3.
Their collection step is eager in 0.3: `urls.map(...)` already returns a
`List`, so no `.collect()` is written.

There is no `async` or `await`: suspension is an inferred effect, and structured
scopes keep it safe.

```morrow
use std.http
use std.net.Net
use std.task.{Task, withDeadline}

type Page = { url: Text, bytes: Int }

fn fetchOne(net: Net, url: view Text) -> Page throws HttpError {
    let response = http.get(url, net)?
    return Page { url: url.clone(), bytes: response.body.len() }
}

fn fetchAll(net: Net, urls: view List<Text>) -> List<Page> throws HttpError {
    return scope {
        let tasks: List<Task<Page, HttpError>> = urls.map(|u| {
            let url = u.clone()
            spawn { fetchOne(net, url) }
        })

        var pages: List<Page> = List.withCapacity(tasks.len())
        for t in tasks { pages.push(t.value()?) }
        pages
    }
}

fn main(net: Net) throws HttpError, Timeout {
    let urls = ["https://example.com", "https://example.org"]
    let pages = withDeadline(Duration.seconds(2), || fetchAll(net, urls))?
    for p in pages { print("{p.url}: {p.bytes} bytes") }
}
```

Each task owns its `Text` (cloned before the spawn), so no view crosses a task
boundary — the capture rule from [06 C-9](06-concurrency.md#65-data-race-freedom).
`fetchOne` looks ordinary: no colour, no `await`. The compiler infers `{alloc,
block, suspend}`; the scope joins the tasks, and the deadline cancels the scope.

## 17.15 Parallel programming

```morrow
use std.sync.Atomic
use std.task.par

type Image = { width: Int, height: Int, pixels: List<u8> }

fn brighten(image: mut Image, amount: u8) {
    for i in 0..image.pixels.len() {
        image.pixels[i] = image.pixels[i].saturatingAdd(amount)
    }
}

fn main() {
    var images = Image.loadAll("frames")          // helper defined elsewhere
    let processed = Atomic(0)

    par.forEach(images, |image| {
        brighten(image, 20)
        processed.fetchAdd(1, .Relaxed)
    })

    print("processed {processed.load(.Relaxed)} images")
}
```

`par.forEach` takes a write view of the list, splits it into disjoint slices, and
gives each task a `mut Image` for its own element. The borrow checker proves no
cross-task aliasing. The `Atomic` counter is the only shared state, and its
memory order is written down.

## 17.16 GUI application

`morrow-gui` is an official package; its API is a **design sketch**.

```morrow
use gui.{App, Button, Column, Element, Label, TextField}
use gui.run

type Counter = { count: Int, name: Text }

enum Msg { Increment, Rename(text: Text) }

fn view(state: view Counter, send: fn(Msg) -> Unit) -> Element {
    Column.new(spacing: 8.0, children: [
        Label.new("Hello, {state.name}"),
        Label.new("Count: {state.count}"),
        Button.new("Increment", onPress: || send(.Increment)),
        TextField.new(
            value: state.name.clone(),
            onEdit: |text| send(.Rename(text)),
        ),
    ])
}

fn update(state: mut Counter, msg: Msg) {
    match msg {
        .Increment => state.count += 1
        .Rename(text) => state.name = text
    }
}

fn main() {
    run(Counter { count: 0, name: "world" }, view, update)
}
```

The architecture is deliberately boring: state, a view function, a message enum,
an update function. No inheritance, no observable framework, no hidden global
event loop. `run` is the only place the platform event loop exists.

## 17.17 Game development

`morrow-gfx` is an official package; its API is a **design sketch**.

```morrow
use gfx.{App, Frame, Input, Key, Renderer, Vec2}
use std.rand.Rng

type Player = { pos: Vec2, vel: Vec2, health: Int }
type Bullet = { pos: Vec2, vel: Vec2, ttl: Float }

type World = {
    player: Player
    bullets: List<Bullet>
    score: Int
}

type Game = { world: World, rng: Rng }

fn updateWorld(world: mut World, input: view Input, dt: Float, random: view Rng) {
    world.player.vel = input.axis(.Left, .Right, .Up, .Down) * 300.0
    world.player.pos += world.player.vel * dt

    if input.pressed(.Space) {
        world.bullets.push(Bullet {
            pos: world.player.pos,
            vel: Vec2 { x: 0.0, y: -600.0 },
            ttl: 2.0,
        })
    }

    for i in 0..world.bullets.len() {
        world.bullets[i].pos += world.bullets[i].vel * dt
        world.bullets[i].ttl -= dt
    }
    world.bullets.retain(|b| b.ttl > 0.0)
    world.score += random.int(0..=1)
}

extend Game : App {
    fn update(self: mut Game, input: view Input, dt: Float) {
        updateWorld(self.world, input, dt, self.rng)
    }

    fn draw(self: view Game, frame: mut Frame) {
        frame.clear(.Black)
        frame.circle(self.world.player.pos, 12.0, .Green)
        for b in self.world.bullets { frame.rect(b.pos, Vec2 { x: 3.0, y: 10.0 }, .Yellow) }
        frame.text(Vec2 { x: 10.0, y: 10.0 }, "score {self.world.score}")
    }
}

fn main() {
    Renderer.run(60, Game {
        world: World {
            player: Player {
                pos: Vec2 { x: 0.0, y: 0.0 },
                vel: Vec2 { x: 0.0, y: 0.0 },
                health: 100,
            },
            bullets: List.new(),
            score: 0,
        },
        rng: Rng.seeded(42),
    })
}
```

The 60 Hz loop is the package's; user code is `update` plus `draw`, with state
owned by `Game`. Frame-scoped arenas (`region frame { }` inside `update`) are the
natural next step for per-frame allocation and are what the game guide teaches.

## 17.18 C interoperability

```morrow
// Generated by:
//   morrow bindgen c --header noise.h --out noise_bindings.morrow --link noise
@link("noise")
extern c "noise.h" as noise {
    @layout(c)
    type NoiseParams {
        frequency: f64
        octaves: u32
        seed: u64
    }

    fn noise_create(params: NoiseParams) -> Foreign<NoiseHandle>?

    @own(noise_destroy)
    type NoiseHandle
    fn noise_destroy(handle: Foreign<NoiseHandle>)

    fn noise_sample(handle: Foreign<NoiseHandle>, x: f64, y: f64) -> f64
}

enum NoiseError { OutOfMemory }

/// A noise source that owns its C handle and cannot leak it.
pub type Noise = { handle: Foreign<NoiseHandle> }

extend Noise {
    pub fn new(frequency: Float, octaves: u32, seed: UInt) -> Noise throws NoiseError {
        let params = NoiseParams { frequency, octaves, seed }
        let handle = unsafe {
            // SAFETY: `params` is `@layout(c)` with the header's exact field
            // types; noise_create returns NULL only on allocation failure.
            noise.noise_create(params)
        } ?? throw NoiseError.OutOfMemory
        return Noise { handle }
    }

    pub fn sample(self: view Noise, x: Float, y: Float) -> Float {
        // SAFETY: `self.handle` is a live handle created above; the C function
        // is documented as reentrant and does not retain the pointer.
        unsafe { noise.noise_sample(self.handle, x, y) }
    }
}

fn main() throws NoiseError {
    let n = Noise.new(0.01, 4, 42)
    print("{n.sample(0.5, 0.5):.4}")
}
```

`@own(noise_destroy)` makes `Foreign<NoiseHandle>` release the C object when it
is dropped. `Foreign<T>` is affine, so the handle cannot be copied or
double-freed. The three `unsafe` blocks are the entire trust surface.

## 17.19 Manual memory management

```morrow
use std.mem.{Layout, NonNull}

type Point = { x: Int, y: Int }

/// A bump allocator over a caller-provided buffer.
type Bump = {
    start: MutPtr<u8>
    offset: Cell<usize>          // shared by every container it serves
    capacity: usize
}

fn alignUp(value: usize, align: usize) -> usize = (value + align - 1) & ~(align - 1)

extend Bump : Allocator {
    unsafe fn allocate(self: view Bump, layout: Layout) -> NonNull<u8>? {
        let aligned = alignUp(self.offset.get(), layout.align)
        let end = aligned + layout.size
        if end > self.capacity { return .None }
        self.offset.set(end)
        // SAFETY: `aligned + size <= capacity` was checked above, so the range
        // is inside the buffer that `start` points into.
        return .Some(NonNull.fromAddress(self.start.address() + aligned))
    }

    unsafe fn deallocate(self: view Bump, ptr: NonNull<u8>, layout: Layout) {
        // A bump allocator frees everything at once; individual frees are no-ops.
    }
}

fn main() {
    var buffer: List<u8> = List.zeros(65_536)
    let bump = Bump {
        start: buffer.asMutPtr(),
        offset: Cell.new(0),
        capacity: buffer.len(),
    }

    var points: List<Point> = List.in(bump)
    for i in 0..1_000 { points.push(Point { x: i, y: i * 2 }) }
    print("{points.len()} points, one allocation, no individual frees")
}
```

`Bump` implements `Allocator`, so `List<Point>.in(bump)` allocates from it. The
cursor is a `Cell` because `allocate` takes a read view of the allocator and
mutates shared state — the one case where interior mutability is the honest
model. `deallocate` is a no-op because the arena is freed wholesale, which is
exactly why arenas are fast.

## 17.20 Compile-time programming

**Design sketch.** `comptime`, `@derive`, lazy range adapters and `.collect()`
are not in 0.3; a range has no `filter` method there.

```morrow
comptime fn isPrime(n: Int) -> Bool {
    if n < 2 { return false }
    var d = 2
    while d * d <= n {
        if n % d == 0 { return false }
        d += 1
    }
    return true
}

const PRIMES: List<Int> = comptime (2..100).filter(|n| isPrime(n)).collect()

comptime fn squares<const N: Int>() -> [u32; N] {
    var table = [0u32; N]
    for i in 0..N { table[i] = (i * i) as u32 }
    return table
}

@derive(Eq, Hash, Debug, Json)
type Point = { x: Int, y: Int }

fn main() {
    print("{PRIMES.len()} primes below 100")
    let squares4: [u32; 4] = comptime squares()
    print("{squares4[3]}")
}
```

`isPrime` is an ordinary function that is also callable at compile time; the
`comptime` marker forces evaluation. `PRIMES` is frozen into read-only data
(region `static`). A derive is typed: `morrow expand` prints the generated impls
and errors point at the field that caused them.

## 17.21 Plugin systems

`morrow-abi` is an official package; its API is a **design sketch**.

```morrow
// ---- host ----
use std.dyn.{Dyn, PluginPolicy}
use std.mem.Memory

trait Filter {
    fn apply(self: view Self, input: view List<u8>) -> List<u8>
}

type Redactor = { plugin: PluginHandle }

extend Redactor : Filter {
    fn apply(self: view Redactor, input: view List<u8>) -> List<u8> {
        return self.plugin.callBytes("apply", input) catch (e) { List.new() }
    }
}

fn loadFilter(loader: Dyn, path: view Text) -> Filter throws PluginError {
    let policy = PluginPolicy.new()
        .allowHeap(Memory.mebibytes(8))
        .allowFuel(1_000_000)
        .denyUnsafe()
    let plugin = loader.load(path, policy)?     // PluginHandle, not a vtable
    return Redactor { plugin }
}

fn main(loader: Dyn) throws PluginError {
    let filter = loadFilter(loader, "plugins/redact.morrowc")?
    let output = filter.apply(b"secret=abc")
    print("{output.len()} bytes")
}
```

```morrow
// ---- plugin ----
@export(name: "morrow_plugin_v1")
fn pluginEntry() -> PluginV1 {
    PluginV1.new(name: "redact", version: "1.0.0", invoke: |args| {
        let text = args.text(0)?
        return .Ok(text.replace("secret", "[redacted]"))
    })
}
```

`PluginHandle` is the ABI's opaque handle: `callBytes` copies one byte slice in
and one out, and never passes a vtable across the boundary. The host adapts the
plugin's function table to its own `Filter` trait on the host side, which is the
only way the ABI can stay versionable ([11 §11.6](11-ffi.md#116-plugin-abi)).

The host grants a capability set and resource limits; the plugin cannot open a
file, a socket or a thread. The ABI is versioned, and a mismatch is detected
before any plugin code runs.

## 17.22 A low-level systems example

```morrow
// A UART driver for a Cortex-M board. No allocator, no runtime, no std.
use core.ptr.Ptr

const DATA: usize = 0        // register indices, not byte offsets
const STATUS: usize = 1
const CONTROL: usize = 2

const TX_READY: u32 = 1 << 5
const ENABLE: u32 = 1 << 0

type Uart = { base: Ptr<u32> }

extend Uart {
    /// The caller must own the peripheral and have mapped its page.
    pub unsafe fn init(base: usize) -> Uart {
        let regs = Uart { base: Ptr.fromAddress(base) }
        // SAFETY: `base` is the UART base from the board file; this function is
        // called once, before interrupts are enabled.
        regs.base.offset(CONTROL).writeVolatile(ENABLE)
        return regs
    }

    pub fn write(self: view Uart, byte: u8) {
        // SAFETY: `self.base` was initialised in `init`; polling TX_READY is the
        // documented handshake for this UART.
        while (self.base.offset(STATUS).readVolatile() & TX_READY) == 0 {}
        self.base.offset(DATA).writeVolatile(byte.toU32())
    }

    pub fn writeText(self: view Uart, text: view Text) {
        for byte in text.bytes() { self.write(byte) }
    }
}

@export(name: "_start")
fn start() -> Never {
    let uart = unsafe { Uart.init(0x4000_4400) }
    uart.writeText("Morrow on bare metal\n")
    loop {}
}
```

No allocation, no panicking, no unwinding. `readVolatile`/`writeVolatile` are
the MMIO primitives: stores are not optimised away or reordered with other
volatile accesses. The two `unsafe` blocks are the hardware contract, three lines
each.

## 17.23 A complete small application

```morrow
use std.fs.Fs
use std.time.{Clock, DateTime}

@derive(Json, Eq, Debug)
type Task = {
    id: Int
    title: Text
    done: Bool = false
    created: DateTime
}

@derive(Json)
type Store = { nextId: Int = 1, tasks: List<Task> = List.new() }

enum AppError {
    Io(IOError)
    Json(JsonError)
    NotFound(id: Int)
    MissingArg(index: Int)
    InvalidTitle(Text)
}

extend AppError : Error {
    fn message(self: view AppError) -> Text {
        match self {
            .Io(e) => "storage error: {e.message()}"
            .Json(e) => "corrupt store: {e.message()}"
            .NotFound(id) => "no task with id {id}"
            .MissingArg(i) => "missing argument {i}"
            .InvalidTitle(t) => "invalid title: `{t}`"
        }
    }
}

extend AppError : From<IOError> { fn from(e: IOError) -> AppError = .Io(e) }
extend AppError : From<JsonError> { fn from(e: JsonError) -> AppError = .Json(e) }

const STORE_PATH: Text = "tasks.json"

fn load(fs: Fs) -> Store throws AppError {
    if !fs.exists(STORE_PATH) { return Store { nextId: 1, tasks: List.new() } }
    return Json.decode<Store>(fs.readText(STORE_PATH)?)?
}

fn save(fs: Fs, store: view Store) throws AppError {
    fs.writeText(STORE_PATH, Json.encode(store)?)?
}

fn add(store: mut Store, title: view Text, now: DateTime) -> Int throws AppError {
    if title.trim().isEmpty() { throw AppError.InvalidTitle(title.clone()) }
    let id = store.nextId
    store.nextId += 1
    store.tasks.push(Task { id, title: title.clone(), done: false, created: now })
    return id
}

fn complete(store: mut Store, id: Int) throws AppError {
    for i in 0..store.tasks.len() {
        if store.tasks[i].id == id {
            store.tasks[i].done = true
            return
        }
    }
    throw AppError.NotFound(id)
}

fn main(fs: Fs, clock: Clock, args: Args) throws AppError {
    var store = load(fs)?
    let command = args.get(1) ?? "list"

    match command {
        "add" => {
            let title = args.get(2) ?? throw AppError.MissingArg(2)
            let id = add(store, title, clock.now())?
            save(fs, store)?
            print("added task {id}")
        }
        "done" => {
            let id = Int.parse(args.get(2) ?? "0") catch (e) { 0 }
            complete(store, id)?
            save(fs, store)?
            print("completed {id}")
        }
        "list" => {
            for task in store.tasks {
                let mark = if task.done { "x" } else { " " }
                print("[{mark}] {task.id}: {task.title}")
            }
        }
        _ => print("usage: tasks [add <title> | done <id> | list]"),
    }
}

@test
fn addRejectsEmptyTitle() {
    var store = Store { nextId: 1, tasks: List.new() }
    let result = add(store, "   ", DateTime.epoch())
    assert(result.isErr(), "an empty title must be rejected")
}

@test
fn completeMissingTaskFails() {
    var store = Store { nextId: 1, tasks: List.new() }
    assert(complete(store, 99).isErr(), "a missing task must fail")
}
```

This program uses capabilities (`Fs`, `Clock`, `Args`), typed errors with a source
chain, JSON derives, validation at construction, string matching, and two tests.
It compiles in `profile app` and `profile system`; in `profile core` it fails at
the `Fs` parameter, which is the correct answer.

---

## 17.24 Example index

| # | Example | New constructs |
|---|---|---|
| 1 | Hello | `fn`, `print` |
| 2 | Variables | `let`, `var`, `const`, tuples, destructuring, interpolation |
| 3 | Functions | expression body, contracts, defaults, variadics |
| 4 | Closures | capture, higher-order, `sortedBy` |
| 5 | Collections | `Map`, `Set`, `Deque`, `List`, `??` |
| 6 | Patterns | enum, `Box`, exhaustive `match`, guards, bindings |
| 7 | Generics | bounds, generic `extend`, const generics |
| 8 | Objects | `trait`, `extend T : Trait`, `dyn`, default method |
| 9 | Data-oriented | `@derive(Table)`, SoA, index loops |
| 10 | Errors | error enum, `Error`, `?`, `catch`, regions |
| 11 | Files | `Fs`, `Dir`, `Drop` |
| 12 | JSON | `@derive(Json)`, typed decode, zero-copy `parse` |
| 13 | HTTP | `Net`, `http.get`, status handling |
| 14 | Async | `scope`, `spawn`, `Task`, deadline |
| 15 | Parallel | `par.forEach`, `Atomic`, disjoint views |
| 16 | GUI | messages, view/update, `run` |
| 17 | Game | app trait, frame loop, seeded RNG |
| 18 | C | `extern c`, `Foreign`, `@own`, generated bindings |
| 19 | Manual memory | `Allocator`, `unsafe`, bump arena, `Cell` |
| 20 | Compile time | `comptime fn`, const collection, derive |
| 21 | Plugins | `Dyn`, ABI version, policy limits |
| 22 | Systems | volatile MMIO, `_start`, no runtime |
| 23 | Application | everything together, plus tests |
