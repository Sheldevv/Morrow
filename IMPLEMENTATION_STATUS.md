# Morrow implementation status

Version 0.7.0 — 24 December 2026.

This file is the honest account of what the repository does. The specification
in `spec/` describes the language; this implementation is the reference
toolchain. A feature is listed as **implemented** only when its syntax, type
checking and runtime behaviour work and a test or a current example executes it.
Parsing alone is not support.

## Five execution models

| Model | Command | Status | Evidence |
|---|---|---|---|
| Interpreter | `morrow run FILE [ARGS...]` | Implemented for the current language | 75 manifest entries (73 runnable, 1 test-runner, 1 compile-only check); `python3 tools/conformance.py`; `cargo test --workspace` |
| Bytecode + VM | `morrow build --bytecode` then `morrow vm IMAGE\|PKG [ARGS...]` | Implemented; format `MBC1`, version 1.6; packages are verified and run from `bytecode/main.mbc` | Every runnable manifest program produces the same exact output as the interpreter (`bytecode_vm_matches_the_interpreter_for_every_manifest_program`); `tools/conformance.py` passes 73/73 runnable examples and 28/28 feature tests; `package_command_builds_*` runs an archive through the VM |
| Native compiler | `morrow build FILE` | Implemented for the current language with full official conformance parity; genuine C11 code generation and host C compiler | `tools/conformance.py`: 73/73 runnable examples and 28/28 feature tests pass natively with exact output and no `N001` cases; native parity tests in `cli.rs`, `core.rs`, `collections.rs`, `stdlib_milestone.rs`, `language_expansion.rs` (strict generated-C compile) | Fused VM + image | `morrow build --fused FILE` (legacy host) and `morrow build --fused --target NAME...` / `--target all` (prebuilt MorrowVM runtimes) | Implemented, with embedded assets, program arguments, multi-target output, checksum-verified runtime download/cache, offline and no-download modes, safe extraction and per-target reporting | `all_four_execution_models_print_the_same_output`, `fused_and_vm_programs_take_the_same_arguments_as_the_interpreter`, `fused_executable_embeds_assets`; `fused_targets.rs` (19 tests); `fused_runtime.rs` (4 tests); runtime unit tests (8) |
| True VM-fused + MPK | `morrow build --fused-vm [--target NAME...\|all] [FILE]` | Implemented for pure-Morrow and packaged C-library applications with target shared libraries; prebuilt v0.7.0 MorrowVM runtime + embedded MPK, no local compiler, release/offline/assets/cache/runtime-tag; FFI manifest v2 with target and target-resolved struct layouts; structs by value/returns, struct/opaque pointers, nested structs/arrays/typedef aliases, field access; x86_64 SysV, Windows x64 (fixed positional register/stack and sret stub), AArch64 dispatch; explicit unsupported-construct errors; relative asset paths preserved; Linux x86_64 and Windows x86_64 via Wine executed for FFI and raylib FlappyBird, macOS/AArch64 assembled only | `fused_targets.rs` VM-fused FFI/ABI/asset/Windows-assembly tests, `morrow-package` C ABI layout tests, `examples/raylib-flappybird` Linux/Xvfb and Windows/Wine acceptance; existing `vm_fused_c_library_builds_without_compiler_and_runs_standalone_with_assets`, `vm_fused_pure_app_all_targets_assets_release_cache_and_no_compiler`, `vm_fused_c_library_assembles_all_targets_with_target_shared_libraries`, `vm_fused_rejects_runtime_without_vm_fusion_marker_and_missing_shared_library` |

The five models share the lexer, parser, checker, diagnostics and runtime.
There is no second front end and no second error model.

`tools/conformance.py` is the unified four-model harness (`interpreter`,
`bytecode`, `fused`, `native`). It runs the same sources, compares stdout and
exit status, separates compile and runtime failures, isolates feature cases in
temporary project directories with resources, and verifies declared native
`N001` limitations. The committed results live in
[docs/backends.md](docs/backends.md) and the generated
[docs/conformance/](docs/conformance/) inventory (`inventory.json`,
`examples.md`, `features.md`).

## Ecosystem (v0.5)

| Area | Status | Evidence |
|---|---|---|
| `.mpk` container | Implemented: `MORROWPK` 1.0, manifest, index, SHA-256 hashes, DEFLATE, dedup, lazy entries, deterministic output, safe extraction | `cargo test -p morrow-package` (17 tests including semver and signatures) |
| Package CLI | Implemented: `morrow pkg` add, remove, install, update, tree, search, info, download, publish, verify, keygen, sign, yank, owners, report, register, login, logout, whoami, token create/revoke; top-level aliases; JSON output for search, info, tree and whoami; official `@morrow`/`@morrowlang` shorthand resolution with canonical manifest and lockfile identities | CLI tests `package_command_*`, `add_install_*`, `crates/morrow-cli/tests/ecosystem_v05.rs` and `namespace_shorthand.rs` |
| Project kinds | `application`, `library`, `native-library`, `toolchain` in `[package] kind`; optional metadata (`authors`, `keywords`, `categories`, `homepage`, `repository`, `documentation`, `private`); semantic-version validation | Library and application package tests; ecosystem tests |
| Source imports and project modules | Implemented for `morrow check`, `morrow run`, `morrow test`, `morrow lsp` and `morrow build`: `[language] oop_mode` (`project`, `file`, `hybrid`; default `hybrid`), project-wide discovery, logical `package` declarations (project/hybrid), file imports, package imports, selected declarations, namespace aliases, brace groups, file globs (direct child files only) and package/group globs; `use` and `import` are synonyms. Direct `morrow.toml` dependencies load from path directories, `.mpk` project/shared cache, or registry download cached in `.morrow/packages`; `.mh` and C headers contribute docs, functions, parameters, constants, structs and enums; public `extend` methods work on imported types. Visibility covers `T012`, ambiguity `T013`, file-mode package `T014`, cross-package cycles `M-1`, and missing imports `T006`. Native, bytecode and fused `morrow build` include multi-file project sources: bytecode and fused run full module semantics; direct native builds compile project types, constants, and unqualified functions inside the native core and report `N001` outside it. Limits: bytecode builds reject C-library imports, `morrow package` packages one `src/lib.morrow`, C function bodies are not translated, transitive dependencies are not loaded, and there is no persistent build cache | CLI `crates/morrow-cli/tests/oop_packages.rs` (10 end-to-end tests, including multi-file builds in every OOP mode and package alias builds); `cargo test -p morrow-lsp` (33 tests including project/file/hybrid modes, package alias completion, visibility diagnostics, cycle diagnostics, source reload, C/native imports); `cargo test -p morrow-package surface::tests`; `examples/oop/*` verified with `morrow run`/`check` and bytecode/fused builds |
| Official libraries | `libraries/morrow-gfx` (`@morrow/gfx`, pure Morrow software frame model), `libraries/morrow-gui` (`@morrow/gui`, pure Morrow layout and hit testing) and `libraries/raylib` (`@morrow/raylib`, raylib 6.2 headers and native libraries for Linux, macOS and Windows with a planned Morrow header); ready-to-upload `.mpk` files in `dist/packages/` | `morrow test libraries/morrow-gfx/src/lib.morrow`, `morrow test libraries/morrow-gui/src/lib.morrow`, `morrow test libraries/raylib/src/lib.morrow`; `morrow inspect dist/packages/*.mpk --list --verify` |
| Dependencies | Path, git (`rev`, `tag`, `branch` pinned to a commit) and registry (HTTP(S) or local directory); lockfile with canonical identity, archive SHA-256, source, commit and dev flag; shared package cache and git cache; `--offline`; yanked versions skipped; dependency tree; shorthand resolves centrally in `morrow-package::identity` (unique official namespace wins, both official namespaces are an ambiguity error, explicit qualified names never fall back, legacy names keep their identity) | `ecosystem_v05.rs`: `remote_registry_end_to_end_*`, `git_dependencies_are_pinned_in_the_lockfile`; `namespace_shorthand.rs`; `morrow-package` identity tests; `morrow-registry` qualified HTTP route test |
| Signatures | Ed25519 detached signatures (`morrow-signature-v1`) over format, name, version and archive SHA-256; keygen/sign/verify; registry verifies, stores and returns signatures; download writes `.sig.json`; tampered archives and wrong keys rejected | `morrow-package` signature tests; `remote_registry_end_to_end_*` (unsigned, signed, tampered) |
| Registry server | Implemented: `morrow-registry` storage and threaded HTTP/1.1 API `/api/v1`; accounts with PBKDF2-HMAC-SHA256; hashed tokens with revocation; organizations; publishing with authentication, immutability and signature verification; search; downloads; owners; yanking; private packages; reports; static website serving with SPA fallback and traversal guard | `cargo test -p morrow-registry` (5 tests); `remote_registry_end_to_end_*` starts a real server over TCP |
| Hosted website and registry | Implemented: FreeBuff Sites Worker in `hosting/` serves the static site and the `/api/v1` registry API with D1 metadata and R2 archives; live at <https://morrow-mp0kh0.freebuff.site> (preview: <https://morrow-mp0kh0-preview.freebuff.site>) | `hosting/test/unit.test.mjs`; `hosting/test/api.test.mjs` against local `wrangler dev` and the deployed preview; CLI publish, download, install and toolchain install against the hosted API |
| Toolchains | Implemented: `toolchain.toml` kinds `morrow`, `native`, `script`, `hybrid`; compiler, VM, linker, assembler and SDK declarations; host/target checks; `execute` plus project `[toolchain] grant` enforcement; install from directory, `.mpk` or registry name; project pin with `morrow toolchain use`; discovery project, user, environment, system; compiler and VM execution for script/native/Morrow components; packaging and publishing | `ecosystem_v05.rs`: `toolchains_select_compile_run_and_enforce_permissions`; `toolchain` unit tests |
| Website | Implemented: static SPA in `website/` with home, a beginner Learn area, searchable Docs (Stable and Development channels), generated API reference, package and toolchain pages, accounts and dashboard, downloads from the GitHub Releases API, community pages and syntax highlighting for Morrow code blocks. `morrow registry serve` and the hosted Worker serve it beside `/api/v1` | `python3 tools/build_website.py --check` (data freshness); registry static serving tests; hosted Worker tests; `npm run test:browser` (`tests/browser/playground.spec.js`, six Playwright tests covering desktop and mobile Chrome) |
| Online playground (WebAssembly) | Implemented: `crates/morrow-wasm` compiles the parser, checker, interpreter, bytecode encoder/VM and native C generator to `website/wasm/morrow.wasm`; `#/playground` runs it in a Web Worker (`website/assets/morrow-worker.js`) with vendored Monaco Editor 0.52.2 and a Morrow language definition and a standard-input box passed to `std.io`. Users choose the bytecode VM (default), the interpreter or native C output, edit and run any example, run `@test` files, and see output, C source or rendered diagnostics. Browser sandbox: in-memory `Fs` seeded with `examples/words.txt`, `Assets` with `words.txt`, empty `Args`, `Clock.nowMillis` returns 0 | `node --test hosting/test/wasm.test.mjs` runs every example in `examples/manifest.tsv` through both the interpreter and bytecode VM, checks expected output and parity, checks the native C generator and its diagnostics, the in-memory filesystem, compile errors and failing tests; `tests/browser/playground.spec.js` checks Monaco, worker execution, all three engines, edits, Reset, reload, Ctrl+Enter, docs highlighting and mobile layout |
| CI/CD | Workflows in `.github/workflows/ci.yml` and `release.yml`: Linux Rust tests and conformance checks, WebAssembly build and Node tests, Playwright browser tests, hosted Worker API tests, Linux/macOS/Windows builds and smoke tests; release validation, five-runner release matrix, VS Code `.vsix` and Zed extension packaging, archives, `SHA256SUMS`, `release-metadata.json` and GitHub Release publishing. The release workflow runs for a `v*` tag or for a `main` push whose workspace version has no tag yet; it creates the tag when starting from `main`. `tools/check_release.py` and `tools/build_release_metadata.py` validate metadata locally | GitHub Actions runs for `main`; local checks: `check_release.py --tag v0.6.0`, `build_release_metadata.py` on a sample directory, `npm run test:browser`, `node --test hosting/test/wasm.test.mjs` |
| Plugins | External executables, API version check, explicit permission grants, no execution on install, help discovery | `plugin_install_does_not_execute_*`; 11 plugin unit tests |
| Editor support | Language server (`morrow lsp` and standalone `morrow-lsp`), project source and dependency loading from `morrow.toml` using the shared checker and selected OOP mode (`project`/`file`/`hybrid`), project-wide and imported/package/alias/glob completions, hover and signature help, project-file and package go-to-definition, manifest and `.morrow` source reload, VS Code extension (manifest + source watchers, `package`/`import` highlighting, doc-block highlighting), Zed extension, tree-sitter grammar with `package`/`import`, `alias`, `class`, `constructor`, `init`, `extern c type` and qualified-attribute rules, brace groups and globs. Builtin docs cover `Number`, `Double`, `Integer`, `Boolean`, `String`, `Queue`, `Stack`, `Deque`, `TextBuilder`, `Option`, `Result`, `Range`, collection/text methods and `std.text.*` path members with completion, hover and signature help; document symbols cover classes, aliases and struct attributes, and constructor inference completes `TextBuilder`/`Queue`/`Stack`/`Deque` values | `cargo test -p morrow-lsp` (41 tests: project/file/hybrid modes, package alias completion, visibility/cycle diagnostics, language-expansion symbols, source reload, C/native imports, new collection/TextBuilder/std.text completion, hover and signature help); CLI LSP test; `node editors/vscode/test/validate.js`; tree-sitter parse/query on package/import/language-expansion samples; `docs/editors.md` |

Implemented limits that are not claimed as complete:

- **Hosted service scope:** the website and registry API run on the FreeBuff
  Sites free tier at <https://morrow-mp0kh0.freebuff.site> (preview:
  <https://morrow-mp0kh0-preview.freebuff.site>), backed by D1 and R2. The
  service has no email delivery, malware scanning, per-day analytics or
  vulnerability database. `morrow registry serve` remains the self-hosted
  reference server; it has no built-in TLS termination or CDN.
- **Transitive dependencies:** `morrow pkg install` resolves the dependencies
  declared in the root manifest. Dependencies declared inside a dependency are
  stored and shown in metadata but are not installed automatically.
- **Compiler import:** `morrow check`, `morrow run`, `morrow test` and
  `morrow lsp` load project source files (with OOP modes, packages and flexible
  imports) and direct project dependencies (Morrow source, `.mh` and C headers).
  Multiple files, OOP modes and project dependencies are included in native,
  bytecode and fused `morrow build`; bytecode builds reject C-library imports,
  native builds link C libraries and compile only the native core (other
  features report `N001`), and C function bodies are not executed (calling one
  in the interpreter panics with an explicit message). Transitive dependencies
  are not loaded, and external dependency definitions do not jump to source
  files yet.
- **Toolchain linker/assembler:** declared, listed and displayed, but the
  built-in native backend does not invoke them.
- **Plugins from the registry:** `morrow plugin install` accepts a local
  directory or downloaded `.mpk`; it does not fetch by name from a registry.

User generic classes, aliases, methods, functions, bounds, traits and protocol
collections are implemented on all four execution models. Remaining language
and ecosystem limits are listed in this file, [docs/backends.md](docs/backends.md)
and [docs/roadmap/progress.md](docs/roadmap/progress.md): there is no fixed-width
bytecode lowering or full verifier, closures capture by read-only value, async
parallelism and a persistent garbage collector are not implemented, and the
native backend still maps `Text.toLower`/`toUpper` ASCII-only and targets the
host platform in local CI. Multi-file source organization is implemented for `morrow check`,
`run`, `test`, `lsp` and `morrow build` (native, bytecode and fused) through
project OOP modes, logical packages and file/package/glob imports. Project
dependency imports use `use`/`import`; pure-Morrow dependency modules embed
into bytecode and fused builds, and packaged C libraries build natively or
through `--fused-vm`.

### Runnable chapter 17 examples and Learn

- All 26 sections of `spec/17-examples.md` are complete runnable programs in
  `examples/spec17-01-hello.morrow` … `examples/spec17-26-isolation.morrow`,
  including three leniency examples (`spec17-24` to `spec17-26`).
  Specification chapter [27](spec/27-leniency.md) documents leniency in depth.
  They are listed in `examples/manifest.tsv` and checked with exact output by
  `python3 tools/check_examples.py`. The chapter keeps each section's teaching
  topic with the current language and states what is still future design
  (traits, user generic types and bounds, `@derive`, `Box`, `comptime`, FFI,
  async/parallel tasks, plugin ABI, allocators/unsafe, MMIO and GUI/game
  backends).
- New built-in methods used by the examples: `Text.lines()`, `Text.bytes()`,
  `Float.sqrt()`, `Float.abs()`, `List` helpers (`first`, `last`, `contains`,
  `indexOf`, `lastIndexOf`, `reversed`, `removeAt`, `insert`, `remove`,
  `add`, `retain(predicate)`, `any`, `all`, `find`, `findIndex`, `count`,
  `flatMap`, `chunked`, `take`, `drop`, `toSet`/`toQueue`/`toStack`/`toDeque`,
  `forEach`, `fold`, `reduce`), `Map` helpers (`clear`, `containsValue`),
  `Set` (`Set.new`, `Set.of`, `values`, `sorted`, set algebra and iteration),
  `Option.map/filter/andThen`, `Result.map/andThen` and
  `Range.start/end/isInclusive/contains`.
- A separate beginner **Learn** area (`learn/*.md`, `#/learn`) teaches the
  current language from zero programming knowledge. It has its own sidebar,
  search and version selector and is separate from Docs; all 43 Morrow code
  blocks in the lessons run with the current toolchain.

### Bytecode and the VM

- Format: `MORROWBC` magic, major/minor version, flags, FNV-1a checksum, payload
  length, then a fixed-width little-endian encoding of the checked program, its
  expression type table, the source name and length, and embedded assets.
- The major version must match the VM; a newer minor version is rejected.
- The current format is version `1.6`. Minor `6` appended `Ty::Generic`, `Ty::Duration`, `Ty::DateTime`, `Ty::TcpStream`, `Ty::TcpListener`, `Ty::UdpSocket`, `Ty::ChildProcess`, `Ty::BufferedReader`, `Ty::BufferedWriter`, `Ty::Database`, `Ty::Image`, `Ty::Channel`, `Ty::Mutex`, `Ty::AtomicInt` and `Ty::TaskQueue` for user generics, traits and the extended standard library; images with older minors remain loadable. Minor `5` added `Ty::Regex`, `Ty::File`, `Ty::Iterator`, `Ty::ArgParser`, `Ty::ParsedArgs` and `Ty::ProcessOutput`. Minor `2` added variadic spread
  expression payloads, minor `3` appended `Ty::Set` to the type enum for the
  built-in `Set`, and minor `4` appended `Ty::TypeParam`, `Ty::Queue`,
  `Ty::Stack`, `Ty::Deque` and `Ty::TextBuilder` for generic functions/methods
  and the new collection/builder types; images with older minors remain
  loadable.
- Every image is validated before execution: magic, length, checksum, format
  version, duplicate function names, asset names and sizes. A corrupt or
  truncated file is an error, never a panic.
- Limits: 256 MiB payload, 64 MiB per asset, 4096 assets, plus the shared
  runtime limits of 50 million steps and 512 nested calls.
- **What it is not yet:** the image is a *structured* bytecode (one typed
  instruction tree per function), not fixed-width stack or register code. This
  is what lets the VM share the reference evaluator exactly. A fixed-width
  lowering and a full verifier are planned; the container and compatibility
  rules will stay. See `DECISIONS.md` D27.

### Native backend

Implemented for the current language (verified by `tools/conformance.py`,
the native positive tests and the existing strict generated-C FFI test):

- `Int`, `Float`, `Bool`, `Text`, `Number`, `Unit`, functions, recursion,
  literal constants, global variables, bindings, destructuring `let` for
  tuples/records, assignment and compound assignment;
- checked integer arithmetic (overflow and division by zero panic with the same
  exit code as the interpreter), comparison, boolean logic, bit operations,
  casts, float text formatting including `:.N` precision interpolation;
- `if`/`else if`/`else` both as statement and value, `while`, `loop`, range
  `for`, list `for`, `for mut` (including `continue` and element removal),
  `break`, `continue`, `return`, `defer`;
- records (`type`/object literals and structural record mapping), tuples,
  unit enums, struct equality, field/fixed-key access, `extend` methods,
  `view` parameters, implicit `self`, `mut self` methods;
- closures with read-only captures and higher-order `List` callbacks;
- generic `List<T>` for `Int`, `Text`, structs, nested lists and options:
  literals, indexing, iteration, `List.new`/`List.of`, `len`, `isEmpty`,
  `push`/`add`, `pop`, `get`, `first`, `last`, `removeAt`, `remove`, `clear`,
  `insert`, `contains`, `indexOf`, `lastIndexOf`, `reverse`, `reversed`, `sort`,
  `sorted`, `sortBy`, `sortedBy`, `take`, `drop`, `join`, `forEach`, `map`,
  `filter`, `retain`, `any`, `all`, `find`, `findIndex`, `count`, `fold`,
  `reduce`, `flatMap`, `chunked`;
- `Option<T>`: `.Some`/`.None`, `??`, `isSome`, `isNone`, `unwrap`, `unwrapOr`,
  `unwrapOrElse`, `map`, `filter`, `andThen`, `orElse`, `contains`, equality,
  formatting and `match`;
- `Text` methods: `len` (UTF-8 chars), `isEmpty`, `trim`, `toLower`/`toUpper`
  (ASCII-only; see limits), `contains`, `startsWith`, `endsWith`, `split`,
  `splitWhitespace`, `lines`, `bytes`, `replace`, `indexOf`, `lastIndexOf`,
  `slice`, `clone`;
- `print`, `eprintln`, `panic`, `assert`, interpolation and formatting for all
  native value types; project multi-file functions/constants; `@struct` and
  `pure` declarations in the native core;
- `-O0`, `-O1`, `-O2`, `-O3`, `-Os`, `-Oz`; `--release` means `-O2` unless a
  level is given;
- `--cc PATH`, `MORROW_CC_<TARGET>`, `<triple>-gcc`, and `clang --target=...`;
- `--emit-c PATH` keeps the generated C11 source;
- payload enums and pattern matching (including recursive payload enums),
  `Result`, errors and `throws`/`?`/`catch`; default/variadic parameters and
  spread; generic functions, methods, classes, aliases, bounds and explicit or
  inferred type arguments; classes, constructors, `init` blocks and
  auto-parameter fields; user traits, default/static dispatch and primitive
  protocol methods; `Map`, `Set`, `Queue`, `Stack`, `Deque`, `TextBuilder`,
  lazy `Iterator` adapters and conversions; `Json`, regex, `Char`/`Bytes`,
  `std.data`, `std.text` codecs and namespace helpers, `std.fs`, `std.io`
  input and formatted output, `std.time`, `std.sys`, `std.cli`,
  `std.collections` namespace functions and `main` capabilities (`Args`,
  `Env`, `System`, `Clock`, `Assets`); non-strict leniency and embedded
  assets as exercised by the official examples and feature tests.

All official runnable examples and feature-conformance cases pass natively,
with no remaining declared `N001` cases in
[docs/conformance/features.md](docs/conformance/features.md). Constructs outside
the tested native core that code generation cannot lower still report `N001`
and write no executable instead of miscompiling. `N002` means the program has no
`main`; `N003` is an internal missing type.

Known native limits that are not `N001`: `Text.toLower`/`toUpper` map ASCII
only (the interpreter/VM map Unicode case); text and list storage is allocated
for the process lifetime with no collector; complete tables are in
[docs/backends.md](docs/backends.md).

Targets are declared in `morrow-native/src/target.rs`: `x86_64-linux-gnu`,
`x86_64-linux-musl`, `aarch64-linux-gnu`, `aarch64-linux-musl`,
`x86_64-windows-gnu`, `aarch64-windows-gnu`, `x86_64-macos`, `aarch64-macos` and
`riscv64-linux-gnu`, plus `host`. `morrow target list` shows which compiler this
machine has. Cross builds need a matching C cross compiler and sysroot; this
repository's CI only proves the host target, because no cross toolchain is
installed by default.

The generated C keeps its runtime in the same translation unit. Text is
allocated for the process lifetime; there is no collector in this tier yet. The
counted integer helpers and the float-to-text routine are written to match the
interpreter: whole values with one fixed decimal, other values as shortest
round-trip decimals without exponent notation.

### Fused executables

`morrow build --fused FILE` copies the running `morrow` executable and appends
the bytecode image plus a 40-byte footer. Running the file detects the footer and
executes the payload; `argv` goes to the Morrow program unchanged. `--asset
FILE` and `--assets DIR` embed resources, exposed only through the read-only
`Assets` capability. The VM, format and semantics are the same as the standalone
model.

`morrow build --fused --target NAME` (repeatable) and `--target all` compile the
MPK image once and fuse it with the official prebuilt `morrowvm-*` runtime for
each selected target: `linux-x86_64`, `linux-aarch64`, `macos-x86_64`,
`macos-aarch64` and `windows-x86_64`. Targets are validated before source
loading or network access. Runtime metadata comes from GitHub release metadata
(default tag `v<version>`, overridable with `--runtime-tag`/`MORROW_RUNTIME_TAG`
or local `MORROW_RUNTIME_METADATA`); archives are verified against release
`SHA256SUMS`, `release-metadata.json` or asset `digest` metadata, extracted
safely (no traversal, links, bad CRCs or bombs), and cached atomically under
`<cache>/runtimes/<tag>/<target>/<archive-sha>/` with a `current.json` pointer.
`--offline` and `--no-download` are supported, corrupt downloads never poison
the cache, and cached executables are re-verified before reuse. Pure-Morrow
target fusion never invokes a C compiler, never executes or strips a foreign
runtime, and continues other targets after one fails. Output defaults to
`dist/<target>/<app>[.exe]`; `-o DIR` sets the root for multiple targets, and a
single target writes `-o FILE` when given. `morrowvm` detects fused payloads on
startup and reports corrupt or missing payloads with exit 1; the runtime archive
must contain the `MORROW-FUSE-IDLE` marker (v0.6.0 or newer).

C-library applications keep the native path. `--fused` without targets keeps
the legacy native fallback; explicit targets map to matching native targets,
select each dependency's packaged library from `native/<platform>/`, and report
`not VM-fused`. A target without a packaged library fails with the checked
directories; host libraries are never linked into a foreign build. A packaged
shared library is a link fallback after a static archive fails, and missing
cross compilers are reported by the native backend.

`morrow build --fused-vm` is the distinct true VM-fused mode. It always obtains
a prebuilt target `morrowvm` runtime (requiring the v0.6.2 `MORROW-VMFUSE-1`
marker in addition to v0.6.0's `MORROW-FUSE-IDLE`), embeds the MPK payload and
reports "prebuilt MorrowVM runtime + embedded MPK payload ... no native
compiler was used". It supports the host runtime target by default, repeated
`--target` values, `--target all`, `--release`, assets, offline/no-download and
`--runtime-tag`, and rejects `--cc`/`--emit-c`. Pure-Morrow builds invoke no
compiler. For C-library applications, each dependency's target shared library
(`.so`/`.dylib`/`.dll`) under `native/<platform>/` and a JSON C ABI manifest
derived from the headers are embedded as reserved `__morrow_native/` assets. At
runtime the VM extracts libraries and user assets to a private 0700 temporary
directory, loads libraries with `dlopen`/`LoadLibrary`, resolves symbols and
calls them through ABI trampolines (x86_64 SysV, Windows x64, AArch64), rewrites
relative embedded asset paths passed as `Text`/`char *` arguments to extracted
copies (relative asset names preserve their build-directory paths for
`--assets`, with trailing-suffix fallback for older packs), then unloads
libraries and removes the directory on exit. The v2 FFI manifest carries the
target and resolved struct layouts (`size`, `align`, offsets, field types)
computed from headers per target (`long` 32-bit on Windows, 64-bit on Unix).
Supported signatures cover standard-width signed/unsigned integers,
floats/doubles, bool, chars, C strings and returns, `char **`, integer
arrays/pointers, `void *` opaque handles, enums as 32-bit integers, C structs
passed and returned by value (nested structs, fixed/char arrays, typedef
aliases), struct pointers (struct/list/`Int` arguments; pointer returns as
`Int` handles) and struct field access through imported types/aliases.
x86_64 System V uses INTEGER/SSE/MEMORY classification and `rdi` `sret`;
Windows x64 uses positional register slots and stack slots, 1/2/4/8-byte
aggregates by value, larger aggregates by pointer and `rcx` `sret` (the old
Win64 stub consumed SysV registers and crashed on the first FFI call; the
fixed stub passes the FFI fixture and raylib FlappyBird under Wine); AArch64
uses HFA `v` registers, `x` registers for aggregates up to 16 bytes and `x8`
`sret`. Unions, bitfields, complex numbers, unresolved layouts, callbacks,
variadics, mutable array write-back and ownership transfer are rejected at call
time with explicit diagnostics. Static-only packages fail with `packaged C
library ... has no prebuilt shared library for target ...`, missing target
directories fail with `... has no native libraries for target ...`, and missing
runtime markers fail with guidance to use a v0.6.2 runtime/tag. Neither error
falls back to native compilation. C-library `--fused` keeps the native path
described above.

The host is stripped of debug information before the payload is appended, so
the output is smaller than the compiler binary; the build message reports the
total size and payload size for legacy host fusion and the runtime plus MPK
sizes for targeted builds. `strip` and `upx` rewrite a
file from its sections and delete the payload; the shipped host (including
fused-capable `morrowvm`) carries a marker for this, so such a program reports
the missing payload and exits 1 instead of printing CLI help or VM usage
(`fused_executable_drops_debug_symbols_and_reports_a_lost_payload`,
`host_stripping_before_payload_is_supported_and_late_stripping_is_safe`).
`fused_targets.rs` covers multi-target and all-five builds, layout, downloads,
cache reuse, offline/no-download, checksum and archive failures, malicious
archives, partial failures, unsupported targets, foreign non-execution, pure
fusion without a C compiler, assets/multi-file projects, payload corruption and
native/C-library behavior; `fused_runtime.rs` covers the standalone `morrowvm`
fused loader, assets, arguments, modules, malformed payloads and stripping.

Known limits: the output includes the whole CLI or runtime binary, so it is
measured in megabytes, not kilobytes; macOS code signing must happen after the
payload is appended; appended data is ignored by ELF, PE and Mach-O loaders but
is not a hardened anti-tamper format. Integrity is a checksum, not a signature.
Only the five published runtime targets are supported; runtime releases older
than v0.6.0 lack the fused-host marker and `--fused-vm` requires v0.6.2 or newer
with `MORROW-VMFUSE-1`. Cross-building native C-library applications needs
target packaged libraries and a matching C compiler; foreign targets are
validated by format/payload inspection and fake-compiler selection tests, not
executed in the test environment. `--fused-vm` foreign targets are assembled
with real/fake runtimes and target shared-library bytes and verified
structurally; Linux x86_64 C-library executables and the raylib FlappyBird
example execute locally, and the Windows x86_64 FFI fixture and raylib
FlappyBird executable are executed through Wine under Xvfb (the release
workflow smoke-tests the real Linux x86_64 runtime, and CI may execute other
hosts where runners exist). The Windows x64 trampoline was fixed in v0.6.2 to
use Windows positional registers/stack and `sret` in `rcx`; AArch64 and macOS
x86_64/AArch64 trampolines are compiled/cross-checked but not executed in this
Linux x86_64 environment. VM FFI supports structs by value (arguments and
returns), nested structs/arrays/typedef aliases, struct/opaque pointers and
struct field access, but not unions, bitfields, complex numbers, unresolved
layouts, callbacks, variadics, mutable array write-back or ownership transfer;
packaged shared libraries still depend on system libraries present on the
target machine.

## Language features

Implemented and tested:

| Area | What works | Test or example |
|---|---|---|
| Lists and collection helpers | `[1, 2, 3]`, nesting, indexing; `List` read helpers `len`, `isEmpty`, `get`, `first`, `last`, `contains`, `indexOf`, `lastIndexOf`, `reversed`, `join`, `sorted`, `sortedBy`, `map`, `filter`, `any`, `all`, `find`, `findIndex`, `count`, `forEach`, `fold`, `reduce`, `flatMap`, `chunked(size)`, `take(count)`, `drop(count)`, `toSet`, `toQueue`, `toStack`, `toDeque`; mutators `push`/`add`, `pop`, `insert(index, value)`, `removeAt(index)`, `remove(value) -> Bool`, `clear`, `retain`, `reverse`, `sort`, `sortBy`; `flatMap` flattens callback lists, `chunked(size)` panics for `size <= 0`, `take`/`drop` panic for negative counts and clamp large counts, and `List.toStack` puts the first element at the bottom; `add(value)` is an alias of `push` and appends at the end without an index; higher-order methods are eager and callbacks cannot use `throws`; `any`/`all`/`find`/`findIndex` short-circuit, `reduce` returns `.None` on empty and does not call its callback for one element, `fold` returns the initial value on empty, `forEach` runs all elements and returns `Unit`; `map`/`filter`/`flatMap` return new lists; `get`/`removeAt` return `.None` out of range without changing the list; `insert` accepts `0..=len` and panics outside it without clamping; `remove` removes the first equal element and returns whether one was removed; `reversed` leaves the source unchanged; `len`/`isEmpty` are the standard accessors (no `length`/`size` aliases) and fixed arrays support only `len`/`isEmpty`; mutating calls need a mutable place (`M020`); length changes during `for mut` report `M030`; equality follows `==` for generic elements; interpreter, bytecode VM, standalone VM, fused and WebAssembly agree; native refuses the new list helpers with `N001` | `crates/morrow-cli/tests/collections.rs` (6 tests), `crates/morrow-cli/tests/stdlib_milestone.rs` (6 tests), `eager_collection_calls_do_not_see_later_changes`, `collections`, `arrays` |
| Concise type syntax | `T[]` is `List<T>`; `T[N]` is a fixed array; suffixes chain, so `Int[]?` and `Int?[]` differ; `{K: V}` is `Map<K, V>`; after `type Name =`, a braced body is a record when its first entry is not a known type name and a map alias when it starts with a built-in or declared type/class/enum/alias. Capitalization is never consulted; `alias Name = {K: V}` is always a map. Explicit type-argument constructor calls work for `List<Int>.new()`, `List<Text>.of(...)`, `Map<Text, Int>.new()`, `Set<Int>.new()` and `Set<Int>.of(...)`; wrong type-argument counts report `T008` and constructor argument errors report `T031`/`T030` | `concise_array_and_map_types_resolve_to_existing_types`, `braced_type_bodies_use_declared_names_not_capitalization`, `types`, `crates/morrow-cli/tests/collections.rs` |
| `Number` type | First-class built-in numeric type; values stay `Int` or `Float` at runtime. `Int`/`Float`/`Double` convert to `Number` implicitly in every leniency mode including `strict`; narrowing needs `as Int` or `as Float`. Two `Int` operands keep integer arithmetic; mixed `Number` operations promote to binary64; comparisons and conversions follow `docs/types-and-classes.md`. Works in collections, generics, records/classes, `Option`, JSON decode and aliases; interpreter, bytecode VM, fused and WebAssembly share the evaluator. Native direct builds refuse `Number` with `N001`. Limits: no native `Number` lowering; FFI conversion is metadata only | `crates/morrow-cli/tests/language_expansion.rs` (10 tests), `examples/language-expansion.morrow` |
| Generic functions and methods | `fn name<T, U>(...)` and `extend` generic methods with type-parameter substitution; inference from non-closure arguments, closures, variadic arguments/spreads and expected return types; explicit `f<Type>(...)` and `obj.m<Type>(...)` calls; recursion with explicit type arguments; generic module functions in projects; generic variadics and callback forwarding; equality/printing/collection use on generic values; `T030` conflicts, `T033` unresolved, `T008` explicit count, `T011` explicit args on non-generic call, `T092` generic function values; interpreter, bytecode VM, standalone VM, fused and WebAssembly agree; native refuses with `N001`; limits: no trait bounds, const generics, user generic types or aliases | `crates/morrow-cli/tests/generics.rs` (4 tests), `examples/generic-functions.morrow`, `examples/spec17-07-generics.morrow`, `docs/types-and-classes.md` |
| Type aliases | `alias Name = Type` and `type Name = Type` are transparent aliases for primitives, records, enums, distinct types, arrays, maps, optionals, tuples, function types, generic instances and compound types; chains resolve on demand; cycles report `T015`; built-in `String`=`Text`, `Integer`=`Int`, `Boolean`=`Bool`, `Double`=`Float`; `Decimal` reports `T017`; aliases construct/pattern-match as their target and export across project/file packages; LSP completion/docs. Limits: cross-file alias cycle detection is per-file/import graph; user generic aliases still `T090` | `language_expansion.rs`, parser/semantics tests, LSP test |
| Class declaration styles | `class`, `data class` and `type` share one nominal product model with value semantics and no inheritance. Header parameters become public fields and automatic-constructor parameters; `constructor(...)` bodies run with mutable `self` and require all non-default fields (`T034`); `init` runs once after fields and header parameters; class literal rejected with `T034` when a constructor exists. Methods in class/extend omit the receiver to get implicit read `self: view Type`; mutation needs explicit `mut self`. Constructors, methods and aliases export across packages. Limits: no constructor delegation (`this(...)`), no constructor overload resolution beyond normal call checking, no properties/getters | `language_expansion.rs` (class styles, constructor errors, package/file modes), parser tests |
| Struct-like attributes | `@struct` marks product-layout/value intent; `@cstruct("CName")` and `extern c type Name = { ... }` imply `@cstruct`+`@struct`, restrict fields to `Int`/`Float`/`Bool`/`Char`/nested `@cstruct` (`T016`), preserve declaration order and value copying; redundant `@struct` with `@cstruct`/`extern c type` and invalid targets report `P0025`. Limits: no C calls, no emitted padding/alignment/ABI offsets, native backend refuses products with `N001`; conversion hooks and `override` remain unresolved design and are not implemented | `language_expansion.rs`, parser/semantics tests, `docs/types-and-classes.md` |
| Object literals | `{ name: "Ada", age: 36 }`, quoted or bare keys, field shorthand, mixed types, dot and fixed-key access, nesting, mutation through a place | `object_literals_support_quoted_keys_and_field_shorthand`, `data` |
| Records | exact-field conversion to a declared `type` at a typed boundary, structural method resolution, no implicit nominal identity | `a_record_converts_to_a_named_type_only_with_exact_fields`, `a_record_with_the_wrong_fields_does_not_convert` |
| Maps | `map { "a": 1 }`, Text and integer keys, index returns `Option`, `insert`, `get`, `getOrElse(key, fallback)`, `containsKey`, `containsValue`, `remove`, `keys`, `values`, `entries`, `merge(other)`, `mapValues(transform)`, `sorted`, `len`, `isEmpty`, `clear`; `containsValue`, `getOrElse` and `remove` use `==`, `clear` needs a mutable place (`M020`), empty `containsValue` is false, `merge` and `mapValues` copy the receiver, and missing keys return `.None`; interpreter, bytecode VM, standalone VM, fused and WebAssembly agree; native refuses all map helpers with `N001` | `map_missing_keys_are_none_and_accessors_agree`, `maps`, `crates/morrow-cli/tests/collections.rs`, `crates/morrow-cli/tests/stdlib_milestone.rs` |
| Sets | Built-in generic `Set<T>`; constructors `Set.new()` (annotation required, `T033` otherwise) and `Set.of(...)` (deduplicates in first-occurrence order); methods `len`, `isEmpty`, `contains`, `insert -> Bool`, `remove -> Bool`, `clear`, `values -> List<T>`, `sorted -> List<T>` (ordered elements only), `union`, `intersection`, `difference`, `symmetricDifference`, `isSubsetOf`, `isSupersetOf`; equality via `==` is order-insensitive and uses the same equality as `List` (records, enums and nested collections work); printing uses `{a, b}` and iteration, `values()` and union/intersection/difference preserve insertion/receiver order; `insert`/`remove`/`clear` need a mutable place (`M020`); `for item in set` is read-only copy iteration and `for mut` reports `T034`; indexing reports `T030`; JSON encodes a set as an array and `Json.decode<Set<T>>` removes duplicates; interpreter, bytecode VM, standalone VM, fused and WebAssembly agree; native refuses `Set` values and helpers with `N001` | `crates/morrow-cli/tests/collections.rs` (6 tests), `crates/morrow-cli/tests/stdlib_milestone.rs` (6 tests), `examples/collections.morrow`, `examples/spec17-05-collections.morrow`, `docs/collections.md` |
| Queues, stacks and deques | Built-in generic `Queue<T>`, `Stack<T>` and `Deque<T>` with `new()` (annotation required, `T033`) and `of(...)`, explicit type-argument constructors, `len`, `isEmpty`, `contains`, `values`, `clear`, safe `Option`-returning `front`/`back`/`dequeue`/`pop`/`peek`/`popFront`/`popBack`, `enqueue`/`dequeue`, `push`/`pop`/`peek`, `pushFront`/`pushBack`/`popFront`/`popBack`; value semantics, order-sensitive equality, front-to-back iteration/printing (`Stack.values()` bottom-to-top), JSON array encode/decode including nested collections, records and enums; mutating calls require a mutable place (`M020`), `for mut` reports `T034`, wrong types report `T030`, wrong arity `T031`; interpreter, bytecode VM, standalone VM, fused and WebAssembly agree; native refuses with `N001` | `crates/morrow-cli/tests/stdlib_milestone.rs` (6 tests), `examples/collections.morrow`, `docs/collections.md` |
| `TextBuilder` | Mutable UTF-8 builder with value semantics: `TextBuilder.new()`, `append`, `appendChar`, `appendLine`, `clear`, `len`, `isEmpty`, `build`; equality, printing, `clone`, JSON string encoding; `mut TextBuilder` parameters; immutable mutation reports `M020`, wrong argument types/arity `T030`/`T031`, type arguments `T011`; interpreter, bytecode VM, standalone VM, fused and WebAssembly agree; native refuses with `N001` | `crates/morrow-cli/tests/stdlib_milestone.rs` (6 tests), `examples/text-encoding.morrow`, `docs/text.md` |
| `Option` | `T?`, `.Some`, `.None`, `??` right-associative, `match`, `isSome`, `isNone`, `unwrapOr`, `unwrapOrElse`, `orElse`, `unwrap`, `map`, `filter`, `andThen`; callbacks are non-throwing functions (nullary for `unwrapOrElse`); `orElse` takes an `Option<T>`; `Option<Option<T>>` rejected; native refuses method calls with `N001` | `coalesce_is_right_associative`, `nullable`, `crates/morrow-cli/tests/core.rs`, `crates/morrow-cli/tests/stdlib_milestone.rs` |
| `Result` | `Result<T, E>` (enum error type), `isOk`, `isErr`, `ok`, `err`, `unwrapOr`, `unwrapOrElse`, `map`, `mapErr`, `andThen`; `Result.andThen` requires a compatible error set; `unwrapOrElse` callback receives the error; `mapErr` may change the error type; native refuses method calls with `N001` | `crates/morrow-cli/tests/core.rs`, `crates/morrow-cli/tests/stdlib_milestone.rs` |
| Ranges | `0..n` exclusive, `0..=n` inclusive; `..<` accepted as legacy; `start`, `end`, `isInclusive`, `contains`, `len` helpers; `len` returns the iteration count and is 0 for empty/reversed ranges without overflow; native refuses range values and method calls with `N001` | `pipelines_insert_the_value_and_ranges_change_spelling`, `ranges`, `crates/morrow-cli/tests/core.rs`, `crates/morrow-cli/tests/stdlib_milestone.rs` |
| Pipeline | `x \|> f`, `x \|> f(a)`, `x \|> Mod.f(a)`, `x \|> obj.m`, `x \|> obj.m(a)`, `x \|> .m(a)`; left-associative, tighter than `catch`, looser than `??`; eager | `pipelines_accept_bare_calls_calls_and_methods`, `pipe_dot_form_uses_the_value_as_the_receiver`, `pipelines` |
| Enum payloads | positional `Code(Int, Text)`, named `User { name: Text }`, named inside `()`, matching by position or field | `enum_payloads_support_positional_and_named_forms`, `enums` |
| Throwing calls | `fn f() -> T throws E`; a call has type `T`; `E` must be in the caller's set or inside `catch` (`E022`); failure is a signal; `Result` stays explicit | `a_throwing_call_has_its_plain_type_and_propagates_failure`, `errors` |
| Function values | `let f = parse`, `fn() -> Unit throws E` types, calls through values, subset widening of error sets | `a_function_value_keeps_its_error_set`, `throwing_function_values_and_defer_keep_their_contract` |
| `catch` | handles a thrown error and an `Err` result; optional binding; single-error binding is typed, multi-error binding is opaque | `throws_and_catch` |
| `defer` | runs on normal exit, `return`, error propagation and loop exits | `reports_uncaught_error` |
| Iteration | read iteration binds copies; `for mut item in list` writes back; `Set` iteration yields values in insertion order and rejects `for mut` with `T034`; map/range/text and structural changes are rejected | `iteration`, `mutable_iteration_writes_each_element_back`, `crates/morrow-cli/tests/collections.rs` |
| JSON | `Json.parse`, `Json.stringify`, `Json.encode`, `Json.decode<T>`, `Json.Null`, typed accessors, `Option` indexing, lexeme-preserving numbers | `json`, `json-decode` |
| JSON null policy | `None` record fields omitted; `Some(Json.Null)` written as null; missing vs null kept; decoding symmetric | `none_is_omitted_from_a_record_but_some_json_null_is_written` |
| Views | `view T` read receivers and parameters; `mut T` write receivers; writes through a read view rejected (`M020`) | `a_read_view_cannot_be_mutated` |
| Embedded assets | `Assets` capability: `exists`, `readText`, `entries`; read-only, no filesystem access; carried by bytecode and fused images | `fused_executable_embeds_assets`, `vm_reads_only_embedded_assets`, `assets` |
| Standard I/O | `std.io`: `input(prompt)` (prompt flush, line strip, EOF panic), `readLine`, `readAll`, `write`, `print`, `println`, `writeln`, `writeLine`, `eprint`, `eprintln`, `flush`; `Stdin`/`Stdout`/`Stderr` capabilities; works in interpreter, VM, fused and WebAssembly with stdin; native refuses with `N001`; forbidden in `pure` | `io`, CLI I/O tests, `std_io` interpreter/VM/WASM tests |
| Standard text | `std.text`: `trim`, `toLower`, `toUpper`, `split`, `splitWhitespace`, `join`, `contains`, `startsWith`, `endsWith`, `replace`, `chars`, `lines`, `bytes`, `encodeUtf8`, `decodeUtf8`, `repeat`, `encodeHex`, `decodeHex`, `encodeBase64`, `decodeBase64`, `codePoints`, `fromCodePoints`, `charAt`; existing `Text` methods stay available, plus Unicode-character-indexed `charAt`, `codePointAt`, `slice`, `indexOf`, `lastIndexOf` returning `Option`; `encodeUtf8` matches `bytes`; `decodeUtf8` accepts `Int[]` or fixed arrays and returns `Result<Text, ParseError>`, rejecting out-of-range values or invalid UTF-8 without panicking; hex accepts upper/lower case, Base64 decode is strict padded canonical, `fromCodePoints` rejects surrogates/out-of-range values, and all decoding returns `Result<Text, ParseError>` without panicking; `TextBuilder` is implemented; all functions are pure; interpreter, VM, fused and WebAssembly agree; native refuses with `N001`; limits: UTF-16, other encodings, Unicode categories/normalization, grapheme clusters and regex | `text-encoding` example, `crates/morrow-cli/tests/text.rs`, `crates/morrow-cli/tests/stdlib_milestone.rs` (6 tests: interpreter/bytecode/standalone VM/fused parity, native refusal, invalid input, Unicode/indexing, TextBuilder, diagnostics), `docs/text.md` |
| Math, random and noise | `std.math`: predeclared constants `PI`, `TAU`, `E` (also `std.math.*`); numeric helpers `abs`, `min`, `max`, `clamp`, `sqrt`, `cbrt`, `pow`, `exp`, `ln`, `log2`, `log10`, `sin`, `cos`, `tan`, `asin`, `acos`, `atan`, `atan2`, `sinh`, `cosh`, `tanh`, `floor`, `ceil`, `round`, `trunc`, `hypot`, `sign`, `lerp`, `inverseLerp`, `remap`, `smoothstep`, `degrees`, `radians`, `isNaN`, `isInfinite`; integer helpers `gcd`, `lcm`, `isPrime`, `factorial`; SplitMix64 random helpers `seed`, `random`, `randomRange`, `randomInt`, `randomBool`, `randomGaussian`, `randomNormal` (fresh seed each run; explicit `seed` is deterministic) (forbidden in `pure`, `E010`); deterministic noise `noise`, `noise2`, `perlin`, `perlin2`, `fbm`, `fbm1`; user declarations shadow unqualified names; same algorithms in interpreter, VM, fused, native C and WebAssembly | `math` example, `crates/morrow-cli/tests/math.rs` (interpreter/bytecode/standalone/VM/fused/native parity, pure checks, error cases), `host_math` unit tests, `docs/math.md` |
| Leniency profiles | Configurable `strict` (default), `slight`, `lenient`, `dynamic` and `fault-tolerant` profiles through `@leniency`, `@implicit_casts`, `@dynamic_values`, `@recoverable_errors` and `@file:` attributes on files, functions, OOP declarations, `extend` blocks/methods, blocks, constants and statements; project `[syntax]` / `[syntax.rules]` configuration; explicit precedence and scope restoration; integer division unchanged by widening; runtime-checked `Json` conversions; `isolate` boundaries with `Result<T, ErrorSet>` that never catch panics. Interpreter, bytecode VM, fused and WebAssembly agree; native direct builds refuse non-strict leniency with `N001` | `crates/morrow-cli/tests/leniency.rs` (11 tests), `morrow` semantics tests, `leniency` example, `docs/leniency.md` |

`&T` is still accepted as a legacy spelling of `view T`, and `..<` as `..`.
New code should use the new spellings.

## Not implemented

| Feature | Status |
|---|---|
| `shape` | Removed from v1. Not in the grammar, not parsed. |
| Inline anonymous record types | Not in 0.4 syntax. A record type is written only as `type Name = { ... }`; structural record values are inferred. |
| `is` | Not in the grammar or operator table. Use `match`. |
| `while let` | Not implemented; only `if let` exists. |
| Iterator / lazy adapters / `.collect()` | Not implemented. Collection transformations are eager; `Set`, `Queue`, `Stack`, `Deque` and `TextBuilder` are built-in, but lazy adapters, collection traits/interfaces and persistent collections are not implemented. |
| Traits and conformance | Trait declarations and `extend T : Trait` are parsed; explicit error (`P0102`). `dyn` is `T091`. |
| User generic types, bounds and aliases | Parsed; explicit error (`T090`). Generic functions and generic methods are implemented; built-in `List`, `Map`, `Set`, `Queue`, `Stack`, `Deque`, `Option` and `Result` are generic types. Trait bounds, const generics and user generic declarations remain future work. |
| Variadics and spread | Implemented: `name: Type...` (canonical) and legacy `...name: Type`; last parameter only, no default/view, binds as `List<Type>`; zero or more arguments; `...value` explicitly spreads a `List<T>` or fixed array; no implicit array unpacking (`T094`); variadic and generic function values rejected (`T092`); methods, module functions and generic variadics supported; constructors/header parameters and variadics in closures rejected; interpreter, bytecode VM, standalone VM, fused and WebAssembly agree; native refuses with `N001`; FFI variadics unsupported; bytecode format minor is 5 (minor 2 added spread expressions, minor 3 added `Ty::Set`, minor 4 added generic/collection/builder type tags, minor 5 added regex/file/iterator/CLI type tags; older minor images remain loadable) | `crates/morrow-cli/tests/variadics.rs`, `examples/variadics.morrow` |
| Multi-dimensional indexing | `m[0, 1]` reports `P0010`; write `m[0][1]`. |
| Array-to-`List` conversion | No implicit conversion; an array stays an array. |
| `extern` / FFI | Parsed as a block and rejected with `P0100` in Morrow source. `native-library` packages can be built, published and downloaded; their `.mh` and C headers are read for docs, types, constants and function signatures in imports and the language server. In `--fused-vm` builds, declared C functions in packaged libraries are called through the runtime FFI for supported signatures (scalars, floats, bool, chars, C strings/returns, `char **`, integer arrays/pointers, `void *` handles, enums as i32, C structs by value in arguments/returns including nested structs/arrays/typedef aliases, struct pointers, struct field access) using embedded target shared libraries and target-resolved layouts; unsupported constructs (unions, bitfields, complex numbers, unresolved layouts, callbacks, variadics) report an explicit call-time error; mutable array write-back and ownership transfer remain unsupported. Outside a VM-fused payload, calling a C function in the interpreter panics with an explicit message, and native/bytecode behavior is unchanged. |
| `static` | Reserved and rejected with `P0101`. |
| Full borrow checker | Views are parameter modes plus direct-root alias checks (`M030`). No lifetimes, no view-returning functions. |
| Copy-on-write | The interpreter and VM copy eagerly; the semantic model is value semantics. The native tier allocates text for the process lifetime. |
| Regions / GC / tasks | Lexical `region`/`scope` blocks only; no collector, scheduler, async or structured tasks. |
| Native backend: non-core features | Refused with `N001`; the fused model covers the full language. |
| Direct machine-code backend | Not implemented. Cranelift is the planned next tier; C11 is the current native backend. |
| Fixed-width bytecode lowering | Not implemented; the image is a structured checked tree (D27). |
| Bytecode as an untrusted sandbox | Images are integrity-checked and capability rules still apply, but the VM is not a security sandbox for hostile bytecode. |
| Source modules and package linking | Project source modules use `[language] oop_mode` (`project`, `file`, `hybrid`; default `hybrid`), logical `package` declarations, project-wide discovery, explicit file/package imports, selected declarations, aliases, brace groups and globs in `morrow check`, `run`, `test`, `lsp` and `morrow build` (native, bytecode and fused). `use` and `import` are synonyms. Project dependencies load with `use`/`import` (source, `.mh` and C headers). Bytecode and fused builds embed multi-file projects and pure-Morrow modules; bytecode rejects C-library imports. Direct native builds compile project types, constants and unqualified functions inside the native core and report `N001` for features outside it. Transitive dependencies are not loaded. |
| Hosted registry and website | Implemented on FreeBuff Sites: the Worker in `hosting/` serves the static website and `/api/v1` with D1 and R2. Limits: FreeBuff free-tier quotas, one hosted region, no email delivery or malware scanning, and preview data is test data. |
| Playground limits | The playground runs the interpreter and bytecode VM in WebAssembly and generates native C, but it cannot compile or run a native executable in the browser because there is no host C compiler. It uses an in-memory `Fs`, empty `Args`, one embedded asset and a fixed `Clock` value. It runs in one Web Worker under the shared 50 million step limit and cannot open multi-file projects or packages. |
| Provenance, transparency logs and vulnerability scanning | Not implemented. Ed25519 package signatures, archive hashes, immutable versions and publisher metadata are implemented. |
| DAP/REPL, header import, FFI | Header import is implemented for `morrow.toml` dependencies in `morrow check`/`run`/`test` and `morrow lsp`; `doc --from-header` renders a header outside a compiler. Runtime FFI exists for packaged C libraries in `--fused-vm` as described above (not arbitrary `extern` blocks). The LSP covers the open file, project sources/packages under the selected OOP mode and direct dependency modules; go-to-definition covers project files and packages, not external dependency archives. Rename and references are not implemented; there is no debug adapter or REPL. |
| `morrow fmt`, `lint`, `repl` | Not implemented; the CLI says so. |
| Transitive dependency install | `morrow pkg install` resolves direct dependencies only; transitive packages are recorded in metadata and shown on the website but not installed automatically. |
| Registry toolchain linker/assembler use | Declared and displayed in `toolchain.toml` and package pages; the built-in native backend does not call linker or assembler components. |
| Cross-compilation CI | Targets and compiler discovery exist. Release workflows build native binaries on Linux x86_64/aarch64, macOS x86_64/aarch64 and Windows x86_64 runners and run the full suite only on Linux x86_64. Cross-compiled Morrow output is not tested. |

## Conformance

- `examples/models.morrow` is the shared core program: checked arithmetic,
  functions, loops, text, interpolation, floats and booleans. It runs through the
  interpreter, the bytecode VM, a fused executable and a native executable with
  identical output (`all_four_execution_models_print_the_same_output`).
- Every runnable manifest program is built as bytecode and compared with its
  expected output under `morrow vm`.
- Targeted fused builds and runtime management are covered by
  `crates/morrow-cli/tests/fused_targets.rs` (15 end-to-end tests with a local
  release server and fixture tar.gz/ZIP archives), `crates/morrow-cli/src/runtime.rs`
  unit tests (8) and `crates/morrow-vm/tests/fused_runtime.rs` (4 tests for the
  standalone `morrowvm` fused loader).
- Native `hello`, `fizzbuzz`, `functions` and `models` are compared with the
  interpreter, as are floats, checked overflow/division, loop shadowing and NUL
  bytes in text. All 73 runnable examples and 28 feature cases pass natively;
  `native_backend_refuses_unsupported_features_instead_of_miscompiling` still
  asserts that an unlowerable construct writes no executable.
- Integer literals do not adapt to `Float` by default; `2.0 + 1`,
  `let n: Float = 1` and `1.0 == 1` are `T030` errors under `strict`
  (`numeric_literals_do_not_adapt_to_float`).
- Leniency profiles, attribute inheritance and restoration, project `[syntax]`
  rules, integer division before widening, dynamic JSON conversion failures,
  `isolate` recovery and panic propagation, VM/fused/test parity and native
  `N001` refusal are covered by `crates/morrow-cli/tests/leniency.rs` and
  `examples/leniency.morrow`.
- A fused executable with a damaged payload reports corruption and exits 1
  (`corrupt_fused_executable_reports_an_error`).
- Program arguments are checked in all runnable models
  (`fused_and_vm_programs_take_the_same_arguments_as_the_interpreter`).
- The type table's start-offset collision is regression-tested implicitly by
  interpolation; the parser now shifts inline expression spans.
- The workspace runs 309 tests: unit tests for each crate, package/semver/
  signature/registry/plugin tests, and end-to-end CLI tests that build and
  execute real artifacts. `crates/morrow-cli/tests/ecosystem_v05.rs` starts a
  real registry server over TCP, publishes, signs, searches, downloads,
  installs online and offline, manages owners and yanking, pins a git
  dependency, and compiles and runs programs with script and Morrow toolchains.
  One CLI test starts `morrow lsp` and exchanges initialize, diagnostics,
  completion, document symbols and shutdown messages over stdio. The
  `morrow-lsp` suite covers project loading from C headers and native Morrow
  path dependencies, registry download and offline cache use, alias and
  unprefixed completion, hover, signature help and manifest-change reloads.
- `tools/check_release.py --tag v0.6.2`, `tools/build_website.py --check`,
  `tools/check_spec.py` and `tools/check_examples.py --historical` pass.
  `hosting/test/wasm.test.mjs` runs the examples through the interpreter and
  bytecode VM, checks their output parity and checks native C generation.
  `hosting/test/unit.test.mjs` and `hosting/test/api.test.mjs` cover the Worker
  helpers and the Worker HTTP API against `wrangler dev`; the latter also runs in
  the `hosted-worker` CI job. `tests/browser/playground.spec.js` runs six
  Playwright tests in the `browser` CI job. The official library projects pass
  `morrow test` and their packages pass `morrow inspect --list --verify`.

## How to check the claims

```bash
cargo fmt --all -- --check
cargo build
cargo test --workspace
python3 tools/check_spec.py
python3 tools/check_examples.py --historical

./target/debug/morrow run examples/wordcount.morrow
./target/debug/morrow run examples/args.morrow alpha beta
./target/debug/morrow test examples/tests.morrow

./target/debug/morrow build --bytecode examples/hello.morrow -o hello.mbc
./target/debug/morrow vm hello.mbc

./target/debug/morrow build --fused examples/assets.morrow \
    --asset examples/words.txt -o assets-app
./assets-app

./target/debug/morrow build examples/fizzbuzz.morrow -O2 -o fizzbuzz
./fizzbuzz

./target/debug/morrow target list

# inside a project with morrow.toml:
./target/debug/morrow package .
./target/debug/morrow inspect <name>-<version>.mpk --list --verify
./target/debug/morrow doc --json examples/functions.morrow

# ecosystem flow (two terminals or background the server):
./target/debug/morrow registry serve --root /tmp/morrow-registry --bind 127.0.0.1:8787 --website website
MORROW_HOME=/tmp/morrow-home ./target/debug/morrow pkg register --username demo --password 'demo-pass-1' --registry http://127.0.0.1:8787
MORROW_HOME=/tmp/morrow-home ./target/debug/morrow pkg publish examples/morrow-library --registry http://127.0.0.1:8787
MORROW_HOME=/tmp/morrow-home ./target/debug/morrow pkg search geometry --json

# hosted website worker (Node 20 or newer):
node --test hosting/test/unit.test.mjs
npx wrangler dev --config hosting/wrangler.jsonc --port 8788   # separate terminal
MORROW_TEST_BASE=http://127.0.0.1:8788 node --test hosting/test/api.test.mjs

# playground compiler (WebAssembly):
python3 tools/build_wasm.py
node --test hosting/test/wasm.test.mjs

# browser tests (Playwright; needs the Chromium browser once):
npm ci
npx playwright install chromium
npm run test:browser
```

`tools/check_examples.py` reads `examples/manifest.tsv`, compares exact stdout
with `examples/expected/*.out`, and with `--historical` type-checks the v0.1
programs without running them.

## Repository layout

- `crates/morrow-syntax` — lexer, AST, parser.
- `crates/morrow-semantics` — types and checker.
- `crates/morrow-interpreter` — runtime, JSON codec, assets, test runner.
- `crates/morrow-bytecode` — image format, validation, fused container.
- `crates/morrow-vm` — image loading and execution.
- `crates/morrow-native` — targets, C emitter, toolchain driver.
- `crates/morrow-diagnostics` — codes, spans, rendering.
- `crates/morrow-lsp` — the `morrow lsp` language server.
- `crates/morrow-package` — `.mpk` container, manifests, semver, signatures, headers and docs.
- `crates/morrow-registry` — file-backed registry storage, accounts, API and HTTP server.
- `crates/morrow-cli` — the `morrow` command, package and registry commands, toolchains and plugins.
- `crates/morrow-wasm` — WebAssembly entry point and JSON bridge for the online playground.
- `crates/morrow-vm` also builds the standalone `morrowvm` binary; `crates/morrow-lsp` builds `morrow-lsp`.
- `website/` — static single-page website served by the registry; data is generated by `tools/build_website.py`. Contains the vendored Monaco Editor (`vendor/monaco/`) and the playground module (`wasm/morrow.wasm`).
- `hosting/` — FreeBuff Sites Worker for the hosted website and registry API, local Wrangler config and Node tests.
- `tests/browser/` — Playwright browser tests and a small static test server; `package.json`, `package-lock.json` and `playwright.config.js` configure them.
- `site-manifest.json` — FreeBuff Sites deploy manifest (Worker modules, compatibility date, website assets).
- `tools/` — `check_spec.py`, `check_examples.py`, `build_website.py`, `check_release.py`, `build_release_metadata.py`.
- `.github/workflows/` — `ci.yml` and `release.yml`.
- `editors/vscode` — the VS Code extension (TextMate grammar, LSP client, run
  commands).
- `editors/zed` — the Zed extension, with a tree-sitter grammar in
  `editors/tree-sitter-morrow`.
- `docs/editors.md` — setup and limits for both extensions.

`examples/` has 63 current programs, all listed in
`examples/manifest.tsv`. 61 run with their expected output, `tests.morrow` runs
in test mode, and `examples/assets.morrow` is type-checked there and built with
an embedded asset in the CLI tests. `examples/v0.1/` keeps the 10
previous programs as history; it is not part of the current example set.

## Explicitly unsupported (by design)

Implementation inheritance, token macros, implicit numeric conversion,
truthiness, assignment as an expression, `static mut`, a stable language ABI,
and a second syntax for `&T` beyond the legacy spelling are absent from Morrow
by design.

### Standard-library expansion (23 December 2026, unreleased)

- **`std.core`:** `Option` adds `okOr`, `contains`, `mapOr`, `zip`, `or`,
  `expect`, `inspect`; `Result` adds `unwrap`, `expect`, `mapOr`, `or`,
  `inspect`; `Range` adds `isEmpty`, `values`, `iter`, `first`, `last`;
  `std.core.toText/typeName/identity/compare`; `Int`/`Float`/`Bool`/`Char`
  conversion and classification methods; `String` indexing and math helpers
  return safe `Option` results.
- **Lazy `Iterator<T>`:** built-in lazy iterator with `Iterator.new/of`, `next`,
  `peek`, `map`, `filter`, `take`, `skip`, `takeWhile`, `dropWhile`,
  `enumerate`, `chain`, `zip`, `flatMap`, `collect`, `toList`, `toSet`,
  `toQueue`, `toStack`, `toDeque`, `count`, `forEach`, `fold`, `reduce`, `any`,
  `all`, `find`, `first`, `last`, `min`, `max`, `sum`, `product`, `join`;
  `iter()` on every collection, map, set and range.
- **`std.text` and regex:** Unicode-safe `Text` methods (`byteLen`, `trimStart`,
  `trimEnd`, `reverse`, `repeat`, `padStart`, `padEnd`, `capitalize`,
  `replaceFirst`, `stripPrefix`, `stripSuffix`, `count`, `words`, `isBlank`,
  `parseFloat`, `iter`), `TextBuilder.appendInt/appendFloat/appendBool`,
  URL/UTF-16/byte-level hex and Base64 encodings and a dependency-free `Regex`
  engine (`Regex.new`, `pattern`, `groupCount`, `isMatch`, `find`,
  `findIndex`, `findAll`, `replace`, `split`, plus `std.text.regex*`).
- **`std.collections`:** aggregate and algorithm helpers on `List`, `Map`, `Set`
  (`sum`, `product`, `min`/`max`/`minBy`/`maxBy`, `partition`, `groupBy`,
  `distinct`, `zip`, `enumerate`, `windowed`, `sortedDescending`,
  `sortDescending`, `binarySearch`, `intersperse`, `flatten`, `getOrInsert`,
  `mapKeys`, `invert`, `isDisjointFrom`) and the pure `std.collections.*`
  functions `zip`, `enumerate`, `flatten`, `unique`, `groupBy`, `partition`,
  `binarySearch`, `sort`, `sortBy`, `reverse`, `intersperse`.
- **`std.io`/`std.fs`:** `std.io.ask`/`readInt`; `Fs` gains byte/text read and
  write, append, `File` streaming handles (`openRead/openWrite/openAppend`,
  `readLine/readAll/readBytes/write/writeLine/writeBytes/flush/close/isClosed`),
  directories (`createDir/createDirAll/listDir/walk/removeDir/removeDirAll`),
  `copy`, `rename`, `removeFile`, `size`, `modifiedMillis`, `isFile`/`isDir`,
  read-only permissions; pure path helpers `std.fs.join`, `normalize`,
  `resolve`, `isAbsolute`, `parent`, `fileName`, `fileStem`, `extension`,
  `components`, `separator`.
- **`std.data`:** `std.data.parseCsv/parseCsvWith/formatCsv/formatCsvWith`,
  `parseToml/formatToml`, `parseXml/formatXml` (JSON tree shape) and
  `Json.isValid`; malformed input returns `ParseError`/`JsonError`.
- **`std.math`, `std.time`, `std.sys`:** `std.math.log`, `fract`, `wrap`,
  `roundTo`, `approxEqual`, `moveTowards`, `shuffle`, `randomChoice`; standalone
  calendar/duration helpers in `std.time` (`formatIso`, `parseIso`,
  `formatDuration`, `isLeapYear`, `daysInMonth`, `fromParts`, `startOfDay`,
  `year`...`millisecond`, `weekday`, `dayOfYear`) and `Clock.sleep`,
  `monotonicMillis`, `nowMillis`, `nowSeconds`; `Env` (`get`, `getOrElse`,
  `contains`, `entries`), `System` (`osName`, `arch`, `family`,
  `pathSeparator`, `lineSeparator`, `executablePath`, `currentDir`,
  `tempDir`), `Process` (`run`, `exit`, `id`) with `ProcessOutput`
  (`exitCode`, `success`, `stdout`, `stderr`), `Args` extras (`all`, `isEmpty`,
  `contains`, `first`), and `std.sys.*` platform helpers.
- **`std.cli`:** `ArgParser`/`ParsedArgs` (flags, options, repeatable options,
  positionals, subcommands, help, validation errors), interactive
  `std.cli.confirm` and `std.cli.select`, ANSI styling helpers, `table`,
  `progressBar`, `spinner`, line/screen clearing and cursor movement.
- **Architecture:** all new functions are evaluated by the shared
  `morrow-interpreter` runtime over the checked AST, so interpreter, bytecode
  VM, standalone VM, fused executables and WebAssembly agree without new
  bytecode instructions. Bytecode format minor 5 appends the six new `Ty`
  variants. Built-in error enums `ParseError`, `JsonError`, `IOError` and
  `OutOfRange` are constructible in source.
- **Tests/examples/docs:** `crates/morrow-cli/tests/stdlib_expansion.rs`
  (9 tests: four-model parity for core/text/collections/iterators/regex,
  data/time/sys/cli parity, filesystem streams and errors, path helpers,
  env/process/system/clock/args parity, interactive prompts, purity/
  mutability/type diagnostics, runtime edge cases, native `N001` refusals),
  LSP builtin docs test (41 LSP tests), new examples `iterators`, `regex`,
  `data-formats`, `cli-tool`, `time`, `file-streams`, `paths`, `system`
  (72 current examples, 10 historical), new guides `docs/iterators.md`,
  `docs/regex.md`, `docs/data.md`, `docs/fs.md`, `docs/time.md`,
  `docs/sys.md`, `docs/cli-apps.md`.
- **Native backend:** new types (`Regex`, `File`, `Iterator`, `ArgParser`,
  `ParsedArgs`, `ProcessOutput`), new namespace functions and new capabilities
  remain explicit `N001` refusals; the scalar native core is unchanged.
- **Remaining limits:** no user traits/interfaces, user generic types/aliases,
  const generics, closures with mutable capture, streaming CSV/TOML/XML
  parsers, time zones, asynchronous processes/signals, collection hashing or
  persistent collections.

## Generics, traits and standard-library completion (24 December 2026)

- **Generic type system:** user generic classes (`class Box<T>`), generic type
  aliases (`type IntBox = Box<Int>`), multiple type parameters, nested generic
  types, generic functions and methods with explicit type arguments or
  inference, trait bounds (`<T: ToText>`), substitution and checking of type
  parameters, and diagnostics for wrong arity and missing bounds. The parser
  resolves generic class self types and infers generics on `extend Box<T>`.
- **Traits and protocols:** parsed `trait` declarations with required and
  default methods, `extend Target : Trait` implementations (including generic
  targets and record/enum targets), supertraits, multiple bounds, default
  method dispatch and conflict/missing-method checks. Predeclared traits:
  `Equatable`, `Comparable`, `ToText`, `Hash`, `Clone`, `Default`, `Iterable<T>`,
  `Iterator<T>`, `Serializable`, `Reader`, `Writer`. Primitive values satisfy
  the structural built-in protocols; user types satisfy them through trait
  implementations or matching methods.
- **Collections and iterators:** protocol-driven iteration (`Iterable.iter`,
  `Iterator.next`) for built-in and user iterable types, lazy adapters,
  `collect`/`toList`/`toSet`, generic bounded algorithms (`largest<T:
  Comparable>`), Comparable-based sorting, and hashing/equality paths for
  `Map`/`Set`. Existing collection semantics and APIs are preserved.
- **Standard-library modules:**
  - `std.crypto`: SHA-1/256/512, HMAC-SHA-256, CRC-32, OS random, hex/constant-time comparison, dependency-free.
  - `std.io`/`std.fs`: `Reader`/`Writer` traits, `BufferedReader`, `BufferedWriter`, memory reader/writer, stream adapters, temp files/dirs, richer metadata and permissions, symlinks, directory walking.
  - `std.data`/`std.text`: JSON-lines streaming, CSV row streaming, XML/TOML helpers, UTF-16/UTF-32/URL codecs, NFC/NFD normalization, accent removal, Unicode character classification, extra regex helpers, generic `serialize`/`deserialize`.
  - `std.time`/`std.sys`: `Duration` and `DateTime` values, arithmetic, parsing/formatting and UTC offset helpers, environment mutation, `spawn`/`runPipeline` child processes with piped input/output.
  - `std.concurrent`: `Channel<T>`, `Mutex<T>`, `AtomicInt`, `TaskQueue`, parallel map and worker reporting (cooperative deterministic runtime).
  - `std.net`: real TCP stream/listener and UDP sockets on native hosts; WebAssembly reports `NetError.Unsupported`.
  - `std.reflect`, `std.debug`, `std.test`, `std.bench`: runtime type/field inspection, assertions, dumps, call-stack traces, test helpers, timers and benchmarks.
  - `std.db`: in-memory and JSON-backed document database with tables, ids, queries, updates, deletes and JSON export.
  - `std.media`: RGBA images, pixel operations, PPM/BMP codecs, WAV encoding/decoding and sample inspection.
  - `std.gui`: headless cross-platform widget tree, layout boxes, hit testing, events, text and SVG rendering architecture.
- **Native compiler:** trait declarations no longer refuse; `extend` trait
  implementations are statically dispatched on records/classes, default trait
  methods (user and built-in `Comparable`/`Equatable`) are materialized per
  target type, and primitive values support the built-in protocol methods
  (`toText`, `compare`, `equals`, `lessThan*`, `clone`, `hash` for numbers).
  Generic types/functions, throwing functions, `Result`, closures with
  capabilities and the extended standard-library types still report explicit
  `N001`.
- **Conformance:** 75 example entries (73 runnable) and 28 feature cases.
  Interpreter, bytecode VM and fused VM pass all runnable examples and all
  feature cases. Native passes 29/73 runnable examples and 11/28 feature cases,
  including `traits-static-dispatch`; all remaining cases report documented
  `N001` diagnostics with zero mismatches.
- **Incomplete modules/limits:** full time-zone database; async networking
  and scheduler; SQL/driver-backed `std.db`; platform-native windowing/rendering
  for `std.gui`; full XML/TOML streaming parsers; and generic reflection
  metadata.

## Native backend parity and v0.7.0 (24 December 2026)

- **Native lowering:** generic functions and methods are monomorphized on
  demand into cached concrete C helpers; generic classes and structs are
  pre-specialized from the checker type table; class constructors, `init`
  blocks and auto-parameter fields are inlined; recursive payload enums are
  pre-registered and boxed; throwing functions, `Result`, variadics and spread,
  traits, collections, iterators, capabilities, file I/O, data formats,
  time/system/CLI helpers, regex and `Json` are emitted against generated C11
  runtime helpers.
- **Correctness fixes:** `Map.remove` returns `Option<V>` with the removed
  value; struct-list element field assignment uses lvalues; iterator `zip`
  receiver typing and `Int.toText`/scalar method result types are corrected;
  tuple and structural-record conversion handles equal field layouts; list
  constructor inference and closure result inference match the checker.
- **Conformance:** 75 manifest entries (73 runnable, one test-runner, one
  compile-only check) and 28 feature tests. Interpreter, bytecode VM, fused VM
  and native pass 73/73 runnable examples and 28/28 features with exact output;
  there are no native `N001` limitations in the conformance inventory.
- **Release:** version 0.7.0 updates the workspace, CLI runtime tag, VS Code and
  Zed extensions, changelog, website documentation data, stable snapshot and
  WebAssembly playground; the generated conformance inventory and backend docs
  are synchronized with the verified results.
