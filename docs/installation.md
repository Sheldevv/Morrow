# Installation

Morrow ships as prebuilt archives on GitHub Releases and can be built from
source with Cargo. This page explains both paths and the support level of each
download.

## Prebuilt releases

Every release publishes one CLI archive and one standalone VM archive per
supported platform:

| Platform | CLI archive | VM archive | Support level |
|---|---|---|---|
| Linux x86_64 | `morrow-linux-x86_64.tar.gz` | `morrowvm-linux-x86_64.tar.gz` | Fully tested |
| Linux ARM64 | `morrow-linux-aarch64.tar.gz` | `morrowvm-linux-aarch64.tar.gz` | Compiled and smoke-tested |
| macOS Intel | `morrow-macos-x86_64.tar.gz` | `morrowvm-macos-x86_64.tar.gz` | Compiled and smoke-tested |
| macOS Apple silicon | `morrow-macos-aarch64.tar.gz` | `morrowvm-macos-aarch64.tar.gz` | Compiled and smoke-tested |
| Windows x86_64 | `morrow-windows-x86_64.zip` | `morrowvm-windows-x86_64.zip` | Compiled and smoke-tested |

The CLI archive contains `morrow`, `morrowvm`, `morrow-lsp`, `README.md` and
`LICENSE`. The VM archive contains `morrowvm`, `README.md` and `LICENSE`.
The same five `morrowvm-*` VM archives are the prebuilt runtimes downloaded by
`morrow build --fused --target NAME` (see below). Starting with v0.6.0, every
`morrowvm` executable contains the fused-payload support and
`MORROW-FUSE-IDLE` marker required for target fusion. Binary archives use a
top-level `morrowvm-<platform>-<arch>/` directory; Windows archives use
`.zip` and contain `morrowvm.exe`.

Support levels mean:

- **Fully tested**: built on Linux x86_64, and the full Rust test suite,
  specification checks, example checks and smoke tests pass in CI.
- **Compiled and smoke-tested**: built on a native runner and checked with the
  interpreter, bytecode VM, legacy fused-executable smoke test and the
  fused-host marker check before upload.
- **Experimental**: built but not verified for release use. No current release
  artifact is in this tier.
- **Unsupported**: no artifact is built. This currently includes Windows ARM64,
  FreeBSD, ARMv7 and WebAssembly/WASI. The native backend needs a C compiler
  for the target; the release pipeline does not cross-compile the Rust binaries.

The download page on the Morrow website reads this list from the GitHub
Releases API and shows the tier, checksum and release notes for each archive.

### Editor extensions

Every release also publishes:

| IDE | Archive | Install |
|---|---|---|
| VS Code | `morrow-vscode-<version>.vsix` | Download it, then run `code --install-extension morrow-vscode-<version>.vsix` or use **Extensions: Install from VSIX...** |
| Zed | `morrow-zed-<version>.tar.gz` and `morrow-zed-<version>.json` | Packaged Zed extension archive for the Zed extension registry; for local work use `zed: install dev extension` on `editors/zed` |

The extensions contain syntax support and an LSP client or launcher. They need
`morrow` on `PATH` for `morrow lsp` and the run/build/test/check commands. See
[editors.md](editors.md) for details.

### Verify and install

Download the archive for your platform, then check its SHA-256 against the
value in `SHA256SUMS` or `release-metadata.json` from the same release:

```bash
# Linux
sha256sum -c SHA256SUMS --ignore-missing
# macOS
shasum -a 256 morrow-linux-x86_64.tar.gz
# Windows PowerShell
Get-FileHash .\morrow-windows-x86_64.zip -Algorithm SHA256
```

Extract the archive and put the binaries on `PATH`:

```bash
tar -xzf morrow-linux-x86_64.tar.gz
export PATH="$PWD/morrow-linux-x86_64:$PATH"
morrow --version
morrowvm --version
```

`release-metadata.json` uses the schema `morrow-release-metadata-v1` and lists
each artifact with its component, platform, architecture, SHA-256, size, tier
and download URL. Platform artifacts use components `morrow-cli` and
`morrowvm`; editor artifacts use `vscode-extension` and `zed-extension` with
platform and architecture `any`.

## Build from source

You need a stable Rust toolchain (the repository pins `stable` with `rustfmt`
and `clippy` in `rust-toolchain.toml`) and a C11 compiler for native Morrow
builds.

```bash
git clone https://github.com/Sheldevv/Morrow.git
cd Morrow
cargo build --release --workspace --bins
./target/release/morrow --version
./target/release/morrowvm --version
./target/release/morrow-lsp --help
```

Copy `target/release/morrow`, `target/release/morrowvm` and
`target/release/morrow-lsp` into a directory on `PATH`.

## File locations

| Data | Default location | Override |
|---|---|---|
| User config and toolchains | Linux `$XDG_DATA_HOME/morrow` (or `~/.local/share/morrow`), macOS `~/Library/Application Support/morrow`, Windows `%APPDATA%\morrow` | `MORROW_HOME` |
| Package and git cache | Linux `~/.cache/morrow`, macOS `~/Library/Caches/morrow`, Windows `%LOCALAPPDATA%\morrow\cache` | `MORROW_HOME` makes the cache `<MORROW_HOME>/cache` |
| Saved registry logins | `<morrow home>/config.toml` | `MORROW_HOME` |
| Project dependencies | `.morrow/packages/` and `morrow.lock` in the project | — |
| Project toolchains | `.morrow/toolchains/` in the project | — |
| MorrowVM runtime cache | `<cache>/runtimes/<tag>/<target>/` | `MORROW_HOME` moves `<cache>` to `<MORROW_HOME>/cache` |

`MORROW_HOME` isolates all user state. This is useful for tests, CI and trying
a second registry. Runtime cache entries contain the downloaded archive, the
safely extracted tree, `meta.json` and the atomic `current.json` pointer.

## Multi-target fused builds

Pure-Morrow programs can be fused with prebuilt MorrowVM runtimes for any of
the five published targets without a C compiler or a target-side Morrow
installation:

```bash
morrow build --fused --target linux-x86_64 src/main.morrow
morrow build --fused --target linux-x86_64 --target windows-x86_64 src/main.morrow -o dist
morrow build --fused --target all src/main.morrow -o dist
```

The compiler compiles the MPK image once, resolves the matching `morrowvm-*`
runtime from GitHub release metadata, verifies its SHA-256 against release
`SHA256SUMS`, `release-metadata.json` or asset `digest` metadata, extracts and
caches it safely, then fuses the runtime and payload. Default output for one
target is `dist/<target>/<app>[.exe]`; `-o DIR` sets the root for multi-target
builds. Use `--offline` or `--no-download` for controlled environments, and
`--runtime-tag TAG` or `MORROW_RUNTIME_TAG` to select a release. See
[cli.md](cli.md#prebuilt-morrowvm-targets-and-fused-builds) for the target
table, checksum rules, cache layout and errors.

For a C-library application, `morrow build --fused-vm` still uses a prebuilt
target runtime and embeds the matching packaged shared library at runtime, with
no C compiler. Each dependency must provide `native/<platform>/` shared library
(e.g. `.so`/`.dylib`/`.dll`); static-only packages fail clearly. The runtime
extracts the library and assets to a private temporary directory and calls C
through its FFI layer (supported: scalar integers/floats, booleans, chars,
strings, text lists, integer arrays and pointers, opaque handles, C structs by
value in arguments and returns, nested structs/arrays/typedef aliases, struct
pointers, and target-dependent x86_64 System V, Windows x64 and AArch64 calling
conventions; unions, bitfields, callbacks, variadic calls, mutable array
write-back and ownership transfer are reported as unsupported constructs). `--fused` without
targets and `--fused` with C libraries keep their existing native behavior and
need the target library plus a matching C compiler or cross compiler. See
[cli.md](cli.md#true-vm-fused-builds---fused-vm) and
[libraries.md](libraries.md) for details.

## First program

```bash
morrow new hello
cd hello
morrow run src/main.morrow
morrow build src/main.morrow --bytecode -o hello.mbc
morrowvm hello.mbc
morrow build src/main.morrow --fused -o hello-app
./hello-app
morrow build src/main.morrow --fused --target linux-x86_64
./dist/linux-x86_64/hello
```

The [getting started guide](getting-started.md) explains the five execution
models. The [command reference](cli.md) lists all options.
