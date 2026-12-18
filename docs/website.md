# Website

The Morrow website is a static single-page application in `website/`: plain
HTML, CSS and JavaScript with no build step. Monaco Editor is vendored under
`website/vendor/monaco/`, and the playground compiler is a WebAssembly module
in `website/wasm/morrow.wasm`. `morrow registry serve` serves the site on the
same address as the registry API, so one process provides the site, docs
search, package pages, accounts, downloads and the playground.

## Sections

- **Home** (`#/`): introduction, language characteristics, the five execution
  models, documentation and package search boxes, featured packages from the
  registry, latest GitHub Release summary, and community links.
- **Learn** (`#/learn`): beginner lessons from `learn/*.md`, with their own
  sidebar, search and version selector. This area starts from zero programming
  knowledge and only uses features that work today. It is separate from Docs.
- **Docs** (`#/docs`): all repository Markdown rendered as searchable pages,
  with a section sidebar, in-page table of contents and a version selector.
  Documentation comes from `README.md`, `docs/*.md`, `spec/*.md`,
  `CHANGELOG.md`, `MIGRATION.md`, `ARCHITECTURE.md`, `DECISIONS.md`,
  `IMPLEMENTATION_STATUS.md` and generated API documentation. The Docs area
  leaves out the `learn/*.md` lessons so the two areas stay separate.
- **Playground** (`#/playground`, "Try it online"): an embedded Monaco Editor
  with Morrow syntax highlighting edits any example from `examples/`. **Run**
  (or Ctrl+Enter) executes the program in a Web Worker with the WebAssembly
  build of the bytecode VM (the default), the interpreter, or the native C
  generator. Compile errors show rendered diagnostics and `@test` files run as
  tests. A **Standard input** box passes text to `std.io` `input`, `readLine`
  and `readAll`. Edits are temporary and last until the tab is reloaded.
- **API reference** (`#/docs/reference/api`): generated from doc comments with
  `morrow doc --json`, the same data used for `.mh` headers.
- **Packages** (`#/packages`): search, filter by kind and owner, and package
  detail pages with README, API documentation, versions, dependencies,
  signatures, archive entries, owner controls, yanking and reports.
- **Toolchain packages**: toolchain pages show the parsed `toolchain.toml`:
  identity, host platforms, target platforms, compiler, VM, linker, assembler,
  SDK, permissions and component commands.
- **Account** (`#/account`): register, sign in with password or API token,
  edit profile, list packages you manage with download totals, manage
  organizations and members, create and revoke API tokens, and resolve
  security reports. A public package download never needs an account.
- **Downloads** (`#/downloads`): reads the GitHub Releases API directly. It
  shows the latest stable release, previous releases, platform and
  architecture selection, CLI and MorrowVM archives, support tier, SHA-256
  checksums, verification commands and release notes. There is no separate
  downloads database in the repository.
- **Community** (`#/community`): publishers and organizations derived from
  package ownership, most downloaded and recently updated packages, publisher
  and organization profile pages, and contribution links.

## Run it locally

```bash
cargo build --workspace
./target/debug/morrow registry serve --root .morrow-registry --bind 127.0.0.1:8787 --website website
```

Open `http://127.0.0.1:8787/`. If `website/index.html` exists in the current
directory, `--website` is optional. Register an account on the account page or
with `morrow pkg register`, then publish a package with `morrow pkg publish .`
to see it in the registry pages.

The website calls the API on the same origin (`/api/v1/...`). When opened
without a server (for example from `file://`), it tries
`http://127.0.0.1:8787`. If the registry is down, pages show an offline notice
and the downloads page shows a build-from-source section.

## Generate the data files

The static site reads generated JSON files:

| File | Contents |
|---|---|
| `website/data/docs.json` | Current documentation and Learn lessons (development channel) |
| `website/data/docs-stable.json` | Snapshot for the stable channel |
| `website/data/versions.json` | Channels, current version and stable snapshot version |
| `website/data/api-docs.json` | Raw API items from `morrow doc --json` |
| `website/data/examples.json` | Runnable example sources (including the 23 chapter 17 programs), modes and descriptions for the playground |

Build them with:

```bash
python3 tools/build_website.py
```

The generator needs a built CLI (`cargo build -p morrow-cli`) or `--morrow
PATH` for the API reference. It has no third-party Python dependencies.

Options:

- `--check`: fail if any generated file on disk is out of date. CI runs this.
- `--snapshot-stable`: replace `docs-stable.json` with the current docs and
  set the stable version to the workspace version. Use this at release time.
  Normal development builds leave the stable snapshot alone.

The version selector lists **Stable** (the snapshot) and **Development**
(the current workspace docs). While the workspace version equals the stable
snapshot, both show the same text.

## Playground and WebAssembly

The playground runs the same parser, type checker, diagnostics, bytecode VM,
tree-walking interpreter and native C generator as the native CLI, compiled to
WebAssembly by the `morrow-wasm` crate. The module has no imports. It takes
UTF-8 source through linear memory and returns a JSON result with diagnostics,
stdout, stderr, exit code, test outcomes and, for the native engine, generated
C source. The browser bridge is `website/assets/morrow-wasm.js`; the page starts
it in the Web Worker `website/assets/morrow-worker.js` so a running program does
not block the page. The worker asks the page to run engine 1 (bytecode VM),
0 (interpreter) or 2 (native C generator) and passes the standard-input box
through `morrow_run_engine_with_input`.

Build the module and copy it into the site:

```bash
rustup target add wasm32-unknown-unknown
python3 tools/build_wasm.py
```

`tools/build_wasm.py` builds the `wasm` Cargo profile (`opt-level = "s"`,
LTO, stripped) and writes `website/wasm/morrow.wasm`.

In the browser sandbox, the `Fs` capability uses an in-memory filesystem
seeded with `examples/words.txt`. Files written by a program last for that run
and clear before the next run. The `Assets` capability contains `words.txt`,
`Args` is empty, and `Clock.nowMillis` returns 0. The bytecode VM engine encodes
the checked program to an `MBC1` image, validates and decodes it, then runs the
decoded module. The native engine returns the C11 source that `morrow build`
would pass to the C compiler, or the `N001`/`N002` native diagnostics. A browser
has no host C compiler, so the playground cannot compile or execute the native
executable itself.

Monaco Editor 0.52.2 is vendored under `website/vendor/monaco/` with its MIT
license and third-party notices. The site loads Monaco and its CSS only on the
playground page. The custom `morrow` language definition covers keywords,
types, strings, raw strings, numbers, comments, attributes, labels and
function calls, with a dark theme that matches the site. Code fences labeled
`morrow` in the docs and package pages get the same colors from a small
highlighter in `app.js`.

The playground has a Node test and a committed browser test suite:

```bash
node --test hosting/test/wasm.test.mjs
npm ci
npx playwright install chromium
npm run test:browser
```

`wasm.test.mjs` loads the real `website/wasm/morrow.wasm` through the browser
bridge and runs every example in `examples/manifest.tsv` with both the
interpreter and the bytecode VM, compares their output with
`examples/expected/*.out`, checks the in-memory filesystem, compile errors,
failing tests and native C generation. `tests/browser/playground.spec.js` uses
Playwright with a small static test server in `tests/browser/server.mjs` and
checks Monaco syntax colors, worker execution, the three engines, temporary
edits across example and route switches, Reset, reload, tests, compile errors,
Ctrl+Enter, docs highlighting and the mobile layout. The root `package.json`
only installs the browser test tool; the website itself still has no npm build
step.

## Deployment

The website and package registry are hosted on FreeBuff Sites:

| Environment | URL |
|---|---|
| Production | <https://morrow-mp0kh0.freebuff.site> |
| Preview | <https://morrow-mp0kh0-preview.freebuff.site> |

A FreeBuff Sites Worker (`hosting/worker.js`) serves the static files in
`website/` from the `ASSETS` binding and the `/api/v1` registry API from two
bindings:

| Binding | Type | Contents |
|---|---|---|
| `DB` | D1 database | Accounts, tokens, organizations, package metadata, versions and reports |
| `FILES` | R2 bucket | Immutable `.mpk` archives at `packages/<name>/<version>.mpk` |

The API is implemented in plain JavaScript modules in `hosting/` with no npm
dependencies: `worker.js` (routing, CORS and static files), `registry.js`
(accounts, tokens, organizations, publishing, search, downloads, owners,
yanking and reports), `mpk.js` (complete `.mpk` reader and validator),
`toml.js`, `semver.js` and `crypto.js` (WebCrypto SHA-256, PBKDF2 and Ed25519).
It follows the same routes and response shapes as `morrow-registry`; see
[registry.md](registry.md). Tables are created by the Worker on the first API
request.

Use the hosted registry from the CLI:

```bash
morrow pkg register --username you --password '...' --registry https://morrow-mp0kh0.freebuff.site
morrow pkg publish . --registry https://morrow-mp0kh0.freebuff.site
morrow pkg add geometry --registry https://morrow-mp0kh0.freebuff.site
morrow pkg install --registry https://morrow-mp0kh0.freebuff.site
morrow toolchain install NAME --registry https://morrow-mp0kh0.freebuff.site
```

`site-manifest.json` at the repository root lists the Worker modules, the
compatibility date, the `website/` assets directory and the client-side
fallback. Before a deploy, run `python3 tools/build_website.py
--snapshot-stable` so the hosted documentation data matches the latest
Markdown. Deploy the preview first, check it, then deploy production.

### Run and test the hosted Worker locally

```bash
npx wrangler dev --config hosting/wrangler.jsonc --port 8788
```

Wrangler runs the same Worker with local D1 and R2 storage and the `website/`
assets. In another terminal:

```bash
node --test hosting/test/unit.test.mjs
MORROW_TEST_BASE=http://127.0.0.1:8788 node --test hosting/test/api.test.mjs
```

`unit.test.mjs` covers the TOML parser, semver ordering, the `.mpk` reader,
real CLI archive and signature fixtures, Ed25519 verification and password
hashing. `api.test.mjs` exercises the HTTP API end to end: static files, CORS,
accounts, token revocation, signed publishing, search, downloads, yanking,
owners, private packages, organizations and reports. The same API test accepts
a deployed base URL with `MORROW_TEST_BASE`. The tests use only Node.js
built-ins (Node 20 or newer).

### Other hosts

Any static host can serve `website/`, but pages that use accounts, packages or
reports need a registry URL on the same origin. `morrow registry serve
--website website` serves the static site and the Rust registry API together
for a self-hosted deployment. The downloads page works without a registry
because it reads GitHub Releases directly.

## Limits

- The Markdown renderer used by the generator and the site covers the
  constructs in this repository: headings, paragraphs, lists, tables, code
  blocks, blockquotes, links, emphasis and inline code. It is not a full
  CommonMark implementation.
- The downloads page uses the unauthenticated GitHub API, which is rate
  limited. If the limit is reached it says so and links to GitHub.
- Account email cannot be edited on the website; only display name and bio can
  be changed.
- Package analytics are totals stored by the registry, not per-day time series.
- The playground runs the bytecode VM and interpreter, and generates native C,
  in a Web Worker. It cannot compile or run a native executable in the browser
  because there is no host C compiler. It uses an in-memory `Fs`, empty `Args`,
  one embedded asset (`words.txt`) and a fixed clock value. Programs share the
  50 million step limit and run in one worker, so a long loop keeps that worker
  busy until the limit stops it.
