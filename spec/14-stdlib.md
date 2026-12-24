# 14 — Standard library

Status: **normative** for the tier boundaries and the rules; **design sketch** for
individual APIs, which are not frozen and are marked as such in `morrow doc`.

**Implementation status (v0.6, 23 December 2026).** The reference toolchain
implements a substantial practical subset of this chapter: built-in `List`,
`Map`, `Set`, `Queue`, `Stack`, `Deque`, `TextBuilder`, `Text`, `Option`,
`Result`, `Range`, `Json`, `Iterator<T>`, `Regex`, `File`, `ArgParser`,
`ParsedArgs` and `ProcessOutput`; expanded pure combinators on `Option`,
`Result` and `Range`; `std.core` (`toText`, `typeName`, `identity`, `compare`);
`std.io` console helpers, `ask`, `readInt` and standard stream capabilities;
`std.math` constants, floating-point/integer helpers, extended rounding/log/
interpolation helpers, seeded random and deterministic noise; `std.text`
methods, UTF-8/UTF-16/hex/Base64/URL codecs, Unicode-safe indexing methods and
regex helpers; `std.collections` pure algorithm functions; `std.fs` `Fs`
capability with whole-file and streamed `File` I/O, directories, metadata,
copy/rename/remove and portable path helpers; `std.data` CSV, TOML and XML
parsers/writers plus `Json.isValid`; `std.time` UTC calendar/duration helpers;
`std.sys` platform helpers; and `std.cli` argument parsing, prompting, tables,
progress/spinners, styling and cursor helpers with the `Fs`, `Args`, `Clock`,
`Env`, `System`, `Process` and `Assets` capabilities. User generic functions
and generic methods work with these types. Interpreter, bytecode VM, standalone
VM, fused executables and WebAssembly share the same runtime behavior; the
native tier covers only the scalar core and refuses the rest with `N001`.
Everything else below is a design sketch. When this chapter and
[IMPLEMENTATION_STATUS.md](../IMPLEMENTATION_STATUS.md) disagree, the status file
is correct for the reference implementation.

Additional convenience methods implemented for the current examples are
`Text.lines()`, `Text.bytes()`, `Float.sqrt()`, `Float.abs()` and the eager
`List` helpers described below. `List<T>` supports `len`, `isEmpty`, `get`,
`first`, `last`, `contains`, `indexOf`, `lastIndexOf`, `reversed`,
`push`/`add`, `pop`, `insert`, `removeAt`, `remove`, `clear`, `retain`,
`reverse`, `sort`, `sortBy`/`sortedBy`, `map`, `flatMap`, `filter`, `any`, `all`, `find`,
`findIndex`, `count`, `forEach`, `fold`, `reduce`, `join`, `chunked`, `take`,
`drop`, `toSet`, `toQueue`, `toStack` and `toDeque`. `add(value)` is an
alias of `push(value)` and appends one element at the end without an index.
`get` and `removeAt` return `Option` for out-of-range indices; `first` and
`last` return `Option` on an empty list; `insert(index, value)` accepts
`0..=len` and panics outside that range without clamping; `remove(value)`
removes the first equal element and returns whether one was removed;
`reversed()` returns a new list and leaves the source unchanged. `len()` and
`isEmpty()` are the standard collection accessors; there are no `length()` or
`size()` aliases. Fixed arrays support only `len()` and `isEmpty()`.

`Map<K, V>` supports `len`, `isEmpty`, `insert`, `get`, `getOrElse`,
`containsKey`, `containsValue`, `remove`, `keys`, `values`, `entries`,
`merge`, `mapValues`, `sorted` and `clear`. `containsValue(value)` and `getOrElse`
use `==`; `containsValue` returns false on an empty map and `getOrElse`
returns its fallback for a missing key; `clear()` needs a mutable place.
`Set<T>` is a built-in generic set with `Set.new()` (annotation required) and
`Set.of(...)` (deduplicating, first occurrence order). It supports `len`,
`isEmpty`, `contains`, `insert -> Bool`, `remove -> Bool`, `clear`, `values`,
`sorted`, `union`, `intersection`, `difference`, `symmetricDifference`,
`isSubsetOf`, `isSupersetOf`, order-insensitive `==`, insertion-order printing
and `for` iteration. `insert`/`remove`/`clear` need a mutable place; `for mut`
over a `Set` reports `T034`; `sorted()` needs ordered elements. `Set` uses
linear `==` equality (including records, enums and nested collections), not
hashing. JSON encodes a `Set` as an array and `Json.decode<Set<T>>` removes
duplicate values. All built-in collection constructors also accept explicit
type arguments: `List<Int>.new()`, `List<Text>.of("a")`,
`Map<Text, Int>.new()`, `Set<Int>.new()`, `Set<Int>.of(1)`, `Queue<Int>.new()`,
`Queue<Text>.of("a")`, `Stack<Int>.new()`, `Stack<Int>.of(1, 2)`,
`Deque<Int>.new()` and `Deque<Int>.of(2, 3)`. Wrong type-argument counts report
`T008`.

`Queue<T>`, `Stack<T>` and `Deque<T>` are built-in generic collections with
`new()` (annotation required) and `of(...)`. `Queue` provides `len`, `isEmpty`,
`contains`, `values`, `enqueue`, `dequeue`, `front`, `back` and `clear`;
`Stack` provides `len`, `isEmpty`, `contains`, `values`, `push`, `pop`, `peek`
and `clear`; `Deque` provides `len`, `isEmpty`, `contains`, `values`,
`pushFront`, `pushBack`, `popFront`, `popBack`, `front`, `back` and `clear`.
End reads and removals return `Option`; mutating calls need a mutable place
(`M020`); `for mut` over these collections reports `T034`. Equality is
order-sensitive, iteration and printing go front-to-back (`Stack.values()` is
bottom-to-top), their JSON form is an array, and `Json.decode<T>` reads them
back. `TextBuilder` is a mutable UTF-8 buffer (`new`, `append`, `appendChar`,
`appendLine`, `clear`, `len`, `isEmpty`, `build`) with value semantics; JSON
encodes it as a string. `List` also provides `flatMap`, `chunked(size)`,
`take(count)`, `drop(count)` and `toSet`/`toQueue`/`toStack`/`toDeque`.
`chunked(size)` panics for `size <= 0`, `take`/`drop` panic for negative counts
and clamp large counts. `Queue`, `Stack`, `Deque` and `TextBuilder` are
refused by native builds with `N001`.

Eager collection methods still return collections immediately (`List.map` and
`List.filter` return a new `List`; queries such as `any`, `all`, `find`,
`findIndex`, `count`, `forEach`, `fold` and `reduce` run to completion during
the call). Lazy pipelines use the built-in `Iterator<T>` type: every collection
and range has `.iter()`, adapters such as `map`, `filter`, `take`, `skip`,
`chain`, `zip`, `enumerate`, `flatMap`, `takeWhile` and `dropWhile` are lazy,
and terminal methods (`collect`, `toList`, `toSet`, `count`, `fold`, `reduce`,
`any`, `all`, `find`, `first`, `last`, `sum`, `product`, `min`, `max`, `join`)
consume the iterator. `Iterator.new()` and `Iterator.of(...)` create iterators
directly. See `docs/iterators.md`.
`Map` indexing and `Map.get` return `Option`; a missing key is `.None`, not a
panic. Map iteration through `keys`, `values` and `entries` is insertion order;
`sorted()` sorts by key and yields `(key, value)` tuples. `Set` iteration and
`values()` are insertion order; set equality is order-insensitive.

## 14.1 Four tiers, one rule each

| Tier | Ships with | Stability | Rule for inclusion |
|---|---|---|---|
| **`core`** | every program, no runtime, no allocator | stable forever | needed to express the language |
| **`alloc`** | every program in `alloc`-capable profiles | stable forever | owning containers and heap types |
| **`std`** | most programs, capability-gated | stable with deprecation | every program that talks to a machine or a network needs it |
| **official packages** | opt-in, versioned separately | semver | domain functionality: GUI, graphics, audio, ML, databases |
| **community** | opt-in | their own | everything else |

The inclusion test for `std`: *would two independent projects of this kind
otherwise each write their own, and get it wrong?* JSON parsing, UTF-8 handling,
cryptographic primitives, and HTTP framing pass. A web framework, an ORM, a game
engine and a GUI toolkit fail, because "right" is a design choice, not a fact.

## 14.2 `core`

No allocation, no OS, no threads, no panics beyond `abort`. This is the target for
kernels, bootloaders, and freestanding embedded.

| Module | Contents |
|---|---|
| `core.option` | `Option<T>`, `??`, combinators (implemented: `isSome`, `isNone`, `unwrapOr`, `unwrapOrElse`, `orElse`, `unwrap`, `map`, `filter`, `andThen`, `okOr`, `contains`, `mapOr`, `zip`, `or`, `expect`, `inspect`; `std.core` namespace supplies `toText`/`typeName`/`identity`/`compare`) |
| `core.result` | `Result<T, E>`, `?`, combinators (implemented: `isOk`, `isErr`, `ok`, `err`, `unwrapOr`, `unwrapOrElse`, `map`, `mapErr`, `andThen`, `unwrap`, `expect`, `mapOr`, `or`, `inspect`; `?` on `Option` is not implemented) |
| `core.iter` | `Range` (`start`, `end`, `isInclusive`, `contains`, `len`, `isEmpty`, `values`, `iter`, `first`, `last`) and built-in lazy `Iterator<T>` with adapters and terminal operations (implemented; user traits and an `IntoIterator` protocol are design-only) |
| `core.cmp` | `Eq`, `Ord`, `PartialOrd`, `Ordering` |
| `core.hash` | `Hasher`, `Hash`, the default SipHash-1-3 |
| `core.num` | integer/float traits, checked/wrapping/saturating ops, `NonZero` |
| `core.text` | `Text` view operations: `len`, `chars`, `bytes`, `split`, `splitWhitespace`, `wordSpans` (on `view [u8]`), `lines`, `trim`, `toLower`, `parse`, `find`, `startsWith`, `replace`, comparisons, `TextBuilder` over a caller buffer |
| `core.mem` | `sizeOf`, `alignOf`, `swap`, `replace`, `take`, `MaybeUninit` |
| `core.ptr` | `Ptr`, `MutPtr`, `NonNull`, pointer arithmetic (unsafe) |
| `core.fmt` | `Display`, `Debug`, the interpolation machinery |
| `core.slice` | `view [T]`, `mut [T]`, sorting, searching, chunking |
| `core.array` | `[T; N]` operations, `zip`, `map` |
| `core.async` | nothing (no tasks in `core`) |

`Text` in `core` is a view over UTF-8 with no ownership. `alloc.Text` adds the
owning, copy-on-write type. This split is what lets a kernel parse a string
without a heap.

## 14.3 `alloc`

| Module | Contents | Notes |
|---|---|---|
| `alloc.list` | `List<T>`; constructors `new`, `of`, `withCapacity`, `zeros`, `in(allocator)`; `push`, `pop`, `insert`, `remove`, `retain`, `len`, `view(range)`, `viewMut(range)`, `splitMut(n)`, `take(n) -> &[T]`, `sort`, `sorted`, `sortBy`, `sortByDescending`, `join`, `enumerate` | design; the reference toolchain implements the eager `List` subset (index searches, `contains`, `first`/`last`, `reversed`, `removeAt`, `insert`, `remove -> Bool`, `clear`, `push`/`add`, `map`/`filter`, `any`/`all`/`find`/`findIndex`/`count`/`forEach`/`fold`/`reduce`, `sorted`/`sortedBy`, `sort`/`sortBy`) and no lazy adapters |
| `alloc.map` | `Map<K, V, H = DefaultHasher>`, `Set<T>`; `get`, `getOrInsert` (returns a write view), `update(key, default, f)`, `entries()` yielding `Entry { key: view K, value: view V }` | design: hash map/set and entry API; the reference toolchain implements `Map<K, V>` and `Set<T>` with linear `==` equality, insertion-order iteration and no hashing |
| `alloc.sorted` | `SortedMap`, `SortedSet`, `BTree` | deterministic iteration |
| `alloc.text` | owning `Text`, `TextBuilder` | UTF-8, no integer indexing |
| `alloc.boxed` | `Box<T>`; `new`, `get -> view T`, `getMut -> mut T`, `take -> T` (no implicit deref) | unique heap value |
| `alloc.rc` | `Rc<T>`, `Weak<T>` | refcount, single thread |
| `alloc.shared` | `Shared<T>` | GC, `NoObservableDrop` |
| `alloc.arena` | `Region`, `SyncRegion` | bump allocation |
| `alloc.string` | `Str` formatting helpers, `join`, `split` collecting | |
| `alloc.deque` | `Deque<T>` | ring buffer |
| `alloc.bitset` | `BitSet` | |
| `alloc.channel` | `Channel<T>` (SPSC/MPMC) | reusable in `std` |

## 14.4 `std`

Organised by capability. Every module that touches the world takes the relevant
capability as a parameter; none uses a global.

| Module | Contents | Capability |
|---|---|---|
| `std.io` | implemented: `input`, `ask`, `readInt`, `readLine`, `readAll`, `write`, `print`, `println`, `writeln`, `eprint`, `eprintln`, `flush`, `Stdin`, `Stdout`, `Stderr`; design: generic `Reader`, `Writer`, `Buffered` interfaces | `Stdout`/`Stderr`/`Stdin` |
| `std.math` | implemented: `PI`, `TAU`, `E`, `abs`, `min`, `max`, `clamp`, `sqrt`, `cbrt`, `pow`, `exp`, `ln`, `log2`, `log10`, `sin`, `cos`, `tan`, `asin`, `acos`, `atan`, `atan2`, `sinh`, `cosh`, `tanh`, `floor`, `ceil`, `round`, `trunc`, `hypot`, `sign`, `lerp`, `inverseLerp`, `remap`, `smoothstep`, `degrees`, `radians`, `isNaN`, `isInfinite`, `gcd`, `lcm`, `isPrime`, `factorial`, `seed`, `random`, `randomRange`, `randomInt`, `randomBool`, `randomGaussian`, `randomNormal`, `noise`, `noise2`, `perlin`, `perlin2`, `fbm`, `fbm1` | none (SplitMix64 generator with a fresh seed each run; explicit `seed` is deterministic; random helpers are not `pure`) |
| `std.text` | implemented: `trim`, `toLower`, `toUpper`, `split`, `splitWhitespace`, `join`, `contains`, `startsWith`, `endsWith`, `replace`, `chars`, `lines`, `bytes`, `encodeUtf8`, `decodeUtf8`, `repeat`, `encodeHex`, `decodeHex`, `encodeBase64`, `decodeBase64`, `codePoints`, `fromCodePoints`, `charAt`; existing `Text` methods stay available, including Unicode-indexed `charAt`, `codePointAt`, `slice`, `indexOf`, `lastIndexOf`; `TextBuilder`; design: UTF-16, other encodings, Unicode categories/normalization, regex | none |
| `std.collections` | implemented built-ins: `List`, fixed arrays, `Map`, `Set`, `Queue`, `Stack`, `Deque`, `TextBuilder` methods and conversions; no module namespace yet; design: lazy `Iterator` adapters, collection traits/interfaces, persistent collections | none |
| `std.fs` | `File`, `Dir`, `Metadata`, `Path`; `File.readText`, `readAll`, `writeText`, `writeAll`, `open`, `chunks(size)`, `chunkBatches(chunk, maxInFlight)` (bounded streaming), `MappedFile`; `Dir.open`, `createAll`, `entries`, `join`; atomic replace | `Fs` |
| `std.net` | `TcpListener`, `TcpStream`, `UdpSocket`, `resolve` | `Net` |
| `std.http` | `Client` (pooling, TLS, redirects, timeouts), `Server` primitives (routing is a package) | `Net` + a `Tls` config |
| `std.tls` | TLS 1.3 client/server, certificate verification | `Net` + `TrustStore` |
| `std.json` | `Json`, `Json.parse`, `Json.stringify`, `Json.encode`, `Json.decode<T>`, typed accessors, `Json.Null` | none |
| `std.toml` | `Toml`, `parse`, `encode` | none |
| `std.time` | `Instant`, `Duration`, `DateTime`, calendars, formatting/parsing | `Clock` for `now` |
| `std.sync` | `Mutex`, `RwLock`, `Once`, `Semaphore`, `Barrier`, `Atomic*`, `Lazy` | none |
| `std.thread` | `Thread`, `pool`, `pin`, `yield` | `Threads` |
| `std.task` | `spawn`, `scope`, `Task`, `par`, `select` | none (runtime) |
| `std.process` | `Command`, `Child`, `Stdio`, exit codes | `Process` |
| `std.env` | `Env`, `Args` | `Env` / `Args` |
| `std.path` | `Path`, `PathBuf`, join, normalise, platform rules | none |
| `std.rand` | `Rng` interface, seeded PRNG (xoshiro), `Rng.secure()` | `Rng` |
| `std.crypto` | §13.8 | `Rng` |
| `std.compress` | DEFLATE/zlib, gzip, zstd | none |
| `std.encoding` | base64, hex, UTF-8/UTF-16, varint, CBOR | none |
| `std.log` | structured logger, levels, JSON output, redaction | a `Logger` value |
| `std.test` | assertions, property testing, snapshot testing, deterministic scheduling | none |
| `std.math` | float helpers, `Complex`, `Rational`, `Decimal`, `stats`, `linear` | none |
| `std.units` | `Quantity<T, Dim>`, SI dimensions, conversions | none |
| `std.data` | `Table<T>` (SoA), `Column`, hashing, sorting | `alloc` |
| `std.ffi` | `CStr`, `Foreign<T>`, `CStr.from`, layout helpers | none |
| `std.diag` | error codes, `Trace`, `morrow explain` integration | none |

Deliberately **not** in `std`:

- **GUI** — every toolkit encodes a different event/render model; a std GUI would
  freeze one. Official package `morrow-gui`.
- **Graphics** — same; official `morrow-gfx` (Vulkan/Metal/DX12/WGPU backends).
- **Audio** — official `morrow-audio`.
- **Image codecs** — official `morrow-image`.
- **Database drivers** — official `morrow-db-sql`, `-postgres`, `-sqlite`.
- **ML** — official `morrow-tensor` (CPU/GPU arrays, autodiff) and bindings.
- **Regex** — official `morrow-regex`; a regex engine is a large, security-
  sensitive component that belongs to a maintainer, not to the core.
- **XML** — official package. JSON and TOML are in `std` because configuration and
  data exchange are universal; XML is domain-specific.
- **HTTP server framework, ORM, templating, CLI parsing** — official or community
  packages; `std.http.Server` provides only the protocol primitives.

## 14.5 Design rules for the library

1. **No global state.** No global logger, no global allocator, no global RNG, no
   global config. Everything is a value.
2. **Capabilities are parameters**, never looked up from a thread-local.
3. **Collections are eager in 0.3.** `List.map`, `List.filter` and the other
   higher-order `List` methods return their results immediately. Iterator
   adapters, lazy pipelines and `.collect()` are a future design, not a 0.3 API.
   `for` iterates a collection value, including `Set`.
4. **Allocation is explicit.** A function that allocates says so in its effect
   set; `TextBuilder` exists where repeated concatenation would be quadratic.
5. **Errors are typed and small.** `IOError` has a `kind` enum and a source, not a
   `Text`.
6. **No hidden panics in APIs used for input.** `parse` returns `Result`;
   `unwrap` is the caller's choice. Bounds checks on indexing are the documented
   behaviour, with `get`/`getMut` returning `Option` for the non-panicking case.
7. **Every public item has an example in its docs, and the examples are compiled
   and run as tests** (`morrow test --doc`).
8. **No deprecated API survives a major version.** Removed means removed.
9. **The API is small.** A new module must justify its maintenance forever.
10. **Unsafe is quarantined.** Each module has one audit summary; `std` publishes
    its `unsafe` count per module in the docs.

### Collections in 0.3

```morrow
fn main() {
    var values = [1, 2, 3, 4]
    let doubled = values.map(|value| value * 2)   // eager: a new List now
    let evens = values.filter(|value| value % 2 == 0)
    values.push(5)
    print(doubled)                                  // [2, 4, 6, 8]
    print(evens)                                    // [2, 4]
    print(values.any(|value| value > 3))           // true: eager, short-circuits
    print(values.fold(0, |total, value| total + value)) // 15

    var scores: Map<Text, Int> = map { "Ada": 100 }
    print(scores["Ada"] ?? 0)                       // 100
    print(scores["missing"] ?? -1)                  // -1: .None, not a panic
    for (name, score) in scores.sorted() { print("{name} {score}") }

    let unique: Set<Int> = Set.of(1, 2, 1, 3)
    print(unique)                                   // {1, 2, 3}
    print(unique.contains(3))                       // true
}
```

`map`, `filter` and the higher-order queries are ordinary eager methods. A
later change that makes them lazy would be a breaking change and needs an
edition, so 0.3 code can rely on the result being independent of later pushes
to the source list. `.collect()` does not exist in 0.3.

`any`, `all`, `find` and `findIndex` short-circuit as soon as the result is
known. `count`, `forEach`, `map`, `filter`, `retain`, `fold` and `reduce` visit
all elements, except that `reduce` returns `.Some(element)` for a single
element without calling its callback and returns `.None` for an empty list.
`fold(initial, combine)` returns `initial` for an empty list. Callbacks take
one value (two for `fold`/`reduce` combine), cannot use `throws`, never run on
an empty list and are allowed in `pure` functions. `forEach` actions return
`Unit`.

List utilities follow the same eager, value-returning rules. `indexOf`,
`lastIndexOf`, `contains`, `first` and `last` read without changing the list;
`removeAt` returns `.None` for an out-of-range index and leaves the list
unchanged; `insert(index, value)` accepts `0..=len` and panics outside that
range without clamping; `remove(value)` removes the first equal element and
returns a `Bool`; `add(value)` is an alias of `push(value)` and appends at the
end; `reversed()` returns a new list while `reverse()` changes the list in
place. All length-changing list methods are rejected with `M030` during
`for mut` iteration. Queue, stack and deque reads/removals return `Option`,
mutating operations need a mutable place, `for mut` over them reports `T034`,
and their JSON form is an array. `chunked`, `take` and `drop` are eager and
copy; `take(0)` and `drop(0)` return valid boundary results, while
`chunked(0)`, `take(-1)` and `drop(-1)` panic. The methods are predeclared on
the built-in types; there is no `std.collections` namespace yet.

## 14.6 JSON: the worked example

JSON is in `std` because every program that talks to a network needs it, and
because a hand-rolled parser is a security bug waiting to happen.

There is **one public JSON type: `Json`**. The internal representation is not
part of the API. `Json` is a dynamic value, and a *typed boundary* turns it into
a record or back. `Json.parse`, `Json.stringify`, `Json.encode` and
`Json.decode<T>` are ordinary functions that return `Result`; they are not
`throws` functions and they do not raise a failure signal.

```morrow
type User = {
    name: Text,
    age: Int,
    email: Text? = .None
}

fn main() throws JsonError {
    let text = "\{ \"name\": \"Ada\", \"age\": 36 \}"

    // Dynamic access: parsing returns Result, indexing returns Option.
    let data = Json.parse(text)?
    let name = data.text("name") ?? "anonymous"
    print(name)
    print(data.has("email"))

    // Typed access: the field types drive the conversion.
    let user = Json.decode<User>(text)?
    let email = user.email ?? "none"
    print("{user.name} {user.age} {email}")

    // Encoding writes a value back to text.
    print(Json.encode(user)?)
    print(Json.stringify(data, pretty: true)?)
}
```

### The API

| Call | Type | Meaning |
|---|---|---|
| `Json.parse(text)` | `Result<Json, JsonError>` | parse JSON text into a dynamic value |
| `Json.stringify(value, pretty: Bool = false)` | `Result<Text, JsonError>` | write a value as compact or pretty text |
| `Json.encode(value)` | `Result<Text, JsonError>` | the same encoder under an explicit name |
| `Json.decode<T>(text)` | `Result<T, JsonError>` | parse and convert to the static type `T` |
| `value[key]` | `Option<Json>` | index a `Json` value by text or integer |
| `value.has(key)` | `Bool` | true when the key exists, even if its value is null |
| `value.text(key)`, `int`, `float`, `bool`, `array`, `object` | `Option<...>` | typed field lookup on a `Json` value |
| `value.at(key)`, `value.require(key)` | `Option<Json>`, `Result<Json, JsonError>` | dynamic lookup and required lookup |
| `value.asText()`, `asInt()`, `asFloat()`, `asBool()`, `asArray()`, `asObject()` | `Option<...>` | convert the `Json` value itself |
| `value.len()` | `Int` | length of an array, object or text |

These are methods on a **value** of type `Json`; the table uses `value` as a
variable name. There is no lowercase `json` type and no `std.json.Value` type.

`Json.Null` is the explicit JSON null. It is a value, not the absence of a
value.

### Missing key versus explicit null

```morrow
let present = Json.parse("\{ \"nick\": null \}")?
let absent = Json.parse("\{ \}")?

present["nick"]     // .Some(Json.Null)
absent["nick"]      // .None
present.has("nick") // true
absent.has("nick")  // false
```

`Option<Json>` keeps the two cases apart. A beginner can use `??` or a match;
the typed accessors keep the common case short.

### Numbers keep their lexeme

A JSON number is stored as the text that appeared in the input. `Json.stringify`
writes it back unchanged, so an integer larger than `i64` survives a round trip.
`asInt`/`int` accept only an exact integer that fits; `asFloat`/`float` convert
explicitly. A plain `Float` writes one decimal place when it is integral
(`1.0`, not `1`).

### Option and record fields

Encoding follows one rule set, and decoding is symmetric:

- A **record field** whose value is `Option.None` is **omitted**.
- `Some(Json.Null)` is written as `null`; it is not omitted.
- A **standalone** `Option.None` is written as `null`. A standalone
  `Some(Json.Null)` is also written as `null`, so these two standalone values
  are **not round-trip injective**: decoding that `null` gives `.None` for an
  ordinary `Option<T>` and `Some(Json.Null)` for `Json?`. Use a record field
  when the difference must survive.
- A `Json?` field keeps `null` as `Some(Json.Null)` when decoded.
- A missing field with an `Option` type decodes to `.None`; a missing required
  field is a `JsonError`.
- An explicit `null` decodes to `.None` for an ordinary `Option<T>`, and to
  `Some(Json.Null)` for `Json?`.
- `Option<Option<T>>` is rejected: one spelling of absence is enough.
- A `Set<T>` is encoded as a JSON array in insertion order; decoding an array
  into `Set<T>` removes duplicate equal values.

### Limits and errors

- Unknown fields in the input are ignored when decoding into a record, so a
  service can add fields without breaking clients.
- A wrong type, a missing required field, or invalid JSON returns
  `JsonError`; `?` propagates it and `catch` handles it.
- Duplicate keys are **rejected** by the 0.3 parser and return a
  `JsonError`. The parser never silently keeps the first or the last value.
- The reference interpreter has no depth limit yet; a later runtime will use a
  bounded depth and return an error, not crash. This is a documented limitation.
- `@derive(Json)` and renamed fields are design-only; write an explicit record
  type and use `Json.decode<T>`.

## 14.7 Stability and size

- `core` and `alloc` are frozen at 1.0 and can never break. `std` can deprecate
  with two editions of notice. Official packages follow semver independently.
- The library is compiled per profile, so `core` builds do not contain `std`.
- Dead-code elimination removes unused modules: a program that never calls
  `std.http` does not contain it. `morrow inspect --sections` shows what is
  linked.
- The docs are generated from source with doctests, so an example that does not
  compile fails CI.

## 14.8 What the library deliberately does not decide

- How to structure an application (no `Application` base type).
- How to log (a `Logger` interface, no global).
- How to configure (a `Config` type is yours; TOML/JSON parsing is provided).
- How to render a UI (official package).
- How to talk to a database (official packages, protocol-specific).
- How to test (assertions and property testing are provided; structure is yours).

That list is the boundary between a standard library and a framework, and it is
enforced by the inclusion test in §14.1.

## 14.9 Backend conformance

Every documented standard-library module MUST behave identically on the
interpreter, bytecode VM and fused VM. Native compilation may implement a
documented subset of modules and APIs in its current tier; every API outside
that subset MUST fail the native build with `N001` and write no executable, and
the exact subset and remaining limits MUST be listed in `docs/backends.md`.
Feature conformance cases in `tests/conformance/` exercise the four models and
may declare an expected native `N001` only for such a documented limit.
Known non-`N001` native limits (currently ASCII-only `Text` case mapping and
process-lifetime allocation) MUST be documented and are not claimed as parity;
they are tracked with the native conformance matrix.

## 14.10 Extended foundations (24 December 2026)

The following opt-in modules are part of the predeclared standard library:
`std.crypto` (SHA-1/256/512, HMAC-SHA-256, CRC-32, OS random, hex and
constant-time comparison), `std.io` buffered and memory reader/writer streams,
`std.fs` temporary entries, richer metadata, permissions, symlinks and walked
directories, `std.data` JSON-lines/CSV streaming, XML/TOML helpers and generic
trait-based `serialize`/`deserialize`, `std.text` UTF-16/UTF-32/URL codecs,
Unicode normalization and character classification, `std.time` `Duration` and
`DateTime` arithmetic and parsing/formatting, `std.sys` environment mutation
and child-process pipelines, `std.concurrent` channels, mutexes, atomics and
task queues, `std.net` TCP/UDP sockets, `std.reflect`/`std.debug`/`std.test`/
`std.bench`, `std.db` JSON document tables, `std.media` RGBA images and
PPM/BMP/WAV codecs, and `std.gui` headless widget trees, layout, events and
SVG rendering. `Iterable<T>`, `Iterator<T>`, `Comparable`, `Equatable`,
`ToText`, `Hash`, `Clone`, `Default`, `Serializable`, `Reader` and `Writer` are
predeclared traits. The interpreter, bytecode VM and fused VM implement every
module; native support is limited to the documented subset in `docs/backends.md`
and reports `N001` for anything outside it.
