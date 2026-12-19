# Morrow for Zed

Syntax highlighting, outline, bracket matching, indentation, and the Morrow
language server for `.morrow` files.

The extension starts `morrow lsp` from the `morrow` toolchain. The server
provides diagnostics, completion, hover, signature help, inlay hints,
go-to-definition, document symbols, and semantic tokens. It reads `morrow.toml`
and loads project dependencies for `use`, so imported libraries complete, hover
and type-check. The tree-sitter grammar provides highlighting, brackets,
indentation, and the outline.

## Requirements

- `morrow` on `PATH`. Build it from the Morrow repository with
  `cargo build --release` and add `target/release` to `PATH`.
- A current Zed. The extension uses `schema_version = 1` and
  `zed_extension_api = "0.7.0"`, and Zed compiles it for `wasm32-wasip2`.

## Install from a release or the extension registry

Every Morrow release publishes `morrow-zed-<version>.tar.gz` and
`morrow-zed-<version>.json`. These are the packaged extension archive and
manifest produced by Zed's official `zed-extension` CLI for the Zed extension
registry. They contain the compiled extension, the compiled grammar, the
language configuration and the queries. The archive requires version `0.6.2`.

## Install as a dev extension

1. In Zed, run `zed: install dev extension` and select this directory
   (`editors/zed`).
2. Open a `.morrow` file. The language name is **Morrow**.

Zed compiles the Rust extension and the tree-sitter parser itself. It needs
Rust (through rustup) and downloads its own wasi-sdk. If the language server
does not start, open `zed: open log` and check that `morrow` is on `PATH`.

Zed clones the grammar into `editors/zed/grammars/morrow/`. That directory is
ignored and must not contain source files. If an earlier install attempt left
a folder there, delete it and install again.

## Grammar source and the pin

`extension.toml` loads the grammar from this repository:

```toml
[grammars.morrow]
repository = "https://github.com/Sheldevv/Morrow"
rev = "e932e9473c056c9dc17304d90f72c2d1d7443ad6"
path = "editors/tree-sitter-morrow"
```

Zed clones that repository into `editors/zed/grammars/morrow/`, fetches `rev`,
checks it out, and compiles
`editors/zed/grammars/morrow/editors/tree-sitter-morrow/src/parser.c`. The
grammar lives at `editors/tree-sitter-morrow`, outside the extension, because
Zed needs `editors/zed/grammars/morrow` for its own clone.

`rev` is pinned to the full SHA of a pushed commit on `main` that contains the
generated parser. Zed does `git fetch --depth 1 origin <rev>`, so a branch
name, tag or short SHA can fail. After changing the grammar or parser, update
`rev` to the new full commit SHA.

```sh
git rev-parse HEAD   # after pushing a commit that contains src/parser.c
```

## Package an extension archive

The release workflow uses Zed's `zed-extension` CLI and writes
`morrow-zed-<version>.tar.gz` and `.json`. To run it locally:

```sh
zed-extension --source-dir editors/zed --output-dir dist/zed --scratch-dir /tmp/zed-scratch
```

The pinned grammar commit must already be pushed. The archive is for the Zed
extension registry; use the dev extension flow above for local iteration.

If the grammar is not pushed yet, or you are changing it, point the entry at a
local checkout that is a git repository with a commit:

```toml
[grammars.morrow]
repository = "file:///absolute/path/to/Morrow"
rev = "<full SHA of a local commit that contains editors/tree-sitter-morrow>"
path = "editors/tree-sitter-morrow"
```

This clones the whole Morrow repository from disk. The commit must exist; an
uncommitted grammar cannot be fetched. Do not keep this local override in a
commit.

## Queries

Zed loads `highlights.scm`, `brackets.scm`, `indents.scm`, `outline.scm`, and
`runnables.scm` from the language directory (`languages/morrow/`), not from the
grammar repository. The first four are copies of the grammar's queries in
`editors/tree-sitter-morrow/queries/`. `runnables.scm` is maintained here.
After changing the grammar queries, copy them across:

```sh
cd editors/zed
cp ../tree-sitter-morrow/queries/highlights.scm \
   ../tree-sitter-morrow/queries/brackets.scm \
   ../tree-sitter-morrow/queries/indents.scm \
   ../tree-sitter-morrow/queries/outline.scm \
   languages/morrow/
```

## Run shortcuts and tasks

Zed extensions cannot add global keybindings. This extension does ship language
tasks in `languages/morrow/tasks.json`, so they appear in `task: spawn` when a
Morrow file is open. `runnables.scm` also puts a run indicator next to
`fn main`; it runs the `morrow-run` task, which is `Morrow: run current file`:

- `Morrow: run current file`
- `Morrow: build current file`
- `Morrow: test current file`
- `Morrow: check current file`

Add shortcuts in `~/.config/zed/keymap.json` (`zed: open keymap`). The task name
must match the label exactly:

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

On macOS, use `cmd-shift-r` and the other `cmd-` forms instead, or keep the
`ctrl-` bindings.

The same tasks work from a project-local `.zed/tasks.json`:

```json
[
  {
    "label": "morrow: run current file",
    "command": "morrow",
    "args": ["run", "$ZED_FILE"],
    "save": "current"
  },
  {
    "label": "morrow: build current file",
    "command": "morrow",
    "args": ["build", "$ZED_FILE"],
    "save": "current"
  },
  {
    "label": "morrow: test current file",
    "command": "morrow",
    "args": ["test", "$ZED_FILE"],
    "save": "current"
  }
]
```

`ctrl-shift-r` is bound to `task::Rerun` by default in Zed. The binding above
replaces it. `alt-shift-t` and `alt-t` still open the task picker and rerun.

## Semantic tokens

The server sends standard LSP semantic tokens. Zed turns them off by default.
To combine them with the grammar's highlighting, add this to
`~/.config/zed/settings.json`:

```json
{
  "semantic_tokens": "combined"
}
```

## Honest limits

- The tree-sitter grammar emits `/** ... */` as one `doc_block_comment` node,
  so Zed colors the whole block as documentation but does not separately
  highlight inner JSDoc tags, `{Type}` annotations or parameter names yet.
  VS Code does.
- The language server checks the open file plus direct dependency modules from
  `morrow.toml`. Go-to-definition does not jump into imported packages, and
  bytecode or native `morrow build` rejects library imports; use `morrow run`
  or `morrow test`.
- C header declarations provide types, docs, completion and parameters, but
  calling a C function in the interpreter panics until native FFI exists.

## Develop

```sh
rustup target add wasm32-wasip2
cargo build --target wasm32-wasip2 --release
cargo check
```

The build output goes to `target/`, which is gitignored. Install the dev
extension again after a change.

## Sources used

- [Developing Extensions](https://zed.dev/docs/extensions/developing-extensions):
  `schema_version = 1`, extension layout, `wasm32-wasip2`, `register_extension!`.
- [Language Extensions](https://zed.dev/docs/extensions/languages):
  grammar `repository`/`rev`/`path`, `file://` for local development,
  `languages/<name>/config.toml` keys, language server entries, semantic tokens.
- [Tasks](https://zed.dev/docs/tasks): `languages/<language>/tasks.json`,
  `$ZED_FILE`, `task::Spawn` with `task_name`.
- [zed_extension_api 0.7.0](https://docs.rs/zed_extension_api/0.7.0/): the
  `Extension` trait, `Worktree::which`, `Worktree::shell_env`, `Command`.
- [Zed extension manifest source](https://github.com/zed-industries/zed/blob/main/crates/extension/src/extension_manifest.rs):
  `GrammarManifestEntry` and `LanguageServerManifestEntry` fields.
