# Morrow raylib (`@morrow/raylib`)

`morrow-raylib` is the official raylib package for Morrow. It bundles the
official raylib 6.2 C headers and native libraries for the supported desktop
platforms, plus the Morrow helper module, header and documentation.

The package is a `native-library` package. Its `.mpk` contains the platform
archives under `native/`, the C headers and Morrow header under `headers/`,
the compiled helper module `bytecode/lib.mbc`, generated docs, the raylib
license, this README and package metadata. The bytecode module contains the
pure Morrow helpers from `src/lib.morrow` together with external stubs for the
C header declarations, so helpers such as `rectangle` execute normally while
native calls such as `DrawTexturePro` go through VM-fused FFI.

## Bundled raylib 6.2 artifacts

Source: the official raylib 6.2 release assets from
<https://github.com/raysan5/raylib/releases/tag/6.2>.

| Platform directory | Files |
|---|---|
| `native/linux-x86_64/` | `libraylib.a`, `libraylib.so.6.2.0` |
| `native/linux-aarch64/` | `libraylib.a`, `libraylib.so.6.2.0` |
| `native/macos-x86_64/` | universal `libraylib.a`, universal `libraylib.6.2.0.dylib` |
| `native/macos-aarch64/` | universal `libraylib.a`, universal `libraylib.6.2.0.dylib` |
| `native/windows-x86_64/` | MSVC `raylib.lib`, `raylibdll.lib`, `raylib.dll` |
| `native/windows-x86_64-mingw/` | MinGW `libraylib.a`, `libraylibdll.a`, `raylib.dll` |
| `native/windows-aarch64/` | MSVC `raylib.lib`, `raylibdll.lib`, `raylib.dll` |

The macOS files are universal binaries, placed in both macOS architecture
directories so platform selection is simple. The Linux shared libraries are
versioned; use the static archives for a self-contained build or add the
versioned shared library to your loader path.

Headers in `headers/`:

- `raylib.h`, `raymath.h` and `rlgl.h` from the official raylib 6.2 release.
- `raylib.mh`: the machine-readable Morrow API header generated from
  `src/lib.morrow`.
- `docs/raylib.md`: rendered documentation for the same header.

The package includes raylib's original zlib-style `LICENSE` at the package
root.

## Morrow API

`src/lib.morrow` defines the value types `Vector2`, `Color`, `Rectangle`,
`Camera2D` and `Key`, plus vector, color, rectangle and camera helpers. It also
publishes `pub extend` blocks for `Vector2` (`add`, `sub`, `scale`, `dot`) and
`Rectangle` (`contains`). Those helpers are checked and tested by the Morrow
toolchain. Window, input, drawing, texture, audio and timing calls come from
the bundled C headers (`raylib.h`, `raymath.h`, `rlgl.h`).

With the package as a project dependency, `use raylib` exposes the Morrow
helpers and the C header declarations without a prefix; `use raylib as rl`
exposes them as `rl.InitWindow(...)`, `rl.Vector2`, `rl.LIGHTGRAY`, and so on.

## Build, test and package

`morrow package` compiles `src/lib.morrow` with the generated C-header binding
declarations into `bytecode/lib.mbc`. Check and test the helpers, then package:

```bash
morrow check src/lib.morrow
morrow test src/lib.morrow
morrow package . -o ../../dist/packages/raylib-0.1.0.mpk
morrow inspect ../../dist/packages/raylib-0.1.0.mpk --list --verify
```

To refresh the checked-in documentation and header:

```bash
morrow doc --json src/lib.morrow > headers/raylib.mh
morrow doc src/lib.morrow > docs/raylib.md
morrow doc --from-header headers/raylib.mh > /dev/null
```

The checked-in deliverable is `dist/packages/raylib-0.1.0.mpk`. Publish it with
the canonical package name `@morrow/raylib`.

## Calling raylib from Morrow

Use the packaged raylib native library in VM-fused mode (no local compiler is
invoked by `--fused-vm`):

```bash
morrow build --fused-vm --target linux-x86_64 --assets assets/ src/main.morrow -o app
./app
```

`examples/raylib-flappybird` is a complete Flappy Bird-style example that loads
textures with `LoadTexture` (`Texture2D` returned by value), draws with
`DrawTexturePro`/`DrawTextureEx` (`Rectangle`, `Vector2`, `Color`, `Font`), uses
`MeasureTextEx` and `DrawTextEx`, checks collisions and embeds `assets/`.
Build it with `--fused-vm --target all --assets assets/`; `--test` runs a
deterministic automated session and saves a screenshot. The example was run
end to end on Linux x86_64 (Xvfb/llvmpipe) and Windows x86_64 under Wine, after
copying the executable outside the project. The VM-fused runtime FFI supports
C structs by value (arguments and returns), struct pointers, opaque pointers,
arrays/nested structs/typedef aliases and target-dependent ABI layouts for
x86_64 System V, Windows x64 and AArch64. Unions, bitfields, callbacks,
variadic calls, mutable array write-back and ownership transfer are reported as
unsupported at call time.

## Honest limits

- C calls require a native build or a VM-fused (`--fused-vm`) executable with
  the packaged shared library for the target. Calling a C function such as
  `InitWindow` in the plain interpreter or in a bytecode/standalone VM image
  without the embedded native payload panics with an explicit message.
- The package is importable with `use raylib` in `morrow check`, `morrow run`,
  `morrow test`, `morrow lsp` and `morrow build`. Native and `--fused` builds
  link the packaged raylib library for the target; bytecode images do not
  execute C calls.
- The macOS, Linux and Windows binaries are the official prebuilt raylib 6.2
  release files. Linux x86_64 and Windows x86_64 were linked/loaded through the
  VM-fused FlappyBird example here (Windows under Wine); the macOS and AArch64
  binaries were checked structurally and packaged but not executed in this
  environment.
