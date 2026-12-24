# 17 — Code examples
Status: **current and runnable**. Every program in this chapter is a complete program that compiles and runs with the current toolchain. Each section below contains the exact source in `examples/spec17-XX-*.morrow`; all 26 files are listed in [`examples/manifest.tsv`](../examples/manifest.tsv) and checked for exact output by `python3 tools/check_examples.py` (63 current examples in total). The interpreter, bytecode VM and WebAssembly playground test cover the runnable set; the native C backend still accepts only its documented core subset.
Some language designs described in other chapters are not implemented yet: user-defined traits, user-written generic types and functions, `@derive`, `Box`, `Deque`, `comptime`, FFI, structured concurrency, parallel tasks, the plugin ABI, raw pointers and memory-mapped I/O. Each section below states what is missing and how the runnable program teaches the same idea with today’s language. Chapters 01–16 remain the normative description of the current core and the design of later features.
Two conventions used throughout:
- Views are created by the compiler at call boundaries, so no `&` appears at a call site. `f(x)` passes a read view if `f` takes `view T`, and a write view if it takes `mut T`.
- Capabilities (`Fs`, `Net`, `Clock`, `Args`, `Dyn`, `Assets`, `Stdin`, `Stdout`, `Stderr`) are handles passed by value. The current toolchain provides `Fs`, `Clock`, `Args` and `Assets`.
> **Runnable examples.** The exact files live in [`examples/`](../examples). Use the [Playground](#/playground) link on the website to run them in the browser, or run `morrow run examples/spec17-01-hello.morrow` locally.
## 17.1 Hello, world
This program shows the smallest complete program. Source: [`examples/spec17-01-hello.morrow`](../examples/spec17-01-hello.morrow).
```morrow
// 17.1 Hello, world — the smallest complete Morrow program.
fn main() {
    print("Hello, world!")
}
```
**What runs today, and what is still future design.** No missing language features. `print` writes one line to `Stdout`; in `profile core` there is no stdout and `print` is not in scope.
## 17.2 Variables and constants
This program shows `let`, `var`, `const`, explicit conversions and destructuring. Source: [`examples/spec17-02-variables.morrow`](../examples/spec17-02-variables.morrow).
```morrow
// 17.2 Variables, constants, conversions and destructuring.
const MAX_SCORE: Int = 100
const GREETING: Text = "Hello"

type Point = { x: Int, y: Int }

fn main() {
    let name = "Alice"
    var score = 0
    score += 10

    let ratio = (score as Float) / (MAX_SCORE as Float)
    print("{GREETING}, {name}. Score {score}/{MAX_SCORE} ({ratio})")

    let (x, y) = (1, 2)
    let Point { x: px, y: py } = Point { x: 3, y: 4 }
    print("tuple {x},{y}; point {px},{py}")
}
```
**What runs today, and what is still future design.** `let` bindings are immutable and `var` bindings are mutable. There is no implicit numeric conversion: write `score as Float` or enable a leniency profile. The ratio prints as `0.1` because percent formatting is not implemented yet.
## 17.3 Functions
This program shows expression bodies, default parameters and read views. Source: [`examples/spec17-03-functions.morrow`](../examples/spec17-03-functions.morrow).
```morrow
// 17.3 Functions: expression bodies, default values and read views.
fn hypotenuse(a: Float, b: Float) -> Float = (a * a + b * b).sqrt()

fn clamp(x: Int, lo: Int, hi: Int) -> Int {
    if x < lo {
        return lo
    }
    if x > hi {
        return hi
    }
    return x
}

fn greet(name: view Text, punctuation: Text = "!") -> Text {
    return "Hello, {name}{punctuation}"
}

fn sum(numbers: view List<Int>) -> Int {
    var total = 0
    for number in numbers {
        total += number
    }
    return total
}

fn main() {
    print("{hypotenuse(3.0, 4.0)}")
    print("{clamp(120, 0, 100)}")
    print(greet("Ada"))
    print(greet("Ada", "?"))
    let numbers = [1, 2, 3, 4]
    print("{sum(numbers)}")
}
```
**What runs today, and what is still future design.** `hypotenuse` uses an expression body and the implemented `Float.sqrt()` method. `clamp` shows ordinary checks; function contracts (`requires`) and variadic parameters are still design-only, so this version uses a `List<Int>` parameter for `sum`.
## 17.4 Closures
This program shows closures, higher-order collection methods and eager results. Source: [`examples/spec17-04-closures.morrow`](../examples/spec17-04-closures.morrow).
```morrow
// 17.4 Closures capture local values. Collection calls are eager.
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
**What runs today, and what is still future design.** `sortedBy`, `filter`, `map` and `last` are implemented. Collection calls are eager: each call returns a new `List` immediately. Closure capture is read-only; moving owned values into stored closures is not part of the current toolchain.
## 17.5 Collections
This program shows `Map`, `Set`, `Queue`, `List`, sorted iteration and key checks. Source: [`examples/spec17-05-collections.morrow`](../examples/spec17-05-collections.morrow).
```morrow
// 17.5 Collections: sets, maps, lists and deterministic sorted output.
fn main() {
    var scores: Map<Text, Int> = Map.new()
    scores.insert("Ada", 98)
    scores.insert("Grace", 95)

    let ada = scores.get("Ada") ?? 0
    let keys: List<Text> = scores.keys().sorted()
    let keyList = keys.join(", ")
    print("{keyList}; Ada = {ada}")

    for (name, score) in scores.sorted() {
        print("{name}: {score}")
    }

    var seen: Set<Int> = Set.new()
    for n in [1, 2, 2, 3, 3, 3] {
        if !seen.insert(n) {
            continue
        }
        print("{n} is new")
    }

    var queue: Queue<Int> = Queue.of(1, 2, 3)
    queue.enqueue(4)
    print("queue has {queue.len()} items; first is {queue.front().unwrap()}")
    let sortedList: List<Int> = [3, 1, 2].sorted()
    print(sortedList)
}
```
**What runs today, and what is still future design.** `Map.get`, `Map.keys`, `Map.sorted`, `containsKey`, `Set.insert`, `Set.contains`, `Queue.of`/`enqueue`/`front` and `List.sorted` are implemented. `Map.update` and lazy iterators are still future design; this program uses the built-in `Queue<Int>`.
## 17.6 Pattern matching
This program shows recursive enums, exhaustive `match`, guards and option patterns. Source: [`examples/spec17-06-patterns.morrow`](../examples/spec17-06-patterns.morrow).
```morrow
// 17.6 Pattern matching: recursive enums, value patterns and guards.
enum Expr {
    Number(value: Float)
    Add(left: Expr, right: Expr)
    Mul(left: Expr, right: Expr)
    Neg(inner: Expr)
}

fn eval(e: view Expr) -> Float {
    return match e {
        .Number(v) => v
        .Add(l, r) => eval(l) + eval(r)
        .Mul(l, r) => eval(l) * eval(r)
        .Neg(x) => -eval(x)
    }
}

fn describe(value: Int?) -> Text {
    return match value {
        .None => "nothing"
        .Some(0) => "zero"
        .Some(n) if n >= 1 && n <= 9 => "digit {n}"
        .Some(n) if n < 0 => "negative {n}"
        .Some(n) => "number {n}"
    }
}

fn main() {
    let e = Expr.Add(
        Expr.Number(1.5),
        Expr.Mul(Expr.Number(2.0), Expr.Number(3.0)),
    )
    print("{eval(e)}")
    print(describe(.Some(7)))
    print(describe(.Some(-4)))
    print(describe(.None))
    print(describe(.Some(42)))
}
```
**What runs today, and what is still future design.** The recursive enum `Expr` holds its children directly, and `match` covers every case. `Box<T>`, range patterns such as `n @ 1..=9` and an implicit reference-counted heap are still design-only; this version uses guards such as `n >= 1 && n <= 9`.
## 17.7 Generics
This program shows a generic function, a built-in stack, typed helpers and nested built-in collections. Source: [`examples/spec17-07-generics.morrow`](../examples/spec17-07-generics.morrow).
```morrow
// 17.7 Generic functions, built-in stacks and nested collections.
fn show<T>(value: T) -> T {
    return value
}

fn largest(items: view List<Int>) -> Int? {
    var best: Int? = .None
    for item in items {
        let current = best.unwrapOr(item)
        if best.isNone() || item > current {
            best = .Some(item)
        }
    }
    return best
}

fn dot(a: view List<Float>, b: view List<Float>) -> Float {
    if a.len() != b.len() {
        return 0.0
    }
    var total = 0.0
    for i in 0..a.len() {
        total += a[i] * b[i]
    }
    return total
}

fn main() {
    var stack: Stack<Int> = Stack.new()
    stack.push(1)
    stack.push(2)
    print("{show(stack.pop() ?? 0)}")

    let numbers = [3, 9, 4]
    print("{largest(numbers).unwrap()}")
    print("{dot([1.0, 2.0], [3.0, 4.0])}")

    var index: Map<Text, List<Int>> = Map.new()
    index.insert("evens", [2, 4, 6])
    for (label, values) in index.sorted() {
        print("{label}: {values.len()} values")
    }

    let maybe: List<Int?> = [.Some(1), .None, .Some(3)]
    let total = maybe.map(|value| value ?? 0)
    print(total)
}
```
**What runs today, and what is still future design.** User generic functions and generic methods are implemented, with inferred and explicit type arguments. User-defined generic types, trait bounds and const generics are not implemented. This program uses the built-in `Stack<Int>`, a generic function `show<T>`, concrete helpers, `Map<Text, List<Int>>` and `List<Int?>` from the built-in generic collections; `examples/generic-functions.morrow` shows more generic functions and generic methods.
## 17.8 Classes and interfaces
This program shows methods on an enum as data-oriented objects. Source: [`examples/spec17-08-objects.morrow`](../examples/spec17-08-objects.morrow).
```morrow
// 17.8 Objects as data: methods on an enum, with no class hierarchy.
enum Shape {
    Circle(radius: Float)
    Rect(width: Float, height: Float)
}

extend Shape {
    fn area(self: view Shape) -> Float {
        return match self {
            .Circle(radius) => 3.14159265 * radius * radius
            .Rect(width, height) => width * height
        }
    }

    fn name(self: view Shape) -> Text {
        return match self {
            .Circle(radius) => "circle"
            .Rect(width, height) => "rectangle"
        }
    }
}

fn main() {
    let shapes: List<Shape> = [
        Shape.Circle(2.0),
        Shape.Rect { width: 3.0, height: 4.0 },
    ]
    var total = 0.0
    for shape in shapes {
        total += shape.area()
    }
    print("total {total:.2}")
    for shape in shapes {
        print("{shape.name()}: {shape.area():.2}")
    }
}
```
**What runs today, and what is still future design.** Morrow has no `class`. Traits, `dyn Trait`, default methods and trait-bounded dispatch are still design-only. This version puts `area` and `name` on the `Shape` enum with `extend`, which gives the same data model without inheritance.
## 17.9 Data-oriented programming
This program shows arrays of columns for particle state. Source: [`examples/spec17-09-data-oriented.morrow`](../examples/spec17-09-data-oriented.morrow).
```morrow
// 17.9 Data-oriented programming: parallel columns instead of records.
fn main() {
    let count = 3
    var posX: List<Float> = List.new()
    var posY: List<Float> = List.new()
    var velX: List<Float> = List.new()
    var velY: List<Float> = List.new()
    var life: List<Float> = List.new()

    for i in 0..count {
        posX.push(i as Float)
        posY.push(0.0)
        velX.push(0.0)
        velY.push(0.0)
        life.push(5.0)
    }

    let dt = 0.1
    let gravity = -9.81
    for i in 0..posX.len() {
        velY[i] += gravity * dt
        posX[i] += velX[i] * dt
        posY[i] += velY[i] * dt
        life[i] -= dt
    }

    print("{posX.len()} particles, first at ({posX[0]}, {posY[0]:.3})")
    print("life {life[0]:.1}")
}
```
**What runs today, and what is still future design.** `@derive(Table)` and a built-in struct-of-arrays container are not implemented. The runnable program keeps the same data-oriented shape with parallel `List` columns for position, velocity and life, and an index loop.
## 17.10 Error handling
This program shows a typed error enum, throws, catch and validation. Source: [`examples/spec17-10-errors.morrow`](../examples/spec17-10-errors.morrow).
```morrow
// 17.10 Error handling with typed errors, propagation and catch.
enum ConfigError {
    Read(source: Text)
    Missing(key: Text)
    Invalid(key: Text, reason: Text)
}

extend ConfigError {
    fn message(self: view ConfigError) -> Text {
        return match self {
            .Read(source) => "could not read the config: {source}"
            .Missing(key) => "missing key `{key}`"
            .Invalid(key, reason) => "invalid value for `{key}`: {reason}"
        }
    }
}

type Config = { host: Text, port: Int }

fn findKey(text: view Text, key: view Text) -> Text? {
    for line in text.lines() {
        let parts = line.split("=")
        if parts.len() == 2 && parts[0].trim() == key {
            return .Some(parts[1].trim())
        }
    }
    return .None
}

fn load(fs: Fs, path: view Text) -> Config throws ConfigError {
    let text = fs.readText(path) catch (e) {
        throw ConfigError.Read("cannot read file")
    }
    let host = findKey(text, "host") ?? throw ConfigError.Missing("host")
    let portText = findKey(text, "port") ?? throw ConfigError.Missing("port")
    let port = Int.parse(portText) catch (e) {
        throw ConfigError.Invalid("port", "not a number")
    }
    if port < 1 || port > 65535 {
        throw ConfigError.Invalid("port", "out of range")
    }
    return Config { host: host.clone(), port: port }
}

fn main(fs: Fs) {
    let path = "target/spec17-config.txt"
    fs.writeText(path, "host = localhost\nport = 8080\n") catch {
        return
    }
    let config = load(fs, path) catch (e) {
        print("error: {e.message()}")
        return
    }
    print("listening on {config.host}:{config.port}")

    fs.writeText(path, "host = localhost\nport = 99999\n") catch {
        return
    }
    let bad = load(fs, path) catch (e) {
        print("error: {e.message()}")
        return
    }
    print("unexpected: {bad.host}")
}
```
**What runs today, and what is still future design.** Typed error enums, `throw`, `throws`, `catch`, `??` and `Fs` are implemented. `distinct` types, the `Error` trait and `From` conversions are still design-only, so `ConfigError` is an enum with a `message` method and errors are wrapped explicitly.
## 17.11 File operations
This program shows reading, writing, copying and checking a file with `Fs`. Source: [`examples/spec17-11-files.morrow`](../examples/spec17-11-files.morrow).
```morrow
// 17.11 File operations through the `Fs` capability.
fn copyText(fs: Fs, source: view Text, destination: view Text) -> Int throws IOError {
    let data = fs.readText(source)?
    fs.writeText(destination, data)?
    return data.len()
}

fn main(fs: Fs) throws IOError {
    let source = "target/spec17-input.txt"
    let output = "target/spec17-output.txt"
    fs.writeText(source, "line one\nline two\n")?

    let copied = copyText(fs, source, output)
    print("copied {copied} characters")
    print("destination exists: {fs.exists(output)}")

    let text = fs.readText(output)?
    for line in text.lines() {
        print("| {line}")
    }
}
```
**What runs today, and what is still future design.** `Fs.readText`, `Fs.writeText` and `Fs.exists` are implemented. Directory handles, recursive copy helpers, `Dir`, `File` values and automatic drop-based file closing are not implemented yet; the program uses the `Fs` capability on two files.
## 17.12 JSON serialisation
This program shows typed decode, encode, defaults and dynamic access. Source: [`examples/spec17-12-json.morrow`](../examples/spec17-12-json.morrow).
```morrow
// 17.12 JSON: typed decoding, encoding and dynamic access.
type User = {
    id: Int
    name: Text
    email: Text? = .None
    roles: List<Text> = List.new()
}

fn main() throws JsonError {
    let text = "\{ \"id\": 7, \"name\": \"Ada\", \"roles\": [\"admin\", \"dev\"] \}"
    var user = Json.decode<User>(text)?
    print("{user.name} has {user.roles.len()} roles")

    user.email = .Some("ada@example.com")
    let encoded = Json.encode(user)?
    print(encoded)

    let value = Json.parse(text)?
    let name = value.text("name") ?? "?"
    print("dynamic name: {name}")
}
```
**What runs today, and what is still future design.** `Json.decode<T>`, `Json.encode`, `Json.parse` and `JsonError` are implemented. `@derive(Json)` and field-rename attributes such as `@json(name: ...)` are not implemented, so the program uses plain field names and an explicit optional field.
## 17.13 HTTP requests
This program shows request validation and typed error mapping. Source: [`examples/spec17-13-http.morrow`](../examples/spec17-13-http.morrow).
```morrow
// 17.13 Request and response handling, using a local response value.
enum RequestError {
    Status(code: Int)
}

extend RequestError {
    fn message(self: view RequestError) -> Text {
        return match self {
            .Status(code) => "request failed with status {code}"
        }
    }
}

enum ApiError {
    Http(code: Int)
    Shape(reason: Text)
}

extend ApiError {
    fn message(self: view ApiError) -> Text {
        return match self {
            .Http(code) => "request failed: status {code}"
            .Shape(reason) => "bad payload: {reason}"
        }
    }
}

type Response = { status: Int, body: Text }
type Release = { tag: Text, publishedAt: Text }

fn requireStatus(response: Response) -> Response throws ApiError {
    if response.status != 200 {
        throw ApiError.Http(response.status)
    }
    return response
}

fn latestRelease(response: Response) -> Release throws ApiError {
    let ok = requireStatus(response)?
    let release = Json.decode<Release>(ok.body) catch (e) {
        throw ApiError.Shape("could not decode release")
    }
    return release
}

fn main() {
    let good: Response = {
        status: 200,
        body: "\{ \"tag\": \"v0.6.1\", \"publishedAt\": \"2026-12-18\" \}"
    }
    let release = latestRelease(good) catch (e) {
        print("error: {e.message()}")
        return
    }
    print("{release.tag} published {release.publishedAt}")

    let missing = Response { status: 404, body: "{}" }
    let missingRelease = latestRelease(missing) catch (e) {
        print("error: {e.message()}")
        return
    }
    print("{missingRelease.tag}")
}
```
**What runs today, and what is still future design.** The `Net` capability and `std.http` client are not implemented yet. This program keeps the same response, validation and error-shape design with a local `Response` value, `requireStatus` and `Json.decode<Release>`.
## 17.14 Async programming
This program shows fetching several pages and collecting results. Source: [`examples/spec17-14-async.morrow`](../examples/spec17-14-async.morrow).
```morrow
// 17.14 Fetching several pages in order. Structured tasks are planned.
type Page = { url: Text, bytes: Int }

fn fetchOne(url: view Text) -> Page {
    let size = url.len() * 10
    return Page { url: url.clone(), bytes: size }
}

fn fetchAll(urls: view List<Text>) -> List<Page> {
    var pages: List<Page> = List.new()
    for url in urls {
        pages.push(fetchOne(url))
    }
    return pages
}

fn main() {
    let urls = [
        "https://example.com",
        "https://example.org/docs",
    ]
    let pages = fetchAll(urls)
    for page in pages {
        print("{page.url}: {page.bytes} bytes")
    }
}
```
**What runs today, and what is still future design.** There is no `async`/`await` syntax in Morrow, and `scope`, `spawn`, `Task` and `withDeadline` from the design are not implemented. The program performs the same work in order with a plain loop over a local page model.
## 17.15 Parallel programming
This program shows brightening a list of images with disjoint mutable iteration. Source: [`examples/spec17-15-parallel.morrow`](../examples/spec17-15-parallel.morrow).
```morrow
// 17.15 Processing a list of images one by one.
type Image = {
    name: Text
    pixels: List<Int>
}

extend Image {
    fn brighten(self: mut Image, amount: Int) {
        for i in 0..self.pixels.len() {
            let next = self.pixels[i] + amount
            if next > 255 {
                self.pixels[i] = 255
            } else {
                self.pixels[i] = next
            }
        }
    }
}

fn makeImage(name: Text, pixel: Int) -> Image {
    return Image { name: name, pixels: List.of(pixel, pixel) }
}

fn main() {
    var images: List<Image> = [
        makeImage("sky", 200),
        makeImage("field", 100),
    ]
    var processed = 0
    for mut image in images {
        image.brighten(20)
        processed += 1
    }
    print("processed {processed} images")
    for image in images {
        print("{image.name}: first pixel {image.pixels[0]}")
    }
}
```
**What runs today, and what is still future design.** `par.forEach`, `Atomic` and threads from the design are not implemented yet. The program processes the images one by one with `for mut image in images`, keeping ownership and mutation rules the same.
## 17.16 GUI application
This program shows a state, message and view model for a counter. Source: [`examples/spec17-16-gui.morrow`](../examples/spec17-16-gui.morrow).
```morrow
// 17.16 A headless GUI state, message and view model.
type Counter = {
    count: Int
    name: Text
}

enum Msg {
    Increment
    Rename(text: Text)
}

extend Counter {
    fn update(self: mut Counter, msg: Msg) {
        match msg {
            .Increment => { self.count += 1 }
            .Rename(text) => { self.name = text }
        }
    }
}

fn render(state: view Counter) -> Text {
    return "Hello, {state.name}\nCount: {state.count}\n[Increment] [name: {state.name}]"
}

fn main() {
    var state = Counter { count: 0, name: "world" }
    state.update(.Increment)
    state.update(.Increment)
    state.update(.Rename("Morrow"))
    print(render(state))
}
```
**What runs today, and what is still future design.** The official GUI package has a pure-Morrow API, but package imports and a window backend are not implemented. This program runs the same state, message enum, update method and text view without opening a window.
## 17.17 Game development
This program shows a headless world update with player, bullets and score. Source: [`examples/spec17-17-game.morrow`](../examples/spec17-17-game.morrow).
```morrow
// 17.17 A headless game loop: player input, bullets and score.
type Vec2 = { x: Float, y: Float }
type Player = { pos: Vec2, vel: Vec2, health: Int }
type Bullet = { pos: Vec2, vel: Vec2, ttl: Float }

type World = {
    player: Player
    bullets: List<Bullet>
    score: Int
}

extend World {
    fn step(self: mut World, dt: Float, fire: Bool, scoreStep: Int) {
        let nextX = self.player.pos.x + self.player.vel.x * dt
        let nextY = self.player.pos.y + self.player.vel.y * dt
        self.player.pos.x = nextX
        self.player.pos.y = nextY

        if fire {
            let shot: Bullet = {
                pos: Vec2 { x: nextX, y: nextY },
                vel: Vec2 { x: 0.0, y: -60.0 },
                ttl: 2.0
            }
            self.bullets.push(shot)
        }

        for mut bullet in self.bullets {
            bullet.pos.x += bullet.vel.x * dt
            bullet.pos.y += bullet.vel.y * dt
            bullet.ttl -= dt
        }
        self.bullets.retain(|b| b.ttl > 0.0)
        self.score += scoreStep
    }
}

fn main() {
    let initialPlayer: Player = {
        pos: Vec2 { x: 0.0, y: 0.0 },
        vel: Vec2 { x: 10.0, y: 0.0 },
        health: 100
    }
    var world: World = {
        player: initialPlayer,
        bullets: List.new(),
        score: 0
    }
    world.step(1.0, false, 0)
    world.step(0.5, true, 1)
    world.step(0.5, false, 1)

    print("player at ({world.player.pos.x}, {world.player.pos.y})")
    let bullet = world.bullets.first().unwrap()
    print("bullets: {world.bullets.len()}, first at y {bullet.pos.y}, ttl {bullet.ttl}")
    print("score {world.score}")
}
```
**What runs today, and what is still future design.** The official graphics package has a pure-Morrow API, but package imports, a renderer and a frame loop are not implemented. This program models the game world, input flags, bullet movement, expiry and score in a testable step function.
## 17.18 C interoperability
This program shows a safe wrapper type with a constructor and sampling method. Source: [`examples/spec17-18-foreign.morrow`](../examples/spec17-18-foreign.morrow).
```morrow
// 17.18 A safe native-style wrapper. Direct C calls are planned, not enabled.
type Noise = {
    frequency: Float
    octaves: Int
    seed: Int
}

fn makeNoise(frequency: Float, octaves: Int, seed: Int) -> Noise {
    let result: Noise = {
        frequency: frequency,
        octaves: octaves,
        seed: seed
    }
    return result
}

extend Noise {
    fn sample(self: view Noise, x: Float, y: Float) -> Float {
        let raw = (x * 0.7 + y * 0.3) * self.frequency * (self.seed as Float)
        let octaveFactor = 1.0 + (self.octaves as Float) * 0.01
        return raw * octaveFactor
    }
}

fn main() {
    let n = makeNoise(0.01, 4, 42)
    print("{n.sample(0.5, 0.5):.4}")
}
```
**What runs today, and what is still future design.** `extern c`, generated bindings, `Foreign<T>`, `@own`, `@layout` and `unsafe` are not implemented yet. The runnable program keeps the wrapper shape with pure Morrow code: a private `makeNoise` constructor and `Noise.sample`.
## 17.19 Manual memory management
This program shows alignment, a bump cursor and an out-of-space check. Source: [`examples/spec17-19-memory.morrow`](../examples/spec17-19-memory.morrow).
```morrow
// 17.19 A bump allocator model over a fixed list of slots.
type Bump = {
    buffer: List<Int>
    offset: Int
    capacity: Int
}

fn alignUp(value: Int, align: Int) -> Int = ((value + align - 1) / align) * align

extend Bump {
    fn allocate(self: mut Bump, size: Int) -> Int? {
        let aligned = alignUp(self.offset, 8)
        let end = aligned + size
        if end > self.capacity {
            return .None
        }
        self.offset = end
        return .Some(aligned)
    }
}

fn main() {
    var buffer: List<Int> = List.new()
    for i in 0..64 {
        buffer.push(0)
    }
    var bump: Bump = {
        buffer: buffer,
        offset: 0,
        capacity: 64
    }

    let first = bump.allocate(12) ?? -1
    let second = bump.allocate(8) ?? -1
    let failed = bump.allocate(100)
    print("first offset {first}, second offset {second}")
    print("used {bump.offset} of {bump.capacity} slots")
    print("large allocation succeeded: {failed.isSome()}")
}
```
**What runs today, and what is still future design.** Allocators, raw pointers, `unsafe`, `Cell`, `Allocator` conformance and `List.in(allocator)` are not implemented. This program models the bump allocator over a fixed `List<Int>` of slots, with alignment and capacity checks.
## 17.20 Compile-time programming
This program shows building a prime table and squares before later work. Source: [`examples/spec17-20-compile-time.morrow`](../examples/spec17-20-compile-time.morrow).
```morrow
// 17.20 Computing a prime table and squares before the rest of main runs.
fn isPrime(n: Int) -> Bool {
    if n < 2 {
        return false
    }
    var d = 2
    while d * d <= n {
        if n % d == 0 {
            return false
        }
        d += 1
    }
    return true
}

fn squares(count: Int) -> List<Int> {
    var table: List<Int> = List.new()
    for i in 0..count {
        table.push(i * i)
    }
    return table
}

fn main() {
    var primes: List<Int> = List.new()
    for n in 2..100 {
        if isPrime(n) {
            primes.push(n)
        }
    }
    let table = squares(4)
    print("{primes.len()} primes below 100")
    print("last prime {primes.last().unwrap()}")
    print("square 4 = {table[3]}")
}
```
**What runs today, and what is still future design.** `comptime`, `@derive`, compile-time collection and fixed-size const generics are not implemented. The program computes the same prime list and square table at the start of `main` and prints the results.
## 17.21 Plugin systems
This program shows plugin metadata and a filtered text operation. Source: [`examples/spec17-21-plugin.morrow`](../examples/spec17-21-plugin.morrow).
```morrow
// 17.21 A text filter with plugin-style metadata and a size limit.
type Plugin = {
    name: Text
    version: Text
    maxBytes: Int
}

fn applyFilter(plugin: view Plugin, input: view Text) -> Text {
    if input.len() > plugin.maxBytes {
        return "[input too large]"
    }
    return input.replace("secret", "[redacted]")
}

fn main() {
    let plugin: Plugin = {
        name: "redact",
        version: "1.0.0",
        maxBytes: 16
    }
    let filtered = applyFilter(plugin, "secret=abc")
    print("{plugin.name} {plugin.version}: {filtered}")
    let longInput = "secret=this-input-is-too-large"
    print(applyFilter(plugin, longInput))
}
```
**What runs today, and what is still future design.** `Dyn`, the plugin ABI, `PluginHandle`, resource policies and `@export` are not implemented. This program models the plugin as a metadata record and a pure function with a size limit and redaction rule.
## 17.22 A low-level systems example
This program shows UART register writes, status polling and byte iteration. Source: [`examples/spec17-22-systems.morrow`](../examples/spec17-22-systems.morrow).
```morrow
// 17.22 A UART register model, without direct hardware access.
const DATA: Int = 0
const STATUS: Int = 1
const CONTROL: Int = 2
const TX_READY: Int = 32
const ENABLE: Int = 1

type Uart = { regs: List<Int> }

fn initUart() -> Uart {
    var regs: List<Int> = List.of(0, TX_READY, 0)
    regs[CONTROL] = ENABLE
    return Uart { regs: regs }
}

extend Uart {
    fn write(self: mut Uart, byte: Int) {
        while (self.regs[STATUS] & TX_READY) == 0 {
            // Wait for the transmitter in real hardware.
        }
        self.regs[DATA] = byte
    }

    fn writeText(self: mut Uart, text: view Text) {
        for byte in text.bytes() {
            while (self.regs[STATUS] & TX_READY) == 0 {
                // Wait for the transmitter in real hardware.
            }
            self.regs[DATA] = byte
        }
    }
}

fn main() {
    var uart = initUart()
    uart.writeText("Morrow")
    print("last byte: {uart.regs[DATA]}")
    print("control enabled: {(uart.regs[CONTROL] & ENABLE) != 0}")
}
```
**What runs today, and what is still future design.** Raw pointers, volatile memory-mapped I/O, `unsafe`, `@export`, no-runtime profiles and direct hardware registers are not implemented. This program models the UART registers with a `List<Int>`, using `Text.bytes()` and the same enable/status/data logic.
## 17.23 A complete small application
This program shows a task store with file storage, JSON, errors and tests. Source: [`examples/spec17-23-application.morrow`](../examples/spec17-23-application.morrow).
```morrow
// 17.23 A small task application with errors, JSON, files and a store.
type Task = {
    id: Int
    title: Text
    done: Bool = false
    created: Int
}

type Store = {
    nextId: Int = 1
    tasks: List<Task> = List.new()
}

enum AppError {
    Storage(reason: Text)
    Corrupt(reason: Text)
    NotFound(id: Int)
    InvalidTitle
}

extend AppError {
    fn message(self: view AppError) -> Text {
        return match self {
            .Storage(reason) => "storage error: {reason}"
            .Corrupt(reason) => "corrupt store: {reason}"
            .NotFound(id) => "no task with id {id}"
            .InvalidTitle => "task title cannot be empty"
        }
    }
}

const STORE_PATH: Text = "target/spec17-tasks.json"

fn validateTitle(title: view Text) -> Text throws AppError {
    if title.trim().isEmpty() {
        throw AppError.InvalidTitle
    }
    return title.clone()
}

extend Store {
    fn addTask(self: mut Store, title: view Text, created: Int) -> Int {
        let id = self.nextId
        self.nextId += 1
        let task: Task = {
            id: id,
            title: title.clone(),
            done: false,
            created: created
        }
        self.tasks.push(task)
        return id
    }

    fn completeTask(self: mut Store, id: Int) -> Bool {
        for i in 0..self.tasks.len() {
            if self.tasks[i].id == id {
                self.tasks[i].done = true
                return true
            }
        }
        return false
    }
}

fn emptyStore() -> Store {
    return Store { nextId: 1, tasks: List.new() }
}

fn load(fs: Fs) -> Store throws AppError {
    if !fs.exists(STORE_PATH) {
        return emptyStore()
    }
    let text = fs.readText(STORE_PATH) catch (e) {
        throw AppError.Storage("cannot read the task file")
    }
    let store = Json.decode<Store>(text) catch (e) {
        throw AppError.Corrupt("invalid JSON")
    }
    return store
}

fn save(fs: Fs, store: view Store) throws AppError {
    let text = Json.encode(store) catch (e) {
        throw AppError.Storage("cannot encode tasks")
    }
    fs.writeText(STORE_PATH, text) catch (e) {
        throw AppError.Storage("cannot write the task file")
    }
}

fn main(fs: Fs) {
    fs.writeText(STORE_PATH, "\{ \"nextId\": 1, \"tasks\": [] \}") catch {
        return
    }
    var store = load(fs) catch (e) {
        print("error: {e.message()}")
        return
    }
    let firstTitle = validateTitle("Learn Morrow") catch (e) {
        print("error: {e.message()}")
        return
    }
    let secondTitle = validateTitle("Build a project") catch (e) {
        print("error: {e.message()}")
        return
    }
    let first = store.addTask(firstTitle, 0)
    let second = store.addTask(secondTitle, 0)
    print("added tasks {first} and {second}")

    let completed = store.completeTask(first)
    print("completed first: {completed}")
    save(fs, store) catch (e) {
        print("error: {e.message()}")
        return
    }

    var reloaded = load(fs) catch (e) {
        print("error: {e.message()}")
        return
    }
    for task in reloaded.tasks {
        let mark = if task.done { "x" } else { " " }
        print("[{mark}] {task.id}: {task.title}")
    }
    let missing = AppError.NotFound(99)
    print("missing: {missing.message()}")
}

@test
fn addTaskAssignsIds() {
    var store = emptyStore()
    let id = store.addTask("Learn Morrow", 0)
    assert(id == 1, "the first task gets id 1")
    assert(store.tasks.len() == 1, "the new task is stored")
}

@test
fn completeMissingTaskReturnsFalse() {
    var store = emptyStore()
    assert(!store.completeTask(99), "a missing task is not completed")
}
```
**What runs today, and what is still future design.** This uses current capabilities and types: `Fs`, `Json`, typed error enums, `throws`, `catch`, records and `extend` methods. `Clock`, `Args`, `@derive(Json)` and automatic error conversion are not used because they are not implemented; the program writes and reloads a JSON task file.
## 17.24 Leniency profiles
This program shows file, function, block and statement profiles and the documented cast conversions. Source: [`examples/spec17-24-leniency.morrow`](../examples/spec17-24-leniency.morrow).
```morrow
// 17.24 Leniency profiles, scopes and documented conversions.
@file:leniency("slight")

const LIMIT: Float = 10

@leniency("strict")
fn exactRatio(total: Int, count: Int) -> Float {
    return (total as Float) / (count as Float)
}

@leniency("lenient")
fn describe(score: Int) -> Text {
    let grade: Text = 'A'
    let bonus: Option<Int> = 5
    return "{grade}: {score + bonus.unwrapOr(0)}"
}

fn main() {
    // Both operands are Int, so `/` divides as integers before the result
    // widens to Float.
    let integerRatio: Float = 5 / 2
    print(integerRatio)

    // Mixed arithmetic widens the Int operand before the operation.
    let mixed: Float = 1 + 2.5
    print(mixed)
    print(1.0 == 1)
    print(LIMIT)

    print(exactRatio(5, 2))
    print(describe(90))

    @leniency("lenient") {
        let letter: Text = 'B'
        print(letter)
    }

    // The block is closed, so the file-level `slight` profile applies again.
    let widened: Float = 7
    print(widened)

    @leniency("lenient")
    let wrapped: Option<Int> = 8
    print(wrapped.unwrapOr(0))
}
```
**What runs today, and what is still future design.** All five profiles, rule overrides, project `[syntax]` settings and item, block and statement attributes are implemented. Leniency never changes integer division: `5 / 2` stays `2`, then widens to `2.0`. The native direct backend refuses non-strict leniency with `N001`; use the interpreter, bytecode VM, fused build or WebAssembly. Chapter [27](27-leniency.md) covers the full feature in depth.
## 17.25 Dynamic JSON conversions
This program shows runtime-checked conversions between `Json` and static types. Source: [`examples/spec17-25-dynamic.morrow`](../examples/spec17-25-dynamic.morrow).
```morrow
// 17.25 Dynamic JSON conversions under the `dynamic` profile.
type Server = {
    host: Text
    port: Int
    tls: Bool
}

@leniency("dynamic")
fn main() {
    let raw: Json = 41
    let count: Int = raw
    print(count + 1)

    let text: Json = "morrow"
    let label: Text = text
    print(label)

    let encoded: Json = Server { host: "localhost", port: 8080, tls: true }
    let server: Server = encoded
    print("{server.host}:{server.port} tls={server.tls}")

    let list: Json = [1, 2, 3]
    let numbers: List<Int> = list
    print(numbers.len())

    let optText: Json = "value"
    let maybe: Option<Text> = optText
    print(maybe.unwrapOr("none"))

    // `Json.decode<T>` remains the checked boundary for expected failures.
    let decoded = Json.decode<Server>("\\{ \"host\": \"example.com\", \"port\": 443, \"tls\": true \\}") catch (e) {
        print("decode failed")
        return
    }
    print("{decoded.host} uses {decoded.port}")

    @leniency("strict") {
        let plain = 7
        print(plain)
    }
}
```
**What runs today, and what is still future design.** `dynamic` enables runtime-checked encoding to `Json` and decoding from `Json` for supported static types. A shape or type mismatch stops execution with a panic, not a default value; `Json.decode<T>` stays the checked API that returns `Result`. Dynamic values add no method lookup, dynamic dispatch or narrowing.
## 17.26 Error isolation
This program shows `isolate`, a retry loop and a fallback. Source: [`examples/spec17-26-isolation.morrow`](../examples/spec17-26-isolation.morrow).
```morrow
// 17.26 Fault isolation with `isolate`, retries and explicit handling.
enum LoadError {
    Missing(name: Text)
    Corrupt(name: Text, reason: Text)
}

fn load(name: Text, attempts: Int) -> Int throws LoadError {
    if attempts < 2 {
        throw LoadError.Missing(name)
    }
    if name.isEmpty() {
        throw LoadError.Corrupt(name, "empty name")
    }
    return 40 + attempts
}

// Enable only error isolation here; casts remain strict in this function.
@recoverable_errors("isolated")
fn recover(name: Text, limit: Int) -> Int {
    var attempt = 0
    while attempt < limit {
        attempt += 1
        let result = isolate(|| load(name, attempt))
        match result {
            .Ok(value) => {
                print("loaded {name} on attempt {attempt}: {value}")
                return value
            }
            .Err(error) => {
                print("attempt {attempt} failed: {error}")
            }
        }
    }
    print("giving up on {name}")
    return 0
}

@leniency("fault-tolerant")
fn main() {
    let value = recover("config", 3)
    print("final: {value}")

    let fallback = isolate(|| load("missing", 0)).unwrapOr(-1)
    print("fallback: {fallback}")

    // `catch` still handles a declared error directly.
    let caught = load("direct", 0) catch (error) {
        print("caught: {error}")
        -1
    }
    print("caught value: {caught}")

    // `fault-tolerant` includes lenient casts; both operands are Int here.
    let ratio: Float = 5 / 2
    print(ratio)
}
```
**What runs today, and what is still future design.** `isolate` returns a `Result` for declared errors and never catches panics, failed assertions, arithmetic failures or bounds failures. `fault-tolerant` enables lenient casts plus isolation; `@recoverable_errors("isolated")` enables isolation alone. Error isolation does not suspend, restart or skip unrelated work automatically, so the example writes its own retry loop.
---
## 17.27 Example index
| # | Example | Runnable file | Main constructs | Still future design |
|---|---|---|---|---|
| 1 | Hello | spec17-01-hello.morrow | `fn`, `print` | — |
| 2 | Variables | spec17-02-variables.morrow | `let`, `var`, `const`, tuples, destructuring, interpolation | — |
| 3 | Functions | spec17-03-functions.morrow | expression body, defaults, `view` | contracts (`requires`), variadics |
| 4 | Closures | spec17-04-closures.morrow | capture, `sortedBy`, `filter`, `map` | stored owning closures |
| 5 | Collections | spec17-05-collections.morrow | `Map`, `Set`, `List`, `??`, sorted iteration | `Map.update`, lazy iterators, collection traits |
| 6 | Patterns | spec17-06-patterns.morrow | enum, exhaustive `match`, guards, bindings | `Box`, range patterns |
| 7 | Generics | spec17-07-generics.morrow | concrete stack, built-in generic collections | user generic types, trait bounds, const generics |
| 8 | Objects | spec17-08-objects.morrow | `extend` methods on an enum | traits, `dyn`, default methods |
| 9 | Data-oriented | spec17-09-data-oriented.morrow | parallel `List` columns, index loops | `@derive(Table)`, SoA container |
| 10 | Errors | spec17-10-errors.morrow | error enum, `throw`, `throws`, `catch` | `distinct`, `Error`, `From` |
| 11 | Files | spec17-11-files.morrow | `Fs`, `readText`, `writeText`, `exists` | `Dir`, `File`, drop-based closing |
| 12 | JSON | spec17-12-json.morrow | typed decode and encode, dynamic parse | `@derive(Json)`, `@json` rename |
| 13 | HTTP | spec17-13-http.morrow | status validation, error mapping, JSON body | `Net`, `std.http` |
| 14 | Async | spec17-14-async.morrow | ordered page collection | `scope`, `spawn`, `Task`, deadline |
| 15 | Parallel | spec17-15-parallel.morrow | `for mut` over images | `par.forEach`, `Atomic`, threads |
| 16 | GUI | spec17-16-gui.morrow | state, message enum, update, text view | GUI package imports, event loop |
| 17 | Game | spec17-17-game.morrow | world step, bullets, score | graphics package backend, frame loop |
| 18 | C | spec17-18-foreign.morrow | wrapper type, factory function, method | `extern c`, `Foreign`, `@own`, bindings |
| 19 | Manual memory | spec17-19-memory.morrow | alignment, bump cursor, capacity check | `Allocator`, `unsafe`, pointers, `Cell` |
| 20 | Compile time | spec17-20-compile-time.morrow | prime table and squares before use | `comptime`, `@derive`, const generics |
| 21 | Plugins | spec17-21-plugin.morrow | metadata record, size limit, redaction | `Dyn`, plugin ABI, policy limits |
| 22 | Systems | spec17-22-systems.morrow | register model, polling, `Text.bytes` | volatile MMIO, `Ptr`, `@export`, no-runtime |
| 23 | Application | spec17-23-application.morrow | `Fs`, `Json`, error enum, records, methods, tests | `Clock`, `Args`, `@derive`, auto `From` |
| 24 | Leniency profiles | spec17-24-leniency.morrow | `@file`, function, block and statement leniency profiles, casts | native direct backend support |
| 25 | Dynamic JSON | spec17-25-dynamic.morrow | `dynamic` profile, `Json` encode/decode conversions | checked non-panicking conversion form |
| 26 | Error isolation | spec17-26-isolation.morrow | `isolate`, retries, `recoverable_errors`, `catch` | isolation beyond declared errors |
