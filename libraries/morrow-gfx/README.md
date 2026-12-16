# Morrow GFX (`@morrow/gfx`)

`morrow-gfx` is the official 2D graphics package for Morrow. It provides value
types and a small software frame model that run with the current interpreter
and bytecode VM.

The package is a pure Morrow library (`kind = "library"`). Its `.mpk` contains
the checked library image, the generated API header, generated API docs, this
README and package metadata.

## What it provides

- `Vec2`: vector math (`add`, `sub`, `scale`, `dot`, `length`, `normalized`,
  `lerp`, `distance`).
- `Color`: 8-bit RGBA colors, packed integer conversion, `withAlpha` and common
  named colors.
- `Rect`: coordinates, size, `contains`, `center` and `intersects`.
- `Key` and `Input`: `inputState()` creates empty state; held keys use `press`, `release`, `isDown` and `axis`.
- `Frame`: a software pixel buffer with `clear`, `setPixel`, `pixel`, `fillRect`,
  `rect`, `line`, `circle` and `triangle` (outline helpers are included).
- `Renderer`: fixed-step timing helper with `deltaSeconds` and `advance`.

## Build, test and package

From this directory:

```bash
morrow check src/lib.morrow
morrow test src/lib.morrow
morrow package . -o ../../dist/packages/morrow-gfx-0.1.0.mpk
morrow inspect ../../dist/packages/morrow-gfx-0.1.0.mpk --list --verify
```

The checked-in deliverable is
`dist/packages/morrow-gfx-0.1.0.mpk`. Publish it with the canonical package name
`@morrow/gfx`.

## Honest limits

- This is a software/reference model. It has no window, GPU, audio or native
  backend yet. The planned Vulkan/Metal/DX12/WGPU backends in the graphics
  design are future work.
- Blending is not implemented: drawing writes a pixel color directly.
- Text drawing is not implemented in the software frame model.
- The reference compiler cannot import library packages yet, so another Morrow
  program cannot link `@morrow/gfx` directly today. The package is a complete,
  reproducible distribution artifact with a checked bytecode image, header and
  docs. Source-level library linking is future work.
