# Libraries and packages

Morrow has four project kinds in `morrow.toml`:

| `kind` | Artifact |
|---|---|
| `application` | a runnable program |
| `library` | Morrow code as bytecode, a header and docs |
| `native-library` | C libraries for each platform, plus headers |
| `toolchain` | a CLI plugin or development tool |

The full format is in [spec/26](../spec/26-ecosystem.md).

## A Morrow library

A library has no `main`. The compiler checks every declaration and body as
usual. This example is complete:

[morrow-library/](../examples/morrow-library/README.md) contains a `geometry`
package with a public record type, a public extension and two functions.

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

The compiler cannot import a library package. There is no module system, and
`.mh` headers are not read by the compiler. A library package is a reproducible
distribution artifact today; linking it into another program is future work.

## A C library

A `native-library` package holds C artifacts under `native/<platform>/` and
headers under `headers/`.

[c-library/](../examples/c-library/README.md) is a working C library:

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

Morrow cannot call C yet. There is no `extern` block and no binding
generator, so a native-library package is a distribution artifact. The C
library itself is real and its test runs with `cc`. See
[spec/11](../spec/11-ffi.md#119-packaged-c-libraries).

## Dependencies

Local path dependencies are implemented:

```bash
cd app
morrow add --path ../geometry
morrow install
morrow update
```

`add` records the dependency in `morrow.toml`. `install` copies each package
into `.morrow/packages/` and writes `morrow.lock` with the name, version,
source and SHA-256. Path dependencies stay live: a local edit is used on the
next build. Registry dependencies are pinned by the lockfile.

A dependency can be stored in two ways, and a package can mix them:

```toml
[dependencies.geometry]
path = "../geometry"
representation = "nested"      # or "extracted"
```

`morrow vm app.mpk` runs an application package. It does not link libraries.

## Local registry

A registry is a directory of immutable `.mpk` files:

```bash
morrow publish . --registry ./registry
morrow search geometry --registry ./registry
morrow add geometry --registry ./registry
```

Publishing the same name and version twice is refused. There is no hosted
registry, no network fetch and no signature. Integrity is SHA-256 only.
