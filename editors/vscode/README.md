# Morrow for VS Code

Morrow language support in VS Code. Highlighting and snippets work on their
own. Diagnostics, completion, hover, signature help, go to definition, symbols,
inlay hints and semantic highlighting come from the Morrow language server
(`morrow lsp`).

## Features

- Syntax highlighting for functions, types, enums, attributes, string
  interpolation and format specifications, doc comments, lifetimes and numbers.
- Completion for local names, keywords, types, functions and methods.
- Hover types and documentation, signature help, go to definition.
- Type inlay hints and parameter name hints.
- Outline and breadcrumbs for declarations.
- Errors and warnings in the Problems panel, refreshed as you type.
- Run button in the editor title bar, status bar and context menu.
- Commands and shortcuts for run, build, fused build, test and check.
- Snippets for declarations, control flow, patterns, tests and pipelines.

## Requirements

The `morrow` executable must be on your `PATH`, or set `morrow.path` to its full
path. The extension starts `morrow lsp`; if the executable is missing it shows
one warning and leaves the commands available.

## Run the extension from source

1. Open this `editors/vscode` folder in VS Code.
2. Press `F5`. VS Code opens an Extension Development Host.
3. Open a `.morrow` file in the new window.

There are no npm dependencies and no build step.

## Install from a release

Every Morrow release publishes `morrow-vscode-<version>.vsix`. Download it and
install it with:

```bash
code --install-extension morrow-vscode-0.5.1.vsix
```

Or open **Extensions: Install from VSIX...** in VS Code.

## Package the extension

```bash
npx @vscode/vsce@4.1.1 package --out ../../dist/morrow-vscode-0.5.1.vsix
code --install-extension ../../dist/morrow-vscode-0.5.1.vsix
```

## Settings

| Setting | Default | Meaning |
|---|---|---|
| `morrow.path` | `morrow` | Path to the Morrow executable. |
| `morrow.server.enabled` | `true` | Start `morrow lsp` for language features. |
| `morrow.run.args` | `[]` | Extra arguments for Run. |

## Commands and shortcuts

| Command | Shortcut | Action |
|---|---|---|
| Morrow: Run File | `Ctrl+F5` (`Cmd+F5`) | `morrow run FILE` with `morrow.run.args`. |
| Morrow: Build Native Executable | `Ctrl+Shift+B` (`Cmd+Shift+B`) | `morrow build FILE`. |
| Morrow: Build Fused Executable | - | `morrow build --fused FILE`. |
| Morrow: Test File | `Ctrl+Alt+T` (`Cmd+Alt+T`) | `morrow test FILE`. |
| Morrow: Check File | - | `morrow check FILE`. |
| Morrow: Restart Language Server | - | Restart `morrow lsp`. |

Commands save the file before they run, then start a terminal in the file's
folder. The extension also registers a `morrow` task type with `run`, `build`,
`buildFused`, `test` and `check` actions.

## Honest limits

- The extension does not compile Morrow. It forwards requests to `morrow lsp`.
- Semantic highlighting needs the server to return semantic tokens. If a
  server does not advertise the feature, the TextMate grammar still highlights
  the file.
- The language server checks one file at a time, as the compiler does today.

## Validation

```bash
node test/validate.js
```

The script parses every JSON file, compiles every TextMate regular expression,
checks command handlers and snippet prefixes, and tests the LSP message framing
with partial and non-ASCII frames.
