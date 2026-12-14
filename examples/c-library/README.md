# C library example: `morrowmath`

This project has `kind = "native-library"` in its manifest. It is a real C
library with a public header, and Morrow packages it under
`native/<platform>/` together with the header.

The C code is plain C11:

- [headers/morrowmath.h](headers/morrowmath.h) — the public API.
- [src/morrowmath.c](src/morrowmath.c) — the implementation.
- [tests/test_morrowmath.c](tests/test_morrowmath.c) — a C test with asserts.

## Build and test the C library

```bash
./build.sh
```

The script uses `cc` (or `$CC`), builds a static archive for this machine and
runs the C test:

```text
c library test: ok
library: native/linux-x86_64/libmorrowmath.a
```

The `native/` directory is build output. It is not committed.

## Package it with Morrow

```bash
morrow package .
morrow inspect morrowmath-1.0.0.mpk --list --verify
```

```text
package: morrowmath 1.0.0
kind: native-library
format: 1.0
entries: 5
  headers/morrowmath.h	664	deflate
  native/linux-x86_64/libmorrowmath.a	1996	deflate
```

The other entries are `manifest`, `metadata/package.toml` and `README.md`.
`morrow package` also prints the package size and its SHA-256 hash.

Run `./build.sh` before `morrow package` so that the archive exists. Without a
built archive the package still verifies; it just contains the header.

## Current limit

Morrow cannot call C yet. There is no `extern` block and no binding
generator, so this package is a distribution artifact: another C program can
use the header and the archive, but a Morrow program cannot. See
[spec/26](../../spec/26-ecosystem.md#263-project-types) and
[spec/11](../../spec/11-ffi.md#119-packaged-c-libraries).
