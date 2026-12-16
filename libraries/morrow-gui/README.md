# Morrow GUI (`@morrow/gui`)

`morrow-gui` is the official GUI building-block library for Morrow. It gives
applications a small, explicit element tree, a deterministic layout pass, hit
testing and functional field updates. It is pure Morrow and runs with the
current interpreter and bytecode VM.

The package is a pure Morrow library (`kind = "library"`). Its `.mpk` contains
the checked library image, the generated API header, generated API docs, this
README and package metadata.

## What it provides

- `Element`: `label`, `button`, `buttonEnabled`, `textField`, `column` and
  `row` constructors.
- `Theme`: sizing values with `defaultTheme()`.
- `layout(element, width, theme)`: computes a flat list of `LayoutBox` values
  with paths (`0`, `0.1`, `0.2.0`), positions and sizes.
- `hitTest(layout, x, y)`: returns the deepest `LayoutBox` at a point, or
  `.None`.
- `buttonAt(layout, x, y)`: returns the label of an enabled button at a point.
- `fieldAt(layout, x, y)`: returns the path of a text field at a point.
- `withFieldValue(element, path, value)`: returns a new element tree with the
  text field at `path` updated.
- `Element.count()`, `Element.buttons()` and `Element.fields()` helpers.

## Build, test and package

From this directory:

```bash
morrow check src/lib.morrow
morrow test src/lib.morrow
morrow package . -o ../../dist/packages/morrow-gui-0.1.0.mpk
morrow inspect ../../dist/packages/morrow-gui-0.1.0.mpk --list --verify
```

The checked-in deliverable is
`dist/packages/morrow-gui-0.1.0.mpk`. Publish it with the canonical package
name `@morrow/gui`.

## Honest limits

- The layout pass uses fixed row heights and equal-width row children. It does
  not measure text, wrap lines, support scrolling or resolve constraints.
- There is no platform window, event loop, renderer or native widget toolkit
  yet. `morrow-gui` supplies the state, layout and hit-test model that a
  backend can draw.
- The reference compiler cannot import library packages yet, so another Morrow
  program cannot link `@morrow/gui` directly today. The package is a complete,
  reproducible distribution artifact with a checked bytecode image, header and
  docs. Source-level library linking is future work.
