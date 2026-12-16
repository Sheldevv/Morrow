# Libraries and packages

Morrow has four project kinds in `morrow.toml`:

| `kind` | Artifact |
|---|---|
| `application` | a runnable program |
| `library` | Morrow code as bytecode, a header and docs |
| `native-library` | C libraries for each platform, plus headers |
| `toolchain` | a declarative compiler, VM or SDK package |

The full format is in [spec/26](../spec/26-ecosystem.md). For dependency,
lockfile, signature and publishing details see [packages.md](packages.md).

## Official libraries

Three official packages live in [`libraries/`](../libraries/README.md). They are
built for manual upload to the `@morrow` namespace:

| Project | Package name | Kind | Ready-to-upload package |
|---|---|---|---|
| [`morrow-gfx`](../libraries/morrow-gfx/README.md) | `@morrow/gfx` | `library` | `dist/packages/morrow-gfx-0.1.0.mpk` |
| [`morrow-gui`](../libraries/morrow-gui/README.md) | `@morrow/gui` | `library` | `dist/packages/morrow-gui-0.1.0.mpk` |
| [`raylib`](../libraries/raylib/README.md) | `@morrow/raylib` | `native-library` | `dist/packages/raylib-0.1.0.mpk` |

`morrow-gfx` provides vector, color, input and software frame types plus a
software pixel canvas. `morrow-gui` provides an element tree, deterministic
layout, hit testing and functional text-field updates. Both are pure Morrow;
`morrow package libraries/morrow-gfx -o dist/packages/morrow-gfx-0.1.0.mpk`
builds them with checked bytecode, headers and docs. `raylib` bundles the real
raylib 6.2 headers and native libraries for Linux, macOS and Windows with a
generated Morrow binding header and docs.

The reference compiler cannot import library packages yet, and Morrow cannot
call C yet. `morrow-gfx` and `morrow-gui` do not have native window or GPU
backends. These packages are complete distribution artifacts for the registry;
their README files state the same limits.

## A Morrow library

A library has no `main`. The compiler checks every declaration and body as
usual. [morrow-library/](../examples/morrow-library/README.md) contains a
`geometry` package with a public record type, a public extension and two
functions.

```toml
[package]
name = "geometry"
version = "1.0.0"
kind = "library"
description = "Rectangles, areas and scaling, written as a Morrow library."
license = "MIT"
```

```bash
cd examples/morrow-library
morrow package .
morrow inspect geometry-1.0.0.mpk --list --verify
morrow doc src/lib.morrow
```

The package has six entries:

```text
bytecode/lib.mbc      the checked library image
headers/geometry.mh   the JSON API header
docs/geometry.md      the rendered documentation
manifest              the package manifest
metadata/package.toml package metadata
README.md             the project readme
```

The header is generated from public declarations. Documentation comes from a
JSDoc block before an item, or from `@doc("...")` attributes. A documented
type that contradicts the signature produces warning `D001`.

`morrow package` does not include the source of a library. The header and the
`docs/` entry carry the public surface.

### Current limit

The compiler cannot import a library package. There is no source module system,
and `.mh` headers are not read by the checker. A library package is a
reproducible distribution artifact with headers and documentation today;
linking it into another program is future work.

## A C library

A `native-library` package holds C artifacts under `native/<platform>/` and
headers under `headers/`. [c-library/](../examples/c-library/README.md) is a
working C library:

```text
morrowmath/
├── morrow.toml          kind = "native-library"
├── headers/morrowmath.h
├── src/morrowmath.c
├── tests/test_morrowmath.c
└── build.sh
```

Build it with a C compiler and package the result:

```bash
cd examples/c-library
./build.sh
morrow package .
morrow inspect morrowmath-1.0.0.mpk --list --verify
```

The package then contains `native/linux-x86_64/libmorrowmath.a` and the public
header. A consumer must select the directory for its own platform.

### Current limit

Morrow cannot call C yet. There is no `extern` block and no binding generator,
so a native-library package is a distribution artifact. The C library itself
is real and its test runs with `cc`. See
[spec/11](../spec/11-ffi.md#119-packaged-c-libraries).

## Dependencies

Path, git and registry dependencies are implemented:

```bash
morrow pkg add geometry                        # from the default registry
morrow pkg add --path ../geometry              # packaged from the directory
morrow pkg add --git https://example.com/geometry.git --tag v1.0.0
morrow pkg install                             # resolve, verify, cache; write morrow.lock
morrow pkg update                              # refresh registry dependencies
morrow pkg tree --json
```

`morrow pkg add` records the dependency in `morrow.toml`. `morrow pkg install`
packages path dependencies, clones and pins git dependencies to a commit, or
downloads and verifies registry dependencies, then writes
`.morrow/packages/<name>.mpk` and `morrow.lock`. `--offline` uses only the
lockfile and caches. A dependency can be stored as a nested archive or an
extracted directory, and a package can mix both:

```toml
[dependencies.geometry]
path = "../geometry"
representation = "nested"      # or "extracted"
```

Transitive dependencies are not installed automatically yet. `morrow vm
app.mpk` runs an application package; it does not link libraries.

## Registries and signatures

Publish to a self-hosted registry or a local directory:

```bash
morrow registry serve --website website
morrow pkg register --username alice --password '...' --registry http://127.0.0.1:8787
morrow pkg publish . --registry ./registry          # local directory
morrow pkg publish . --sign alice.key                # signed, immutable version
morrow pkg search geometry --json
morrow pkg verify geometry-1.0.0.mpk --public-key HEX
```

Publishing the same name and version twice is refused. Published versions are
immutable and can be yanked with a reason. See [registry.md](registry.md) and
[packages.md](packages.md).

## Toolchains

A `toolchain` project uses the same package format to ship a custom compiler,
a custom MorrowVM, an SDK or a combination. See
[toolchains.md](toolchains.md). CLI plugins are separate tools configured with
`plugin.toml`; see [plugins.md](plugins.md).
