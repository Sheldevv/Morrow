# Official libraries

These projects are the first official Morrow libraries. Each project builds a
`.mpk` package whose canonical package name is in the `@morrow` namespace for
manual registry upload.

| Directory | Package name | Kind | Deliverable |
|---|---|---|---|
| [`raylib/`](raylib/README.md) | `@morrow/raylib` | `native-library` | `dist/packages/raylib-0.1.0.mpk` |
| [`morrow-gui/`](morrow-gui/README.md) | `@morrow/gui` | `library` | `dist/packages/morrow-gui-0.1.0.mpk` |
| [`morrow-gfx/`](morrow-gfx/README.md) | `@morrow/gfx` | `library` | `dist/packages/morrow-gfx-0.1.0.mpk` |

The three deliverables are checked-in in [`../dist/packages/`](../dist/packages).
Publish each one with the registry owner account; do not rename the package in
`morrow.toml`, because the manifest name is the canonical registry identity.

## Build and verify

From the repository root:

```bash
morrow check libraries/morrow-gfx/src/lib.morrow
morrow test libraries/morrow-gfx/src/lib.morrow
morrow check libraries/morrow-gui/src/lib.morrow
morrow test libraries/morrow-gui/src/lib.morrow
morrow check libraries/raylib/src/lib.morrow
morrow test libraries/raylib/src/lib.morrow

morrow package libraries/morrow-gfx -o dist/packages/morrow-gfx-0.1.0.mpk
morrow package libraries/morrow-gui -o dist/packages/morrow-gui-0.1.0.mpk
morrow package libraries/raylib -o dist/packages/raylib-0.1.0.mpk

morrow inspect dist/packages/morrow-gfx-0.1.0.mpk --list --verify
morrow inspect dist/packages/morrow-gui-0.1.0.mpk --list --verify
morrow inspect dist/packages/raylib-0.1.0.mpk --list --verify
```

`morrow-gfx` and `morrow-gui` are pure Morrow libraries. Their packages contain
a checked bytecode image, generated API header and docs, README and metadata.
`raylib` is a native-library package with the official raylib 6.2 headers and
native libraries for Linux, macOS and Windows, its checked-in Morrow header,
and `bytecode/lib.mbc` containing the compiled Morrow helpers and external C
declaration stubs.

## Current limits

- `morrow check`, `morrow run`, `morrow test` and `morrow lsp` import project
  dependencies with `use`, including the Morrow source, `.mh` headers, C header
  declarations and packaged bytecode of these libraries. Native builds link a
  packaged C library, and VM-fused C-library applications embed its target
  shared library and FFI manifest. Pure bytecode images cannot call C bindings.
- `raylib` bundles the real C headers and libraries. Its pure Morrow helpers
  run in the interpreter, bytecode VM and VM-fused executable; C functions
  such as `InitWindow` require a native or VM-fused build and report an explicit
  error in a plain interpreter or bytecode image without FFI.
- `morrow-gfx` has a software frame model, not a GPU/window backend.
  `morrow-gui` has layout and hit testing, not a window or renderer.
