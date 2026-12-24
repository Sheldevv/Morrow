# Contributing

Morrow is developed in one repository: compiler crates, runtime, package
tools, registry, website, editor extensions and documentation.

## Ground rules

- Preserve established design decisions in [DECISIONS.md](../DECISIONS.md) and
  the [specification](../spec/00-vision.md).
- Do not add fake implementations or placeholder commands that look complete.
  If something is not finished, it must fail with a clear diagnostic or be
  documented as not implemented.
- A feature is complete only when it works and has a test that runs it.
- Update [IMPLEMENTATION_STATUS.md](../IMPLEMENTATION_STATUS.md) and the
  relevant guide when behavior changes.
- Keep the toolchain dependency-light. The CLI, registry and package crates use
  Rust only; the website and tools use plain HTML, CSS, JavaScript and Python 3
  with no npm or pip build step. Monaco Editor is the one vendored browser
  dependency, under `website/vendor/monaco/` with its license files, and the
  playground compiler is the generated `website/wasm/morrow.wasm`. The root
  `package.json` has one development dependency, `@playwright/test`, only for
  the committed browser tests.

## Repository map

| Path | Contents |
|---|---|
| `crates/morrow-syntax` | Lexer, AST, parser |
| `crates/morrow-semantics` | Types and type checker |
| `crates/morrow-interpreter` | Interpreter runtime, JSON, assets, test runner |
| `crates/morrow-bytecode` | `.mbc` image format and fused container |
| `crates/morrow-vm` | MorrowVM (`morrowvm` binary) |
| `crates/morrow-native` | Targets, C emitter, native compiler driver |
| `crates/morrow-diagnostics` | Diagnostic codes, spans, rendering |
| `crates/morrow-package` | `.mpk` format, manifest, semver, signatures, headers |
| `crates/morrow-registry` | Registry storage, API and HTTP server |
| `crates/morrow-lsp` | Language server (`morrow-lsp`, `morrow lsp`) |
| `crates/morrow-cli` | The `morrow` binary, package commands, toolchains, plugins |
| `crates/morrow-wasm` | WebAssembly entry point for the online playground |
| `website/` | Static website served by the registry, with Monaco Editor and the playground WebAssembly module |
| `hosting/` | FreeBuff Sites Worker for the hosted website and registry API (JavaScript, D1, R2) |
| `tests/browser/` | Playwright browser tests and their static test server |
| `tools/` | Specification, example, backend conformance (`conformance.py`), website and release checks |
| `tests/conformance/` | Backend-neutral feature cases, multi-file/resource projects, expected outputs and `manifest.tsv` |
| `spec/` | Numbered language specification |
| `docs/` | User and developer guides |
| `examples/` | Current examples (`manifest.tsv`) and historical programs |
| `editors/` | VS Code extension, Zed extension, tree-sitter grammar |
| `.github/workflows/` | CI and release workflows |

## Build and test

```bash
cargo fmt --all -- --check
cargo build --workspace
cargo test --workspace
python3 tools/check_spec.py
python3 tools/check_examples.py --historical
python3 tools/conformance.py --examples --features
python3 tools/build_website.py --check
node --test hosting/test/unit.test.mjs
node --test hosting/test/wasm.test.mjs
npm ci
npx playwright install chromium
npm run test:browser
```

After changing the interpreter, syntax, diagnostics or examples, rebuild the
playground compiler:

```bash
python3 tools/build_wasm.py
```

Run one integration test file while working on the ecosystem:

```bash
cargo test -p morrow-cli --test ecosystem_v05
```

`cargo test --workspace` starts real registry servers on local ports, runs real
`git` commands for git dependencies, and runs real toolchain scripts. Those
tests need `git` and a POSIX shell (they are `#[cfg(unix)]` where they use
scripts).

## Adding or changing a language feature

1. Check the specification chapter and [DECISIONS.md](../DECISIONS.md) for the
   established design.
2. Implement syntax in `morrow-syntax`, checking in `morrow-semantics`, and
   runtime behavior in `morrow-interpreter` first.
3. Make the bytecode VM and fused executable behave the same through the
   shared evaluator.
4. Extend the native backend only where it can match the same semantics;
   otherwise it must refuse with `N001` and write no output. Maintain the
   matrix in [backends.md](backends.md) and the native limitation list.
5. Add or update an example listed in `examples/manifest.tsv`, or a focused
   cargo test. For cross-backend behaviour, add or update a feature case in
   `tests/conformance/cases/` and its row in `tests/conformance/manifest.tsv`;
   declare `n001` only for a documented native limit.
6. Run `python3 tools/conformance.py --examples --features --write-inventory`
   after changing behaviour or coverage, then run all checks above.

## Working on the website

The site is static files plus generated data:

```bash
cargo build -p morrow-cli
python3 tools/build_website.py
./target/debug/morrow registry serve --website website
```

Edit Markdown in `docs/`, `spec/` or the root project documents, then run the
generator again. Do not edit `website/data/*.json` by hand. At release time,
run `python3 tools/build_website.py --snapshot-stable` to update the stable
docs snapshot.

The playground and docs syntax highlighting use Monaco Editor and a small
tokenizer in `website/assets/app.js`; the WebAssembly bridge is
`website/assets/morrow-wasm.js` and the playground Web Worker is
`website/assets/morrow-worker.js`. The playground supports the bytecode VM,
the interpreter and native C generation. See
[website.md](website.md#playground-and-webassembly) for the build and sandbox
details.

The deployed site runs the Worker in `hosting/` on FreeBuff Sites. Run and test
it locally with:

```bash
npx wrangler dev --config hosting/wrangler.jsonc --port 8788
MORROW_TEST_BASE=http://127.0.0.1:8788 node --test hosting/test/api.test.mjs
```

See [website.md](website.md) for the bindings, deployment manifest and limits.

## Working on the registry

`crates/morrow-registry` contains the storage and HTTP server. API routes are
in `src/server.rs`; storage, accounts and package rules are in `src/lib.rs`.
The CLI client is in `crates/morrow-cli/src/registry.rs` and `pkg.rs`. If you
change a request or response shape, update:

- the registry tests and the CLI end-to-end test
  (`crates/morrow-cli/tests/ecosystem_v05.rs`),
- the hosted Worker in `hosting/registry.js` and `hosting/worker.js`, plus
  `hosting/test/api.test.mjs`,
- the website calls in `website/assets/app.js`,
- [registry.md](registry.md).

## Releasing

See [ci-cd.md](ci-cd.md) for the release checklist and the workflow.
