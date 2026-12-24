# Command reference

Every command is a subcommand of `morrow`. Run `morrow help` for the short
list, `morrow pkg --help` for package commands and `morrow toolchain --help`
for toolchains. Exit codes: `0` success, `1` compile/runtime/operation failure,
`2` usage error.

## Common commands

```bash
morrow new NAME [--lib|--native-library|--toolchain]
morrow init
morrow run [FILE] [ARGS...]        # check and interpret (default src/main.morrow)
morrow check [FILE]                # parse and type-check only
morrow test [FILE]                 # run every @test function
morrow build [FILE] [options]      # native executable (default)
morrow build --bytecode [FILE]     # portable .mbc image
morrow build --fused [FILE]        # legacy host-fused executable
morrow build --fused --target linux-x86_64 [FILE]   # prebuilt MorrowVM runtime
morrow build --fused --target linux-x86_64 --target windows-x86_64 [FILE]
morrow build --fused --target all [FILE]            # all five runtime targets
morrow vm FILE|PKG [ARGS...]       # run an image or a package
morrow clean                       # report output and runtime cache paths
morrow doc [FILE] [--json]         # print the public API or a .mh header
morrow doc --from-header FILE      # render a header without source
morrow audit [FILE]                # list capabilities and unsafe blocks
morrow target list                 # native and MorrowVM targets, archives, compilers
morrow target show NAME            # details for one native or runtime target
morrow version                     # print the version
morrow lsp                         # language server on stdin/stdout
```

`morrow doc --json FILE` prints a machine-readable `.mh` header.

`morrow run`, `morrow vm` and fused executables inherit standard input and
flush pending output before `input()` or `readLine()` waits, so interactive
programs work in a terminal and with pipes. Use `morrow run app.morrow <
input.txt` or `printf 'Ada\n' | ...`. See [io.md](io.md) for the `std.io`
functions and stream capabilities.

Not implemented yet: `fmt`, `lint` and `repl`. They print a message and exit 2.

## Project organization and imports

`morrow check`, `morrow run`, `morrow test` and `morrow lsp` follow
`[language] oop_mode` in `morrow.toml` (`project`, `file` or `hybrid`; default
`hybrid`). They load direct dependencies and all project source files under
`src/`, resolve logical `package` declarations and check imports with the same
module loader. See [modules.md](modules.md) for the full rules.

```morrow
package game

import game.entities as entities   // namespace alias
import game.entities.*             // package contents
import entities.{player, enemy}    // file imports (file mode)

fn main() {
    let p = entities.Player { health: 10 }
    print(p.health)
}
```

`use` and `import` are synonyms. Selected declarations
(`import game.entities.Player`), braces, per-item aliases and globs work in one
resolver. `morrow lsp` uses the same project loader and reloads when
`morrow.toml` or a project `.morrow` source changes.

The dependency API surface is built from Morrow source, `.mh` headers or C
header declarations (types, constants, function signatures, parameters and
attached comments). Path dependencies are read from their directory; `.mpk`
packages come from `.morrow/packages`, the shared cache, or the registry, which
is queried and cached on demand.

Native `morrow build` compiles imported library modules and links packaged C
libraries (headers and the library for the target platform). Bytecode builds
embed pure-Morrow library modules; they refuse modules that bind C functions,
because the standalone VM cannot call C. For a C-library program, `morrow build
--fused` without explicit targets builds a standalone native executable with
the same sources and assets. `morrow build --fused-vm` embeds packaged target
shared libraries in the MPK and calls them through the runtime FFI (see below).
When a program imports a C library, `morrow run` builds a native executable in
a temporary folder, runs it and removes the folder.
`morrow run --native` and `morrow run --bytecode` force a mode; `--release`,
`--opt`, `--cc` and `--target` customize the temporary native build. See
[libraries.md](libraries.md).

## Build options

| Option | Meaning |
|---|---|
| `-o, --output PATH` | write the artifact here; with multiple fused or VM-fused targets, the output root directory |
| `--release` | same as `-O2` |
| `-O0 -O1 -O2 -O3 -Os -Oz` | optimisation level (default `-O0`) |
| `--target NAME` | native target from `morrow target list`; with `--fused` or `--fused-vm`, repeatable MorrowVM target (`linux-x86_64`, `linux-aarch64`, `macos-x86_64`, `macos-aarch64`, `windows-x86_64`, or `all`; `--fused` also accepts legacy `host`) |
| `--runtime-tag TAG` | MorrowVM release tag to download (default `v0.7.0`; env `MORROW_RUNTIME_TAG`) |
| `--offline` | build with cached MorrowVM runtimes only; never use the network |
| `--no-download` | do not download missing MorrowVM runtimes |
| `--toolchain NAME[@VERSION]` | use an installed toolchain for this build or run |
| `--cc PATH` | C compiler for the native backend |
| `--emit-c PATH` | keep the generated C source |
| `--asset PATH` | embed one asset (repeatable; native, fused, fused-vm or bytecode) |
| `--assets DIR` | embed a directory (repeatable; native, fused, fused-vm or bytecode) |

Native builds embed assets and extract them to a temporary folder at startup,
so the executable does not need the asset folder beside it. Bytecode images
expose assets through the `Assets` capability. `--release` and `-O*` select the
C compiler optimisation level for native builds and the C-library native
fallback; pure bytecode and VM-fused images are not optimised by those flags.
Bytecode is target independent, so `--target` and `--cc` apply to native or
fused builds as described below. A native build needs a C11 compiler;
`--fused-vm` never invokes one and rejects `--cc` and `--emit-c`. A native
build writes nothing when it refuses a construct with `N001`.

`--toolchain` on `morrow build` applies to native builds and calls the
toolchain's compiler. On `morrow run` it calls the toolchain's VM with a
temporary `.mbc` image. Without the flag, a `[toolchain] use` pin in
`morrow.toml` is used if present and granted.

## Prebuilt MorrowVM targets and fused builds

For a pure-Morrow application, `morrow build --fused --target NAME` uses the
pipeline `source -> MPK bytecode image -> prebuilt target MorrowVM runtime ->
fused standalone executable`. The compiler:

1. Parses and validates every requested target before reading or compiling the
   source. Unknown targets and mixed runtime/native target lists exit with code
   2. It compiles the MPK image once for the whole invocation.
3. It obtains the matching `morrowvm-*` runtime for each target (from valid
   cache or by download), then appends the MPK payload with the standard
   `MORROW-FUSED-1\0\0` footer and rewrites the runtime's `MORROW-FUSE-IDLE`
   marker to `MORROW-FUSE-HOST`.
4. It writes one executable per target and reports each success or failure.
   When one target fails, the remaining targets still run and the command exits
   1 after printing `<n> of <total> targets failed`.

Supported runtime targets:

| Target ID | Runtime archive | Format | Executable |
|---|---|---|---|
| `linux-x86_64` | `morrowvm-linux-x86_64.tar.gz` | tar.gz | `morrowvm` |
| `linux-aarch64` | `morrowvm-linux-aarch64.tar.gz` | tar.gz | `morrowvm` |
| `macos-x86_64` | `morrowvm-macos-x86_64.tar.gz` | tar.gz | `morrowvm` |
| `macos-aarch64` | `morrowvm-macos-aarch64.tar.gz` | tar.gz | `morrowvm` |
| `windows-x86_64` | `morrowvm-windows-x86_64.zip` | zip | `morrowvm.exe` |

`--target all` expands to these five targets in order; duplicate targets are
removed. `--target host` without other targets keeps the legacy host-compiler
fusion path. Runtime assets must be fused-capable (v0.6.0 or newer, containing
`MORROW-FUSE-IDLE`); archives without the marker are rejected. `--fused-vm`
additionally requires the v0.6.2 `MORROW-VMFUSE-1` runtime marker.

### Output layout and naming

- A single explicit target with `-o FILE` writes exactly `FILE`.
- A single explicit target without `-o` writes
  `dist/<target>/<app>[.exe]` relative to the current directory.
- Multiple targets or `--target all` treat `-o DIR` as the output root and
  default to `dist`; each executable is `<root>/<target>/<app>[.exe]`.
- `<app>` is the manifest package name when the source belongs to a project
  with a valid package name, otherwise the source file stem. Windows targets
  add `.exe`.
- Legacy `--fused` with no target (or `--target host`) keeps its existing
  behavior: output next to the source or at `-o`.

### Runtime download, checksums and cache

The default release tag is `v<compiler version>` (for this release `v0.7.0`).
`--runtime-tag TAG` or `MORROW_RUNTIME_TAG` selects another tag. The compiler
reads GitHub release metadata at
`<MORROW_RELEASE_API_BASE>/repos/Sheldevv/Morrow/releases/tags/<tag>` (default
`https://api.github.com`), looks only for the exact `morrowvm-*` archive name,
and uses asset download metadata. If the GitHub API is unavailable or rate
limited, it falls back to the release's `release-metadata.json` asset.
`MORROW_RUNTIME_METADATA` can point to a local release metadata JSON file for
mirrors and tests.

SHA-256 verification uses, in order: the asset's `digest` metadata
(`sha256:<hex>`), or the release `SHA256SUMS` asset, or checksums in
`release-metadata.json`. A hash mismatch, missing listed checksum, size
mismatch, missing asset, HTTP error or unsupported download URL fails the
target with a clear error and leaves no valid cache entry. If the release
publishes no checksum metadata at all, the build prints a warning and relies on
safe extraction and runtime validation. Automatic downloads can be disabled
with `--no-download` or `MORROW_NO_DOWNLOAD`; offline builds (`--offline` or
`MORROW_OFFLINE`) use only valid cached runtimes.

The cache is stored under `<cache>/runtimes/<tag>/<target>/` (the user cache
is `<MORROW_HOME>/cache` when `MORROW_HOME` is set). The pointer and record
schemas are versioned (`v2` in this release); entries written with an older
schema are ignored and downloaded again, so rebuilt runtimes under the same
release tag replace stale caches automatically. Each valid entry is
`<archive-sha256>/archive/<archive>`, `<archive-sha256>/tree/...` and
`<archive-sha256>/meta.json`, pointed to by an atomic `current.json` written
from a temporary file. Downloads are staged as `.part` files and extracted in a
`.staging-*` directory; interrupted or failed operations clean up and never
become a valid entry. Reused entries are checked against the recorded archive,
executable and archive SHA-256 values and the fused-host marker. Extraction
accepts only regular files and directories, rejects absolute paths, `..`
traversal, symlinks, hard links, unsupported tar entry types, bad checksums or
CRC values, oversized entries/archives and too many entries. Runtime
executables are never run during packaging; only a host-target runtime may be
passed to the host `strip` tool before the payload is appended.

### C-library applications and explicit targets

`use` of a packaged C library makes the application a native C-library build,
not a VM bytecode image. `morrow build --fused` without explicit targets keeps
that legacy native standalone fallback. With explicit runtime targets:

- Each runtime target maps to its matching native target and selects each
dependency's packaged library from `native/<platform>/` (Linux by
architecture, macOS by architecture, Windows `-mingw` then native). The
output is a native executable, not VM-fused, and the build message says so.
Output follows the target layout: `dist/<target>/<app>[.exe]`, or
`<root>/<target>/<app>[.exe]` for multiple targets with `-o DIR`.
- If a dependency carries libraries but no directory for the selected target,
the build fails with `packaged C library NAME has no native libraries for
target TRIPLE (checked native/.../)`. The compiler never links host libraries
into a foreign build and never turns a foreign target request into a host
build.
- The target needs a C compiler: `--cc`, `MORROW_CC_<TARGET>`,
`<triple>-gcc` or `clang --target=<triple>`. A missing compiler reports the
native backend's error (for example `no C compiler found for target ...`).
- A static archive is preferred. If linking it fails and the package also
provides a shared library, the build retries with the shared library and
copies it beside the executable (with the Linux SONAME alias and
`$ORIGIN`/`@executable_path` run path).

Pure-Morrow `--fused --target` builds never invoke a C compiler, including
when no compiler is installed on `PATH`.

### True VM-fused builds (`--fused-vm`)

`morrow build --fused-vm [FILE]` is the distinct compiler-independent
execution model:

```text
prebuilt target MorrowVM runtime  +  embedded MPK payload  =  standalone executable
```

It is separate from `--fused` and from native compilation. The compiler builds
the MPK payload (bytecode, assets and, for C libraries, the target shared
library and FFI manifest), obtains the prebuilt `morrowvm-*` runtime through
the same release metadata, checksum and cache pipeline described above, then
appends the payload with the standard fused footer. It never invokes `cc`,
`gcc`, `clang`, MinGW, Xcode, target sysroots or any native application
compiler, and rejects `--cc` and `--emit-c`. The success message reports the
runtime, embedded MPK payload and that no native compiler was used.

```bash
# Host runtime target by default.
morrow build --fused-vm src/main.morrow

# One explicit target; -o names the file.
morrow build --fused-vm --target windows-x86_64 src/main.morrow -o myapp.exe

# Several targets or all five, with release mode and assets.
morrow build --fused-vm --release --assets assets --target linux-x86_64 --target macos-aarch64 src/main.morrow -o dist
morrow build --fused-vm --target all src/main.morrow -o dist

# Offline rebuild from cached runtimes, or a specific compatible release.
morrow build --fused-vm --offline --target linux-x86_64 src/main.morrow
morrow build --fused-vm --runtime-tag v0.6.2 --target linux-x86_64 src/main.morrow
```

- Targets are the same five runtime targets as `--fused --target`; `--target
  all` selects all five, and no target selects the host runtime target.
  Foreign runtimes and libraries are assembled without executing them. The
  command does not claim a target was run; only the host artifact is executed
  by tests where the host matches.
- Runtime compatibility: the runtime must contain both `MORROW-FUSE-IDLE`
  (v0.6.0+) and `MORROW-VMFUSE-1` (v0.6.2+). Older or mismatched runtimes fail
  with an error naming the missing marker and suggesting a v0.6.2 runtime or a
  compatible `--runtime-tag`. The embedded payload is the same versioned MPK
  bytecode image (format 1.1) with the standard footer; the runtime validates
  it before execution and rejects incompatible images.
- Assets use `--asset`/`--assets`; they are embedded in the MPK and extracted
  by the runtime to a private temporary directory. Asset names preserve their
  relative path from the build directory (so `--assets assets/` embeds
  `assets/bird.png`, matching native builds). Relative asset paths passed to C
  functions are resolved to those extracted copies, including trailing-suffix
  fallback for older packs; the temporary directory is removed on exit. The
  executable works after the source project is moved or deleted.
- C libraries: each dependency must provide a loadable shared library for the
  target under `native/<platform>/` (Linux arch, macOS arch, Windows
  `-mingw` then native). The compiler embeds the library under
  `__morrow_native/lib/` plus `__morrow_native/manifest.json` with the C ABI
  signatures extracted from its headers. A static-only package fails with
  `packaged C library ... has no prebuilt shared library for target ...`; a
  missing target directory fails with `... has no native libraries for target
  ...`. Neither error falls back to native compilation. System libraries that
  the packaged shared library itself needs must exist on the target machine.
- Runtime FFI: the VM loads the embedded libraries with `dlopen` /
  `LoadLibrary`, resolves exported symbols and calls them with target ABI
  conventions (x86_64 System V, Windows x64, AArch64). The embedded version 2
  manifest records the target and each C struct's resolved size, alignment,
  field offsets and field types from the target's headers, so `Texture2D`,
  `Rectangle`, `Vector2`, `Color`, `Font` and other structs work without
  assuming identical layouts across platforms. Supported C types include
  integer widths and signedness, `float`/`double`, `_Bool`, `char`,
  `char *`/`const char *` strings, `char **` text lists, integer arrays and
  pointers, `void *` opaque handles, structs passed and returned by value
  (including nested structs, fixed arrays, char arrays and typedef aliases),
  struct pointer arguments (single structs, lists/arrays of structs or `Int`
  handles), struct pointer/opaque pointer returns as `Int` handles, enum values
  as 32-bit integers and string/path returns. Struct fields are readable from
  returned values and through imported aliases, including nested fields.
  x86_64 System V classifies structs into INTEGER/SSE/MEMORY, uses a hidden
  `sret` pointer in `rdi` and 8-byte stack slots; Windows x64 uses positional
  register slots, passes 1/2/4/8-byte aggregates by value and larger ones by
  pointer with `sret` in `rcx`; AArch64 passes HFAs in `v0`-`v3`, aggregates up
  to 16 bytes in `x` registers and larger ones by reference with `sret` in
  `x8`. Calls with unions, bitfields, complex numbers, unresolved layouts,
  function pointers/callbacks or variadic parameters report an explicit error
  naming the function or argument; mutable array write-back and ownership
  transfer are not supported. Bytecode builds and standalone `morrow vm` of an
  MPK without the runtime native payload still refuse C bindings; there is no
  silent native fallback.
- Windows x64 runtime fix and verification: v0.6.2 runtimes use the Windows
  positional argument registers/stack and hidden return pointer; the old Win64
  stub used SysV registers and crashed on the first FFI call. Use a v0.6.2
  runtime built with this fix. Linux x86_64 and Windows x86_64 under Wine were
  executed with the raylib example described in
  [docs/libraries.md](libraries.md#vm-fused-c-libraries---fused-vm); macOS and
  AArch64 artifacts are assembled but not executed in this environment.
- Output layout matches fused builds: `dist/<target>/<app>[.exe]` by default,
  `-o FILE` for one target, `-o DIR` for multiple; a failed target does not
  stop the others and the command exits 1 if any target failed.

## Project syntax settings

`morrow.toml` may set the default leniency profile and individual rules for the
project:

```toml
[syntax]
leniency = "slight"

[syntax.rules]
implicit_casts = true
dynamic_values = false
recoverable_errors = "explicit"
```

The built-in default remains `strict`. `morrow run`, `check`, `test`, `build`,
`test` packages and `doc` load these settings. A file can override them with
`@file:leniency("slight")`; functions, declarations, blocks and statements can
override narrower scopes with the same attribute family. The native direct
build refuses non-strict programs with `N001`; use `morrow run`,
`morrow build --fused` or `morrow build --bytecode`. See
[leniency.md](leniency.md) for every profile, conversion rule and the
`isolate` boundary.

## Packages and registries

The namespace form is `morrow pkg <command>`. Top-level aliases `add`, `remove`,
`install`, `update`, `publish` and `search` call the same implementation.

```text
morrow pkg search [TEXT] [--kind K] [--category C] [--owner U] [--json]
morrow pkg info NAME[@VERSION] [--json]
morrow pkg download NAME[@VERSION] [-o PATH]
morrow pkg install [DIR] [--offline] [--registry URL|DIR]
morrow pkg add NAME[@VERSION] [--dev] [--version V] [--registry URL|DIR]
morrow pkg add --path DIR [--dev]
morrow pkg add --git URL [--rev R | --tag T | --branch B] [--dev]
morrow pkg remove NAME [--dev]
morrow pkg update [--registry URL|DIR]
morrow pkg tree [--json]
morrow pkg publish [DIR] [--dry-run] [--sign KEYFILE] [--token TOKEN] [--registry URL|DIR]
morrow pkg verify FILE [--signature FILE] [--public-key HEX]
morrow pkg keygen [-o morrow.key]
morrow pkg sign FILE --key KEYFILE [-o FILE]
morrow pkg yank NAME@VERSION --reason TEXT
morrow pkg owners NAME [--add USER | --remove USER]
morrow pkg report NAME[@VERSION] --message TEXT
morrow pkg register --username U --password P [--email E] [--registry URL|DIR]
morrow pkg login --username U --password P [--registry URL|DIR]
morrow pkg login --token TOKEN [--registry URL|DIR]
morrow pkg logout
morrow pkg whoami [--json]
morrow pkg token create --username U --password P [--label L]
morrow pkg token revoke ID
```

Common options:

- `--registry URL|DIR` selects a local registry directory or an `http(s)`
  registry URL for that command. Order: `--registry`, `MORROW_REGISTRY`, then
  the saved default registry.
- `--token TOKEN` selects a bearer token. Order: `--token`, `MORROW_TOKEN`,
  then the saved login for the registry.
- `--json` is supported by `search`, `info`, `tree`, `whoami` and some error
  paths. Other commands print human-readable summaries.
- `--offline` makes `install` use only the lockfile, project cache, shared
  package cache and git cache.

The older top-level commands `morrow package [DIR]`, `morrow inspect PKG
[--list] [--verify]`, `morrow add`, `morrow remove`, `morrow install`, `morrow
update`, `morrow publish`, `morrow search` remain available.

See [packages.md](packages.md) for manifest syntax, the lockfile, signatures and
dependency rules.

### Registry server

```bash
morrow registry serve [--root DIR] [--bind ADDR] [--website DIR]
```

Defaults: root `.morrow-registry`, bind `127.0.0.1:8787`, website `website`
when `website/index.html` exists. One process serves the API under `/api/v1`
and the static website at `/`. See [registry.md](registry.md).

## Toolchains

```text
morrow toolchain install SRC [--project] [--force] [--registry URL|DIR]
morrow toolchain list [--json]
morrow toolchain info NAME[@VERSION] [--json]
morrow toolchain use NAME[@VERSION]
morrow toolchain use --clear
morrow toolchain remove NAME [--project]
morrow toolchain help
```

`SRC` is a toolchain directory, an `.mpk` file, or a package name on the
selected registry (`name` or `name@version`). Install never executes a
component. `use` writes a `[toolchain] use = "name@version"` pin in the current
project's `morrow.toml`. See [toolchains.md](toolchains.md).

## Plugins

```text
morrow plugin list
morrow plugin install DIR|FILE.mpk [--force]
morrow plugin remove NAME
morrow plugin info NAME
```

An installed plugin adds a top-level command `morrow <name>`. The CLI checks
the plugin API version and every declared permission before it starts the
plugin. Permission checks are CLI policy, not an operating-system sandbox.
Installation copies files and never runs the plugin. See [plugins.md](plugins.md).

## Environment variables

| Variable | Effect |
|---|---|
| `MORROW_HOME` | Base directory for user config (`config.toml`), user toolchains and the cache (`cache/`) |
| `MORROW_REGISTRY` | Default registry URL or directory when `--registry` is absent |
| `MORROW_TOKEN` | Bearer token when `--token` is absent |
| `MORROW_PLUGIN_HOME` | Extra plugin directories (path list) |
| `MORROW_TOOLCHAIN_HOME` | Extra toolchain directories (path list) |
| `MORROW_TOOLCHAIN_ACTIVE` | Set for running toolchain components; prevents auto-selecting the pinned toolchain again |
| `MORROW_CC_<TARGET>` | C compiler for a native target |
| `MORROW_RUNTIME_TAG` | MorrowVM release tag for fused target builds when `--runtime-tag` is absent |
| `MORROW_RELEASE_API_BASE` | GitHub-compatible release API base URL (default `https://api.github.com`) |
| `MORROW_RUNTIME_METADATA` | Local release metadata JSON file instead of the API |
| `MORROW_OFFLINE` | Truthy value behaves like `--offline` for runtime builds |
| `MORROW_NO_DOWNLOAD` | Truthy value behaves like `--no-download` for runtime builds |
| `MORROW_TOOLCHAIN`, `MORROW_TOOLCHAIN_VERSION`, `MORROW_TOOLCHAIN_KIND`, `MORROW_TOOLCHAIN_DIR`, `MORROW_TOOLCHAIN_COMPONENT`, `MORROW_PERMISSIONS` | Passed to toolchain components |

## Output and file locations

- A native build writes the executable where `-o` says, or next to the source.
- A bytecode build writes `<source>.mbc` unless `-o` is given.
- A legacy fused build writes an executable with the source name unless `-o` is given.
- A single targeted fused build writes `-o FILE` if given, otherwise
  `dist/<target>/<app>[.exe]`; multiple targets write
  `<output-root>/<target>/<app>[.exe]` with output root `dist` unless `-o DIR`.
- MorrowVM runtime caches live under `<cache>/runtimes/<tag>/<target>/`.
- `morrow clean` does not delete output files or runtime caches; it reports
  their locations.
- `morrow package` writes `<name>-<version>.mpk` in the project directory unless
  `--out` says otherwise.
- Installed dependencies go to `.morrow/packages/<name>.mpk`; the lockfile is
  `morrow.lock`; project toolchains go to `.morrow/toolchains/`.
- User config is `<morrow home>/config.toml`; shared caches are under the
  platform cache directory (see [installation](installation.md)).

`morrow build --fused` reports the total size and the payload size. See
[spec/25](../spec/25-execution-models.md) for the image format and the limits.
