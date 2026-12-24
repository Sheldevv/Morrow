# Roadmap progress tracker

Last updated: 24 December 2026. Baseline: release `v0.7.0`, which includes the
standard-library completion and full four-backend parity increments. The
implementation truth remains [IMPLEMENTATION_STATUS.md](../../IMPLEMENTATION_STATUS.md);
the per-backend matrix and generated counts are in
[../backends.md](../backends.md) and [../conformance/](../conformance/).

## Status vocabulary

| Status | Meaning |
|---|---|
| Planned | In the vision, not designed in enough detail to code |
| Design required | Open semantic/architectural decisions block implementation |
| In progress | Partly implemented, or syntax/foundation exists without complete semantics/tests/docs |
| Implemented | Working semantics exist |
| Tested | Covered by automated tests with meaningful assertions/parity checks |
| Documented | User-facing and design/docs are updated |
| Blocked | Cannot advance until another feature/runtime/decision lands |

A feature is only "complete" when it is Implemented, Tested and Documented.
The table shows the furthest evidence level reached: `Documented` means all three
are present, `Tested` means implemented and tested but docs need work, and
`In progress` means the description names the missing piece.

## Language features

| Feature | Phase | Status | Evidence and remaining gap |
|---|---|---|---|
| Generic functions and methods (`fn f<T>`, `extend` generic methods, inference, explicit `<T>` calls) | 2 / D | Documented | `crates/morrow-cli/tests/generics.rs`, `examples/generic-functions.morrow`, `examples/traits-and-generics.morrow`; implemented across interpreter, bytecode VM, fused VM and native; bytecode format minor 4 appended `Ty::TypeParam`; docs `docs/types-and-classes.md`, `spec/01`, `spec/02`, `spec/04`, `IMPLEMENTATION_STATUS.md`; limits: no const generics or generic function values (`T090`/`T092`) |
| Transparent type aliases (`alias`/`type Name = Type`, chains, cycles) | 1 / A | Documented | `language_expansion.rs`, parser/semantics tests, `generics.rs`, `docs/types-and-classes.md`; user generic aliases implemented; cross-file cycle analysis partial |
| Built-in aliases (`String`, `Integer`, `Boolean`, `Double`; `Decimal` diagnosed) | 1 / A | Documented | Checker/parser/LSP tests and docs; avoid misleading additional names |
| Concise array/optional/map syntax (`T[]`, `T[N]`, `T[][]`, `T[]?`, `T?[]`, `{K:V}`) | 1 / A | Documented | Parser, checker and CLI tests, `docs/types-and-classes.md`; named const lengths and map-key restriction cleanup remain |
| Map/record disambiguation without capitalization | 1 / A | Documented | Tests `braced_type_bodies_use_declared_names_not_capitalization`, `map_and_record_disambiguation_does_not_use_capitalization`; docs `spec/02`, D26 |
| Variadic parameters (`name: Type...`, legacy `...name: Type`) | 1 / A | Documented | Implemented in parser/checker/interpreter/VM/fused/native/WASM; `crates/morrow-cli/tests/variadics.rs`, `examples/variadics.morrow`; variadic function values rejected `T092`; constructors/header parameters/closures reject variadics; FFI variadics unsupported; docs `spec/01-syntax.md`, `spec/grammar.ebnf`, `docs/types-and-classes.md`, `IMPLEMENTATION_STATUS.md` |
| Spread operator (`...values`) | 1 / A | Documented | `crates/morrow-cli/tests/variadics.rs`; only variadic call arguments; explicit flattening of `List<T>` or fixed array; no implicit array unpacking (`T094`); named/fixed args after spread rejected; bytecode format minor `2` (`ExprKind::Spread`); docs `docs/types-and-classes.md`, `spec/01-syntax.md`, `spec/grammar.ebnf` |
| Official `Number` type | 2 / D | Tested | Interpreter/VM/fused/WASM/WebAssembly parity in `language_expansion.rs`; native supports scalar `Number` arithmetic, conversions and formatting (conformance case `numbers`); FFI lowering missing; docs `docs/types-and-classes.md`, `spec/02` |
| Unified class declaration styles (`class`, `data class`, `type` record, constructors, header auto-constructor, `init`) | 2 / D | Documented | `language_expansion.rs`, parser tests, `docs/types-and-classes.md`; constructor delegation/properties open; native lowers constructors, `init` blocks and auto-parameter fields |
| `extend` methods | 2 / D | Documented | Tests in `language_expansion.rs`, package tests; adds methods only, no fields/layout changes; native supports struct `extend` methods with `view`/implicit/`mut self` (examples `structs`, `objects`; feature `collections-list`/`closures`) |
| `@struct` / `@cstruct` / `extern c type` | 2 / D | In progress | Parsed/checked value types and field restriction tests; no native layout/padding/ABI offsets, no C header emission, conversion hooks unresolved; docs `docs/types-and-classes.md` |
| OOP organization modes (`project`, `file`, `hybrid`) and packages/imports/globs | 3 / E | Documented | `oop_packages.rs` (10 tests) covers all modes and multi-file bytecode, fused and native builds plus package alias builds; native project-module lookup now resolves unqualified cross-file functions and constants; LSP tests, `docs/modules.md`; transitive/package cache limits and package command multi-file library support remain |
| General-purpose attributes | 3 / E | In progress | Closed attribute parser and leniency/struct/test attributes implemented; broader attribute catalog and user-defined metadata design open |
| Leniency profiles (`strict`, `slight`, `lenient`, `dynamic`, `fault-tolerant`) with scoped overrides and `isolate` | 3 / E | Documented | `leniency.rs`, semantics tests, `examples/leniency.morrow`, `spec17-24`...`spec17-26`, `docs/leniency.md`, `spec/27`; profiles and purity attributes pass on all four backends; contracts remain untested natively; runtime vs conversion policy split documented |
| Official package namespace shorthand | 3 / E | Documented | `namespace_shorthand.rs`, package identity tests, lockfile/canonical ids; LSP/compiler edge behavior with installed packages needs coverage |
| Automatic standard-library imports / layered prelude | 4 / B | In progress | Existing io/math/print/collection methods predeclared; `std.text` foundation is qualified-only (`use std.text` optional); no configurable prelude, no tree-shaken linking model, no formal prelude manifest yet |

## Standard-library modules

| Module | Phase | Status | Evidence and remaining gap |
|---|---|---|---|
| `std.core` | 4 / B | Documented | Built-in `Option`, `Result`, `Range`, `Number`, `Unit`, tuples and interpolation; combinators (`Option.okOr/contains/mapOr/zip/or/expect/inspect`, `Result.unwrap/expect/mapOr/or/inspect`, `Range.isEmpty/values/iter/first/last`), `std.core.toText/typeName/identity/compare`, numeric/bool/char conversions; tested in `stdlib_expansion.rs`, `core.rs`, `stdlib_milestone.rs`; `examples/core.morrow`, `docs/core.md`, LSP docs; user traits/generics implemented; `Pair` and const generics not implemented |
| `std.io` | 4 / B | Documented | Console helpers/capabilities in `io` tests, VM/Wasm tests, `std.io` input/formatted output in `docs/io.md`; `ask`/`readInt` input helpers and `std.cli` interactive prompts (`confirm`, `select`) with purity checks; file streams are in `std.fs`; structured logging and buffered generic Reader/Writer abstractions planned; native lowers input and formatting |
| `std.text` | 4 / B | Documented | Text methods plus qualified foundation (`trim`, case, split, join, contains, replace, chars, lines, bytes, UTF-8, hex/Base64 byte-level codecs, URL, UTF-16, code points, Unicode-indexed `charAt`/`codePointAt`/`slice`/`indexOf`/`lastIndexOf`); `TextBuilder` (`appendInt/appendFloat/appendBool`); Unicode-safe `byteLen`, `trimStart/End`, `reverse`, `repeat`, `padStart/End`, `capitalize`, `replaceFirst`, `stripPrefix/Suffix`, `count`, `words`, `isBlank`, `parseFloat`, `iter`; dependency-free `Regex` engine and `std.text.regex*`; tested in `text.rs`, `stdlib_milestone.rs`, `stdlib_expansion.rs`; `examples/text-encoding.morrow`, `examples/regex.morrow`; docs `docs/text.md`, `docs/regex.md`; normalization/graphemes/Unicode categories planned |
| `std.collections` | 5 / C | Documented | Built-in eager `List`/`Map`/`Set`/`Queue`/`Stack`/`Deque` plus lazy `Iterator<T>` (`iter()` everywhere; `map/filter/take/skip/takeWhile/dropWhile/enumerate/chain/zip/flatMap/collect/next/peek` and terminal operations); algorithms on `List` (`sum/product/min/max/minBy/maxBy/partition/groupBy/distinct/zip/enumerate/windowed/sortedDescending/sortDescending/binarySearch/intersperse/flatten`), `Map` (`iter/filter/mapKeys/invert/getOrInsert`), `Set` (`iter/toList/first/map/filter/fold/any/all/count/isDisjointFrom`) and pure `std.collections.*` functions; tested in `collections.rs`, `stdlib_milestone.rs`, `stdlib_expansion.rs`; `examples/collections.morrow`, `examples/iterators.morrow`; docs `docs/collections.md`, `docs/iterators.md`; no user traits/hashing/collection traits/persistent collections |
| `std.math` | 4 / B | Documented | Constants, float/integer helpers, seeded random and deterministic noise plus `log`, `fract`, `wrap`, `roundTo`, `approxEqual`, `moveTowards`, `shuffle`, `randomChoice`; parity tested in `math.rs`, `stdlib_expansion.rs`, `host_math` unit tests; `examples/math.morrow`, `docs/math.md`; random stays here; advanced numeric types planned |
| `std.fs` | 5 / C | Documented | `Fs` capability: whole-file text/bytes read/write/append, `File` streaming handles (`openRead/openWrite/openAppend`, line/bytes/whole reads, write/writeLine/writeBytes, flush, close), directories (`createDir/createDirAll/listDir/walk/removeDir/removeDirAll`), `copy`, `rename`, `removeFile`, `size`, `modifiedMillis`, `isFile/isDir`, read-only flag; pure `std.fs` path helpers (`join`, `normalize`, `resolve`, `isAbsolute`, `parent`, `fileName`, `fileStem`, `extension`, `components`, `separator`); tested in `stdlib_expansion.rs` across all models; `examples/file-streams.morrow`, `examples/paths.morrow`, `docs/fs.md`; sandboxed Wasm in-memory Fs |
| `std.data` | 5 / C | Documented | Built-in `Json` plus `std.data.parseCsv/parseCsvWith/formatCsv/formatCsvWith`, `parseToml/formatToml`, `parseXml/formatXml` (JSON tree shape) and `Json.isValid`; malformed input returns `ParseError`/`JsonError`; tested in `stdlib_expansion.rs` four-model parity; `examples/data-formats.morrow`, `examples/json.morrow`, `docs/data.md`; in-memory only (no streaming parsers); native lowers data helpers |
| `std.mem` | 4 / B | Design required | No allocator/buffer/public memory APIs; depends on memory/ownership design |
| `std.sys` | 5 / C | Documented | `Args` (`len/get/all/isEmpty/contains/first`), `Env` (`get/getOrElse/contains/entries`), `System` (`osName/arch/family/pathSeparator/lineSeparator/executablePath/currentDir/tempDir`), `Process` (`run/exit/id`) with `ProcessOutput`, and pure `std.sys` platform helpers; tested in `stdlib_expansion.rs` (Unix execution parity), `examples/system.morrow`, `docs/sys.md`; signals/async processes/dynamic loading planned; native lowers capabilities and helpers |
| `std.time` | 5 / C | Documented | `Clock.nowMillis/nowSeconds/monotonicMillis/sleep`; pure `std.time` UTC calendar/duration helpers (`formatIso`, `parseIso`, `formatDuration`, `isLeapYear`, `daysInMonth`, `fromParts`, `startOfDay`, `year`...`millisecond`, `weekday`, `dayOfYear`); tested in `stdlib_expansion.rs`, `examples/time.morrow`, `docs/time.md`; Wasm clock returns 0; time zones, timers and `Duration`/`DateTime` types planned; native lowers time helpers |
| `std.concurrent` | 6 / F | Documented | Cooperative deterministic runtime: `Channel<T>`, `Mutex<T>`, `AtomicInt`, `TaskQueue`, parallel map and worker reporting; exercised by `stdlib-ext-foundations` on all four backends; no OS-thread scheduler or async cancellation |
| `std.net` | 6 / F | Documented | Real TCP stream/listener and UDP sockets on native hosts; WebAssembly reports `NetError.Unsupported`; TLS, HTTP and WebSocket protocols remain planned |
| `std.crypto` | 6 / F | Documented | SHA-1/256/512, HMAC-SHA-256, CRC-32, OS random, hex and constant-time comparison, dependency-free; exercised by `stdlib-ext-foundations` on all four backends |
| `std.reflect` | 6 / F | Documented | Runtime type and field inspection foundation; generic reflection metadata remains limited; exercised by `stdlib-ext-foundations` |
| `std.debug` | 6 / F | Documented | Assertions, value dumps and call-stack trace helpers; `panic`/`assert` builtins remain; exercised by `stdlib-ext-foundations` |
| `std.test` | 6 / F | Documented | `@test` runner works (`examples/tests.morrow`, CLI tests) plus `std.test` assertion/test helpers; exercised by `stdlib-ext-foundations` |
| `std.bench` | 6 / F | Documented | Timer and benchmark helpers; exercised by `stdlib-ext-foundations` |
| `std.cli` | 5 / C | Documented | `ArgParser`/`ParsedArgs` (flags, options, repeatable option values, positionals, subcommands, help, validation errors), interactive `confirm`/`select` (with `std.io.ask/readInt`), ANSI styling, `table`, `progressBar`, `spinner`, line/screen clearing and cursor helpers; tested in `stdlib_expansion.rs` (four-model parity, stdin prompts, purity/mutability diagnostics); `examples/cli-tool.morrow`, `docs/cli-apps.md`; terminal raw mode/TUI toolkit not implemented |
| `std.gui` | 7 / G | Documented | Headless cross-platform widget tree, layout boxes, hit testing, events, text and SVG rendering architecture; headless foundation only, no platform-native windowing backend; exercised by `stdlib-ext-foundations` |
| `std.gui` themes (Light/Dark/System, CSS + Morrow themes) | 7 / G | Design required | No theme engine; depends on std.gui core and CSS parser; design requirements recorded |
| `std.db` | 6 / F | Documented | In-memory and JSON-backed document database with tables, ids, queries, updates, deletes and JSON export; no SQL engine or driver backend; exercised by `stdlib-ext-foundations` |
| `std.media` | 6 / F | Documented | RGBA images, pixel operations, PPM/BMP codecs, WAV encoding/decoding and sample inspection; exercised by `stdlib-ext-foundations` |


## Milestone: Four-backend feature and example parity increment

Completed on 23 December 2026 (unreleased):

- **Conformance inventory and harness:** `tools/conformance.py` runs every
official runnable example and 24 feature cases under `tests/conformance/` on
  the interpreter, bytecode VM, fused VM and native models; it compares stdout
  and exit codes byte for byte, separates compile/runtime failures, isolates
  feature projects (resources, multi-file `morrow.toml`), and writes
  `docs/conformance/inventory.json`, `examples.md`, `features.md` plus the
  support matrix `docs/backends.md`. CI runs the harness and checks that the
  committed inventory matches.
- **Examples on all four models:** 70/70 runnable examples pass on interpreter,
  bytecode VM and fused VM. Native passes 28/70 (up from 6/70 at the start of
  this increment) and refuses the remaining 42 with documented `N001`
  diagnostics; zero native output mismatches or unexpected failures. The only
  skipped manifest entries are the test-runner example (`tests.morrow`) and the
  compile-only `assets.morrow` check.
- **Native features implemented:** checked generic `List<T>` with all documented
  helpers and `List.new`/`List.of`, closures with captures, higher-order list
  callbacks, `Option`/`??`/`match`, Text methods, `extend`/`mut self`/`view`
  parameters, records/structural record mapping, tuples and destructuring,
  unit enums, struct/list/Option equality, formatting and float precision
  interpolation, project multi-file functions/constants.
- **Native semantic fixes:** `for mut` + `continue` infinite loop; `return`
  inside loop bodies dropping its value; list equality using raw C `==`;
  ignored `:.N` float precision; array-literal receiver type-table collision;
  strict generated-C warnings; control-flow body block type coercion.
- **Feature conformance tests:** 24 cases across types, text, collections,
  core/errors, functions, generics, variadics, objects, data, IO/files,
  capabilities, math, runtime, regex, modules and attributes; interpreter,
  bytecode and fused pass 24/24; native passes 10 and reports expected `N001`
  for 14 documented limits.
- **Tests/docs/CI:** updated stale native `N001` expectations in `core.rs`,
  `collections.rs` and `stdlib_milestone.rs` with native-vs-interpreter parity
  tests; updated `IMPLEMENTATION_STATUS.md`, `spec/25`, `spec/14`, `docs/backends.md`,
  `docs/README.md`, `docs/contributing.md`, `docs/text.md`, `docs/ci-cd.md`, this
  tracker and the generated conformance inventory; CI now executes the harness.
- **Known non-`N001` native limits:** `Text.toLower`/`toUpper` are ASCII-only
  (interpreter/VM are Unicode-aware); text/list storage lasts for the process
  lifetime; only the host native target is executed locally.

## Continuation task: Native parity round 2

Concrete follow-up work, in priority order (each needs native tests and an
inventory regeneration):

1. **Errors and sum types:** native `Result<T, E>`, `throws`/`?`/`catch`, and
   payload enum layout/constructors/`match` with payload bindings (unblocks
   `enums`, `errors`, `core`, `patterns`, `spec17-06`, `spec17-08`, `spec17-10`).
2. **Runtime collections and builders:** `Map` (Int/Text/struct keys),
   `Set`, `Queue`, `Stack`, `Deque`, `TextBuilder`, `Iterator<T>` adapters and
   conversions, plus `toList`/`unwrap` list helpers (unblocks `maps`, `nested`,
   `types`, `collections`, `iterators`, `wordcount`, `spec17-05`).
3. **Generics and call shapes:** monomorphized generic functions/methods and
   explicit type arguments, default parameters, variadics and spread
   (unblocks `generic-functions`, `generics`, `variadics`, `spec17-03`,
   `spec17-07`).
4. **Classes and FFI:** class constructors/`init`, `@cstruct`/`extern c type`
   conversions and C-library imports, plus `Number` FFI lowering.
5. **Capabilities and stdlib services:** native runtime support for `Args`,
   `Env`, `System`, `Clock`, `Process`, `Fs`, `File`, `std.io` input/output,
   `std.fs`, `std.time`, `std.sys`, `std.cli`, `Regex`, `Json`, `std.data`,
   `std.text` codec/namespace helpers and `Char`/`Bytes` (unblocks the
   capability, JSON, data, regex, encoding and CLI examples).
6. **Unicode and memory quality:** Unicode-aware native case mapping/whitespace
   for `Text`, a shared ownership/region policy or collector instead of
   process-lifetime allocation, and native cross-target execution in CI where a
   cross compiler is provisioned.

## Milestone: Major Standard Library Expansion

Completed on 23 December 2026 (unreleased):

- **`std.core`:** expanded `Option`/`Result`/`Range` combinators, `std.core`
  utilities, numeric/bool/char conversions, classification and safe `Option`
  conversions.
- **Lazy iterators:** built-in `Iterator<T>` with adapters, terminal
  operations, `Iterator.new/of`, collection/range `.iter()` and `for` support.
- **`std.text` and regex:** Unicode-safe method additions, builder scalar
  appends, URL/UTF-16/byte-level hex and Base64 codecs, and a dependency-free
  regex engine with `Regex` methods and `std.text.regex*` helpers.
- **`std.collections` algorithms:** aggregates, partitioning, grouping,
  deduplication, windowing, binary search, flattening and pure namespace
  algorithm helpers.
- **`std.io` / `std.fs`:** interactive `ask`/`readInt`, buffered `File` streams,
  text/binary/append operations, directory creation/listing/walking/removal,
  copy, rename, metadata, permissions and portable path helpers.
- **`std.data`:** CSV, TOML and XML parsing/formatting plus `Json.isValid`,
  returning typed errors.
- **`std.math` / `std.time` / `std.sys`:** new math and random helpers, UTC
  date/time/duration functions, `Clock` sleep/monotonic methods, `Env`,
  `System`, `Process`, `ProcessOutput` and `Args` extras.
- **`std.cli`:** `ArgParser`/`ParsedArgs`, subcommands, help, interactive
  prompts and terminal styling/table/progress/spinner/cursor helpers.
- **Architecture/bytecode:** all behavior runs through the shared interpreter
  evaluator over the checked AST, so interpreter, bytecode VM, standalone VM,
  fused executables and WebAssembly agree; bytecode format minor 5 appends
  `Ty::Regex`, `Ty::File`, `Ty::Iterator`, `Ty::ArgParser`, `Ty::ParsedArgs`
  and `Ty::ProcessOutput`.
- **Tests/examples/docs:** `crates/morrow-cli/tests/stdlib_expansion.rs`
  (9 tests with four-model parity, diagnostics, edge cases and native `N001`),
  LSP builtin test (41 tests), 8 new examples (72 current examples, 10
  historical), 7 new guides plus updates to `IMPLEMENTATION_STATUS.md`,
  `spec/14-stdlib.md`, `docs/*` and the roadmaps.
- **Native backend:** explicit `N001` refusals for all new types, namespace
  functions and capabilities; the native scalar core is unchanged.
- **Next milestone:** broad completion round two: user traits/generic types and
  collection interfaces, text normalization/streaming data parsers, timers and
  time zones, async process/signal support, and selective native lowering for
  the most common scalar collection/text paths.

## Milestone: generic functions, collections and standard-library expansion

Completed on 22 December 2026:

- **Generic functions and methods:** `Ty::TypeParam(String)` in the shared type
  system; checker substitution and inference from non-closure arguments,
  closures, variadics/spreads and expected return types; explicit
  `f<Type>(...)` and `obj.m<Type>(...)` calls; generic module functions;
  recursion with explicit arguments; diagnostics `T008`/`T011`/`T030`/`T033`/
  `T092`; interpreter, bytecode VM, standalone VM, fused and WebAssembly
  parity; native refusal with `N001`; `crates/morrow-cli/tests/generics.rs`
  (4 tests) and `examples/generic-functions.morrow`.
- **Collection ecosystem:** built-in `Queue<T>`, `Stack<T>` and `Deque<T>` with
  complete APIs, constructors, safe `Option` operations, equality, printing,
  iteration, JSON round trips, mutation checks and generic inference;
  `List.flatMap`/`chunked`/`take`/`drop`/`toSet`/`toQueue`/`toStack`/`toDeque`;
  `Map.getOrElse`/`merge`/`mapValues`; `Set.symmetricDifference`/
  `isSubsetOf`/`isSupersetOf`; JSON decode for records/enums inside
  collections.
- **Standard library foundations:** mutable `TextBuilder`; Unicode-character
  indexed `Text.charAt`, `codePointAt`, `slice`, `indexOf`, `lastIndexOf` with
  safe `Option` results; `std.text.encodeHex`/`decodeHex`/`encodeBase64`/
  `decodeBase64`/`codePoints`/`fromCodePoints`/`charAt`; `Option.orElse`/
  `unwrapOrElse`; `Result.ok`/`err`/`unwrapOrElse`/`mapErr`; `Range.len`;
  shared runtime helpers and strict decoding without panics.
- **LSP and tooling:** builtin type/method/path documentation and dispatch for
  all new APIs; fallback type inference for `TextBuilder`/collection
  constructors; path completion, hover and signature help for `std.text.*`;
  `cargo test -p morrow-lsp` now 40 tests.
- **Tests/examples/docs:** `crates/morrow-cli/tests/stdlib_milestone.rs`
  (6 tests with four-model parity, JSON, diagnostics, runtime panics and native
  `N001`), expanded `examples/collections.morrow`, `examples/text-encoding.morrow`,
  `examples/core.morrow`, new `examples/generic-functions.morrow`; updated
  `docs/collections.md`, `docs/text.md`, `docs/core.md`,
  `docs/types-and-classes.md`, specifications 01/02/04/14/17,
  `IMPLEMENTATION_STATUS.md`, `docs/roadmap/*`, `examples/README.md`, and
  bytecode format minor 4 (`Ty::TypeParam`, `Queue`, `Stack`, `Deque`,
  `TextBuilder`).
- **Native backend:** explicit `N001` for generic functions/methods/calls,
  `Queue`/`Stack`/`Deque`/`TextBuilder`, new list/map/set helpers, new
  `std.text` helpers, and new core combinators; no silent fallback.
- **Remaining limits:** no traits/interfaces, trait bounds, user generic types
  or aliases, const generics, generic function values, lazy iterators,
  collection traits, hashing, persistent collections, UTF-16, normalization,
  grapheme clusters or regex; native retains only its scalar core.

## Completed in the current increment

1. **Persistent roadmap documentation:** added
   `docs/roadmap/language-evolution.md`, `docs/roadmap/standard-library.md`
   and this tracker; linked from `docs/README.md`. The tracker now records the
   implementation truth for each planned feature.
2. **Milestone A completion — variadics and spread:**
   - parser accepts canonical `name: Type...` and keeps legacy `...name: Type`;
     wrong dot counts or duplicate markers report `P0012`, named spreads `P0026`;
   - variadic parameter is last, has no default/view, binds as `List<Type>`; class
     header parameters and constructors reject variadics with `T092`;
   - calls accept zero or more individual arguments; `...value` spreads a
     `List<T>` or fixed array; calling with a list without `...` reports `T094`
     with a hint; spread is rejected outside variadic arguments or before fixed
     arguments; named arguments cannot supply the variadic parameter and fixed or
     named arguments cannot follow a spread;
   - variadic function values are rejected with `T092`;
   - interpreter, bytecode VM, standalone VM, fused executables and WebAssembly
     share the semantics; bytecode format minor is bumped to 2 while old minor 1
     images remain loadable; native refuses variadic declarations and spread
     with `N001`;
   - methods and module functions work; constructors and class header parameters
     are explicitly unsupported for now;
   - tests: `crates/morrow-cli/tests/variadics.rs` (4 tests covering model
     parity, native refusal, declaration/spread diagnostics and no implicit
     array unpacking) and `examples/variadics.morrow` with expected output;
   - docs: `spec/01-syntax.md`, `spec/grammar.ebnf`, `IMPLEMENTATION_STATUS.md`,
     `docs/types-and-classes.md`, and this roadmap.
3. **Milestone B starter — foundational `std.text`:**
   - qualified `std.text.*` functions: `trim`, `toLower`, `toUpper`, `split`,
     `splitWhitespace`, `join`, `contains`, `startsWith`, `endsWith`, `replace`,
     `chars`, `lines`, `bytes`, `repeat`, backed by the same semantics as the
     existing `Text` methods; `repeat` has non-negative count and oversize
     allocation checks;
   - interpreter, bytecode VM, standalone VM, fused executables and WebAssembly
     agree; native refuses with `N001`; all functions are allowed in `pure`;
   - tests: `crates/morrow-cli/tests/text.rs` (3 tests covering model parity,
     native refusal, purity, argument/type diagnostics and runtime panics);
   - docs: `docs/text.md`, `docs/README.md`, `spec/14-stdlib.md`,
     `IMPLEMENTATION_STATUS.md`, LSP builtin docs for all 14 functions, and this
     tracker.
4. **Multi-file `morrow build` verification:**
   - verified `examples/oop` bytecode and fused builds (all six projects) and
     reproduced that direct native builds resolved cross-file types but failed
     unqualified cross-file function calls;
   - fixed native project-module lookup for unqualified functions and constants
     in `crates/morrow-native/src/codegen.rs`;
   - expanded `build_supports_multifile_projects_in_every_mode` in
     `crates/morrow-cli/tests/oop_packages.rs` to run `project`, `file` and
     `hybrid` fixtures through bytecode (default entry), fused and native builds,
     with cross-file types, constants and functions; added
     `bytecode_and_fused_builds_include_package_functions_and_namespace_aliases`;
   - removed stale "build rejects multi-file projects" claims and recorded the
     verified native core boundary in `IMPLEMENTATION_STATUS.md`,
     `docs/modules.md`, `docs/cli.md`, `docs/troubleshooting.md`,
     `docs/editors.md`, `spec/01-syntax.md`, `spec/12-modules.md` and the
     language roadmap.
5. **Milestone B starter — `std.core` helper methods:**
   - decided the starter API is predeclared pure methods on built-in types;
     there is no `std.core` namespace or import;
   - added `Option.map`, `Option.filter`, `Option.andThen`, `Result.map`,
     `Result.andThen`, `Range.start`, `Range.end`, `Range.isInclusive` and
     `Range.contains`; callbacks take one value, cannot use `throws`, and do not
     run for `.None` or `.Err`; `Result.andThen` requires a compatible error
     set; closure return inference keeps `Option`/`Result` payload types from
     `.Some(...)`/`.Ok(...)`;
   - interpreter, bytecode VM, standalone VM, fused executables and WebAssembly
     share the behavior; native refuses the methods with `N001`;
   - tests: `crates/morrow-cli/tests/core.rs` (3 tests covering model parity,
     native refusal, purity, type/arity/runtime errors) and
     `examples/core.morrow` with expected output;
   - docs: `docs/core.md`, `docs/README.md`, `spec/14-stdlib.md`,
     `IMPLEMENTATION_STATUS.md`, LSP builtin docs and this tracker.
6. **Milestone B starter — UTF-8 encode/decode in `std.text`:**
   - added pure qualified functions `std.text.encodeUtf8(text) -> Int[]` and
     `std.text.decodeUtf8(bytes) -> Result<Text, ParseError>`; `encodeUtf8`
     returns the same bytes as `bytes(text)`; `decodeUtf8` accepts a `List<Int>`
     or fixed `Int[N]`, maps values in `0..=255` to bytes, returns
     `.Ok("")` for empty input, and returns `.Err(ParseError.Invalid { message })`
     without panicking for out-of-range values or truncated, overlong,
     surrogate, lone-continuation or out-of-range UTF-8 sequences;
   - interpreter, bytecode VM, standalone VM, fused executables and WebAssembly
     share the behavior; native refuses with `N001`;
   - tests: extended `crates/morrow-cli/tests/text.rs` (parity, pure functions,
     `?` error set, type/arity diagnostics, invalid-input and error-message
     checks, native refusal) and added `examples/text-encoding.morrow` with
     expected output;
   - docs: `docs/text.md`, `docs/README.md`, `spec/14-stdlib.md`,
     `IMPLEMENTATION_STATUS.md`, LSP builtin docs and this tracker.
7. **Milestone C starter — `std.collections` foundations:**
   - added eager `List` helpers `indexOf(value) -> Int?`,
     `lastIndexOf(value) -> Int?`, `reversed() -> List<T>` (copying),
     `removeAt(index) -> T?`, `insert(index: Int, value: T)` and changed
     `remove(value)` to return `Bool`; kept `contains`, `len`, `isEmpty`,
     `first`, `last`, `pop`, `clear`, `retain`, `reverse` and
     `sort`/`sortBy`/`sorted`/`sortedBy` consistent with the standardized
     accessor names (`len`, `isEmpty`; no `length`/`size` duplicates);
   - defined missing/out-of-range behavior: `contains` false, `indexOf`/
     `lastIndexOf` `.None`, `remove` false; `get`/`removeAt` return `.None` and
     leave the list unchanged; `insert` accepts `0..=len` and panics outside it
     without clamping; equality follows `==` for generic elements;
   - mutating methods require a mutable place (`M020`); all length-changing
     `List` calls, now including `remove`, reject structural changes during
     `for mut` iteration with `M030` (previously `remove` was accepted there
     but the interpreter panicked at run time);
   - interpreter, bytecode VM, standalone VM, fused executables and WebAssembly
     share the semantics; native refuses the new list helpers with `N001`;
   - tests: added `crates/morrow-cli/tests/collections.rs` (4 tests: model
     parity, generic/record/nested equality, purity, native `N001`, type/arity/
     mutability/iteration diagnostics, invalid-index runtime panics) and
     `examples/collections.morrow` with expected output;
   - docs: added `docs/collections.md`, updated `docs/README.md`,
     `spec/14-stdlib.md`, `IMPLEMENTATION_STATUS.md`, LSP builtin docs and this
     tracker.
8. **Milestone C advancement — higher-order List callbacks, Map completion and
   built-in `Set<T>`:**
   - added eager higher-order `List` methods `any`, `all`, `find`,
     `findIndex`, `count`, `forEach`, `fold` and `reduce`; `any`/`all`/`find`/
     `findIndex` short-circuit, `count`/`forEach` visit all elements, `fold`
     returns its initial value on an empty list, `reduce` returns `.None` on
     empty and does not call its callback for a single element; `forEach`
     returns `Unit`; all callbacks take one value (two for `fold`/`reduce`
     combine), cannot use `throws`, never run on an empty list and are allowed
     in `pure` functions;
   - added `Map.clear()` and `Map.containsValue(value) -> Bool` using the same
     `==` equality as `List.contains`; `clear` needs a mutable place (`M020`);
   - added the built-in generic `Set<T>` type: constructors `Set.new()`
     (annotation required, `T033`) and `Set.of(...)` (deduplicating in
     first-occurrence order); methods `len`, `isEmpty`, `contains`,
     `insert -> Bool`, `remove -> Bool`, `clear`, `values`, `sorted`, `union`,
     `intersection`, `difference`; equality via `==` is order-insensitive,
     values are stored with linear `==` equality (records, enums and nested
     collections work), printing is `{a, b}`, and `values()`/iteration/algebra
     preserve insertion or receiver order; `sorted()` needs ordered elements;
     `insert`/`remove`/`clear` need a mutable place; `for mut` over a set
     reports `T034`; indexing reports `T030`; Set encodes as a JSON array and
     `Json.decode<Set<T>>` deduplicates;
   - documented and tested the existing `List.add(value: T)` alias of
     `push(value)`: appends one element at the end with no index argument;
   - shared callback checking through `check_callback` for `map`, `filter`,
     `retain`, `sortBy`, `sortedBy` and the new higher-order methods;
     explicit type-argument constructor calls now parse and execute for all
     built-in collection constructors: `List<Int>.new()`, `List<Text>.of(...)`,
     `Map<Text, Int>.new()`, `Set<Int>.new()` and `Set<Int>.of(...)`; the
     previously documented `List<Int>.new()` / `Map<Text, Int>.new()` syntax in
     `spec/01-syntax.md` now works, with `T008`/`T031`/`T030` coverage;
     `Ty::Set` is appended at the end of the bytecode type enum and
     `FORMAT_MINOR` is bumped from 2 to 3, so older minor images remain
     loadable;
   - interpreter, bytecode VM, standalone VM, fused executables and WebAssembly
     share the semantics; native refuses `Set`, List higher-order helpers and
     the new Map helpers with explicit `N001` diagnostics;
   - tests: expanded `crates/morrow-cli/tests/collections.rs` to 6 tests
     covering four-model parity, short-circuit call order, empty/single-element
     behavior, records/nested equality, Set CRUD/algebra/iteration/copies,
     explicit constructor type arguments, Map additions, JSON
     encoding/decoding, purity, generics, native `N001` and
     callback/Type/mutability/iteration diagnostics;
   - examples/docs: expanded `examples/collections.morrow` and expected output,
     updated `examples/spec17-05-collections.morrow` and `spec/17-examples.md`
     to use `Set`, `examples/README.md`, `docs/collections.md`, `docs/README.md`,
     `spec/01-syntax.md`, `spec/02-types.md`, `spec/14-stdlib.md`,
     `IMPLEMENTATION_STATUS.md`, `learn/09-what-comes-next.md`, LSP builtin docs
     and this tracker.

## Validation run for this increment

Run on 22 December 2026 from the repository root:

- `cargo fmt --all -- --check` — passed.
- `cargo test --workspace --locked` — 43 test suites passed, 368 tests passed,
  0 failed. New focused tests: `crates/morrow-cli/tests/generics.rs` (4 passed)
  and `crates/morrow-cli/tests/stdlib_milestone.rs` (6 passed);
  `cargo test -p morrow-lsp` — 40 passed, 0 failed.
- `python3 tools/check_spec.py` — passed (63 files, 242 Morrow blocks, 552
  relative links).
- `python3 tools/check_examples.py --historical` — passed (64 current examples,
  10 historical examples type-checked).
- `python3 tools/build_website.py` and `python3 tools/build_website.py --check`
  — passed (67 docs, 1 API module, 64 examples, version 0.6.4).
- `python3 tools/build_wasm.py` — passed after `rustup target add
  wasm32-unknown-unknown`; wrote `website/wasm/morrow.wasm` (1,563,478 bytes).
- `node --test hosting/test/wasm.test.mjs` — 7 passed, 0 failed.
- `git diff --check` — passed.

## Next milestone

1. **User traits, bounds and reusable collection interfaces:** introduce
   `trait`/`impl`-style conformance or equivalent checked interfaces, trait
   bounds on generic functions and methods, and user generic types; use them
   to express `Comparable`, `Iterable`/`Iterator` and collection interfaces
   in the checker, VM, LSP and docs. Keep native refusal explicit with `N001`.
2. **Lazy iterator and adapter foundation:** with interface support, add lazy
   `Iterator` adapters and `.collect()` without changing the established eager
   behavior of existing collection methods; add `std.collections` namespace or
   documented grouping decisions.
3. **Performance and storage consistency:** evaluate hashing for `Map`/`Set`,
   stable sorting/custom comparators, generic function values, and native
   lowering for common generic/collection paths without breaking bytecode minor
   compatibility (document each intentional format bump).

## Open design decisions blocking larger work

| Decision | Blocks | Needed action |
|---|---|---|
| GUI/DB/Media/regex location: `std.*` vs official packages (spec 14 conflict) | Milestone F/G modules | Accept or amend `spec/14-stdlib.md`, record in `DECISIONS.md` |
| User traits/generics/monomorphisation | `std.core` interfaces, lazy `Iterator` adapters, `std.reflect`, generic collection APIs, generic aliases | Design and implement Phase 2 type-system work |
| Scheduler/GC/memory model | `std.concurrent`, `std.mem`, `std.net` async, cancellation | Design runtime plan per `spec/06`, `spec/10` |
| Native layout/FFI for products and `Number` | `@struct`/`@cstruct` full guarantees, DB/media FFI, native `Number` | Extend native backend/FFI with layout metadata; keep `N001` until ready |
| Theme/CSS engine and GUI backend | `std.gui` and themes | Choose platform/windowing/rendering strategy and optional linkage model |
| Automatic prelude configuration and link pruning | Milestone B completion | Define prelude manifest, collision/shadow rules and configurable overrides |
| Regex/XML/codec security model | `std.text` regex, `std.data` XML, `std.media` | Specify limits, error types, dependency/licensing policy, fuzz tests |

## How to update this tracker

- Change a feature only after semantics, tests and docs exist; otherwise use
  `In progress` and name the missing piece.
- Link evidence (test name, example, doc path) for every non-Planned item.
- Record new unresolved decisions here and in the relevant roadmap file.
- Keep the next actionable task small and concrete.

## Milestone: generic foundations, traits and standard-library completion

Completed on 24 December 2026:

- User generic classes, aliases, methods/functions, multiple/nested parameters,
  trait bounds, substitution and diagnostics; LSP metadata for traits and new
  standard-library namespaces.
- Parsed user traits with default methods, `extend` implementations,
  supertraits, multiple bounds and predeclared `Equatable`, `Comparable`,
  `ToText`, `Hash`, `Clone`, `Default`, `Iterable`, `Iterator`, `Serializable`,
  `Reader` and `Writer`.
- Protocol-driven iterators and collection algorithms, Comparable sorting,
  hashing/equality support and `collect` conversions.
- Substantial `std.crypto`, `std.text`, `std.data`, `std.io`, `std.fs`,
  `std.time`, `std.sys`, `std.concurrent`, `std.net`, `std.reflect`,
  `std.debug`, `std.test`, `std.bench`, `std.db`, `std.media` and `std.gui`
  foundations. Native lowers trait declarations, static dispatch, default
  methods, primitive protocol methods, generic functions/types, `Result` and
  throwing functions, collections/iterators, JSON, file I/O and the extended
  standard-library foundations.
- Bytecode format minor 6; examples 75 (73 runnable); feature conformance 28
  cases. Interpreter, bytecode VM, fused VM and native pass every runnable
  example and every feature case with exact output; the conformance inventory
  has no remaining native `N001` cases (v0.7.0).

Completed v0.7.0 (24 December 2026): full native-backend lowering and parity,
including generic monomorphization, class constructors, recursive payload
enums, traits, collections, iterators, capabilities, data/text/time/system/CLI
modules, regex, JSON, file streams and capability-driven I/O. The generated
conformance inventory and website documentation are synchronized with the
73/73 runnable-example and 28/28 feature results.

Next milestone: platform-backed `std.gui` windowing/rendering, SQL or driver
backends for `std.db`, async networking and scheduling, a collector for the
native runtime, Unicode-aware native case mapping, and cross-target native
execution in CI.
