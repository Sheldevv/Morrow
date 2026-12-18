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

## Using the library from Morrow

The header is also a binding: a Morrow application that adds a path dependency
on this project and writes `use morrowmath` can call the declared C functions in
native builds. For example:

```morrow
use morrowmath

fn main() {
    print(morrow_mul(6, 7))
}
```

Native `morrow build` links `native/<platform>/libmorrowmath.a` for the target
platform, `morrow run` uses a temporary native build, and `morrow build --fused`
without explicit targets uses the same native standalone fallback. The
bytecode VM and VM-fused builds cannot call C. With explicit targets,
`morrow build --fused --target NAME` selects `native/<platform>/` for that
target and needs a matching C compiler or cross compiler; if this example has
no directory for the target, the build reports the checked paths instead of
linking another platform's library. See
[spec/26](../../spec/26-ecosystem.md#263-project-types),
[spec/11](../../spec/11-ffi.md#119-packaged-c-libraries) and
[docs/libraries.md](../../docs/libraries.md).
