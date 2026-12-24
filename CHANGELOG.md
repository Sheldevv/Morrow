# Changelog

## 0.7.0 — 24 December 2026

### Added

- **Full native-backend parity**: the native compiler now passes all 73
  runnable examples and all 28 feature-conformance cases with exact output.
  Interpreter, bytecode VM, fused VM and native pass the same official
  examples and feature tests. Newly lowered natively: throwing functions,
  `throws`/`?`/`catch` and `Result`; payload enums, recursive payload enums
  and exhaustive pattern matching; default and variadic parameters with
  spread; user generic functions, methods, classes, aliases, multiple/nested
  parameters, bounds and explicit or inferred type arguments; classes,
  constructors, `init` blocks and auto-parameter fields; user traits,
  static/default method dispatch and primitive protocol methods; `Map`, `Set`,
  `Queue`, `Stack`, `Deque`, `TextBuilder`, `Json`, regex and lazy `Iterator`
  adapters; `Char`/`Bytes`; file streams, paths and `std.io` input/formatting;
  `std.data`, `std.text`, `std.time`, `std.sys`, `std.cli`, `std.math`,
  `std.collections` namespace functions; and `main` capabilities (`Args`,
  `Env`, `System`, `Clock`, `Assets`).
- **Generic type system and traits**: user generic classes, generic aliases,
  multiple and nested type parameters, generic functions and methods with
  explicit or inferred type arguments, trait bounds, substitution and
  diagnostics; parsed user traits with required and default methods,
  `extend Target : Trait` implementations, supertraits, multiple bounds,
  predeclared protocol traits and conflict checks.
- **Protocol collections and iterators**: protocol-driven iteration for
  built-in and user iterable types, lazy adapters, `collect`/`toList`/`toSet`,
  Comparable-based sorting, hashing and equality paths for `Map`/`Set`, and
  generic bounded algorithms.
- **Standard-library modules**: `std.crypto`, expanded `std.io`/`std.fs`
  readers, writers and streams, `std.data`/`std.text` codecs and data helpers,
  `std.time`/`std.sys` durations, dates, environment and child processes,
  `std.concurrent` channels, mutexes, atomics and task queues, `std.net` TCP
  and UDP sockets, `std.reflect`, `std.debug`, `std.test`, `std.bench`,
  `std.db`, `std.media` and `std.gui` foundations.
- **Documentation and tooling**: expanded language, collection, text, data,
  filesystem, iterator, regex, time, system, CLI and standard-library
  references; language-server hover, completion and signature help; a complete
  four-backend conformance inventory with no remaining native `N001` cases.

### Changed

- Native `Map.remove` now returns `Option<V>` with the removed value, matching
  the interpreter and bytecode VM.
- Rebuilt v0.7.0 release assets and metadata: CLI, standalone MorrowVM runtime
  and editor packages are version `0.7.0`; regenerated website documentation
  data, stable docs snapshot and the WebAssembly playground module.

## 0.6.4 — 19 December 2026

### Fixed

- **Fresh default random seed**: `std.math` random helpers now start each
  program run from a fresh seed instead of a fixed default seed, so `random`,
  `randomRange`, `randomInt`, `randomBool`, `randomNormal` and
  `randomGaussian` give different values across runs. Explicit `seed(value)`
  still reproduces a sequence and keeps results equal in the interpreter,
  bytecode VM, standalone VM, `--fused` executables, native C backend and
  WebAssembly. Updated `docs/math.md`, language-server hover text,
  `IMPLEMENTATION_STATUS.md`, the CLI runtime tag, the website documentation
  data and the WebAssembly playground build. The CLI, VS Code extension and
  Zed extension are version `0.6.4`.

## 0.6.3 — 19 December 2026

### Added

- **`std.math` math, random numbers and noise**: `use std.math` (or
  qualified `std.math.*`) now provides predeclared constants `PI`, `TAU` and
  `E`; numeric helpers `abs`, `min`, `max`, `clamp`, `sqrt`, `cbrt`, `pow`,
  `exp`, `ln`, `log2`, `log10`, `sin`, `cos`, `tan`, `asin`, `acos`, `atan`,
  `atan2`, `sinh`, `cosh`, `tanh`, `floor`, `ceil`, `round`, `trunc`, `hypot`,
  `sign`, `lerp`, `inverseLerp`, `remap`, `smoothstep`, `degrees`, `radians`,
  `isNaN` and `isInfinite`; integer helpers `gcd`, `lcm`, `isPrime` and
  `factorial`; a deterministic SplitMix64 generator with `seed`, `random`,
  `randomRange`, `randomInt`, `randomBool`, `randomGaussian` and
  `randomNormal`; and deterministic noise with `noise`, `noise2`, `perlin`,
  `perlin2`, `fbm` and `fbm1`. Math and noise helpers are allowed in `pure`
  functions; generator helpers report `E010` there. User declarations shadow
  unqualified names while qualified forms always call the builtin. The
  interpreter, bytecode VM, standalone VM, `--fused` executables, native C
  backend and WebAssembly share the same algorithms and produce matching
  results for the same seed and coordinates. Added `docs/math.md`,
  `examples/math.morrow`, language-server hover docs, `crates/morrow-cli/tests/math.rs`
  end-to-end and parity tests, and `std.math` reference updates.
- Rebuilt v0.6.3 release assets: CLI and standalone MorrowVM runtimes for all
  five targets, VS Code and Zed extension packages (`0.6.3`), checksums,
  release metadata and regenerated website documentation data.

## 0.6.2 — 19 December 2026

### Fixed

- **Consistent assignment semantics across VM models**: fixed the VM-fused
  runtime panic `assignment target is not a place` for valid source assignments.
  The shared evaluator now initializes and updates top-level and module globals,
  assigns through struct and nested fields, list/array indexes, `Text` and `Int`
  map keys, `mut` parameters and `for mut` writebacks, and compound assignments;
  it resolves the target place before evaluating the right-hand side so index
  expressions run once and left-to-right. Project-loaded main files keep their
  top-level origin, so globals and mutable parameters write back correctly in
  `morrow.toml` projects. Invalid targets are rejected during checking instead
  of panicking at runtime: assigning through a `Json` field or index reports
  `T020`, and assigning to a captured closure variable reports `M020` (closure
  capture is read-only). Tests cover interpreter, temporary bytecode, standalone
  `.mbc`/`.mpk`, `--fused`, `--fused-vm` and the native supported subset; the
  FlappyBird VM-fused executable completes on Linux x86_64 and Windows x86_64
  under Wine.
- **VM-fused defaults, dotted global paths, shadowing and numeric narrowing**:
  fixed the remaining FlappyBird VM-fused failures. Uninitialized struct-typed
  globals and locals now construct field defaults (nested structs, aliases,
  distinct types, options, arrays, tuples, maps, lists and struct `init`
  blocks) instead of `Unit`. Uppercase-rooted dotted reads and writes such as
  `CONFIG.gravity` resolve the variable before module lookup, including plain
  and compound assignment. A current-program enum or struct name shadows a
  same-named project module (`GameState.Playing` vs `GameState.morrow`), a
  user function shadows a same-named free std builtin (`fn input()`), and
  qualified forms such as `std.io.input(...)` still call the builtin. A
  recorded `Number` to `Int` conversion truncates a float toward zero in calls,
  and therefore in FFI arguments such as raylib texture coordinates. Runtime
  assignment fallback diagnostics now include the target expression, root,
  declared type, function and source byte span. Regression tests cover these
  cases across the interpreter, temporary bytecode, standalone `.mbc`,
  `--fused`, `--fused-vm` and the existing native subset. The full FlappyBird
  loop was verified on Linux x86_64 and Windows x86_64 under Wine with embedded
  assets: start input, movement, pipe spawning and scoring, collision /
  game-over and restart, without the original assets directory and without a
  native compiler. The runtime cache schema is now v2, so an updated CLI
  re-downloads the rebuilt v0.6.2 runtime instead of reusing an earlier cached
  runtime under the same tag.
- **Native-library packages include their compiled Morrow helper module**:
  fixed VM-fused applications using the packaged `@morrow/raylib` MPK crashing
  with `panic: external function 'rectangle' cannot run in the Morrow
  interpreter yet`. The package builder now compiles pure Morrow source in a
  `native-library` project (`src/lib.morrow`) together with generated C-header
  binding declarations into `bytecode/lib.mbc`; native-only packages without
  Morrow source stay supported and keep the declaration fallback. Package
  metadata records the bytecode entry when present. The loader now selects and
  decodes real packaged bytecode, reports invalid bytecode and missing declared
  or library bytecode entries with the package name and entry path, and never
  replaces a missing or corrupt helper module with synthetic stubs. Directory
  dependencies and packages use the same source-plus-header combination, so
  real helpers and native external declarations share one runtime module.
  Regression tests cover interpreter, temporary bytecode, standalone bytecode,
  VM-fused execution, native-only packages and missing/invalid bytecode
  diagnostics. `dist/packages/raylib-0.1.0.mpk` was rebuilt with its compiled
  helpers, and a FlappyBird build using the packaged helper module completed
  rendering on Linux x86_64 under Xvfb.
- **Release separation for the VM-fused runtime fixes**: v0.6.1 release assets
  were built before the expanded VM-fused C FFI and Windows x64 trampoline fix,
  so a v0.6.1 CLI still downloaded the old runtimes. v0.6.2 is the release with
  the rebuilt runtimes, default runtime tag `v0.6.2`, updated extension and
  documentation versions, and the matching FFI/ABI implementation. It includes
  all changes listed for v0.6.2 below.

### Added

- **Distinct VM-fused build mode (`--fused-vm`)**: prebuilt target MorrowVM
  runtime plus embedded MPK payload, with no local C compiler.
- **Expanded C FFI**: manifest v2 target and struct layouts; C structs passed
  and returned by value, nested structs, fixed arrays, char arrays, typedef
  aliases such as `Texture2D = Texture`, struct pointers, opaque handles,
  field access, SysV x86_64, Windows x64 and AArch64 calling conventions, and
  explicit unsupported-construct errors.
- **Windows x86_64 VM-fused crash fix**: the Win64 FFI trampoline now uses the
  Windows x64 register/stack/sret convention instead of the old SysV register
  order.
- **Raylib FlappyBird example and relative asset paths**: added
  `examples/raylib-flappybird`; `--assets assets/` preserves relative names and
  the runtime resolves extracted assets after the executable is moved.
- **Tests and verification**: `fused_targets.rs` covers struct/pointer
  marshalling, ABI layout and alignment, unsupported constructs, Windows target
  assembly and asset paths; `examples/raylib-flappybird` was executed on Linux
  x86_64 under Xvfb and Windows x86_64 under Wine. macOS and AArch64 runtimes
  were assembled only; they were not executed in this environment.

## 0.6.1 — 18 December 2026

### Added

- **Distinct VM-fused build mode (`--fused-vm`)**: `morrow build --fused-vm
  [FILE]` implements the LÖVE-style model `prebuilt target MorrowVM executable
  + compiled MPK payload = standalone executable` as an additional mode, without
  changing native, bytecode or existing `--fused` behavior. Every target uses a
  prebuilt `morrowvm-*` runtime and embeds the application's MPK payload; the
  build never invokes `cc`, `gcc`, `clang`, MinGW, Xcode, a target sysroot or any
  other native application compiler. The build output states that it used a
  prebuilt MorrowVM runtime and an embedded MPK payload and that no native
  compiler was used.
- **Pure-Morrow and C-library applications in VM-fused mode**: pure-Morrow
  programs work exactly as before, with assets, program arguments and
  multi-file modules. Applications that import packaged C libraries now also
  build through `--fused-vm`: each dependency's matching
  `native/<platform>/` shared library (`.so`, `.dylib` or `.dll`) is embedded in
  the MPK as a reserved asset together with a JSON FFI manifest generated from
  the C headers. The target runtime extracts its libraries and assets into a
  private temporary directory, loads the libraries with the OS dynamic loader,
  resolves the exported symbols and calls them from the interpreter. The
  temporary directory is removed after the program exits.
- **Target-aware native library loading and expanded C FFI (structs, pointers
  and calling conventions)**: the MorrowVM runtime selects the packaged library
  bytes for its target and reads a version 2 FFI manifest that names the target
  and embeds resolved struct layouts (`size`, `align`, field offsets and field
  types). It supports C ABI integer widths and signedness, `float`/`double`,
  `_Bool`, `char`, `char*`/`const char*` strings, `char**` text lists, integer
  pointer arrays (`int*`/`int64_t*` and friends), `void*` opaque handles, C
  structs passed and returned by value, nested structs, fixed-size arrays and
  character arrays inside structs, typedef aliases such as `Texture2D =
  Texture`, pointers to structs (arrays/lists of structs, single structs, and
  opaque `Int` handles returned by C), and string/path returns. Struct field
  access works through imported C struct types and aliases, including nested
  fields. Layouts are computed per target from the C headers (for example
  Windows `long` is 32-bit while Unix `long` is 64-bit) with alignment and
  padding. Calling conventions implement x86_64 System V (INTEGER/SSE/MEMORY
  classification, aggregates in GPR/SSE registers, hidden `sret` pointer in
  `rdi`, 8-byte stack slots), Windows x64 (positional register slots, small
  1/2/4/8-byte aggregates by value, larger aggregates by pointer, hidden
  return pointer in `rcx`) and AArch64 (HFA in `v0`-`v3`, non-HFA up to 16 bytes
  in `x` registers, larger aggregates by reference, hidden return pointer in
  `x8`). Embedded asset paths passed to C functions are resolved to the
  extracted private copies. Unsupported constructs (unions, bitfields, complex
  numbers, unresolved struct layouts, function-pointer fields/callbacks,
  variadic parameters) report an explicit call-time error naming the function
  or argument instead of guessing. Strings, arrays and temporary copies are
  owned by the call scratch space and stay valid for the call; returned values
  are copied into Morrow values. Mutable array write-back and ownership
  transfer remain unsupported.
- **Windows x86_64 VM-fused runtime crash fix**: the previous Win64 runtime
  trampoline consumed incoming arguments using the SysV register order
  (`rdi`/`rsi`/`rdx`/`rcx`/`r8`/`r9`) instead of the Windows x64 convention
  (`rcx`/`rdx`/`r8`/`r9` plus stack arguments). On the first raylib FFI call it
  misread a pointer argument (the `flt` pointer) as a stack argument count,
  allocated an invalid stack region and crashed before raylib initialization
  output appeared. Pure-Morrow Windows fused executables did not call FFI and
  ran correctly. The new Windows x64 stub uses positional register slots,
  five/sixth stack arguments at `[rbp+48]`/`[rbp+56]`, small aggregates by value,
  larger aggregates by pointer, floating-point values in the matching
  positional XMM slot, and `sret` in `rcx`. The same fixture now produces
  matching Linux and Windows/Wine FFI output, and the raylib FlappyBird example
  runs on Windows under Wine.
- **Raylib FlappyBird integration example and asset paths**: added
  `examples/raylib-flappybird`, a playable game using raylib `Texture2D` values
  returned by `LoadTexture`, texture draws with `Rectangle`/`Vector2`/`Color`
  values, `GetFontDefault`/`MeasureTextEx`/`DrawTextEx` (`Font` structs),
  collision checks and embedded assets. `--fused-vm --assets assets/` now keeps
  the relative asset names (`assets/bird.png`, ...) in the MPK just like native
  builds, and the runtime resolves relative paths and trailing path suffixes
  against the private extraction directory. `morrow build --fused-vm --target
  linux-x86_64 --target windows-x86_64 --assets assets/` was run and verified
  end to end: the Linux x86_64 executable rendered the game under Xvfb/llvmpipe
  and the Windows x86_64 executable rendered the same game under Wine, both
  after being copied outside the source project; no compiler was invoked.
  `--test` runs a deterministic 420-frame autoplay session, saves a screenshot
  and prints a summary. The checker now resolves field access through imported C
  struct aliases even for inferred return values and nested fields (for example
  `let tex = rl.LoadTexture(...); tex.width` and `font.texture.width`).
- **Runtime compatibility marker**: v0.6.1 `morrowvm` binaries carry the
  `MORROW-VMFUSE-1\0` marker. `--fused-vm` verifies this marker as well as the
  v0.6.0 fused-host marker and rejects older runtimes with a clear message
  pointing to a v0.6.1 runtime. The MPK bytecode format is unchanged (1.1) and
  the existing `MORROW-FUSED-1\0\0` footer is reused.
- **CLI and target options**: `--fused-vm` supports one target, repeated
  `--target` values, `--target all` for the five published runtime targets, a
  default host runtime target, `--release`, `--asset`/`--assets`, `--offline`,
  `--no-download`, `--runtime-tag`, `-o`/`--output` and the existing runtime
  cache/checksum/download pipeline. `--cc` and `--emit-c` are rejected for this
  mode because it never compiles C. Existing `--fused`, native and bytecode
  modes keep their behavior, including C-library `--fused` using the native
  backend and reporting that it is not VM-fused.
- **Clear C-library failures**: a C-library dependency without a loadable shared
  library for the requested target fails during `--fused-vm` with the checked
  `native/<platform>/` paths and guidance to package a shared library or use a
  native build. It never falls back to native compilation. Unsupported C ABI
  signatures (for example unions, bitfields, callbacks/function pointers,
  variadic parameters, complex numbers or a struct whose layout cannot be
  resolved) are rejected when called with an explicit runtime error instead of
  guessed; structs by value and struct pointers are supported.
- **Tests and examples**: `crates/morrow-cli/tests/fused_targets.rs` now includes
  end-to-end tests for a real C shared library built and executed on the host
  through `--fused-vm`, asset extraction and cleanup, stack/register FFI
  arguments, structs by value in arguments and returns, nested structs and
  arrays, typedef aliases, struct-pointer arguments and returned handles,
  target-dependent ABI layout and padding (including Windows `long`), explicit
  unsupported-type errors, Windows target assembly/payload checks, a pure-Morrow
  five-target build with assets and release mode, a five-target C-library
  assembly test verifying each target's embedded library bytes, offline cache
  reuse, no-download and empty-cache errors, old-runtime rejection, static-only
  and missing-target shared-library errors, and compiler traps proving no
  compiler is invoked. `examples/c-library` now builds a shared library beside
  its static archive and documents VM-fused usage with its shared-library
  requirement. The release workflow smoke-tests the real prebuilt Linux x86_64
  `morrowvm` runtime with `--fused-vm`.

### Changed

- `examples/c-library/build.sh` also builds `libmorrowmath.so` (or `.dylib`) for
  the host platform so the example can be tried with `--fused-vm`; packaging and
  native builds keep working unchanged.
- VM-fused `--asset`/`--assets` collection preserves relative asset paths from
  the build directory (for example `assets/bird.png` for `--assets assets/`),
  matching native builds; the FFI asset-path resolver also accepts trailing
  suffixes when an older pack stores a shorter relative name.
- Documentation, specification, website data, editor versions and examples are
  updated to 0.6.1.

### Known limits

- C-library support in `--fused-vm` is ABI-based for scalar values, strings,
  lists, opaque handles, structs by value and struct pointers; unions,
  bitfields, complex numbers, function-pointer fields/callbacks, variadic
  parameters and unresolved layouts still need a native build and report a
  clear error at call time. Mutable array write-back and ownership transfer are
  not implemented. Returned C struct pointers and other pointer returns are
  exposed as opaque `Int` handles for passing back to C; there is no automatic
  pointer dereference into a new Morrow list.
- Unsupported C constructs are diagnosed when the function is called, not at
  `morrow check` time, because the C headers are loaded as opaque declarations.
- A C library needs a prebuilt shared library per target under
  `native/<platform>/`. Static archives alone cannot be loaded by MorrowVM.
  System libraries referenced by the packaged shared library (for example X11,
  GL or platform frameworks) must be available on the target machine.
- Execution verification for this v0.6.1 update covered Linux x86_64 (native,
  including raylib/FlappyBird under Xvfb/llvmpipe) and Windows x86_64 through
  Wine (including raylib/FlappyBird). macOS x86_64, macOS AArch64 and Linux
  AArch64 artifacts are assembled/structurally validated only; they were not
  executed here, and physical Windows hardware was not used. Release CI runners
  cover those platforms where available.

## 0.6.0 — 18 December 2026

### Added

- **Multi-target fused builds with prebuilt MorrowVM runtimes**:
  `morrow build --fused --target NAME` produces a pure-Morrow standalone
  executable from the compiled MPK bytecode image and the official prebuilt
  `morrowvm-*` runtime. Repeat `--target` or use `--target all` to build the
  five supported targets in one command: `linux-x86_64`, `linux-aarch64`,
  `macos-x86_64`, `macos-aarch64` and `windows-x86_64`. Targets are validated
  before the source is loaded or any network request is made; the MPK image is
  compiled once; each target reports success or failure and a failed target
  does not stop the others. Multi-target output goes to
  `dist/<target>/<app>[.exe]` by default, or `<output-root>/<target>/<app>[.exe]`
  with `-o DIR`; a single explicit target writes `-o FILE` when given and
  `dist/<target>/<app>[.exe]` otherwise. The app name comes from the manifest
  package name in a project, or the source stem otherwise. Pure-Morrow target
  fusion never invokes a C compiler.
- **Runtime acquisition and cache management**: new
  `crates/morrow-cli/src/runtime.rs` resolves runtimes through GitHub release
  metadata (`morrowvm-*` assets only), supports the release `SHA256SUMS` file,
  `release-metadata.json` checksums and per-asset `digest` metadata, and falls
  back to the release metadata asset when the GitHub API is unavailable. The
  default tag is `v<workspace version>`; `--runtime-tag TAG`,
  `MORROW_RUNTIME_TAG`, `MORROW_RELEASE_API_BASE`, `MORROW_RUNTIME_METADATA`,
  `MORROW_OFFLINE` and `MORROW_NO_DOWNLOAD` control lookup and mirrors.
  Archives and extracted trees are cached under
  `<cache>/runtimes/<tag>/<target>/<archive-sha>/` with an atomic
  `current.json` pointer, `.part` staging, `.staging-*` directories, SHA-256
  validation of cached executables and archives, and recovery when a pointer
  is missing. `--offline` uses only valid cached runtimes; `--no-download`
  refuses missing downloads. Corrupt downloads, checksum mismatches, missing
  assets and network failures produce actionable errors and leave no valid
  cache entry.
- **Safe runtime archive extraction**: tar.gz and ZIP extraction validates
  paths and rejects absolute paths, `..` traversal, symlinks, hard links,
  unsupported tar entry types, bad checksums/CRC values, oversized entries and
  excessive entry counts. The archive must contain the target's executable
  with the `MORROW-FUSE-IDLE` marker; older runtimes without fused-payload
  support are refused instead of producing a broken executable.
- **Fused runtime integrity and compatibility**: `morrowvm` now detects a
  trailing fused payload at startup, runs it with program arguments, and
  reports a corrupt footer, damaged payload or lost payload with exit code 1
  instead of printing VM usage. The existing `MORROW-FUSED-1\0\0` footer
  format is unchanged. `fuse_runtime_executable` validates the MPK decode
  before fusing, rejects already-fused runtimes and missing markers, rewrites
  the idle marker to `MORROW-FUSE-HOST`, and strips only a host-target runtime
  before appending; foreign runtimes are never stripped or executed. Host
  stripping after fusion still removes the payload safely (the program reports
  the loss), while stripping before fusion remains supported.
- **Explicit C-library target handling**: C-library applications keep the
  native standalone executable path. `--fused` without explicit targets keeps
  the legacy native fallback; with explicit runtime targets, each runtime
  target maps to the matching native target, selects that dependency's
  packaged library from `native/<platform>/` (for example
  `native/windows-x86_64-mingw/` or `native/macos-aarch64/`), and reports that
  the output is not VM-fused. Output uses the target layout
  `dist/<target>/<app>[.exe]`. If a target library is missing, the error names
  the checked `native/<platform>/` directories; the compiler never links host
  libraries into a foreign executable. Shared libraries are used as a link
  fallback when the static archive fails, and are copied beside the executable
  with the Linux SONAME alias. Missing cross compilers are reported by the
  native backend.
- **CLI and target discovery**: `morrow target list` now lists MorrowVM runtime
  targets and archives beside native targets; `morrow target show NAME`
  describes runtime targets; `morrow clean` reports the runtime cache path;
  help documents `--target all`, `--offline`, `--no-download` and
  `--runtime-tag`.
- **Tests and release tooling**: new `crates/morrow-cli/tests/fused_targets.rs`
  covers multi-target and all-five builds, output layout, runtime download and
  cache reuse, offline and no-download behavior, SHA-256SUMS and digest
  verification, corrupt archives, checksum mismatches, malicious archives,
  partial failures, unsupported targets, foreign-runtime non-execution, pure
  fusion without a C compiler, multi-file projects with assets, payload
  corruption, executable format headers, and native/C-library compatibility
  including per-target packaged library selection for directory and `.mpk`
  dependencies. New
  `crates/morrow-vm/tests/fused_runtime.rs` covers fused `morrowvm` execution,
  arguments, assets, multi-file modules, malformed/truncated payloads and
  stripping. The release workflow checks the fused-host marker and runs a real
  downloaded-runtime fusion smoke test on Linux x86_64. Documentation, website
  data, editor versions and examples are updated to 0.6.0.

### Changed

- Fused target lists are parsed and validated before source loading, checking
  or network access; mixed runtime/native target lists and unknown targets exit
  with usage code 2.
- Documentation now describes the pure-Morrow prebuilt-runtime path separately
  from the legacy host-compiler fusion and native C-library fallback. The
  C-library example README and stale multi-file/editor limitations are
  corrected.

### Known limits

- The official runtime target set is the five published `morrowvm-*` archives;
  Windows AArch64 and other platforms are not supported until added to the
  target registry and release pipeline.
- Runtime releases older than v0.6.0 lack the fused-host marker and are rejected
  by target fusion.
- Cross-building C-library applications needs packaged libraries for the
  target platform and a matching C compiler or cross compiler. Foreign target
  executables are format/payload checked but not executed in the test
  environment.

## 0.5.2 — 17 December 2026

### Added

- **Lambdas and trailing lambdas**: calls accept a trailing block as sugar for
  a zero-parameter closure argument, so `drawing { ... }` calls
  `drawing(|| { ... })`. The parser keeps control-flow headers (`if`, `while`,
  `for`, `match`) separate from trailing lambdas. The native direct backend now
  supports function-typed parameters, function values, closure parameters,
  nested closure calls and non-capturing closures; capturing closures still use
  `morrow run`, `--fused` or bytecode builds. The language server decodes
  Windows `file:///C:/...` URIs correctly, so project dependencies and C-library
  completion and hover load on Windows.

- **Language feature expansion**: `Number` is a first-class numeric type that
  keeps an `Int` or `Float` runtime representation and interoperates with
  `Int`/`Float`/`Double` in strict mode; narrowing requires `as Int` or
  `as Float`. `alias Name = Type` and `type Name = Type` declare transparent
  aliases with chains, cycle diagnostics (`T015`), built-in `String`, `Integer`,
  `Boolean` and `Double`, and a `Decimal` diagnostic (`T017`). `class`,
  `data class`, `type` records and `extend` share one product model with
  automatic constructor headers, custom `constructor` bodies, `init` blocks,
  implicit read-only `self` methods, `T034` definite-assignment checks and no
  inheritance. `@struct`, `@cstruct("CName")` and `extern c type Name = { ... }`
  mark the same product model with layout intent (`P0025`, `T016`) and
  value-copy rules. Concise map/record disambiguation after `type Name =` now
  uses known type names, never capitalization. Interpreter, bytecode VM, fused
  executables, WebAssembly, LSP builtins/symbols, VS Code and tree-sitter
  grammars, grammars/specs, examples and tests are updated. Limits: native
  direct builds refuse `Number` and product types with `N001`; FFI calls and
  emitted C layouts are not implemented; constructor delegation and custom
  conversion hooks/`override` are unresolved and not implemented. New guide
  [docs/types-and-classes.md](docs/types-and-classes.md), new example
  `examples/language-expansion.morrow`, and 10 CLI tests in
  `crates/morrow-cli/tests/language_expansion.rs`.
- **Configurable OOP organization, packages and glob imports**: `[language]
  oop_mode` selects `project`, `file` or `hybrid` (default `hybrid`). Project
  mode discovers exported declarations project-wide and supports logical
  `package` declarations; file mode requires explicit file imports and rejects
  `package` with `T014`; hybrid combines both. `use` and `import` share one
  resolver and support package imports, file imports, selected declarations
  (`import game.entities.Player`), namespace aliases (`import game.entities as
  entities`), brace groups (`import entities.{player, enemy}`), per-item group
  aliases, package contents and file globs (direct child `.morrow` files only,
  sorted, excluding the importing file). Visibility covers `pub`,
  `pub(package)` and private declarations with `T012`; ambiguous unqualified
  names report `T013`; cross-package import cycles report `M-1` and print the
  cycle while same-package and file-mode cycles remain legal. CLI `check`,
  `run`, `test` and `lsp` use the shared three-pass project loader; the LSP
  supports project-wide and package completion, visibility/cycle diagnostics,
  and go-to-definition into project files and package members. Native, bytecode
  and fused `morrow build` include multi-file project sources. There is no
  persistent build cache; each command re-reads project sources. New guide
  [docs/modules.md](docs/modules.md), updated `spec/12-modules.md`,
  `spec/01-syntax.md`, `spec/05-objects.md`, grammar, VS Code and tree-sitter
  syntax, examples and tests (9 CLI tests in `oop_packages.rs`, LSP tests).
- **Library imports with `use`**: `morrow check`, `morrow run`, `morrow test`
  and `morrow lsp` read `morrow.toml` and load direct dependencies from path
  directories, `.mpk` project and shared caches, or the registry (downloading
  and caching missing packages in `.morrow/packages`). `use raylib` exposes the
  library's public functions, types, enums, constants, variant paths and public
  `extend` methods without a prefix; `use raylib as rl` exposes them through
  `rl.InitWindow(...)`, `rl.Vector2 { ... }`, `rl.LIGHTGRAY` and similar paths
  only. The loader builds the module API from Morrow source, `.mh` headers or C
  header declarations (typedef structs/unions, enums, `#define` constants,
  function prototypes, parameters and attached comments) and keeps docs for
  hover and signature help. Limits: bytecode and fused builds reject C-library
  imports with an explicit message; transitive dependencies are not loaded, and
  external dependency definitions do not jump to source files (project files
  and package members do).
- **Library modules in native/bytecode builds and `morrow run` (18 December
  2026 update)**: native `morrow build` now includes packaged C headers, links
  packaged native libraries and wraps external C functions, so projects that
  `use` a C library such as `@morrow/raylib` build natively. Pure-Morrow
  library modules are embedded in bytecode and fused images; bytecode and fused
  builds reject C-library modules with an explicit message. `morrow run`
  builds a program that imports a C library to a temporary native binary and
  runs it; flags `--native`, `--bytecode`, `--release`, `--opt`, `--cc` and
  `--target` select the build. Registry responses up to 256 MB are accepted so
  large packages download.
- **Project-aware language server**: `morrow-lsp` loads `morrow.toml` at startup,
  watches its modified time and size, handles `workspace/didChangeWatchedFiles`,
  reloads dependencies, rechecks open documents and republishes diagnostics.
  Completion covers module prefixes and aliases (`rl.`, `rl.Key.`), receiver
  fields and public `extend` methods, and unprefixed names from `use NAME`;
  hover and signature help show library docs and parameter names from `.mh`
  and C headers. The VS Code extension watches `morrow.toml` and forwards
  `workspace/didChangeWatchedFiles`.
- **Editor doc-block highlighting**: the VS Code TextMate grammar highlights
  JSDoc-style tags, `{Type}` annotations, parameter names and bold text inside
  `/** ... */` doc comments. Zed colors the whole doc block as documentation;
  inner tag highlighting is not implemented there because the tree-sitter
  grammar emits the block as one token.
- **Official library updates**: `libraries/raylib/src/lib.morrow` now marks its
  `Vector2` and `Rectangle` extensions `pub`; the generated `headers/raylib.mh`,
  `docs/raylib.md`, README and `dist/packages/raylib-0.1.0.mpk` were regenerated.
  Documentation and website data cover `use` imports, dependency loading in the
  language server, editor changes and the remaining limits.
- New specification chapter **[27 — Configurable leniency](spec/27-leniency.md)**
  covering the design, five profiles, independent rule switches, scope and
  precedence, project `[syntax]` configuration, cast and dynamic `Json`
  conversions, `isolate` error boundaries, diagnostics, guarantees, execution
  model compatibility, guidance and implementation limits.
- Three runnable chapter 17 examples for leniency:
  `examples/spec17-24-leniency.morrow` (profiles and conversions),
  `examples/spec17-25-dynamic.morrow` (dynamic JSON values) and
  `examples/spec17-26-isolation.morrow` (`isolate`, retries, `catch`), with
  expected outputs and manifest entries. Chapter 17 now has 26 runnable
  programs and 57 examples in total.
- Every section of the code examples chapter (`spec/17-examples.md`) now has a
  complete runnable program in `examples/spec17-01-hello.morrow` through
  `examples/spec17-23-application.morrow`. All 23 files are in
  `examples/manifest.tsv` with expected output and checked by
  `tools/check_examples.py`. Each section keeps its topic with today's language
  and clearly labels still-unimplemented designs (traits, user generics,
  `@derive`, `Box`, `Set`, `Deque`, `comptime`, FFI, structured concurrency,
  parallelism, plugin ABI, allocators, volatile I/O and GUI/game backends).
- Small built-in methods used by the examples: `Text.lines()`,
  `Text.bytes()`, `Float.sqrt()`, `Float.abs()`, `List.first()`,
  `List.last()` and `List.retain(predicate)`.
- **Native C FFI string arrays (18 December 2026 update)**: C headers now map
  `char **` and `const char **` to `List<Text>` instead of a single `Text`.
  Native wrappers convert Morrow string lists to temporary `char **` arrays
  for calls and release those buffers after the call. Native returns and
  struct fields keep the original C pointer, copy strings into Morrow values
  and pass the original pointer back to cleanup functions such as
  `UnloadDirectoryFiles`, `UnloadDroppedFiles` and `UnloadTextLines`. Counts
  come from struct count fields or `int *` output parameters. This fixes
  `FilePathList` and `TextJoin` marshalling in Raylib; new tests cover single
  strings, list arguments, array returns, struct conversion, empty arrays and
  ownership cleanup.
- **Native support for Flappy Bird-style programs (18 December 2026 update)**:
  the parser, checker, LSP and native direct backend now support top-level
  `var` globals (including typed globals without initializer), `++`/`--`,
  one-line `if`/`else` bodies, `defer expr`, optional chaining `?.`, local
  enum paths such as `.Start` and `GameState.Playing`, `match` on unit enums,
  struct default fields, `List` methods `.add`, `.clear`, `.len` and `.remove`,
  and `for mut` loops over lists with removal of the current item. Slight
  leniency now allows `Number`, `Int` and `Float` conversions and `Option`
  wrapping/unwrapping. Native builds include project source modules, convert
  C calls and struct helpers such as `rectangle(...)` and `vector2(...)`, and
  emit runtime helpers for optional values, lists, enums and globals. Project
  API discovery also includes declarations from files without a `package`.
  Native and interpreter leniency conversion paths are updated; all workspace
  tests pass.

- **Multi-file builds and editor main handling (18 December 2026 update)**:
  native, bytecode and fused `morrow build` now include all project source
  files and packages instead of rejecting multi-file projects. The language
  server requires `fn main()` only for `src/main.morrow` (or the library entry)
  and checks other project files as modules, so `T001` no longer appears on
  every file in `src`. Documentation and tests are updated.

- **Embedded native assets and standalone C-library builds (18 December 2026
  update)**: `morrow build --asset` and `--assets` now work for native builds.
  Native executables embed the asset bytes, extract them to a private temporary
  folder at startup, preserve their relative paths such as `assets/bird.png`,
  change into that folder so raylib and other file APIs find the files, and
  clean up on exit. The executable no longer needs the asset folder beside it.
  For a program that imports a C library, `morrow build --fused` now builds a
  standalone native executable with embedded assets instead of refusing.
  Bytecode images still reject C-library programs. Tests cover native asset
  generation and the release workflow is updated.

- A separate beginner **Learn** area on the website (`#/learn`, `learn/*.md`)
  with nine short lessons that start from zero programming knowledge. Learn has
  its own sidebar, search and version selector. Docs remains the deeper
  reference area and no longer mixes in Learn pages.


## 0.5.1 — 16 December 2026

The input/output and editor release. Morrow gains a full `std.io` with
Python-style `input`, configurable leniency profiles, official package
namespace shorthand, release artifacts for the VS Code and Zed extensions, and
the first three official library packages.

### Added

- **`std.io` standard input and output**: Python-style
  `let name: Text = input("What's your name? ")` reads a line after writing and
  flushing the prompt, stripping `\n`/`\r\n` and panicking at end of input.
  `readLine() -> Text?`, `readAll() -> Text`, `write`, `print`, `println`,
  `writeln`, `writeLine`, `eprint`, `eprintln` and `flush` are predeclared and also available
  as `std.io.<name>`. The `Stdin`, `Stdout` and `Stderr` capabilities provide
  explicit stream methods. Input and output are rejected in `pure` functions.
- Standard input works in `morrow run`, bytecode VM images, fused executables
  and the WebAssembly playground (which now has a standard-input box). Prompts
  are flushed before reads for interactive CLI use. The native C backend refuses
  `std.io` input and formatted output with `N001`.
- New `io` example and [docs/io.md](docs/io.md); fixed the `docs/leniency.md`
  example to declare its `Point` type.
- **Configurable leniency profiles** (`strict`, `slight`, `lenient`, `dynamic`,
  `fault-tolerant`) integrated with Morrow's existing `@` attribute system.
  Leniency attributes work on files (`@file:leniency("slight")`), functions,
  `type`/`enum` declarations, `extend` blocks and methods, block scopes
  (`@leniency("dynamic") { ... }`), constants and individual statements, with
  lexical inheritance and restoration and `project < file < declaration < block
  < statement` precedence. The built-in default remains `strict`.
- Project configuration in `morrow.toml`:
  `[syntax] leniency = "..."` and `[syntax.rules]` with independent
  `implicit_casts`, `dynamic_values` and `recoverable_errors` switches. Unknown
  settings and profiles are rejected at manifest load. See
  [`docs/leniency.md`](docs/leniency.md), [02 §2.10](spec/02-types.md#210-leniency-profiles-and-conversions)
  and the `leniency` example.
- Documented conversion rules: `slight` adds `Int -> Float` widening and mixed
  `Int`/`Float` arithmetic; `lenient` adds `Char -> Text` and `T -> Option<T>`;
  `dynamic` adds runtime-checked `Json` conversions (`T -> Json` and supported
  static targets, failing loudly on a runtime mismatch); `fault-tolerant` adds
  `isolate` error boundaries. Two-integer `/` always remains integer division,
  even when its result is later widened to `Float`; narrowing stays explicit.
- `isolate(|| expr)` error-isolation boundary, available whenever effective
  `recoverable_errors = "isolated"` (independently of profile, or through
  `fault-tolerant`). It returns `Result<T, ErrorSet>`, catches only declared
  recoverable errors and never catches panics or fabricates success.
- Conversions are carried through the checker, interpreter, bytecode images,
  VM, fused executables, WebAssembly and tests. The native direct C backend
  refuses programs that request non-strict leniency with `N001` and writes no
  executable.
- **Official package namespace shorthand**: unqualified names resolve
  centrally to `@morrow/<name>` or `@morrowlang/<name>` when that official
  package exists, with deterministic ambiguity errors when both exist and a
  legacy fallback only when neither does. Explicit qualified names never fall
  back or get rewritten. Shorthand works across `add`, `install`, `remove`,
  `update`, `search`, `pkg info`, `pkg download` and `pkg tree`; `morrow add`
  writes canonical manifest keys and `morrow.lock` always stores canonical
  identities. Cache and registry names use safe percent-encoded stems, and
  HTTP registry routing keeps percent-encoded qualified names as one segment.
- End-to-end leniency tests (`crates/morrow-cli/tests/leniency.rs`, covering
  every profile, attribute target, precedence rule, config rule, dynamic
  failure, panic propagation, VM/fused parity and native refusal) and package
  shorthand tests (`crates/morrow-cli/tests/namespace_shorthand.rs`, plus a
  qualified-package HTTP registry test).
- **Editor packages in releases**: the release workflow now packages the VS
  Code extension as `morrow-vscode-<version>.vsix` and the Zed extension as
  `morrow-zed-<version>.tar.gz` with its manifest JSON, using the official
  `zed-extension` packaging CLI. Both are published with the platform archives,
  `SHA256SUMS` and `release-metadata.json`; the website downloads page lists
  them. Both extensions are versioned `0.5.1`, and the Zed extension pins the
  grammar to a full pushed commit SHA.
- **Official library packages**: [`libraries/`](libraries/README.md) contains
  `morrow-gfx` (`@morrow/gfx`), `morrow-gui` (`@morrow/gui`) and `raylib`
  (`@morrow/raylib`). Packages are `library` for the two pure-Morrow libraries
  and `native-library` for raylib 6.2 (real headers and native libraries for
  Linux, macOS and Windows plus a planned Morrow header). Ready-to-upload `.mpk`
  files are in `dist/packages/`. The compiler still cannot import packages or
  call C; the guides state these limits.

### Fixed

- Package manifest names are validated with the canonical package identity
  rules, and `[syntax]` is validated when a manifest is parsed.
- Release metadata accepts the new IDE artifacts and checks that their
  version matches the release version.

## 0.5.0 — 16 December 2026

The ecosystem release. Morrow gains a network registry with accounts and
signatures, declarative toolchains, a unified website, standalone VM and LSP
binaries, and multi-platform CI/CD with automated GitHub Releases.

### Added

- **Registry server** (`morrow-registry` crate, `morrow registry serve`):
  file-backed storage and a threaded HTTP/1.1 API under `/api/v1` for accounts,
  tokens, organizations, publishing, search, downloads, owners, yanking and
  reports. It also serves the static website on the same address.
- **Registry client and CLI**: `morrow pkg` commands for `search`, `info`,
  `install`, `add`, `remove`, `update`, `tree`, `download`, `publish`, `verify`,
  `keygen`, `sign`, `yank`, `owners`, `report`, `register`, `login`, `logout`,
  `whoami` and `token create|revoke`. Top-level aliases `add`, `remove`,
  `install`, `update`, `publish` and `search` use the same code.
- **Remote dependencies**: HTTP(S) registries with saved logins, tokens and a
  default registry in `<morrow home>/config.toml`; git dependencies with
  `rev`, `tag` or `branch` pinned to a commit in `morrow.lock`; local registry
  directories remain supported. A shared package cache and `--offline` install
  reuse cached archives and git clones.
- **Semantic versioning**: `morrow-package` now has `Version` and `VersionReq`
  with bare caret requirements, `^`, `~`, `=`, `>=`, `<=`, `>`, `<`, `*`,
  comma-separated comparators and pre-release rules. `package.version` is
  validated on load.
- **Ed25519 package signatures**: `morrow pkg keygen`, `sign` and `verify`
  with detached `morrow-signature-v1` JSON files (`<file>.sig.json` when
  downloaded from a registry). Signatures cover format, name, version and
  archive SHA-256. The registry verifies and returns them in
  `X-Morrow-Public-Key` / `X-Morrow-Signature` headers.
- **Package metadata**: `authors`, `keywords`, `categories`, `homepage`,
  `repository`, `documentation` and `private`, shown by search, `pkg info` and
  the website. Package detail exposes README, rendered API docs, `.mh` headers,
  archive entries and parsed `toolchain.toml`.
- **Declarative toolchains** (`morrow toolchain` and `toolchain.toml`):
  `morrow`, `native`, `script` and `hybrid` implementation kinds; compiler, VM,
  linker, assembler and SDK components; host and target lists; permissions
  checked against a project `[toolchain] grant`; project pinning with
  `morrow toolchain use`; install from a directory, `.mpk` or registry name;
  discovery from project, user, environment and system stores. Running a
  component sets `MORROW_TOOLCHAIN_ACTIVE` so nested `morrow` calls do not
  recurse. `morrow build --toolchain` and `morrow run` select compilers and VMs.
- **Unified static website** (`website/`): home, searchable documentation with
  Stable/Development channels, generated API reference, package discovery and
  detail pages (including toolchain details), account and dashboard pages,
  downloads read live from the GitHub Releases API, and community pages.
  `tools/build_website.py` generates docs, version channels, API data and
  playground examples.
- **Online playground and WebAssembly compiler** (`crates/morrow-wasm`,
  `website/#/playground`): the parser, checker, interpreter, bytecode VM and
  native C generator compile to a self-contained WebAssembly module with a
  virtual in-memory `Fs` for the browser sandbox. A Web Worker runs programs
  off the main thread; users choose the bytecode VM (default), the interpreter
  or native C output. The page embeds Monaco Editor with a custom Morrow
  language definition, lets users edit and run any example (or `@test` file),
  and shows program output, generated C, test results and rendered compile
  errors. Docs and package code fences labeled `morrow` get syntax
  highlighting. `tools/build_wasm.py` rebuilds `website/wasm/morrow.wasm`;
  `hosting/test/wasm.test.mjs` runs all manifest examples through both the
  interpreter and the VM against it, and `tests/browser/playground.spec.js`
  covers the real page in Playwright.
- **Hosted website and registry** (`hosting/`, `site-manifest.json`): a FreeBuff
  Sites Worker serves the static site and the same `/api/v1` registry API with
  D1 metadata and R2 archive storage. Live at
  <https://morrow-mp0kh0.freebuff.site> (preview:
  <https://morrow-mp0kh0-preview.freebuff.site>). Node tests cover the `.mpk`
  reader, TOML, semver, signatures and the full HTTP API.
- **Standalone binaries**: `morrowvm` (VM runner for `.mbc` images) and
  `morrow-lsp` (language server) in addition to `morrow`.
- **CI and releases**: `.github/workflows/ci.yml` (format, build, full Rust
  tests, specification, examples, website data check, WebAssembly build check,
  Node and WASM tests, Playwright browser tests, hosted Worker tests,
  Linux/macOS/Windows builds and smoke tests) and `release.yml` (release
  validation, native builds for Linux x86_64/aarch64, macOS x86_64/aarch64 and
  Windows x86_64, smoke tests, archives, `SHA256SUMS`, `release-metadata.json`
  and GitHub Release publishing). A push to `main` with a new version or a
  `v*` tag starts a release. Scripts: `tools/check_release.py`,
  `tools/build_release_metadata.py`.
- **Integration tests** (`crates/morrow-cli/tests/ecosystem_v05.rs`): a real
  registry server flow with accounts, publishing, immutability, search,
  download, signatures, installs, offline installs, owners, yanking and
  registry toolchain install; git dependency pinning and offline git install;
  toolchain selection, permission refusal, script and Morrow components and
  packaging.
- **Documentation**: new guides for installation, packages, registry API,
  toolchains, plugins, the website, CI/CD and contributing, plus the v0.5
  changelog section.

### Changed

- Workspace version is `0.5.0`.
- `morrow.toml` validation now enforces semantic versions and accepts
  `private`, author/keyword/category/link metadata and git `rev`/`tag`/`branch`.
- `morrow.lock` entries carry the archive `sha256`, source, optional `commit`
  and optional `dev = "true"`.
- Registry dependencies are represented as `registry+URL`, git as `git+URL`
  and path as `path+...`. Path dependencies are packaged live on install.
- `morrow pkg download` writes the signature file next to the archive when the
  registry attached one, and verifies the download checksum and signature.
- `morrow new --toolchain` creates a declarative `toolchain.toml` project
  instead of a `plugin.toml` template. Plugins remain available through
  `morrow plugin`.
- `morrow toolchain use` edits `[toolchain] use` in `morrow.toml`; plugin grants
  stay in `[plugins] grant`.

### Security

- Passwords use PBKDF2-HMAC-SHA256 with per-account salts; tokens are stored as
  SHA-256 hashes and can be revoked.
- Published versions are immutable; publishing requires authentication and
  re-validates the archive, manifest and optional signature.
- Archive extraction rejects absolute and parent paths; packages and toolchains
  never execute during install.
- Toolchain components run only when they declare `execute` and every declared
  permission is granted by the project. This is CLI policy, not an OS sandbox.

### Not included in 0.5.0

- The hosted registry is a FreeBuff Sites free-tier deployment with D1 and R2
  storage. It has no email delivery, malware scanning, per-day analytics or
  custom domain. `morrow registry serve` remains the self-hosted reference
  server.
- The playground generates native C on the core, but it cannot compile or run
  a native executable in the browser; it reports native `N001`/`N002`
  diagnostics. It keeps the in-memory `Fs`, empty `Args`, one embedded asset
  and fixed clock limits, and runs in one Web Worker under the shared step
  limit.
- Dependency installation resolves the root manifest's dependencies; transitive
  dependencies are recorded and shown but not installed automatically.
- The compiler still cannot import compiled `.mpk` libraries or `.mh` headers.
- Language gaps remain: user generics and traits are checked and refused,
  FFI/`extern` is rejected, source modules, concurrency and `fmt`/`lint`/`repl`
  are not implemented.


## 0.4.0 — 14 December 2026

The ecosystem release. Morrow gains a real package format, local dependency
management, generated API headers and a bounded plugin mechanism.

### Added

- **`.mpk` package format 1.0** (`MORROWPK`): 160-byte header, TOML manifest,
  offset-indexed entries, SHA-256 for manifest/index/package/entries, per-entry
  DEFLATE with already-compressed extensions left stored, content deduplication,
  deterministic output and lazy entry reads. It is a custom container, not a ZIP.
- **`morrow-package` crate** with `PackageManifest`, `PackageBuilder`,
  `PackageReader`, `DependencyView`, generated `ApiHeader`, JSDoc/`@doc`
  extraction and `D001` documentation validation.
- **Project kinds**: `application`, `library`, `native-library` and `toolchain`.
  Library checking uses the same checker without requiring `main`; packages carry
  `bytecode/lib.mbc`, generated headers and docs.
- **Package CLI**: `morrow package`, `morrow inspect --list|--verify`,
  `morrow add [--dev] --path`, `morrow remove`, `morrow install` (lockfile and
  local cache), `morrow publish` and `morrow search` against a local registry.
- **Hybrid dependencies**: each dependency may be a nested `.mpk` or an extracted
  directory; both expose the same logical manifest and entries. Registry
  lockfile entries are honoured and hash-checked on later installs.
- **Package VM execution**: `morrow vm app.mpk` verifies the archive and runs
  its `bytecode/main.mbc` through the normal VM.
- **External-command plugins**: `plugin.toml`, API version 1, discovery from
  project/user/home plugin directories, explicit permission grants, no execution
  during install, help integration and `morrow plugin list|install|remove|info`.
- **Documentation headers**: public extension methods are emitted as
  `Type.method`; JSDoc tags `@param`, `@returns`, `@throws`,
  `@example`, `@deprecated`, `@since`, `@see`, `@type`, `@author`, `@internal`;
  attribute-style `@doc`/`@param`/`@returns`; JSON `.mh` output; Markdown render;
  `morrow doc --from-header`.
- New tests: package round-trip/corruption/lazy/dedup/nested-extracted, header
  generation and doc validation, plugin API/permissions/install safety, and CLI
  package, dependency, lockfile, registry and plugin flows.
- **Example projects and guides**: `examples/morrow-library` is a documented
  Morrow library that packages with a header and rendered docs;
  `examples/c-library` is a C library with a real C test and a build script that
  packages as a `native-library`. `examples/README.md` indexes every example,
  and `docs/` holds getting-started, CLI, library and troubleshooting guides.
  `tools/check_spec.py` now also checks links in `docs/` and the example
  READMEs.
- **Language server `morrow lsp`** (`morrow-lsp` crate): diagnostics,
  completion, hover, signature help, go-to-definition, document symbols, inlay
  hints and semantic tokens over stdio JSON-RPC. It uses the same lexer, parser
  and checker as `morrow check` and checks one file at a time.
- **Editor extensions**: `editors/vscode` is a dependency-free extension with a
  TextMate grammar, language configuration, snippets, an LSP client, a run
  button, commands, shortcuts and tasks. `editors/zed` is an extension with a
  tree-sitter grammar that parses every example, highlighting, brackets,
  indentation, outline and runnable queries, language tasks and the language
  server. `docs/editors.md` documents both.

### Changed

- Fused builds strip the host's debug information before appending the payload,
  so a program built by a debug `morrow` is about 7 MiB instead of 50 MiB (about
  3 MiB from a release compiler), and the build message reports the total size.
  A stripped or packed fused program
  now reports that its payload is missing and exits 1; it no longer prints the
  compiler help. The fused-host marker is documented in `spec/25` X-11 and X-14.
- Workspace version is 0.4.0. New projects declare `kind = "application"`.
- `morrow doc` now renders Markdown with documentation, or a JSON header with
  `--json`/`--from-header`; it no longer only lists names.
- `spec/15` no longer bans plugins; bounded external-command plugins are
  normative in `spec/26`. The compiler, formatter and language remain closed.
- `spec/12` permits git dependencies for development with an exact commit; the
  current client records but does not fetch them.

### Not implemented

- Hosted registry, network fetch, accounts, ownership, yanking.
- Package signatures, provenance and transparency logs.
- Compiler import of `.mh` headers; DAP and REPL. The LSP covers one file.
- C FFI and native-library binding generation; packaged C libraries are
  distribution artifacts only.
- Package build scripts and OS sandboxing for plugins.

## 0.3.0 — 14 December 2026

The execution-model release. One front end now feeds four ways to run and
distribute a program: the interpreter, a native compiler, a versioned bytecode
VM, and a fused VM-plus-image executable.

### Added

- **Bytecode image format 1.0** (`MBC1`). Magic, major/minor version, flags,
  FNV-1a checksum and length header around a checked program, its expression
  type table and embedded assets. The loader validates magic, version, size,
  checksum, duplicate names and asset paths; a corrupt image is a clean error.
- **Morrow VM** (`morrow vm IMAGE [ARGS...]`) and the `morrow-vm` crate. It
  executes every runnable example with the same output as the interpreter.
- **Native compiler** (`morrow build FILE`) in the new `morrow-native` crate.
  It emits C11 and drives the system C compiler, producing a standalone
  executable with no Morrow runtime. The direct tier covers `Int`, `Float`,
  `Bool`, `Text`, functions, literal constants, bindings, assignment, checked
  arithmetic, comparison, `if`, `while`, `loop`, range `for`, `break`,
  `continue`, `return`, `print`, `eprintln`, `panic`, `assert` and
  interpolation. Other constructs are refused with `N001`.
- **Optimisation levels** `-O0`, `-O1`, `-O2`, `-O3`, `-Os`, `-Oz`, plus
  `--release` (`-O2` unless a level is given), `--cc PATH` and `--emit-c PATH`.
- **Target table and cross-compilation plumbing**: `x86_64`/`aarch64` Linux
  (glibc and musl), Windows (MinGW-w64), macOS, `riscv64` Linux, and `host`;
  `morrow target list` and `morrow target show NAME`.
- **Fused executables** (`morrow build --fused`): the VM host with the image and
  assets appended behind a checksummed footer. The output runs without Morrow
  installed and passes its own arguments to the program.
- **Embedded assets** and the read-only `Assets` capability (`exists`,
  `readText`, `entries`), available to the interpreter, the VM and fused
  executables through `--asset FILE` and `--assets DIR`.
- `examples/models.morrow` (shared-core conformance program) and
  `examples/assets.morrow`, with expected output for the former.
- `spec/25-execution-models.md`, covering container layout, version policy,
  native targets, fused layout, conformance and limits.
- Differential tests: every runnable manifest program under the VM; all four
  models on `models.morrow`; native `hello`, `fizzbuzz`, `functions` and
  `models`; arguments in the interpreter, VM and fused executables; fused
  assets; checksum rejection; optimisation levels and target reporting.

### Changed

- `morrow run FILE ARGS...` passes trailing arguments to the program without
  requiring `--`. `--` is still accepted.
- The workspace version is 0.3.0.
- The image format uses `serde` and `bincode` (the only external crates); the
  payload is fixed-width little-endian. Encoding is deterministic.
- `IMPLEMENTATION_STATUS.md`, `ARCHITECTURE.md` and the README describe the four
  models and remove the old "no native backend" claim.

### Fixed

- Interpolation spans inside a text literal were based at the literal's start,
  so a parent and its first child shared a type-table key and the child could
  lose its recorded type. Inline expressions now carry their true source offset.
- The native float-to-text routine now matches the interpreter: shortest
  round-trip digits, no exponent notation, and `.0` on whole values.
- A bytecode or fused build cannot be produced from a program with errors, and
  a native build writes no executable when it refuses a construct.
- The checker no longer records an `Int` literal as `Float` in a `Float`
  context. The interpreter kept the runtime `Int`, so `let x: Float = 1` and
  `2.0 + 1` could pass checking and then panic or format differently under the
  native backend. These are now `T030` errors in every model.
- The native backend puts a range `for` index and its bounds in the loop's own
  scope, so an outer binding with the same name is visible after the loop.
- Native text literals keep embedded NUL bytes: generated code passes an
  explicit byte length instead of using `strlen`.
- A fused executable whose payload fails its checksum now reports that it is
  corrupt and exits 1, instead of falling through to the compiler's help.
- Bytecode images are deterministic because the expression type table is sorted,
  and validation rejects a type-table offset past the source instead of using a
  size heuristic.


## Unreleased

### Added

- Concise array and map type syntax. `T[]` means `List<T>`, `T[N]` means the
  fixed array `[T; N]`, and suffixes chain so `Int[]?` and `Int?[]` stay
  distinct. `{K: V}` means `Map<K, V>`, including in aliases such as
  `type Index = {Text: Int[]}`. Generic spellings and one-field lowerCamel
  record declarations keep their existing meaning.
- `examples/types.morrow` and its expected output.

## 0.2.0 — 13 December 2026

Consistency, correctness and implementation pass. The language behaviour, the
normative grammar, the examples and the documentation now describe one model.

### Changed (breaking)

- A call to `fn f(...) -> T throws E` has type `T`. Failure is a typed signal
  checked against the caller's error set; `?` passes a throwing call's value
  through. `Result<T, E>` is now an explicit value type only. Function types
  `fn(...) -> T throws E` carry their error set, with subset widening for
  function values. See `DECISIONS.md` D2 and D25.
- Object literals support field shorthand `{ name, age }`; quoted keys still
  always need `: value`. Inline record types in signatures are rejected.
- `for mut item in list` is implemented for `List` and fixed arrays and writes
  each element back. Read-only iteration still binds copies.
- JSON duplicate object keys are rejected instead of resolved by last-wins.
- The workspace version is now 0.2.0.

### Added

- `examples/iteration.morrow`, `examples/data.morrow` and promoted versions of
  the enum, error, pattern and temperature programs.
- `examples/manifest.tsv` and `tools/check_examples.py`: every current example
  runs and is compared with `examples/expected/*.out`; `--historical`
  type-checks the v0.1 programs.
- Regression tests for the throwing model, throwing function values, `defer` on
  failure, object shorthand, mutable iteration, eager collection calls, JSON
  duplicate keys and Map lookup.

### Fixed

- The checker and interpreter agree that a throwing call returns its plain
  value; `?` no longer type-errors on such a call.
- `.Ok` and `.Err` construction keeps the `Result` type at run time.
- A local function value can be called; the checker no longer says "unknown
  function".
- Function values keep their error set in the type, and a narrower set fits a
  wider function type.
- `?` on a failed `Result` raises its `Err` payload, not the `Result` wrapper;
  `?` on an expression that can neither fail nor produce a `Result` is rejected.
- Unsupported `trait`, conformance, `extern`, `static` and top-level `region`
  declarations are errors, not warnings, so they cannot exit successfully.
- Duplicate literal keys in `map { ... }` are rejected, and a positional
  argument cannot follow a named one.
- The formal grammar has no duplicate `visibility`, no undefined `place`, and
  matches the parser for shorthand, `for mut`, labelled loops, `if`/`else if`,
  map keys, single-index places, pipelines, `catch`, patterns, extern
  declarations and operator precedence.
- Documentation no longer claims inline record types, `is`, `while let`, lazy
  iterators or `.collect()` are part of v0.2.

### Removed

- `examples/proposed/`: supported sketches moved into `examples/`; the rest are
  design text in `SYNTAX-REDESIGN.md`.

## Unreleased — redesign implemented (revision 3)

### Added

- List, object and map literals; record conversion with exact field sets;
  dot and fixed-key access; Map index returns `Option`.
- First-class `Json`: `parse`, `stringify`, `encode`, `decode<T>`, `Json.Null`,
  typed accessors, `Option<Json>` indexing, lexeme-preserving numbers.
- `view T` read views and `T?` nullable types.
- `0..n` and `0..=n` ranges.
- The `|>` pipeline with bare references, calls, method references and the
  leading-dot receiver form.
- `catch` handles both a thrown error and an `Err` result; the binding is
  optional.
- New examples for objects, maps, nested data, JSON, typed decoding, nullable
  values, generics, closures, pipelines, ranges and files. The v0.1 programs
  are kept in `examples/v0.1/`.
- `MIGRATION.md`.

### Changed (breaking)

- An object literal is always a record; `map { ... }` is the only map literal.
- `&T` is legacy; `view T` is the documented spelling.
- `..<` is legacy; `..` is the exclusive range.
- Map and JSON indexing return `Option`.
- `Option.None` record fields are omitted by the JSON encoder; see
  `DECISIONS.md` D18.
- `shape` is removed from v1.
- Iteration binds immutable copies; mutation needs a place.

### Fixed

- Pipeline precedence: `catch` is now looser than `|>`, and `??` is
  right-associative.
- `?` no longer panics on a value from a `throws` call.
- Nested generic types such as `List<List<Int>>` parse.
- A record value keeps working after conversion to a declared type when
  indexed with a fixed key.

## Unreleased — design proposal

No compiler change. Documents only.

### Revision 2 — correction pass

- Object literals are always records, so quoted and unquoted keys no longer
  change the type. Maps use the explicit `map { ... }` literal.
- `type` stays nominal. Anonymous object shapes are structural and convert to a
  declared type only when the field sets match exactly.
- JSON object lookup returns `Option`, so a missing key and an explicit null
  stay different. Typed accessors and a strict `require` were added.
- JSON numbers keep their exact lexeme instead of becoming `Float`.
- `Option` encodes as null by default; omission is opt-in per field.
- The grammar delta is complete, with no undefined production. Pipeline and
  eager-collection semantics are defined.
- `examples/` is back to the runnable v0.1 programs. The proposed programs live
  in `examples/proposed/` and are labelled as proposals.
- The test count in `IMPLEMENTATION_STATUS.md` now matches a real run: 58
  passed, 0 failed.

### Added

- `SYNTAX-REDESIGN.md`: three syntax directions, an evaluation, a recommended
  direction, a JSON-inspired data model, updated EBNF, implementation impact
  and a migration plan.
- `examples/data.morrow` and `examples/json.morrow`: nested records, arrays and
  a `Json` round trip in the proposed syntax.

### Changed

- `examples/` is rewritten in the proposed syntax. The v0.1 programs are kept in
  `examples/v0.1/`.

## 0.1.0 — 2026-12-13

First working reference toolchain.

### Added

- Rust workspace with `morrow-diagnostics`, `morrow-syntax`, `morrow-semantics`,
  `morrow-interpreter` and `morrow-cli`.
- Lexer with spans, all keywords, numeric suffixes, text interpolation, raw and
  byte strings, nested comments and newlines.
- Recursive-descent parser for functions, types, enums, `extend`, `const`,
  `use`, attributes and the full expression/statement core.
- Type checker with nominal types, structs, enums, `distinct`, aliases,
  `Option`/`Result`, error sets, copy semantics, write-view rules with
  direct-root alias rejection, capability types, purity checks and match
  exhaustiveness.
- Tree-walking interpreter with value semantics, checked integer arithmetic,
  recursion, closures, methods, per-parameter `mut` write-back, `defer`,
  `catch`/`?`, patterns, lists, maps, text methods, contracts and
  capability-backed `Fs`/`Args`/`Clock`.
- `morrow new`, `init`, `run`, `check`, `test`, `doc`, `audit`, `clean`.
- 58 tests, including CLI end-to-end tests, nine executable examples and a test
  file.

### Known limits

- No native backend. The interpreter is the only execution engine.
- No copy-on-write, regions, GC, tasks, traits, generics, modules or FFI.
- `fmt`, `lint`, `repl`, `add`, `remove` and `update` are not implemented and
  say so.

See `IMPLEMENTATION_STATUS.md` for the full matrix.
