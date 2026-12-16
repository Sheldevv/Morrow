# Editor support

Morrow ships a language server and two editor extensions. The server is part of
the toolchain, so every editor gets the same parser, checker and diagnostics.

| Piece | Location | Status |
|---|---|---|
| Language server | `crates/morrow-lsp`, command `morrow lsp` | implemented |
| VS Code extension | `editors/vscode` | implemented, not yet loaded in a VS Code window here |
| Zed extension | `editors/zed` | implemented, WASM crate builds, grammar parses every example |

The extensions do not contain a second compiler. They start `morrow lsp`,
forward LSP requests and render the results.

## Release packages

Every Morrow release publishes two editor artifacts with the platform archives
and checksums:

| IDE | Release artifact | Format |
|---|---|---|
| VS Code | `morrow-vscode-<version>.vsix` | Install with `code --install-extension` or **Extensions: Install from VSIX...** |
| Zed | `morrow-zed-<version>.tar.gz` (+ `morrow-zed-<version>.json`) | Packaged extension archive from the official `zed-extension` CLI, for the Zed extension registry |

Both extensions are versioned with the toolchain (`0.5.1` for this release).
They still need the `morrow` CLI on `PATH` for the language server and
commands. The Zed archive contains the compiled extension, grammar and
language files; local development uses the source directory below.

## What the language server does

`morrow lsp` speaks JSON-RPC over stdin and stdout. It checks one file at a
time, because the compiler itself compiles one file today.

| Feature | Behaviour |
|---|---|
| Diagnostics | Lexer, parser and checker errors and warnings, published as you type |
| Completion | Locals, functions, types, constants, enum variants, keywords, snippets, and after `.` the fields and methods of the receiver type |
| Hover | Signatures, doc comments, local types, built-in methods and types |
| Signature help | Function and method parameters, with the active parameter |
| Go to definition | Declarations in the current file |
| Document symbols | Functions, types, fields, enums, variants, constants, `extend` methods |
| Inlay hints | Inferred `let`/`var` types and parameter names at call sites |
| Semantic tokens | Keywords, declared and built-in types, functions, methods, variables, parameters, fields, variants, strings, numbers, comments, operators, attributes |

Settings and commands are editor-specific. The server has no configuration
today.

### What it does not do

- **Rename, references, code actions and formatting.** The compiler has no
  formatter yet; rename and rename across files are not implemented.
- **More than one file.** Imports are accepted and ignored by the compiler, so
  navigation and completion stop at the file boundary.
- **Completion in broken files.** Diagnostics still arrive, and completion falls
  back to literals and known local types, but a file that does not parse gets no
  checker-derived types.
- **Full project indexing.** There is no workspace symbol search.
- **DAP and REPL.** There is no debug adapter and no REPL.

## VS Code

The extension is in [`editors/vscode`](../editors/vscode/README.md). It has no
npm dependencies and no build step.

### Try it from source

1. Open `editors/vscode` in VS Code.
2. Press `F5`. This opens an Extension Development Host.
3. Open a `.morrow` file.

Set `morrow.path` if the executable is not on `PATH`. The extension warns once
and keeps the TextMate highlighting when the binary is missing.

### Package it

```bash
cd editors/vscode
npx @vscode/vsce@4.1.1 package --out ../../dist/morrow-vscode-0.5.1.vsix
code --install-extension ../../dist/morrow-vscode-0.5.1.vsix
```

You can also install `morrow-vscode-<version>.vsix` directly from a GitHub
Release.

### Features

- TextMate grammar with keywords, types, functions, methods, fields, variants,
  attributes, lifetimes, numbers with suffixes, interpolation and format
  specifications, doc comments and nested block comments.
- Language configuration for comments, brackets, auto-closing pairs and
  indentation.
- Snippets for `fn`, `main`, `let`, `var`, `if let`, `match`, `for`, `type`,
  `enum`, `extend`, `test`, `throws`, doc comments and more.
- Providers for everything in the server table above, plus a Problems entry for
  every diagnostic.
- Run button in the title bar, status bar item, context menu and command
  palette.

### Commands and shortcuts

| Command | Shortcut | Runs |
|---|---|---|
| Morrow: Run File | `Ctrl+F5` (`Cmd+F5`) | `morrow run FILE` |
| Morrow: Build Native Executable | `Ctrl+Shift+B` (`Cmd+Shift+B`) | `morrow build FILE` |
| Morrow: Build Fused Executable | none | `morrow build --fused FILE` |
| Morrow: Test File | `Ctrl+Alt+T` (`Cmd+Alt+T`) | `morrow test FILE` |
| Morrow: Check File | none | `morrow check FILE` |
| Morrow: Restart Language Server | none | restart `morrow lsp` |

Commands save the active file first and run in a terminal in its folder. The
extension also contributes a `morrow` task type for `run`, `build`,
`buildFused`, `test` and `check`.

### Settings

| Setting | Default | Meaning |
|---|---|---|
| `morrow.path` | `morrow` | Path to the Morrow executable |
| `morrow.server.enabled` | `true` | Start the language server |
| `morrow.run.args` | `[]` | Extra arguments for Run |

## Zed

The extension is in [`editors/zed`](../editors/zed/README.md). Zed uses
tree-sitter for highlighting; it does not read TextMate grammars. The grammar
is in [`editors/tree-sitter-morrow`](../editors/tree-sitter-morrow/README.md)
and parses every program in [`examples/`](../examples).

### Install as a development extension

1. Build the toolchain: `cargo build --release`, then put `target/release` on
   `PATH`.
2. In Zed, run `zed: install dev extension` and choose `editors/zed`.
3. Open a `.morrow` file. The language name is **Morrow**.

Zed compiles the Rust extension for `wasm32-wasip2` and the grammar itself. It
needs Rust and downloads its own wasi-sdk.

### Grammar pin

`extension.toml` loads the grammar from this repository:

```toml
[grammars.morrow]
repository = "https://github.com/Sheldevv/Morrow"
rev = "3c36bfaf9cc4338ed8c5ce010d8313621a029b99"
path = "editors/tree-sitter-morrow"
```

Zed clones the repository into `editors/zed/grammars/morrow`, checks out `rev`,
and compiles the grammar at `path` inside that clone. The grammar must stay
outside `editors/zed/grammars/` because Zed uses that directory for its clone.
`rev` is pinned to the full SHA of a pushed commit that contains the generated
parser, because Zed fetches with `--depth 1 origin <rev>`; branch names, tags
and short SHAs can fail. After changing the grammar, update `rev` to the new
full commit SHA.

If the grammar is not pushed yet, point the entry at the local repository and a
local commit:

```toml
[grammars.morrow]
repository = "file:///absolute/path/to/Morrow"
rev = "<full SHA of a local commit that contains editors/tree-sitter-morrow>"
path = "editors/tree-sitter-morrow"
```

The commit must exist; an uncommitted grammar cannot be fetched. Do not keep
this local override in a commit.

### Queries

Zed reads `highlights.scm`, `brackets.scm`, `indents.scm`, `outline.scm` and
`runnables.scm` from `editors/zed/languages/morrow`, not from the grammar
repository. The first four are copies of the grammar's queries. After a grammar
query change, copy them again:

```bash
cd editors/zed
cp ../tree-sitter-morrow/queries/highlights.scm \
   ../tree-sitter-morrow/queries/brackets.scm \
   ../tree-sitter-morrow/queries/indents.scm \
   ../tree-sitter-morrow/queries/outline.scm \
   languages/morrow/
```

`runnables.scm` puts a run button next to `fn main`; it uses the `morrow-run`
tag from the task file.

### Run tasks and shortcuts

Zed extensions cannot add global keybindings. They can add language tasks, and
this extension ships them in `editors/zed/languages/morrow/tasks.json`:

- Morrow: run current file
- Morrow: build current file
- Morrow: test current file
- Morrow: check current file

Bind them in `~/.config/zed/keymap.json`:

```json
[
  {
    "context": "Workspace",
    "bindings": {
      "ctrl-shift-r": ["task::Spawn", { "task_name": "Morrow: run current file" }],
      "ctrl-shift-b": ["task::Spawn", { "task_name": "Morrow: build current file" }],
      "ctrl-shift-t": ["task::Spawn", { "task_name": "Morrow: test current file" }]
    }
  }
]
```

Zed starts with `ctrl-shift-r` bound to `task::Rerun`; the binding above
replaces it. On macOS, use the `cmd-` forms or keep `ctrl-`.

Semantic tokens are off by default in Zed. To combine them with the grammar:

```json
{
  "semantic_tokens": "combined"
}
```

## Check the editor work

```bash
# The server unit tests and the end-to-end LSP test in the CLI suite.
cargo test -p morrow-lsp
cargo test -p morrow-cli --test cli language_server

# The VS Code extension files and TextMate regular expressions.
cd editors/vscode && node test/validate.js

# The Zed grammar parses every example with no ERROR nodes.
cd editors/tree-sitter-morrow
tree-sitter parse -q ../../examples/*.morrow
tree-sitter query queries/highlights.scm ../../examples/enums.morrow
cd ../zed
cargo build --target wasm32-wasip2 --release
```

The repository tests do not open VS Code or Zed. They check the protocol, the
grammar, the queries, the extension manifests and the extension scripts. The
extensions were not loaded in a real editor window in this environment; check
the panel, the run button and keybindings in your editor.
