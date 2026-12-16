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

Support levels mean:

- **Fully tested**: built on Linux x86_64, and the full Rust test suite,
  specification checks, example checks and smoke tests pass in CI.
- **Compiled and smoke-tested**: built on a native runner and checked with the
  interpreter, bytecode VM and fused-executable smoke tests before upload.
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

`MORROW_HOME` isolates all user state. This is useful for tests, CI and trying
a second registry.

## First program

```bash
morrow new hello
cd hello
morrow run src/main.morrow
morrow build src/main.morrow --bytecode -o hello.mbc
morrowvm hello.mbc
morrow build src/main.morrow --fused -o hello-app
./hello-app
```

The [getting started guide](getting-started.md) explains the four execution
models. The [command reference](cli.md) lists all options.
