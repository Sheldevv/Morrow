# CI/CD and releases

Morrow uses GitHub Actions only. No paid runners or third-party build services
are required. Workflows live in `.github/workflows/`.

## Continuous integration: `ci.yml`

Runs on every push to `main` and on every pull request.

**Tests and conformance (Linux)** runs on `ubuntu-24.04` with Rust 1.100.1
(the version pinned in `rust-toolchain.toml`, so the WebAssembly output is
reproducible):

1. `cargo fmt --all -- --check`
2. `cargo build --workspace --locked`
3. `cargo test --workspace --locked` — unit tests, package and registry tests,
   end-to-end CLI tests, the self-hosted registry flow, git dependencies and
   toolchain execution tests.
4. `python3 tools/check_spec.py`
5. `python3 tools/check_examples.py --historical`
6. `python3 tools/conformance.py --examples --features --write-inventory`, then
   `git diff --exit-code -- docs/conformance` — every runnable example and
   feature conformance case runs on the interpreter, bytecode VM, fused VM and
   native backend; native `N001` diagnostics are reported separately and the
   committed inventory must match the results.
7. `python3 tools/build_website.py --check`
8. `python3 tools/build_wasm.py`, then `git diff --exit-code --
   website/wasm/morrow.wasm` — the committed playground module must match the
   current Rust sources.
9. `node --test hosting/test/unit.test.mjs hosting/test/wasm.test.mjs` — the
   Worker helpers and every manifest example through the WebAssembly
   interpreter and bytecode VM, plus native C generation.

**Browser tests (Playwright)** runs on `ubuntu-24.04` in the
`mcr.microsoft.com/playwright:v1.66.0-noble` container, which provides Chromium
and its system libraries without an `apt` step:

- `npm ci`
- `npm run test:browser` — `tests/browser/playground.spec.js` starts the static
  test server in `tests/browser/server.mjs`, loads the real website, Monaco
  Editor and `morrow.wasm`, and checks worker execution, the three engines,
  temporary edits, Reset, reload, tests, diagnostics, Ctrl+Enter, docs
  highlighting and the mobile layout.

**Hosted website Worker tests** runs on `ubuntu-24.04`:

- Starts `npx --yes wrangler@4.173.1 dev --config hosting/wrangler.jsonc` on
  `127.0.0.1:8788`.
- Waits for `/api/v1/health`, then runs
  `MORROW_TEST_BASE=http://127.0.0.1:8788 node --test hosting/test/api.test.mjs`
  and stops the local Worker.

**Build** runs on `ubuntu-24.04`, `macos-15-intel` and `windows-latest`:

- `cargo build --workspace --locked`
- Smoke test the built `morrow` and `morrowvm`: run a program with the
  interpreter, build bytecode and run it with the VM.

Failures are not ignored; there are no `continue-on-error` steps. The root
`package.json` and `package-lock.json` install `@playwright/test` only for the
browser test job; the website itself still has no npm build step.

## Release workflow: `release.yml`

Triggered by a push of a tag that starts with `v` (for example `v0.6.2`), or by
a push to `main` when `[workspace.package].version` has no matching tag yet. A
normal push to `main` whose version tag already exists skips the build and
release jobs; a change to `.github/release-update` on a main push rebuilds and
updates the existing release for the current version.

1. **Prepare** (`prepare` job): checks the tag against `Cargo.toml` and
   `CHANGELOG.md` with `python3 tools/check_release.py`. For a `main` push it
   derives `v<version>`, checks local and remote tags, and sets
   `release=true` only when the tag is missing. The tag, version and release
   flag become job outputs.
2. **Build** (`build` job matrix, only when `release=true`):

   | Runner | Platform | Architecture | Artifacts | Tests in release job |
   |---|---|---|---|---|
   | `ubuntu-24.04` | linux | x86_64 | `morrow-linux-x86_64.tar.gz`, `morrowvm-linux-x86_64.tar.gz` | Full `cargo test --workspace`, spec and example checks, then smoke tests |
   | `ubuntu-24.04-arm` | linux | aarch64 | `morrow-linux-aarch64.tar.gz`, `morrowvm-linux-aarch64.tar.gz` | Smoke tests |
   | `macos-15-intel` | macos | x86_64 | `morrow-macos-x86_64.tar.gz`, `morrowvm-macos-x86_64.tar.gz` | Smoke tests |
   | `macos-15-intel` | macos | aarch64 (target `aarch64-apple-darwin`) | `morrow-macos-aarch64.tar.gz`, `morrowvm-macos-aarch64.tar.gz` | Architecture check with `file` |
   | `windows-latest` | windows | x86_64 | `morrow-windows-x86_64.zip`, `morrowvm-windows-x86_64.zip` | Smoke tests |

   All jobs use Rust 1.100.1. macOS aarch64 is cross-compiled on the
   `macos-15-intel` runner because GitHub-hosted `macos-15` arm64 capacity is
   constrained; the Intel runner cannot execute an arm64 binary, so that job
   checks the binary format and architecture with `file` instead of running
   smoke tests. Smoke tests on runnable binaries check `--version`, interpreter
   execution, bytecode build plus `morrowvm`, a legacy fused executable, and
   the fused-host marker (`MORROW-FUSE-IDLE` in `morrowvm` and
   `MORROW-FUSE-HOST` in the fused copy). The Linux x86_64 job also packages the
   runtime archive, serves it over a local HTTP release-metadata fixture, and
   runs `morrow build --fused --target linux-x86_64` both online and with
   `--offline` using the cached runtime, then executes the result. A failed
   smoke test or architecture check fails the job, so no broken artifact is
   published.

   Each CLI archive contains `morrow`, `morrowvm`, `morrow-lsp`, `README.md`
   and `LICENSE` in a top-level `morrow-<platform>-<arch>/` directory. Each VM
   archive contains `morrowvm`, `README.md` and `LICENSE` in
   `morrowvm-<platform>-<arch>/` (Windows ZIP has `morrowvm.exe`). The
   `morrowvm-*` archives are the prebuilt runtimes consumed by multi-target
   fused builds; v0.6.0+ binaries contain the fused payload loader and marker.

3. **Editor extensions** (`ides` job, only when `release=true`): runs on
   `ubuntu-24.04` with Node 22 and Rust 1.100.1.
   - Validates `editors/vscode` with `node test/validate.js` and packages the
     extension with `npx --yes @vscode/vsce@4.1.1 package` as
     `morrow-vscode-<version>.vsix`.
   - Packages `editors/zed` with Zed's official `zed-extension` CLI (pinned
     SHA) for `wasm32-wasip2` and grammar compilation, producing
     `morrow-zed-<version>.tar.gz` and `morrow-zed-<version>.json`.
   - Uploads both as the `dist-ides` workflow artifact.

4. **Release** (`release` job, only when `release=true`):
   - Downloads all build and editor artifacts into `dist/`.
   - Runs `python3 tools/check_release.py --tag TAG --write-notes
     release-notes.md` to extract the changelog section as release notes.
   - Runs `python3 tools/build_release_metadata.py --dist dist --tag TAG
     --version VERSION --base-url ...` to write `dist/SHA256SUMS` and
     `dist/release-metadata.json`.
   - Publishes a GitHub Release with the prepared tag, the release notes and
     every file in `dist/` as an asset. When the release starts from a `main`
     push, this step creates the `vX.Y.Z` tag at that commit. The workflow
   uploads the VS Code `.vsix` and Zed extension archive with the platform
   archives, checksums and metadata.

Support tiers in release metadata and on the website:

| Tier | Meaning |
|---|---|
| `fully-tested` | Linux x86_64: full test suite and conformance checks passed, plus smoke tests |
| `compiled-and-smoke-tested` | Built in CI; passed CLI, VM and fused smoke tests, the fused-host marker check, the Linux x86_64 prebuilt-runtime fusion smoke test where runnable, the architecture check for cross-compiled macOS aarch64, or editor extension validation and packaging |
| `experimental` | Built but not verified for release use (no current artifact) |
| Unsupported | No artifact built: Windows ARM64, FreeBSD, ARMv7, WebAssembly/WASI |

Only artifacts that were actually built appear in the metadata. The script
fails on unknown artifact names or an empty directory.

## Release metadata format

`release-metadata.json` uses schema `morrow-release-metadata-v1`:

```json
{
  "schema": "morrow-release-metadata-v1",
  "version": "0.6.2",
  "tag": "v0.6.2",
  "generated_at": "2026-12-18T00:00:00Z",
  "release_url": "https://github.com/Sheldevv/Morrow/releases/tag/v0.6.2",
  "checksums_file": "SHA256SUMS",
  "artifacts": [
    {
      "name": "morrow-linux-x86_64.tar.gz",
      "component": "morrow-cli",
      "file": "morrow-linux-x86_64.tar.gz",
      "format": "tar.gz",
      "platform": "linux",
      "arch": "x86_64",
      "sha256": "...",
      "size": 1234567,
      "tier": "fully-tested",
      "supported": true,
      "url": "https://github.com/Sheldevv/Morrow/releases/download/v0.6.2/morrow-linux-x86_64.tar.gz"
    },
    {
      "name": "morrow-vscode-0.6.2.vsix",
      "component": "vscode-extension",
      "file": "morrow-vscode-0.6.2.vsix",
      "format": "vsix",
      "platform": "any",
      "arch": "any",
      "sha256": "...",
      "size": 12345,
      "tier": "compiled-and-smoke-tested",
      "supported": true,
      "url": "https://github.com/Sheldevv/Morrow/releases/download/v0.6.2/morrow-vscode-0.6.2.vsix"
    }
  ],
  "support_policy": {
    "fully-tested": "...",
    "compiled-and-smoke-tested": "...",
    "experimental": "..."
  }
}
```

`SHA256SUMS` lists `<sha256>  <filename>` for every archive, including the
`morrowvm-*` runtime archives, the VS Code `.vsix` and the Zed extension
`.tar.gz`. Runtime artifacts use component `morrowvm` and the same platform,
architecture and tier values as their CLI archive. Editor artifacts use
`platform = "any"`, `arch = "any"`, and components `vscode-extension` and
`zed-extension`. Their version must match the release version. Multi-target
fused builds use the same release's `SHA256SUMS` or `release-metadata.json`
checksums to verify downloaded `morrowvm-*` archives.

## Cutting a release

1. Update the version in `Cargo.toml` under `[workspace.package]`.
2. Move the changelog entries into a new `## X.Y.Z — DATE` section in
   `CHANGELOG.md`.
3. Regenerate docs and the stable snapshot:
   `python3 tools/build_website.py --snapshot-stable`.
4. Run locally:

   ```bash
   cargo fmt --all -- --check
   cargo test --workspace --locked
   python3 tools/check_spec.py
   python3 tools/check_examples.py --historical
   python3 tools/conformance.py --examples --features
   python3 tools/check_release.py --tag vX.Y.Z
   python3 tools/build_website.py --check
   python3 tools/build_wasm.py
   node --test hosting/test/unit.test.mjs hosting/test/wasm.test.mjs
   npm ci
   npx playwright install chromium
   npm run test:browser
   ```

5. Commit and push to `main`. If tag `vX.Y.Z` does not exist, the release
   workflow runs the full tests and smoke tests, packages the VS Code `.vsix`
   and Zed extension, creates the missing tag and publishes the GitHub Release.
   Pushing the tag `vX.Y.Z` directly also triggers the release workflow.
6. The website downloads page reads the new release from the GitHub API
   automatically; it shows platform archives and both editor packages, so there
   is no download table to update.

## Local checks

The release scripts only need Python 3:

```bash
python3 tools/check_release.py --tag v0.6.2 --notes
python3 tools/build_release_metadata.py --dist dist --tag v0.6.2 --version 0.6.2
```

`build_release_metadata.py` inspects the files in `--dist`; you can test it by
placing any dummy files with valid artifact names in a temporary directory.
For editor checks, run `cd editors/vscode && node test/validate.js`, and build
the Zed extension for `wasm32-wasip2` with `cargo build --target
wasm32-wasip2 --release`.
