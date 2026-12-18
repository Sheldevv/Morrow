# Architecture

Morrow has **one front end and five execution models**. The lexer, parser, type
checker and diagnostics are shared by all of them. Nothing is re-implemented per
backend, so a program cannot get two different meanings depending on how it is
run.

```text
source (UTF-8)
  -> lexer                         tokens + spans            morrow-syntax
  -> parser                        AST                       morrow-syntax
  -> checker                       symbols, types, errors    morrow-semantics
       |
       +--> interpreter            values and execution      morrow-interpreter
       |
       +--> bytecode encoder       checked image (.mbc)      morrow-bytecode
       |      |
       |      +--> VM              decode, validate, run     morrow-vm
       |      |
       |      +--> fused build     VM binary + payload      morrow-bytecode + CLI
       |
       +--> C emitter              C11 source                morrow-native
              |
              +--> C compiler      machine-code executable   system toolchain
```

The interpreter is the semantic reference. The VM runs the same checked program
through the same runtime; the native backend must agree with both on the shared
core. `tests/cli.rs` checks that agreement by running the same program through
all four original models and comparing exact output; `--fused-vm` executes the
same VM payload through a prebuilt target runtime.

Around that pipeline sits the ecosystem:

```text
source -> parser -> checker -> bytecode image -> .mpk package
                                  |                 |
                                  |                 +-- resources, headers, docs,
                                  |                     native libraries, dependencies
                                  +-- VM / fused executable

project manifest (morrow.toml) -> package builder -> .mpk
                                      |
                                      +-- local path or registry dependency
                                      +-- nested or extracted dependency
```

An `.mpk` is a versioned container with a manifest, a random-access entry index
and per-entry SHA-256 hashes. It is not a ZIP. The container is independent of
the `.mbc` payload: a package can carry code, resources, headers or native
libraries, and the VM still validates the same image bytes. See
[spec/26](spec/26-ecosystem.md).

## Crates

| Crate | Responsibility |
|---|---|
| `morrow-diagnostics` | `Span`, `Diagnostic`, severity, source excerpt renderer |
| `morrow-syntax` | lexer, AST, recursive-descent parser |
| `morrow-semantics` | symbol collection, type resolution, checking, expression types |
| `morrow-interpreter` | tree-walking evaluator, built-ins, embedded assets, test runner |
| `morrow-bytecode` | versioned image format, validation, checksum, fused container |
| `morrow-vm` | image loading, compatibility checks, execution |
| `morrow-native` | target table, C emitter, C toolchain driver, optimisation levels |
| `morrow-package` | `.mpk` container, manifests, semver, Ed25519 signatures, dependency views, headers, docs |
| `morrow-registry` | file-backed registry state, accounts and tokens, publishing, search, reports, HTTP API, static website serving |
| `morrow-lsp` | JSON-RPC transport, document symbols, completion, hover, hints, semantic tokens; `morrow-lsp` binary |
| `morrow-cli` | command dispatch, build modes, projects, package and registry commands, prebuilt runtime download/cache/extraction (`runtime.rs`), toolchains, plugins, rendering |
| `website/` | static single-page website: docs, packages, account dashboard, downloads, community |
| `tools/` | specification, example, website-data and release validation scripts |

The language server is a second consumer of the syntax trees and the checker,
not a second front end. It keeps one checked document in memory, publishes the
checker's diagnostics, and answers editor requests from the same AST. `morrow
lsp` is the process; `editors/vscode` and `editors/zed` are clients.

## One checked image, four models

### Interpreter

`morrow run file.morrow [args...]` parses, checks and evaluates the AST directly.
It is the fastest path from an edit to a result and the reference for every
semantic question. It also backs `morrow test`, `morrow doc` and `morrow audit`.

### Bytecode and VM

`morrow build --bytecode` encodes the checked program, the expression type table
and any assets into a versioned image (`MBC1`). `morrow vm image.mbc` decodes it,
checks the format version, length and FNV-1a checksum, validates structure, and
executes it. The VM never parses source and never repeats type checking.

The image is a **structured bytecode**: one typed instruction tree per function,
not fixed-width stack instructions. This is a deliberate trade. It lets the VM
and the interpreter share one evaluator, so they cannot drift while the language
is still moving. A fixed-width lowering (with a verifier and a register or stack
machine loop) is future work; the container, versioning, validation and
compatibility rules are already stable enough to keep.

The format is little-endian and uses fixed-width integers. The header holds a
magic string, major and minor version, flags, checksum and payload length. The
major version must match exactly; an older minor version is accepted, a newer
one is rejected. Limits: 256 MiB payload, 64 MiB per asset, 4096 assets.

### Native

`morrow build file.morrow` emits C11, then drives the system C compiler
(`cc`, `gcc`, `clang`, `<triple>-gcc`, or a path from `--cc` /
`MORROW_CC_<TARGET>`). The result is a normal machine-code executable with no
Morrow VM and no source file. `-O0`, `-O1`, `-O2`, `-O3`, `-Os` and `-Oz` map to
the C compiler; `--target` selects one of the declared targets.

The direct native tier covers a documented core: `Int`, `Float`, `Bool`, `Text`,
functions, literal constants, bindings, assignment, checked integer arithmetic,
comparison, `if`, `while`, range `for`, `break`, `continue`, `return`,
`print`/`eprintln`/`panic`/`assert`, and interpolation. Anything outside that set
is refused with `N001` and a pointer to `--fused`; it is never compiled with
different behaviour.

Why C: it is a stable, auditable target that exists almost everywhere and gives
cross-compilation without writing an instruction selector per architecture. The
cost is that code quality and target support follow the C compiler. A direct
machine-code backend (Cranelift) is the next step, and the conformance suite is
the contract it must meet.

### Fused executable

`morrow build --fused` writes the VM host executable with the checked image and
its assets appended, then a 40-byte footer (payload length, checksum, base
offset, magic). Running the result detects the footer and executes the payload;
all command-line arguments go to the Morrow program. This is the LÖVE-style
model: one file that runs without Morrow installed. Both the compiler CLI
(`morrow`) and the standalone VM (`morrowvm`) implement the loader and carry
the `MORROW-FUSE-IDLE` marker.

With explicit targets (`--fused --target NAME`, repeatable, or `--target all`),
`morrow-cli` uses the prebuilt-runtime pipeline instead of copying the running
compiler: the source compiles once to an MPK image, and for each of the five
official targets the runtime manager (`morrow-cli/src/runtime.rs`) resolves the
matching `morrowvm-*` archive from GitHub release metadata (default tag
`v<version>`), verifies release checksums, extracts it safely, and caches it
under `<cache>/runtimes/<tag>/<target>/` with an atomic `current.json` pointer.
`fuse_runtime_executable` validates the MPK decode and the runtime marker,
rewrites `MORROW-FUSE-IDLE` to `MORROW-FUSE-HOST`, strips only a host-target
runtime, and appends the same payload and footer. Foreign runtimes are never
executed or stripped. Multi-target output defaults to
`dist/<target>/<app>[.exe]`; a single failed target does not stop the others.
`morrow build --fused-vm` is a distinct mode that always uses this prebuilt
runtime pipeline, requires the v0.6.1 `MORROW-VMFUSE-1` runtime marker, and
never invokes a C compiler. For C-library applications it embeds each
dependency's matching `native/<platform>/` shared library and a JSON C ABI
manifest as reserved MPK assets (under `__morrow_native/`). At startup the
runtime extracts reserved libraries and application assets into a private
0700 temporary directory, loads the libraries with `dlopen`/`LoadLibrary` and
calls exported functions through a small ABI dispatcher (`morrow-interpreter`
`ffi.rs`: x86_64 SysV, Windows x64 and AArch64). The manifest descriptor is
derived from the C headers by `morrow-package`; unsupported signatures (structs
by value, callbacks, variadic calls, non-char pointer returns) fail explicitly.
Libraries and temporary files are unloaded and removed when execution ends.
The existing `--fused` C-library path stays native: explicit targets report a
non-VM-fused native build, select each dependency's library from its matching
`native/<platform>/` directory, and fail clearly when that directory is missing
instead of linking another platform's archive. Missing cross compilers are
native backend errors; a packaged shared library is used as a fallback when a
static link fails.

The fused image is the same VM and the same `.mbc` payload as the standalone
model, so there is no third execution engine. The host copy is stripped of debug
information before the payload goes in, which removes symbols and reduces the
size reported by the build. The copy also has its
`MORROW-FUSE-HOST` marker
rewritten in read-only data, so a program whose payload was removed by `strip`,
`upx` or a section-only copy reports that and exits 1 instead of starting the
compiler or printing VM usage. Trailing data is ignored by ELF, PE and Mach-O
loaders; code signing on macOS would need the payload appended before signing,
which this build does not do. Runtime releases older than v0.6.0 lack the
fused-host marker and are rejected; the five published targets are the only
supported targets.

## Shared contracts

1. **No unchecked execution.** No model evaluates a program with error
   diagnostics. `morrow build`, `morrow vm` and `morrow run` all check first.
2. **One semantic reference.** The interpreter defines behaviour. The VM runs
   the checked tree; the C backend must match the shared core.
3. **Spans everywhere.** Every item, statement, expression, type and pattern
   carries a byte span. Interpolation spans are shifted onto the source so a
   parent and its first child never share a start offset.
4. **One error model.** A function declared `fn f(...) -> T throws E` has a call
   of type `T`. Failure is a typed signal, checked against the caller's `throws`
   set. `Result<T, E>` is separate explicit data; `?` unwraps it and checks its
   errors. `catch` handles both.
5. **Authority is a parameter.** A capability can only be obtained from `main`'s
   parameters. `Assets` is a read-only capability over embedded resources; it
   cannot see the filesystem. No library function can create authority.
6. **Bounded execution.** The shared runtime caps evaluation steps (50 million),
   nested calls (512) and range length (10 million). These are safety rails for
   untrusted input, not language semantics.

## Checking and the type table

The checker is two-phase: register and resolve declarations, then check
constants, defaults, contracts and bodies. Move checking is conservative (a
non-`Copy` value passed by value is moved; a later read is `M010`). Write views
require a mutable place (`M020`). Match exhaustiveness covers booleans, `Option`,
`Result` and user enums.

Expression types are recorded by the expression's **start byte offset**. That
key is ambiguous for a parent and its first child (`a + b` and `a` both start at
`a`), so the table is a hint for the interpreter's leading-dot variants and empty
containers, and never the only source of truth. The native backend resolves
types from bindings, signatures and operators, using the table only as a
fallback.

## Runtime

Values are owned trees (`Text`, `List`, `Map`, structs, records, enums).
Assignment copies. `mut` parameters are passed by copy and written back to the
caller's place after the call, including on error or early return. Control flow
uses a private `Signal` type: `Error`, `Panic`, `Return`, `Break`, `Continue`.
`defer` blocks are stored per scope and run in reverse order on every exit path.

`Assets` values are read-only maps of names to bytes carried by the image. The
interpreter and VM expose `exists`, `readText` and `entries` on the capability.

## Dependencies

The front end and runtime use no compiler framework. The syntax tree and type
table derive `serde`; the image format uses `bincode`. Package tooling adds
`serde_json`, `toml`, `sha2` and `flate2`; these are CLI/library dependencies,
not VM runtime dependencies. No compiler framework is linked into any output. The alternative — a hand-written encoder for the whole
AST — was rejected because a format bug there is a correctness and security
risk, while `serde` + `bincode` is widely audited and stable. Encoding is
fixed-width little-endian; the header carries the format version, so a future
lowering can replace the payload without ambiguity.

## Ecosystem architecture

Package, registry and toolchain code builds on the same compiler front end and
`.mpk` container:

- **Package layer** (`morrow-package`): manifest parsing and validation,
  semantic versions and requirements, deterministic `.mpk` building/reading,
  safe extraction, generated headers and docs, and Ed25519 detached signatures
  (`morrow-signature-v1`). The archive SHA-256 used by registries, lockfiles and
  signatures is the hash of the complete `.mpk` file; the internal package hash
  (bytes 112–144 of the header zeroed) detects corruption. `morrow pkg verify`
  checks both.
- **Registry layer** (`morrow-registry`): state is held in memory behind a
  mutex and persisted as JSON files plus per-package archives under `--root`.
  The HTTP server accepts connections on a thread each, dispatches `/api/v1`
  routes, and serves the website directory for other paths with a single-page
  app fallback and path traversal checks. Passwords use PBKDF2-HMAC-SHA256 with
  random salts; API tokens are random and stored as SHA-256 hashes. The CLI and
  website are two clients of the same API.
- **CLI package layer** (`morrow-cli`: `registry.rs`, `pkg.rs`): resolves
  dependencies from path, git or registry sources; maintains `morrow.lock` and
  the project cache `.morrow/packages/`; reuses a shared cache under the user
  cache directory; supports `--offline`; and implements accounts, publishing,
  signatures, search and reports. Registry and git dependencies are verified
  against the lockfile hash/commit. Path dependencies are rebuilt from source.
- **Toolchains** (`morrow-cli`: `toolchain.rs`): a `toolchain.toml` declares
  components (`compiler`, `vm`, `linker`, `assembler`, `sdk`), each implemented
  in Morrow, as a native executable or as a script. Selection is explicit
  (`--toolchain`) or by project pin (`[toolchain] use`). Every component run
  requires the `execute` permission and a matching project grant. A nested
  `morrow build` or `morrow run` sees `MORROW_TOOLCHAIN_ACTIVE` and does not
  auto-select the pinned toolchain again, which prevents wrapper compilers from
  recursing.
- **Website** (`website/`): static HTML/CSS/JavaScript. Documentation and API
  data are generated into `website/data/*.json` by `tools/build_website.py`;
  package, account and community pages call `/api/v1`; downloads call the
  GitHub Releases API and read `release-metadata.json` and `SHA256SUMS` assets.
  No release data is duplicated in the repository.
- **Release automation** (`.github/workflows/`): CI builds and tests Linux,
  macOS and Windows; the release workflow validates the tag against
  `Cargo.toml` and `CHANGELOG.md`, builds native binaries per platform, runs
  smoke tests, writes `SHA256SUMS` and `release-metadata.json`, and publishes a
  GitHub Release.

Known architectural limits: dependency resolution is one level deep, the
registry is a single-process file store without TLS termination, and packaged
Morrow libraries cannot be imported by the checker yet.

## CLI

`morrow run` prints diagnostics to stderr and program output to stdout. Compile
errors exit 1, panics exit 101, usage errors exit 2, success exits 0.
`morrow test` runs each `@test` function in a fresh interpreter. `morrow build`
writes native, bytecode or fused output; `morrow vm` runs an image; `morrow
target list` prints the target table and the compiler found for each entry.
