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

The script uses `cc` (or `$CC`), builds a static archive and a shared library
for this machine and runs the C test:

```text
c library test: ok
library: native/linux-x86_64/libmorrowmath.a
shared: native/linux-x86_64/libmorrowmath.so
```

On macOS the shared library is `libmorrowmath.dylib`.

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
  native/linux-x86_64/libmorrowmath.so	15200	deflate
```

(Exact sizes and the shared-library entry depend on the host compiler.)

The other entries are `manifest`, `metadata/package.toml` and `README.md`.
`morrow package` also prints the package size and its SHA-256 hash.

Run `./build.sh` before `morrow package` so that the libraries exist. Without a
built library the package still verifies; it just contains the header.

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
without explicit targets uses the same native standalone fallback. With
explicit targets, `morrow build --fused --target NAME` selects
`native/<platform>/` for that target and needs a matching C compiler or cross
compiler; if this example has no directory for the target, the build reports
the checked paths instead of linking another platform's library.

## True VM-fused executable (`--fused-vm`)

With the shared library built, the example also demonstrates a compiler-free
VM-fused build. Create a small application project that depends on this
directory:

```toml
# /tmp/c-app/morrow.toml
[package]
name = "capp"
version = "0.1.0"
kind = "application"

[dependencies]
morrowmath = { path = "/path/to/examples/c-library" }
```

```morrow
// /tmp/c-app/src/main.morrow
use morrowmath

fn main() {
    print(morrow_mul(6, 7))
}
```

Then build for the host target (or a named target such as
`--target linux-x86_64` or `--target all`) and run the result after moving it
away from the source tree:

```bash
morrow build --fused-vm --target linux-x86_64 /tmp/c-app -o /tmp/capp-linux
mv /tmp/capp-linux /tmp/elsewhere && /tmp/elsewhere
# 42
```

`--fused-vm` embeds `native/<platform>/libmorrowmath.so` (`.dylib`/`.dll` on
other platforms) and a C ABI manifest in the MPK, then fuses that payload with
a prebuilt target `morrowvm` runtime. It never invokes `cc`, `gcc`, `clang` or
a target SDK. At runtime MorrowVM extracts the library and any user assets to
a private temporary directory, loads it with the OS dynamic loader and calls
`morrow_mul` through its FFI layer, then removes the directory. The library
only uses `int64_t` and `const char *` signatures, which the VM FFI supports;
structs by value, callbacks and variadic calls are not supported and report an
error. Publish the shared library for each desired target under
`native/<platform>/`. If only the static `.a` exists, `--fused-vm` fails with
`no prebuilt shared library` instead of falling back to native compilation.
Bytecode builds and the standalone `morrow vm` still reject C bindings. See
[spec/26](../../spec/26-ecosystem.md#263-project-types),
[spec/11](../../spec/11-ffi.md#119-packaged-c-libraries),
[spec/25](../../spec/25-execution-models.md#257-true-vm-fused-executables) and
[docs/libraries.md](../../docs/libraries.md).
