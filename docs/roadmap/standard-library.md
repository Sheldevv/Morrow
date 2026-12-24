# Morrow standard-library roadmap

Status: **living roadmap**. This file records the complete standard-library
vision, including modules that do not exist yet. The implementation truth is
[IMPLEMENTATION_STATUS.md](../../IMPLEMENTATION_STATUS.md); see
[language-evolution.md](language-evolution.md) for language features and
[progress.md](progress.md) for the tracker.

> **Implementation snapshot (24 December 2026).** The standard-library
> expansion implements: expanded `Option`/`Result`/`Range` combinators and
> `std.core` utilities; lazy `Iterator<T>` and collection `.iter()`;
> `TextBuilder` scalar appends, Unicode-safe text methods, URL/UTF-16/hex/
> Base64 byte codecs and a dependency-free `Regex` engine; collection
> algorithms and `std.collections.*` functions; `File` streams, directory and
> file operations and `std.fs` path helpers; CSV/TOML/XML in `std.data`;
> calendar/duration helpers and `Clock` sleep/monotonic methods; `Env`,
> `System`, `Process`, `ArgParser`/`ParsedArgs` and terminal helpers in
> `std.sys`/`std.cli`. See [IMPLEMENTATION_STATUS.md](../../IMPLEMENTATION_STATUS.md)
> for evidence. Status paragraphs below that predate this snapshot are
> superseded by it; remaining gaps are user traits/generic types, streaming
> data parsers, time zones, async processes/signals and collection hashing.
> The 24 December increment adds user traits/generic types, protocol-driven
> iterators, crypto/text/time/data/io/fs extensions and foundational
> `std.concurrent`, `std.net`, `std.reflect`, `std.debug`, `std.test`,
> `std.bench`, `std.db`, `std.media` and `std.gui` modules; see
> `IMPLEMENTATION_STATUS.md`. Bytecode format minor is 6.

## Goals and organization rules

- Grow from the small built-in surface into broad, cohesive modules. Prefer a
  small number of broad modules with internal organization over many tiny
  modules.
- Keep foundational APIs portable and dependency-light. Use platform backends
  where needed, behind a documented safety model.
- Keep specialized modules opt-in. Importing unrelated modules must not pull in
  GUI, network, database or media dependencies.
- Preserve capability-based authority: any API that touches the outside world
  takes a capability or explicit handle, never global hidden state.
- Keep existing accepted names and paths where they are already implemented,
  even when this roadmap proposes a cleaner future structure. For example,
  random stays in `std.math`, and path handling belongs in `std.fs`, not a
  separate `std.path` or `std.random` module.

### Existing decision conflicts to resolve deliberately

`spec/14-stdlib.md` currently says some domain modules belong in official
packages rather than `std`: GUI, graphics, audio, image codecs, database
drivers, ML, regex and XML. This roadmap follows the newer direction that
provides `std.gui`, `std.db`, `std.media` and regex functionality as part of a
cohesive, opt-in standard library. That is a design decision, not an
implementation claim. Until accepted explicitly in `spec/14-stdlib.md`:

- treat `std.gui`, `std.db` and `std.media` as **Design required**; regex is
  now implemented in `std.text` with a dependency-free engine (the spec
  conflict for regex is resolved for the current subset);
- keep official packages (`libraries/morrow-gui`, `libraries/morrow-gfx`,
  `libraries/raylib`) working and compatible;
- allow a future `std.gui` facade to share one underlying widget/theme/event
  model with official libraries without forcing every program to link it.

## Import layers

1. **Implicit prelude:** fundamental types, common collection types, basic text
   methods, basic math helpers, `std.io` console helpers and `print`/`write`/
   `readLine`-style APIs. User declarations shadow prelude names.
2. **Automatically resolved common APIs:** existing convenient names such as
   `print`, `write`, `input`, `readLine`, math helpers and collection/text
   methods continue to work with no import. Resolution is formalized and
   documented; it does not link specialized libraries.
3. **Explicit imports:** specialized modules require `import std.net`,
   `import std.crypto`, `import std.gui`, `import std.db`, `import std.media`,
   etc. `use` and `import` remain synonyms.

`use std.*` is currently accepted and ignored for the supported predeclared
names. There is no separate compiled standard-library binary yet, so
"include only the required functionality" is a design goal for the future
build/link model, not a current linker guarantee.

## Module catalog

Statuses use: `Planned`, `Design required`, `In progress`, `Implemented`,
`Tested`, `Documented`, `Blocked`. Every module entry records status, proposed
surface, established decisions, unresolved questions, dependencies, phase,
tests/docs and compatibility.

### `std.core`

- **Purpose:** Fundamental types, abstractions and utilities shared everywhere.
- **Proposed components:** `Option`, `Result`, `Error`, `Number`, `Range`,
  `Pair`, `Unit`, `Comparable`, `Iterable`, `Iterator`, `Clone`, `ToText`.
- **Proposed syntax/API examples:** `let pair: Pair<Int, Text> = (1, "a")`,
  `x.compareTo(y)`, `value.toText()`, `value.clone()`, `for item in iter`.
- **Current status:** **Implemented/Tested/Documented** for the starter helpers:
  predeclared pure methods `Option.map/filter/andThen/orElse/unwrapOrElse`,
  `Result.map/andThen/mapErr/ok/err/unwrapOrElse` and
  `Range.start/end/isInclusive/contains/len` join the existing built-in forms
  for `Option<T>` (`T?`), `Result<T, E>`, `Number`, ranges (`a..b`), `Unit`,
  tuples and text formatting/interpolation. Interpreter, bytecode VM,
  standalone VM, fused executables and WebAssembly agree; native refuses the
  methods with `N001`. `Error` is represented by enums and `ErrorSet` in
  `catch`/`isolate`. `Pair`, `Comparable`, `Iterable`, `Iterator`, `Clone`,
  `ToText` and a `std.core` namespace/module API are not implemented. User
  generic functions and methods are implemented; user traits and generic types
  are parsed and rejected (`P0102`/`T090`).
- **Established decisions:** Keep language-integrated types consistent with the
  type system; do not duplicate `Option`/`Result`/`Number`/`Range` as unrelated
  library wrappers. Core helpers are currently predeclared methods on the
  built-in types, not `std.core.*` qualified functions; no `std.core` namespace
  exists yet. Combinator callbacks take one value, cannot use `throws`, and
  keep `Option`/`Result` semantics: callbacks do not run for `.None`/`.Err` and
  `Result.andThen` keeps a compatible error set. No lazy iterator pipelines yet
  (collections are eager).
- **Unresolved questions:** Which core interfaces can exist before user traits
  and generics; how `ToText` interacts with interpolation and `Display`;
  `Pair` tuple-only or named record; `Iterator` protocol and ownership/views;
  whether a later `std.core` namespace should hold APIs that cannot be built-in
  methods.
- **Dependencies:** User traits/generics, built-in collection methods, type
  checker interfaces.
- **Phase/milestone:** Phase 4 (B) for small additions; full interfaces after
  traits/generics.
- **Tests/docs:** `crates/morrow-cli/tests/core.rs` (3 tests: interpreter,
  bytecode, standalone VM, fused and native `N001`; purity; type and runtime
  errors), `crates/morrow-cli/tests/stdlib_milestone.rs` (combinator and
  `Range.len` parity, diagnostics and native refusal), `examples/core.morrow`
  with expected output, `docs/core.md`, `spec/14-stdlib.md`, LSP builtin docs,
  and existing `Option`/`Result`/`Range`/`Number` tests and
  `docs/types-and-classes.md`.
- **Compatibility:** Keep predeclared types, `??`, `match`, `?`, `catch` and
  existing method names stable.

### `std.io`

- **Purpose:** Console input/output, streams, buffering, binary I/O, formatting
  and logging foundation.
- **Proposed components:** Console helpers (`input`, `readLine`, `readAll`,
  `write`, `print`, `println`, `writeln`, `writeLine`, `eprint`, `eprintln`,
  `flush`), `Stdin`/`Stdout`/`Stderr` capabilities, future `Reader`, `Writer`,
  buffered streams, binary I/O, formatting and logging.
- **Proposed syntax/API examples:** `std.io.print("hi")`,
  `let name = input("Name: ")`, `stdout.writeLine(text)`,
  `<File>.chunks(4096)` (design).
- **Current status:** **Implemented/Tested/Documented** for console helpers and
  `Stdin`/`Stdout`/`Stderr`; interpreter, bytecode VM, fused and WebAssembly
  agree (stdin box in playground); native refuses input/formatted output with
  `N001`; `pure` functions cannot use I/O (`E010`). Streams, buffering, binary
  I/O and structured logging are **Planned**.
- **Established decisions:** Capabilities come from `main`; prompts flush
  before reads; input strips line endings; EOF behavior documented (`input`
  panics, `readLine` returns `.None`, `readAll` returns `""`); user functions
  shadow free builtins; `std.io.*` explicit form works.
- **Unresolved questions:** `IOError` variants and mapping; text vs binary
  stream interfaces; buffering ownership; logger levels/redaction/sinks;
  whether logging is `std.io` or a submodule and how it stays configurable.
- **Dependencies:** Capability runtime, std.fs files for file streams, text
  builder; native I/O lowering later.
- **Phase/milestone:** Phase 4 (B) expansion; Phase 5 (C) for streams/formats.
- **Tests/docs:** `crates/morrow-cli/tests/io.rs`, VM/WASM io tests,
  `docs/io.md`, `spec/14-stdlib.md`.
- **Compatibility:** Preserve all current `std.io` names and behavior; never
  add hidden global loggers or implicit I/O authority.

### `std.text`

- **Purpose:** Useful text manipulation, Unicode handling, builders, encoding,
  regex and search/split/join/trim/case operations.
- **Proposed components:** Existing `Text` methods (`len`, `isEmpty`, `trim`,
  `toLower`, `toUpper`, `split`, `splitWhitespace`, `contains`, `startsWith`,
  `endsWith`, `replace`, `chars`, `lines`, `bytes`, `parseInt`), foundational
  `std.text` UTF-8 helpers (`encodeUtf8`, `decodeUtf8`), `TextBuilder`, other
  encoding helpers, regex, Unicode utilities, and foundational `std.text`
  namespace functions.
- **Proposed syntax/API examples:**

  ```morrow
  let clean = std.text.trim("  hi  ")
  let parts = std.text.split("a,b,c", ",")
  let joined = std.text.join(parts, ", ")
  let upper = std.text.toUpper("morrow")
  let repeated = std.text.repeat("ab", 3)
  let bytes = std.text.encodeUtf8("Aé")
  let text = std.text.decodeUtf8(bytes) catch (_error) { "" }
  ```

- **Current status:** **Implemented/Tested/Documented** for built-in `Text`
  methods, interpolation and the foundational `std.text` qualified functions
  backed by the same semantics (`trim`, `toLower`, `toUpper`, `split`,
  `splitWhitespace`, `join`, `contains`, `startsWith`, `endsWith`, `replace`,
  `chars`, `lines`, `bytes`, `encodeUtf8`, `decodeUtf8`, `repeat`, `encodeHex`,
  `decodeHex`, `encodeBase64`, `decodeBase64`, `codePoints`, `fromCodePoints`,
  `charAt`). They work in interpreter, bytecode VM, standalone VM, fused builds
  and WebAssembly; native refuses with `N001`. `encodeUtf8` matches `bytes`;
  `decodeUtf8` accepts `Int[]` or fixed arrays and returns
  `Result<Text, ParseError>`, rejecting out-of-range values or invalid UTF-8
  without panicking. `TextBuilder` is implemented with value semantics, `new`,
  `append`, `appendChar`, `appendLine`, `clear`, `len`, `isEmpty` and `build`.
  `Text` methods `charAt`, `codePointAt`, `slice`, `indexOf` and `lastIndexOf`
  use Unicode character indexes and return `Option`; `slice` returns
  `.None` for negative, reversed or out-of-range bounds. Hex accepts upper and
  lower case; Base64 decode is strict padded canonical; both return
  `Result<Text, ParseError>`. `crates/morrow-cli/tests/stdlib_milestone.rs`
  covers parity, diagnostics, invalid input and native `N001`. UTF-16, other
  encodings, Unicode categories/normalization, grapheme clusters and regex are
  **Planned/Design required**. Existing spec decision says regex is a large
  security-sensitive component; its location in `std.text` vs an official
  package needs formal acceptance.
- **Established decisions:** UTF-8 text; there is no `text[i]` subscript
  operator, and explicit `charAt`/`codePointAt`/`slice`/`indexOf`/`lastIndexOf`
  methods use Unicode character indexes and return `Option`; `len` counts
  Unicode scalar values in the built-in method; `parseInt` returns a
  `Result`/`ParseError`; operations are eager and value-returning. UTF-8 byte
  arrays use `Int[]` values in `0..=255`; `decodeUtf8`, `decodeHex`,
  `decodeBase64` and `fromCodePoints` return `Result<Text, ParseError>` instead
  of panicking on invalid input.
- **Unresolved questions:** Exact Unicode normalization/case-folding rules;
  grapheme clusters vs code points; UTF-16 and other future encodings (hex and
  Base64 are implemented in `std.text`); whether multi-byte decode later
  accepts `Bytes` or byte slices; regex feature subset, limits and
  denial-of-service protections; whether `std.text` functions are also
  predeclared or only qualified. Character indexing is settled as Unicode
  character indexes with safe `Option`-returning methods.
- **Dependencies:** Existing `Text` runtime, `List`/`Map`, allocation model,
  the shared `Result<Text, ParseError>` error type.
- **Phase/milestone:** Phase 4 (B) foundational namespace; Phase 5+ builders,
  encoding, regex.
- **Tests/docs:** `crates/morrow-cli/tests/text.rs`,
  `crates/morrow-cli/tests/stdlib_milestone.rs` (TextBuilder, Unicode, hex and
  Base64 parity/diagnostics/native refusal), existing text method tests,
  `examples/variadics.morrow` (`std.text.join`), `examples/text-encoding.morrow`,
  `docs/text.md`, `spec/14-stdlib.md`, `IMPLEMENTATION_STATUS.md`, LSP builtin docs
  and path-completion/hover/signature help for `std.text.*`.
- **Compatibility:** Keep all current `Text` methods and UTF-8 rules; new
  `std.text.*` aliases must match method behavior exactly.

### `std.collections`

- **Purpose:** Arrays, lists/vectors, maps/sets, queues/stacks/deques, iterators,
  collection algorithms and immutable utilities.
- **Proposed components:** Built-in `List<T>`/`T[]` and fixed arrays; `Map<K,V>`
  and `{K: V}`; built-in `Set<T>`, `Queue<T>`, `Stack<T>`, `Deque<T>` and
  `TextBuilder`; future lazy `Iterator` adapters, collection traits/interfaces,
  algorithms and persistent/immutable collections.
- **Proposed syntax/API examples:** `let xs: Int[] = [1, 2]`,
  `xs.map(|x| x * 2)`, `xs.any(|x| x > 1)`, `xs.fold(0, |a, x| a + x)`,
  `let m: {Text: Int} = Map.new()`, `for item in values`,
  `let set: Set<Int> = Set.new()`, `Set.of(1, 2, 1)`, `set.union(other)`.
- **Current status:** **Implemented/Tested/Documented** for the eager
  `List`/fixed-array/`Map`/`Set`/`Queue`/`Stack`/`Deque`/`TextBuilder` surface.
  `List<T>` supports read helpers `len`, `isEmpty`, `get`, `first`, `last`,
  `contains`, `indexOf`, `lastIndexOf`, `reversed`, `join`, `sorted`,
  `sortedBy`, `map`, `flatMap`, `filter`, `any`, `all`, `find`, `findIndex`,
  `count`, `forEach`, `fold`, `reduce`, `chunked(size)`, `take(count)`,
  `drop(count)` and conversions `toSet`/`toQueue`/`toStack`/`toDeque`; mutators
  `push`/`add`, `pop`, `insert(index, value)`, `removeAt(index)`,
  `remove(value) -> Bool`, `clear`, `retain`, `reverse`, `sort`, `sortBy`.
  `Map` supports `len`, `isEmpty`, `insert`, `get`, `getOrElse(key, fallback)`,
  `containsKey`, `containsValue`, `remove`, `keys`, `values`, `entries`,
  `merge(other)`, `mapValues(transform)`, `sorted`, `clear`.
  `Set<T>` supports `Set.new()` (annotation required), `Set.of(...)`, `len`,
  `isEmpty`, `contains`, `insert`, `remove`, `clear`, `values`, `sorted`,
  `union`, `intersection`, `difference`, `symmetricDifference`, `isSubsetOf`,
  `isSupersetOf`, order-insensitive equality and `for` iteration. Fixed arrays
  support `len` and `isEmpty`. `Queue<T>`, `Stack<T>` and `Deque<T>` support
  annotation-required `new()` and `of(...)`, `len`, `isEmpty`, `contains`,
  `values`, `clear`, safe `Option`-returning access/removal, `enqueue`/`dequeue`,
  `push`/`pop`/`peek`, `pushFront`/`pushBack`/`popFront`/`popBack`, `front`,
  `back`, order-sensitive equality, front-to-back iteration/printing and JSON
  array round trips including nested collections and records/enums. `TextBuilder`
  supports `new`, `append`, `appendChar`, `appendLine`, `clear`, `len`,
  `isEmpty`, `build`, equality, printing, `clone` and JSON string encoding.
  User generic functions and generic methods work with all built-in
  collections. Lazy iterators, collection traits/interfaces, a dedicated module
  namespace, hashing and persistent/immutable collections remain **Planned**;
  user generic types and trait bounds limit future collection abstractions.
- **Established decisions:** Current collection calls and higher-order `List`
  methods are eager; changing `map`/`filter` to lazy is a breaking change
  requiring an edition. `any`/`all`/`find`/`findIndex` short-circuit;
  `count`/`forEach`/`map`/`filter`/`retain`/`fold`/`reduce` visit all elements
  (except `reduce` skips the callback for one element and returns `.None` on
  empty); `fold(initial, combine)` returns `initial` on empty; `forEach`
  actions return `Unit`; callbacks take one value (two for `fold`/`reduce`
  combine), cannot use `throws`, never run on an empty list and are allowed in
  `pure` functions. `flatMap` callbacks return a `List<U>`; `mapValues`
  callbacks take `(key, value)` and return a new map value type. `Map`
  iteration through `keys`/`values`/`entries` is insertion order; `sorted()`
  sorts by key. `Map.clear`, `Map.containsValue` and `Map.getOrElse` use value
  equality; `Map.containsValue` is false on an empty map; `merge` and
  `mapValues` copy the receiver. `Set<T>` uses linear `==` equality (including
  records, enums and nested collections) rather than hashing, preserves
  insertion order for `values`, printing and `for` iteration, and compares
  equal regardless of order; `Set.insert` / `Set.remove` return `Bool`;
  `union`/`intersection`/`difference`/`symmetricDifference` return new sets in
  receiver order; `isSubsetOf`/`isSupersetOf` handle empty sets; `Set.sorted()`
  needs ordered elements; `for mut` over a set reports `T034`; JSON encodes a
  set as an array and `decode<Set<T>>` deduplicates. `add(value)` is an alias
  of `push(value)` and appends at the end without an index. Indexing is
  bounds-checked; `get` and `removeAt` return `Option` for out-of-range indices
  and leave the list unchanged; `insert` accepts `0..=len` and panics outside
  that range without clamping; `remove(value)` removes the first equal element
  and returns `Bool`; `reversed()` copies while `reverse()` mutates in place.
  `chunked(size)` panics for `size <= 0`, `take`/`drop` panic for negative counts
  and clamp large counts; `List.toStack` puts the first list element at the
  bottom and the last at the top. `Queue`, `Stack` and `Deque` use value
  semantics, safe `Option` end reads/removals, front-to-back iteration and
  printing (stack `values()` is bottom-to-top), order-sensitive equality,
  JSON arrays and `for mut` refusal (`T034`); their mutating methods need a
  mutable place (`M020`). `len()`/`isEmpty()` are the standard accessors; no
  `length()`/`size()` aliases exist. Mutating methods require a mutable place
  (`M020`), and all length-changing calls are rejected during `for mut`
  (`M030`). Equality in searches and removal follows `==`, including records
  and nested collections. Built-in constructors accept explicit type arguments
  (`List<Int>.new()`, `List<Text>.of(...)`, `Map<Text, Int>.new()`,
  `Set<Int>.new()`, `Set<Int>.of(...)`, `Queue<Int>.new()`, `Stack<Int>.of(1, 2)`,
  `Deque<Int>.of(2, 3)`); wrong type-argument counts report `T008`.
  `Ty::Set` was appended in format minor 3; format minor 4 appended
  `Ty::Queue`, `Ty::Stack`, `Ty::Deque`, `Ty::TextBuilder` and `Ty::TypeParam`;
  format minor 5 appends `Ty::Regex`, `Ty::File`, `Ty::Iterator`,
  `Ty::ArgParser`, `Ty::ParsedArgs` and `Ty::ProcessOutput`; older minor images
  remain loadable.
- **Unresolved questions:** Set/Map hashing and equality across `Number` and
  custom types (current equality is linear `==`); iterator trait design and
  lazy adapters; immutable collection sharing/COW; whether `std.collections`
  is a module or only a documentation grouping for built-ins; sorting
  stability and custom comparators; `Set` literal syntax; higher-order helpers
  on Queue/Stack/Deque; reusable collection traits and interfaces.
- **Dependencies:** User traits/interfaces, hashing, allocation model, user
  generic types for trait-based abstractions; current built-ins, generic
  functions and generic methods work without them.
- **Phase/milestone:** Phase 4 (B) core grouping; Phase 5 (C) concrete types and
  algorithms.
- **Tests/docs:** `crates/morrow-cli/tests/collections.rs` (6 tests),
  `crates/morrow-cli/tests/stdlib_milestone.rs` (6 tests covering four-model
  parity, JSON round trips, diagnostics, runtime panics and native `N001`),
  `crates/morrow-cli/tests/generics.rs` (4 tests),
  `examples/collections.morrow`, `examples/generic-functions.morrow`,
  `examples/spec17-05-collections.morrow`, `examples/arrays.morrow`,
  `examples/maps.morrow`, existing CLI tests, `docs/collections.md`,
  `spec/14-stdlib.md`, LSP builtin docs.
- **Compatibility:** Preserve eager methods and existing collection syntax and
  methods. Do not silently change `Map` lookup from `Option`; keep the
  `reverse`/`reversed` and `remove`/`removeAt` distinctions, and keep `Set`
  equality order-insensitive and iteration/printing insertion-ordered.

### `std.math`

- **Purpose:** Mathematical constants, trigonometry, rounding/clamping, powers
  and logarithms, numeric algorithms, random numbers/distributions and integer
  utilities.
- **Proposed components:** Existing constants `PI`, `TAU`, `E`; numeric helpers
  (`abs`, `min`, `max`, `clamp`, `sqrt`, `cbrt`, `pow`, `exp`, `ln`, `log2`,
  `log10`, trig/hyperbolic/inverse, `floor`/`ceil`/`round`/`trunc`, `hypot`,
  `sign`, `lerp`, `inverseLerp`, `remap`, `smoothstep`, `degrees`, `radians`,
  `isNaN`, `isInfinite`); integer helpers (`gcd`, `lcm`, `isPrime`,
  `factorial`); random (`seed`, `random`, `randomRange`, `randomInt`,
  `randomBool`, `randomNormal`, `randomGaussian`); noise (`noise`, `noise2`,
  `perlin`, `perlin2`, `fbm`, `fbm1`). Future `Complex`, `Rational`, `Decimal`,
  statistics, linear algebra and distributions are **Planned/Design required**.
- **Proposed syntax/API examples:** `seed(42); randomInt(1, 6)`,
  `sqrt(81.0)`, `lerp(0.0, 10.0, 0.5)`, `std.math.PI`.
- **Current status:** **Implemented/Tested/Documented** across interpreter,
  bytecode/standalone VM, fused, native C backend and WebAssembly. Random starts
  from a fresh seed each run; explicit `seed(value)` is deterministic and
  parity-safe. Random helpers are non-pure (`E010`); noise and math helpers are
  pure. Random stays in `std.math`; no `std.random` module is planned.
- **Established decisions:** Constants are `Float`; numeric literals do not
  implicitly adapt to `Float` in strict mode; integer helpers check overflow;
  SplitMix64 shared algorithm; noise is hash-based and independent of RNG state;
  user declarations shadow unqualified names; `std.math.*` always reaches the
  builtin.
- **Unresolved questions:** `Number` overloads versus current Int/Float
  specialization; `Decimal` arithmetic (currently rejected `T017`/not built-in);
  additional distributions and their seeding; secure RNG belongs to `std.crypto`
  while statistical RNG stays here; complex/rational ownership and formatting;
  statistics APIs and precision guarantees; fixed-width integer helpers.
- **Dependencies:** Numeric type system (`Number`), floating-point runtime,
  future `std.crypto` for secure random.
- **Phase/milestone:** Phase 4 (B) expansion; advanced numeric types later.
- **Tests/docs:** `examples/math.morrow`, `crates/morrow-cli/tests/math.rs`,
  `host_math` unit tests, `docs/math.md`, `spec/14-stdlib.md`.
- **Compatibility:** Keep all current names, pure rules, fresh-seed default and
  seeded parity. Do not add a top-level `std.random`.

### `std.fs`

- **Purpose:** File/directory operations, metadata and permissions, copy/move/
  delete, temporary files, path manipulation/normalization.
- **Proposed components:** `File`, `Dir`, `Metadata`, `Path`; file read/write/
  append/streaming/chunks; directory create/list/walk; copy/move/remove;
  temporary files; path join/normalize/extension/parent. Path handling is
  consolidated here; no separate `std.path` module.
- **Proposed syntax/API examples:** `fs.readText(path)`, `fs.writeText(path, text)`,
  `fs.exists(path)`, future `fs.copy(from, to)`, `Path.join(a, b)`.
- **Current status:** **In progress/partial.** `Fs` capability implements
  `readText`, `writeText` and `exists` returning `Result`/`IOError`; interpreter,
  VM, fused and WebAssembly in-memory Fs; docs/examples cover this subset.
  `File`/`Dir`/`Metadata`/`Path`, append, copy/move/delete, temp files,
  permissions and directory listing are **Planned**. Native direct backend
  refuses `Fs` with `N001`. Path consolidation is an accepted direction.
- **Established decisions:** Authority is the `Fs` capability from `main`;
  missing files are errors, not silent defaults; Wasm uses a confined in-memory
  filesystem; operations return typed `Result`/`IOError` where they can fail.
- **Unresolved questions:** Exact `IOError` mapping; sandbox/path traversal
  rules; permission model on Windows/POSIX; atomic replace semantics; symlink
  behavior; temp directory lifetime; path normalization and Unicode rules;
  capability scoping (root directory handles); streaming file handles and
  ownership.
- **Dependencies:** Runtime filesystem backend, `IOError`, capabilities,
  text/binary streams, platform layer.
- **Phase/milestone:** Phase 5 (C).
- **Tests/docs:** `examples/files.morrow`, `crates/morrow-cli/tests/cli.rs`
  files tests, `docs/getting-started.md`; future `docs/std/fs.md`.
- **Compatibility:** Keep existing `Fs` methods and `use std.fs` compatibility;
  do not add global filesystem APIs. Path stays in `std.fs`.

### `std.data`

- **Purpose:** JSON, XML, CSV, TOML, serialization/deserialization and data
  conversion.
- **Proposed components:** Built-in `Json` (`parse`, `stringify`, `encode`,
  `decode<T>`, typed accessors), future CSV, TOML, XML parsers/writers and
  serialization helpers.
- **Proposed syntax/API examples:** `let value = Json.parse(text)?`,
  `Json.decode<User>(text)?`, future `Csv.parse(text)`, `Toml.parse(text)`.
- **Current status:** **Implemented/Tested/Documented** for `Json` only
  (interpreter, VM, fused, Wasm); JSON is a built-in type and predeclared API,
  not yet under a `std.data` namespace. XML/CSV/TOML and generic serialization
  are **Planned/Design required**. Existing spec lists JSON and TOML in std but
  XML as an official package; conflict recorded.
- **Established decisions:** One public JSON type `Json`, lexeme-preserving
  numbers, duplicate keys rejected, missing vs explicit null rules, `Json`
  conversions only under dynamic leniency or checked decode, `@derive(Json)`
  design-only.
- **Unresolved questions:** `std.data.Json` alias vs current global `Json`;
  error types for each format; limits (depth/size) for parsers; streaming vs
  tree APIs; XML entity/security policy; CSV dialect/quoting; TOML spec version;
  generic serialization traits pending user traits/generics.
- **Dependencies:** `std.text`, parser limits, error types, generics for
  `decode<T>`/derives.
- **Phase/milestone:** Phase 5 (C).
- **Tests/docs:** `examples/json.morrow`, `examples/json-decode.morrow`,
  CLI JSON tests, `docs/roadmap/standard-library.md`; future `docs/std/data.md`.
- **Compatibility:** Keep `Json.*` and JSON null/option behavior stable.

### `std.mem`

- **Purpose:** Memory allocation, buffers, allocators, memory manipulation and
  low-level utilities.
- **Proposed components:** `alloc`/`free` (allocator-handled), `Buffer`,
  `ByteBuffer`, `Allocator`, copy/fill/zero/compare/swap, `sizeOf`, `alignOf`,
  future `Box`/arena/shared model. The language already has value semantics and
  built-in `Bytes` literals; no user-visible allocator API exists yet.
- **Proposed syntax/API examples:** future `let buf = Buffer.withCapacity(64)`,
  `buffer.writeByte(0x01)`, `Allocator.page()`, `mem.zero(bytes)`.
- **Current status:** **Planned/Design required.** Current spec says allocation
  is explicit and effects/allocators are design-only; `core.mem`/`alloc.arena`
  are sketches. Built-in runtime allocation is internal; no `std.mem` namespace
  or allocator API is implemented.
- **Established decisions:** Memory safety and ownership are not traded away;
  no arbitrary pointer arithmetic in safe code; future allocators are values,
  not hidden globals; unsafe code is quarantined and audited.
- **Unresolved questions:** Allocation effect system; allocator interfaces
  before traits/generics; GC vs regions/allocators; alignment and layout API;
  whether `@struct` stack eligibility exposes memory APIs; Wasm allocator and
  bounds model; `sizeOf`/`alignOf` compile-time semantics.
- **Dependencies:** Memory/ownership model, traits/generics, native/Wasm
  backends, runtime allocation/GC plan.
- **Phase/milestone:** Phase 4 (B) small portable helpers; full allocators after
  runtime design.
- **Tests/docs:** `spec/03-memory.md`, `spec/14-stdlib.md`; no user guide yet.
- **Compatibility:** Existing value semantics remain the default; do not leak
  raw native pointers into safe APIs.

### `std.sys`

- **Purpose:** OS information, environment variables, processes, command-line
  arguments, signals and dynamic library loading.
- **Proposed components:** `Args` capability (`len`, `get` currently),
  `Env`, `Command`/`Child`/`Stdio`, OS name/version/arch, signals, dynamic
  library loading (and FFI handles).
- **Proposed syntax/API examples:** `fn main(args: Args) { print(args.get(0) ?? "") }`,
  future `env.get("HOME")`, `Command.run("ls", [])`.
- **Current status:** **In progress/partial.** `Args` is implemented with `len`
  and `get` (interpreter/VM/fused/Wasm empty args); capabilities `Process`,
  `Net`, `Rng`, `Dyn`, `Gpu` are accepted by the type checker but have no
  methods. `Env`, commands, signals, OS metadata and dynamic loading are
  **Planned/Design required**. Dynamic loading partially exists internally for
  `--fused-vm` C libraries, not as a public safe API.
- **Established decisions:** Authority comes from `main` capabilities; no
  global environment access in libraries; plugins are external processes (D35);
  FFI is explicit and audited (D30/spec 11).
- **Unresolved questions:** Capability names and default grants; process
  permission model; environment mutation vs read-only; signal safety and
  portability; safe dynamic loading/ABI checks; Windows vs POSIX behavior;
  child process lifecycle/cancellation.
- **Dependencies:** Capability/runtime model, `std.io` streams, FFI/ABI,
  concurrency for process cancellation.
- **Phase/milestone:** Phase 5 (C) for Args/env/OS/process basics; dynamic
  loading later with FFI.
- **Tests/docs:** `examples/args.morrow`, capability tests,
  `docs/roadmap/standard-library.md`; future `docs/std/sys.md`.
- **Compatibility:** Keep `Args` methods and capability-based `main` signatures;
  do not add global `env`/process calls.

### `std.time`

- **Purpose:** Dates, timestamps, durations, clocks, timers and time conversion.
- **Proposed components:** `Clock` capability (`nowMillis` currently), future
  `Instant`, `Duration`, `DateTime`, calendars, formatting/parsing, sleep/timer.
- **Proposed syntax/API examples:** `fn main(clock: Clock) { let ms = clock.nowMillis() }`,
  future `Duration.seconds(5)`, `DateTime.parse(text)`.
- **Current status:** **In progress/partial.** `Clock.nowMillis` is implemented;
  returns 0 in the Wasm sandbox; native backend refuses capabilities with
  `N001`. Duration/DateTime/calendar/timer APIs are **Planned/Design required**.
- **Established decisions:** `now` requires a `Clock` capability for testability;
  Wasm sandbox returns a fixed value; spec sketches `Duration` in examples and
  `std.time` as capability-aware.
- **Unresolved questions:** Monotonic vs wall clock split; timezone database
  availability/dependency; calendar/format scope; duration overflow; integer
  millis vs instant precision; sleep/timer and async integration; deterministic
  clock injection for tests.
- **Dependencies:** Capability runtime, `std.core` types, platform time backend,
  formatting.
- **Phase/milestone:** Phase 5 (C).
- **Tests/docs:** Clock capability tests, `spec/14-stdlib.md`; future
  `docs/std/time.md`.
- **Compatibility:** Keep `Clock.nowMillis` behavior including Wasm 0; no global
  time calls.

### `std.concurrent`

- **Purpose:** Threads, synchronization, mutexes/locks, atomics, async tasks,
  cancellation and structured concurrency.
- **Proposed components:** `Thread`, thread pool, `Mutex`, `RwLock`, `Once`,
  `Semaphore`, `Barrier`, `Atomic*`, `Lazy`; `spawn`/`scope`/`Task`/`par`/
  `select`; cancellation tokens.
- **Proposed syntax/API examples:** future
  `scope { let task = spawn(|| work()); task.join() }`,
  `let lock: Mutex<Int> = Mutex.new(0)`.
- **Current status:** **Blocked/Planned.** No thread, async or task runtime
  exists; `spec/06-concurrency.md` is design-only. The native direct tier has no
  concurrency. Threads/async cannot be implemented before runtime scheduler and
  memory model decisions.
- **Established decisions:** No mutable static without synchronization; no data
  races by construction; deterministic/replay mode is a target; `Shared<T>`/
  `Shareable` constraints design-only; interruption must preserve memory safety.
- **Unresolved questions:** Green tasks vs OS threads; stackful vs stackless;
  GC interaction; cancellation model and structured scopes; atomics set and
  memory ordering; channels/select fairness; deterministic scheduler; Wasm
  single-thread model; runtime cost when unused.
- **Dependencies:** Runtime scheduler, ownership/GC/regions, atomics/FFI,
  `std.core` traits, `std.time` timers.
- **Phase/milestone:** Phase 6 (F).
- **Tests/docs:** `spec/06-concurrency.md`, chapter 17 examples (design sketches);
  future `docs/std/concurrent.md`.
- **Compatibility:** No existing concurrent API to preserve; design brackets
  from spec 14's sync/thread/task sketches should be resolved before shipping.

### `std.net`

- **Purpose:** TCP/UDP, sockets, DNS, HTTP, TLS and WebSockets.
- **Proposed components:** `TcpListener`, `TcpStream`, `UdpSocket`, `resolve`,
  HTTP client/server primitives, TLS config/trust store, WebSocket framing.
- **Proposed syntax/API examples:** future `let sock = net.connect("host:80", netCap)?`,
  `http.get(url, net)`.
- **Current status:** **Planned/Blocked.** `Net` capability is type-checked but
  has no methods; `std.http`/`std.tls`/`std.net` modules and socket runtime do
  not exist. WebAssembly has no host network access. Existing website/registry
  network code is Rust/JS tooling, not Morrow stdlib.
- **Established decisions:** Network access requires capabilities; TLS needs an
  explicit trust store; std.http provides protocol primitives only (no web
  framework); no hidden network linking.
- **Unresolved questions:** Async vs blocking socket model; TLS dependency
  (vendored vs platform vs pure Morrow); certificate/trust-store API; HTTP/1.1
  vs HTTP/2 scope; WebSocket frames/extensions; limits against denial of
  service; sandbox/Wasm behavior; DNS and proxy behavior.
- **Dependencies:** `std.concurrent` or blocking runtime, `std.io` streams,
  `std.crypto`, `std.time`, capabilities, platform backends.
- **Phase/milestone:** Phase 6 (F).
- **Tests/docs:** `spec/14-stdlib.md`, `spec/13-security.md`; future
  `docs/std/net.md`.
- **Compatibility:** Keep `Net` capability name; no global sockets.

### `std.crypto`

- **Purpose:** Hashing, cryptographic primitives, encryption utilities and secure
  random generation.
- **Proposed components:** Secure random (`Rng.secure`/OS entropy capability),
  hashes (SHA-2/SHA-3/BLAKE-family as selected), MACs, key derivation, AEAD/
  symmetric encryption, signature primitives, constant-time helpers.
- **Proposed syntax/API examples:** future `Crypto.sha256(bytes)`,
  `Crypto.secureRandom(16)`, `Aead.encrypt(key, nonce, plaintext)`.
- **Current status:** **Planned/Design required.** No Morrow std.crypto API
  exists. Tooling uses Rust/Node crypto libraries (e.g. package signatures
  `morrow-signature-v1`), not language builtins. Statistical random is in
  `std.math`; secure random belongs here.
- **Established decisions:** No invented "encryption utilities" without audited
  primitives; security-sensitive code needs review and test vectors; Wasm
  sandbox has no host entropy unless imported; random in `std.math` is not
  cryptographically secure for secrets (must be documented clearly).
- **Unresolved questions:** Primitive set and policy; pure Morrow vs audited C/
  Rust backend; OS entropy capability model; constant-time guarantees in
  interpreter/VM; key handling/zeroization; Wasm crypto imports; post-quantum
  scope; deprecation policy for algorithms.
- **Dependencies:** Memory/byte buffers, FFI or pure implementations, secure
  capability/entropy source, security review.
- **Phase/milestone:** Phase 6 (F).
- **Tests/docs:** `spec/13-security.md` §13.8; future `docs/std/crypto.md`.
- **Compatibility:** No shipped API yet; keep `std.math` random separate and
  clearly non-secure.

### `std.reflect`

- **Purpose:** Type metadata, reflection and runtime introspection.
- **Proposed components:** Type metadata records, field/variant/method names and
  kinds, `TypeOf<T>`/runtime type info, dynamic invocation/inspection with
  safety limits.
- **Proposed syntax/API examples:** future `Reflect.typeOf(value)`,
  `Reflect.fields(Foo)`, `value.typeName()`.
- **Current status:** **Planned/Design required.** LSP/compiler have internal
  metadata, and `@cstruct`/`@struct` store field lists, but no language-level
  reflection API exists. Generics/traits metadata are design-only.
- **Established decisions:** Prefer static types; reflection must not bypass
  visibility/capability/type safety; derive-based compile-time generation is
  preferred where possible (`@derive` design-only).
- **Unresolved questions:** How much metadata survives compilation/linking;
  binary size/pruning; generic monomorphisation interaction; runtime dispatch
  vs compile-time metadata; private field access rules; serialization use case;
  reflection availability on `core`/embedded targets.
- **Dependencies:** User generics/traits, compiler metadata/interface files,
  derive system, runtime type info.
- **Phase/milestone:** Phase 6 (F).
- **Tests/docs:** `spec/08-comptime.md`, `spec/14-stdlib.md`; future
  `docs/std/reflect.md`.
- **Compatibility:** No existing API; must preserve static type safety.

### `std.debug`

- **Purpose:** Debugging, assertions, stack traces, diagnostics and panic
  handling.
- **Proposed components:** `assert`/`debugAssert`, panic hooks/capture,
  backtraces, formatted diagnostic helpers, logging bridge, debug-only values.
- **Proposed syntax/API examples:** `assert(x > 0, "x must be positive")`,
  future `debug.assert(x > 0)`, `debug.trace()`.
- **Current status:** **In progress/partial.** `panic(message)` and
  `assert(condition, message)` are predeclared builtins; runtime reports errors
  and exit codes 101 for panic; `@test` runs tests. Stack traces, panic hooks,
  debug-only APIs and a `std.debug` namespace are **Planned**. Native core has
  limited assertion/panic support.
- **Established decisions:** Panics are bugs, not recoverable errors; `assert`
  and `panic` are non-pure (`E010`); `isolate` never catches panics (D39);
  useful error messages with source spans.
- **Unresolved questions:** Backtrace availability across interpreter/VM/native/
  Wasm; panic-hook safety and recursion; `debug_assert` removal rules; release
  diagnostics; log/redaction; exit code/termination contract.
- **Dependencies:** Runtime error stack, source map metadata, `std.io` logging.
- **Phase/milestone:** Phase 6 (F); existing panic/assert stay compatible.
- **Tests/docs:** Error/panic tests, `spec/04-errors.md`; future
  `docs/std/debug.md`.
- **Compatibility:** Keep `panic`/`assert` signatures and exit behavior.

### `std.test`

- **Purpose:** Testing framework, assertions, test discovery, fixtures and test
  utilities.
- **Proposed components:** `@test` discovery (exists), assertion helpers,
  setup/teardown fixtures, parameterized/property tests, snapshot tests,
  deterministic scheduling, reporting/TAP/JSON output.
- **Proposed syntax/API examples:** `@test fn adds() { ... }` run by
  `morrow test file.morrow`; future `expectEqual(a, b)`, `fixture(...)`.
- **Current status:** **In progress/partial.** `@test` functions with no
  parameters run via `morrow test`; assertion failures and exited results are
  tested; examples include `examples/tests.morrow`; test libraries exist
  (`libraries/morrow-gui` tests). No assertion library, fixtures, property/
  snapshot tests or structured test API exist. No independent `std.test`
  namespace.
- **Established decisions:** D13: `@test` functions take no parameters and run
  in a fresh interpreter; files with tests need no `main`; `morrow test` is the
  runner. Native/bytecode test execution limits documented.
- **Unresolved questions:** Assertion API and failure formatting; fixture
  lifecycle and capabilities; mocking/injection; property generators/shrinking;
  test timeout/limits; UI/report formats; test discovery across project files;
  deterministic concurrency fixtures.
- **Dependencies:** `std.debug`, `std.io`, test runner CLI, generics for
  property tests.
- **Phase/milestone:** Phase 6 (F); runner already exists.
- **Tests/docs:** `examples/tests.morrow`, CLI test-runner tests,
  `docs/cli.md`; future `docs/std/test.md`.
- **Compatibility:** Keep `@test` and `morrow test` behavior; do not make
  existing test files fail due to required imports/fixtures.

### `std.bench`

- **Purpose:** Benchmarking and performance measurement.
- **Proposed components:** Timer/benchmark harness, warmup iterations, sample
  statistics, setup/teardown, report output, optional black-box sink.
- **Proposed syntax/API examples:** future `@bench fn sort() { ... }` or
  `Bench.run("sort", || sort(values))`.
- **Current status:** **Planned/Blocked.** No benchmark API or runner exists.
  Performance claims in spec 16 are design targets, not measurements from a
  language API.
- **Established decisions:** Use `Clock`/monotonic time; avoid optimizer
  elimination through explicit sinks; report variance, not only averages.
- **Unresolved questions:** Compile-time optimization interaction; benchmark
  isolation across interpreter/VM/native; statistical methodology; output
  format/CI comparison; benchmark discovery and filtering; dependency on
  `std.time`.
- **Dependencies:** `std.time` monotonic clock, test/CLI runner, codegen
  optimization controls.
- **Phase/milestone:** Phase 6 (F).
- **Tests/docs:** `spec/16-performance.md`, `spec/14-stdlib.md`; future
  `docs/std/bench.md`.
- **Compatibility:** No existing API.

### `std.cli`

- **Purpose:** Combined CLI and TUI functionality: argument parsing, flags,
  options, subcommands, help, interactive prompts, menus, progress bars,
  spinners, colored text, cursor control, terminal size/keyboard input, tables,
  panels and terminal layouts.
- **Proposed components:** Parser builder for flags/options/subcommands and help
  generation; interactive prompt/menu/selection; progress/spinner; ANSI style/
  color; cursor/screen control; terminal size/raw keyboard; tables/panels;
  layout helpers for terminal apps.
- **Proposed syntax/API examples:**

  ```morrow
  import std.cli
  // design sketch
  let app = Cli.app("tool", "does useful work")
  app.flag("verbose", "v")
  app.run(args)
  ```

- **Current status:** **Planned/Design required.** No `std.cli` API exists;
  command-line parsing is used by the Rust compiler/CLI tooling, not exposed to
  Morrow programs. `Args` capability exists in `std.sys`; console I/O exists in
  `std.io`.
- **Established decisions:** Keep CLI parsing and TUI in one broad module;
  terminal features must not affect non-terminal programs; colored output must
  respect non-TTY/NO_COLOR conventions when implemented; terminal input needs
  explicit authority/detection.
- **Unresolved questions:** Terminal raw mode/capability permissions; Windows
  console vs ANSI differences; Unicode width/emoji handling; TUI event loop vs
  `std.concurrent`; inline vs full-screen apps; testability with pseudo-
  terminals; error conventions/exit codes; dependency on `std.io` streams and
  `std.sys` environment/terminal detection.
- **Dependencies:** `std.io`, `std.sys`, `std.text`, `std.collections`, optional
  TUI event runtime, `std.concurrent` later.
- **Phase/milestone:** Phase 5 (C) for CLI args/prompt/progress/color; TUI
  layouts/menus after streams and terminal events.
- **Tests/docs:** `spec/14-stdlib.md`, `docs/roadmap/standard-library.md`;
  future `docs/std/cli.md`.
- **Compatibility:** No shipped API; preserve `Args` capability behavior.

### `std.gui`

- **Purpose:** Cross-platform GUI toolkit with one consistent widget/event model
  and several programming styles (OOP, declarative UI, builder/chaining,
  callbacks/events).
- **Proposed components:** Application lifecycle/windows; widgets (buttons,
  labels, text fields, text areas, checkboxes, radio buttons, sliders,
  dropdowns, lists, trees, tables, tabs, menus, toolbars); layouts (`Row`,
  `Column`, `Grid`, `Stack`, `SplitPane`, `ScrollView`); event/callback system;
  native dialogs; clipboard/notifications/drag-and-drop; custom canvas/drawing;
  accessibility; themes/styling.
- **Proposed syntax/API examples:**

  ```morrow
  import std.gui

  fn main() {
      let app = App.new("Morrow")
      var count = 0
      let label = Label.new("0")
      let button = Button.new("Add")
      button.onClick(|| { count += 1; label.text = "{count}" })
      app.setRoot(Column.new([label, button]))
      app.run()
  }
  ```

- **Current status:** **Design required/Planned.** Official libraries
  `libraries/morrow-gui` (pure layout/hit testing) and `libraries/morrow-gfx`
  (software frame model) and `libraries/raylib` exist, but there is no native
  `std.gui` window/widget toolkit or platform integration. Existing spec 14
  deliberately places GUI in official packages; conflict recorded above.
- **Established decisions:** Keep one underlying widget/event model across
  styles; keep the toolkit modular so importing unrelated std modules never
  pulls GUI dependencies; avoid a global hidden app singleton if possible;
  accessibility and theming are core features, not bolt-ons.
- **Unresolved questions:** Windowing backend strategy (native platform vs
  bundled library vs package); binary size/linkage and optional imports; thread/
  main-loop model; declarative UI syntax (is it Morrow constructor syntax,
  builder, or a separate data DSL?); ownership/lifetimes of widget handles;
  layout measurement constraints; cross-platform input/IME/accessibility;
  testing strategy (headless/Playwright-like harness); how official
  `morrow-gui`/`morrow-gfx` relate to `std.gui`; hardware acceleration vs
  software rendering.
- **Dependencies:** Platform/windowing backend, event loop, custom rendering,
  `std.text`/fonts, `std.collections`, theming engine, optional `std.concurrent`;
  Phase 6 platform work.
- **Phase/milestone:** Phase 7 (G).
- **Tests/docs:** `libraries/morrow-gui` tests, `spec/17-examples.md` GUI design
  sketch; future `docs/std/gui.md`.
- **Compatibility:** Preserve existing official GUI libraries; do not force GUI
  linkage into other modules.

#### `std.gui` themes

- **Purpose:** Make customizable theming a core GUI feature with one engine for
  built-in, CSS and native Morrow definitions.
- **Proposed components:** Built-in `Theme.Light`, `Theme.Dark`, `Theme.System`;
  app theme switching; CSS-like selector styling (global and per-widget);
  native `Theme { ... }` values; colors, fonts, borders, spacing, shadows,
  animations; states hover/focused/disabled/pressed; inheritance/overrides;
  optional OS appearance integration.
- **Proposed syntax/API examples:**

  ```morrow
  app.theme = Theme.Dark
  app.theme = Theme.System

  let theme = Theme {
      background: Color("#1e1e2e"),
      foreground: Color("#cdd6f4"),
      accent: Color("#89b4fa"),
      cornerRadius: 8
  }
  app.theme = theme
  ```

  ```css
  Window { background: #1e1e2e; color: #cdd6f4; }
  Button { background: #89b4fa; color: #11111b; border-radius: 8px; padding: 10px; }
  Button:hover { background: #b4befe; }
  ```

- **Current status:** **Design required/Planned.** No theme engine, color
  parsing, CSS parser or state styling exists in Morrow. Layout/theme sketches
  in official libraries are not a complete theming system.
- **Established decisions:** CSS and Morrow themes must compile to the same
  underlying theme engine; global and per-widget styling; runtime switching;
  light/dark/system preference; widget states; inheritance/overrides; no
  unrelated-module GUI dependency.
- **Unresolved questions:** CSS subset and parse/validation errors; selector
  specificity/cascade/inheritance; color spaces and named colors; font loading/
  fallback; animation/timing model; layout spacing units; shadow rendering and
  performance; per-platform native appearance integration; theme serialization/
  hot reload; accessibility contrast requirements; how custom widget parts are
  named/styled.
- **Dependencies:** `std.gui` core widget/render model, `std.text` CSS parser
  helpers, `std.data` color/serialization, `std.time` animation clock.
- **Phase/milestone:** Phase 7 (G), starting after core widgets/events.
- **Tests/docs:** Future `docs/std/gui-themes.md`; design examples in this
  roadmap; GUI accessibility/rendering tests.
- **Compatibility:** No existing public theme API; keep `Theme.Light`/`Dark`/
  `System` names and CSS/Morrow equivalence from the start.

### `std.db`

- **Purpose:** Database interfaces, utilities, SQLite support and query/result
  handling.
- **Proposed components:** `Connection`, `Statement`, `QueryResult`, `Row`,
  parameter binding, transactions, migrations helpers, SQLite backend,
  connection interface for future drivers.
- **Proposed syntax/API examples:** future
  `let db = Db.openSqlite(path)?`,
  `let rows = db.query("SELECT name FROM users WHERE age > ?", [18])?`.
- **Current status:** **Design required/Planned.** No Morrow DB API or SQLite
  binding exists. Spec 14 currently assigns database drivers to official
  packages (`morrow-db-sqlite`, etc.); proposal places core interfaces/SQLite in
  `std.db`; resolve the conflict before implementation.
- **Established decisions:** Drivers are opt-in and must not burden unrelated
  programs; no hidden global connection; SQL parameters must be typed/bound
  (no silent string interpolation requirement); errors are typed results.
- **Unresolved questions:** Bundled SQLite vs system library; license/build/
  cross-compile matrix (Wasm has no SQLite unless virtual/in-memory); interface
  design before traits/generics; async vs blocking; connection pooling; type
  mapping for SQL NULL/Int/Float/Text/Bytes; transaction API; migration scope;
  security of custom SQL.
- **Dependencies:** `std.fs` for database files, FFI/native library packaging,
  memory buffers, `std.collections`, error types.
- **Phase/milestone:** Phase 6 (F).
- **Tests/docs:** `spec/14-stdlib.md`; future `docs/std/db.md`.
- **Compatibility:** No existing API; keep optional linkage.

### `std.media`

- **Purpose:** Image processing, audio processing, media decoding and
  manipulation.
- **Proposed components:** Image buffers/codecs (PNG/JPEG/etc. as scoped),
  pixel operations/resize/crop/blend/color conversion; audio buffers/sample
  formats, resampling, mixing, WAV/other codecs; streaming media decode helpers.
- **Proposed syntax/API examples:** future
  `let image = Image.open(fs, "photo.png")?`,
  `let small = image.resize(320, 200)`,
  `let clip = Audio.open(fs, "sound.wav")?`.
- **Current status:** **Design required/Planned.** No Morrow media APIs exist;
  official `morrow-gfx` frame model and raylib bindings are graphics helpers,
  not image/audio codecs. Spec 14 currently places audio/image codecs in
  official packages; proposal places media in std; resolve conflict.
- **Established decisions:** Keep media codecs opt-in and out of the implicit
  prelude; untrusted media input needs bounds/depth limits and no memory-safety
  bugs; platform backends may optimize but must share semantics.
- **Unresolved questions:** Codec list and licensing/patent policy; pure Morrow
  vs native libraries; image color spaces/alpha/premultiplication; audio sample
  formats/channel layout; streaming vs whole-buffer APIs; device access
  (microphone/speakers) vs file decoding; FFI packaging/cross-platform binaries;
  GUI integration boundaries; sandbox/Wasm behavior.
- **Dependencies:** `std.mem` buffers, `std.fs`/`std.io` byte streams, native
  codec backends/FFI packaging, optionally `std.gui`.
- **Phase/milestone:** Phase 6 (F).
- **Tests/docs:** `spec/14-stdlib.md`; future `docs/std/media.md`.
- **Compatibility:** No existing API; do not force media linking into
  `std.io`/`std.fs`.

## Milestones for standard-library work

| Milestone | Modules | Key result | Dependencies |
|---|---|---|---|
| B — Small STD improvements | `std.core` starter, `std.io`, `std.math`, `std.mem` small helpers, foundational `std.text`, prelude formalization | Everyday basics, no heavy dependencies | Phase 1 syntax, built-in types |
| C — Everyday programming STD | `std.collections`, `std.fs`, `std.data`, `std.time`, `std.sys`, `std.cli` | Real file/data/CLI applications | Runtime capabilities, text/streams |
| F — Advanced STD | `std.concurrent`, `std.net`, `std.crypto`, `std.reflect`, `std.debug`, `std.test`, `std.bench`, `std.db`, `std.media` | Production services, tools and domain libraries | Scheduler/GC/FFI/security review |
| G — GUI framework | `std.gui` + themes | Cross-platform GUI with shared theme engine | Platform/windowing/rendering backends |

## Standard-library maintenance rules

- Every public API needs an example and tests that run in CI.
- New modules must document capabilities, errors, safety limits, platform
  support and whether native/Wasm support exists or reports `N001`.
- Sorting/iteration order, error types and text encoding rules are part of the
  contract and must be documented with the API.
- Do not add a new module when a broad existing module with an internal
  component is enough. In particular: random in `std.math`, paths in `std.fs`,
  CLI/TUI together in `std.cli`.
- Before implementing a module that conflicts with `spec/14-stdlib.md`, update
  the specification decision first; record the decision in `DECISIONS.md`.
