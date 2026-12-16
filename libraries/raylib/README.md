# Morrow raylib (`@morrow/raylib`)

`morrow-raylib` is the official raylib package for Morrow. It bundles the
official raylib 6.2 C headers and native libraries for the supported desktop
platforms, plus the planned Morrow-facing header and documentation.

The package is a `native-library` package. Its `.mpk` contains the platform
archives under `native/`, the C headers and Morrow header under `headers/`,
generated docs, the raylib license, this README and package metadata.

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

## Planned Morrow API

`src/lib.morrow` defines the value types `Vector2`, `Color`, `Rectangle`,
`Camera2D` and `Key`, plus vector, color, rectangle and camera helpers. Those
helpers are checked and tested by the Morrow toolchain. Window, input, drawing,
texture, audio and timing calls are provided by the bundled C API in
`headers/raylib.h`; they are the planned FFI surface for this package.

## Build, test and package

The package builder does not compile `kind = "native-library"` sources, so
check the binding helpers separately, then package:

```bash
morrow check src/lib.morrow
morrow test src/lib.morrow
morrow doc --json src/lib.morrow > headers/raylib.mh
morrow doc src/lib.morrow > docs/raylib.md
morrow doc --from-header headers/raylib.mh > /dev/null
morrow package . -o ../../dist/packages/raylib-0.1.0.mpk
morrow inspect ../../dist/packages/raylib-0.1.0.mpk --list --verify
```

The checked-in deliverable is `dist/packages/raylib-0.1.0.mpk`. Publish it with
the canonical package name `@morrow/raylib`.

## Honest limits

- Morrow cannot call C yet: there is no working `extern` block or binding
  generator. A C program can use the bundled headers and libraries today, and
  the `.mh` header records the planned Morrow surface, but a Morrow program
  cannot invoke raylib functions yet.
- The reference compiler cannot import library packages yet. The package is a
  complete, reproducible distribution artifact; source-level linking is future
  work.
- The macOS, Linux and Windows binaries are the official prebuilt raylib 6.2
  release files. They were checked for archive validity and architecture, not
  linked into a test executable in this environment.
