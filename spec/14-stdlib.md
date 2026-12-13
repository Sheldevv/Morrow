# 14 — Standard library

Status: **normative** for the tier boundaries and the rules; **design sketch** for
individual APIs, which are not frozen and are marked as such in `morrow doc`.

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
| `core.option` | `Option<T>`, `??`, combinators |
| `core.result` | `Result<T, E>`, `?`, combinators |
| `core.iter` | `Iterator`, `IntoIterator`, adapters (lazy, no allocation), `Range` |
| `core.cmp` | `Eq`, `Ord`, `PartialOrd`, `Ordering` |
| `core.hash` | `Hasher`, `Hash`, the default SipHash-1-3 |
| `core.num` | integer/float traits, checked/wrapping/saturating ops, `NonZero` |
| `core.text` | `Text` view operations: `len`, `chars`, `bytes`, `split`, `splitWhitespace`, `wordSpans` (on `&[u8]`), `lines`, `trim`, `toLower`, `parse`, `find`, `startsWith`, `replace`, comparisons, `TextBuilder` over a caller buffer |
| `core.mem` | `sizeOf`, `alignOf`, `swap`, `replace`, `take`, `MaybeUninit` |
| `core.ptr` | `Ptr`, `MutPtr`, `NonNull`, pointer arithmetic (unsafe) |
| `core.fmt` | `Display`, `Debug`, the interpolation machinery |
| `core.slice` | `&[T]`, `mut [T]`, sorting, searching, chunking |
| `core.array` | `[T; N]` operations, `zip`, `map` |
| `core.async` | nothing (no tasks in `core`) |

`Text` in `core` is a view over UTF-8 with no ownership. `alloc.Text` adds the
owning, copy-on-write type. This split is what lets a kernel parse a string
without a heap.

## 14.3 `alloc`

| Module | Contents | Notes |
|---|---|---|
| `alloc.list` | `List<T>`; constructors `new`, `of`, `withCapacity`, `zeros`, `in(allocator)`; `push`, `pop`, `insert`, `remove`, `retain`, `len`, `view(range)`, `viewMut(range)`, `splitMut(n)`, `take(n) -> &[T]`, `sort`, `sorted`, `sortBy`, `sortByDescending`, `join`, `enumerate` | COW, region-parametric |
| `alloc.map` | `Map<K, V, H = DefaultHasher>`, `Set<T>`; `get`, `getOrInsert` (returns a write view), `update(key, default, f)`, `entries()` yielding `Entry { key: &K, value: &V }` | hash, insertion order unspecified outside determinism mode |
| `alloc.sorted` | `SortedMap`, `SortedSet`, `BTree` | deterministic iteration |
| `alloc.text` | owning `Text`, `TextBuilder` | UTF-8, no integer indexing |
| `alloc.boxed` | `Box<T>`; `new`, `get -> &T`, `getMut -> mut T`, `take -> T` (no implicit deref) | unique heap value |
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
| `std.io` | `Reader`, `Writer`, `Buffered`, `Stdout`, `Stderr`, `Stdin` | `Stdout`/`Stderr`/`Stdin` |
| `std.fs` | `File`, `Dir`, `Metadata`, `Path`; `File.readText`, `readAll`, `writeText`, `writeAll`, `open`, `chunks(size)`, `chunkBatches(chunk, maxInFlight)` (bounded streaming), `MappedFile`; `Dir.open`, `createAll`, `entries`, `join`; atomic replace | `Fs` |
| `std.net` | `TcpListener`, `TcpStream`, `UdpSocket`, `resolve` | `Net` |
| `std.http` | `Client` (pooling, TLS, redirects, timeouts), `Server` primitives (routing is a package) | `Net` + a `Tls` config |
| `std.tls` | TLS 1.3 client/server, certificate verification | `Net` + `TrustStore` |
| `std.json` | `Value`, `parse`, `encode`, `@derive(Json)`, streaming, zero-copy views | none |
| `std.toml` | `Value`, `parse`, `encode`, `@derive(Toml)` | none |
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
3. **Iterators are the core abstraction.** `for` desugars to `IntoIterator`;
   adapters are lazy and allocation-free; collecting is explicit.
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

## 14.6 JSON: the worked example

JSON is in `std` because every program that talks to a network needs it, and
because a hand-rolled parser is a security bug waiting to happen.

```morrow
@derive(Json)
type User = {
    id: Int,
    @json(name: "display_name")
    name: Text,
    email: Option<Text> = .None,
}

let user = json.decode(text, User)?            // typed, checked, one pass
let value = json.parse(text)?                  // dynamic: Value, zero-copy views
let name = value.field("display_name")?.asText() ?? "anonymous"
let encoded = json.encode(user, pretty: true)?
```

- `json.decode` is a pull parser over the input bytes, allocating only what the
  target type needs. Unknown fields are an error unless the type is marked
  `@json(ignoreUnknown)`.
- `json.parse` produces a `Value` that borrows from the input (`&Text` views), so
  it is O(n) with no per-string allocation.
- Numbers: integers that do not fit `i64` become `f64` only if the target type is
  a float; otherwise a `NumberOutOfRange` error. There is no silent precision
  loss.
- Duplicate keys are an error by default (configurable).
- Depth is limited (default 128) to prevent stack exhaustion; the limit is a
  parameter, and exceeding it is an error, not a crash.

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
