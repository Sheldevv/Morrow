# Morrow library example: `geometry`

This project has `kind = "library"` in its manifest. It has no `main`
function, so `morrow package` checks the whole file as a library and writes a
`.mpk` with bytecode, a generated header and generated documentation.

The source is [src/lib.morrow](src/lib.morrow). It shows a public record type,
a public extension with documented methods, and two public functions.

## Build the package

Run these commands from this directory:

```bash
morrow package .
morrow inspect geometry-1.0.0.mpk --list --verify
```

The package has the library image, the generated header and docs, the
manifest, metadata and this README. The inspection shows:

```text
package: geometry 1.0.0
kind: library
format: 1.0
entries: 6
  bytecode/lib.mbc	3957	stored
  headers/geometry.mh	3189	deflate
  docs/geometry.md	1449	deflate
```

The other entries are `manifest`, `metadata/package.toml` and `README.md`.
`morrow package` also prints the package size and its SHA-256 hash.

## Read the documentation

```bash
morrow doc src/lib.morrow
```

The command renders the public API as Markdown. The JSON header is available
with `morrow doc --json src/lib.morrow`, and it can be rendered later without
the source:

```bash
morrow doc --json src/lib.morrow > geometry.mh
morrow doc --from-header geometry.mh
```

## Current limit

Another Morrow program cannot import this library yet. The compiler has no
module system, and it cannot read a `.mh` header. The package is a complete,
reproducible distribution artifact; source linking is future work. See
[spec/26](../../spec/26-ecosystem.md#263-project-types).
