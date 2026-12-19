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
generated Morrow binding header and docs. The
[`examples/raylib-flappybird`](../examples/raylib-flappybird/README.md) project
is a playable Flappy Bird-style integration example for raylib through the
VM-fused runtime FFI.

Morrow programs import project dependencies with `use` in `morrow check`,
`morrow run`, `morrow test`, `morrow lsp` and `morrow build`. The loader reads
Morrow source, `.mh` headers and C header declarations, so imported functions,
types, constants, docs and parameter names reach the checker, interpreter,
language server and native backend. Native `morrow build` compiles imported
Morrow modules and links a packaged C library for the target platform. Bytecode
builds embed pure-Morrow modules; they refuse modules that bind C functions.
For a C-library program, `morrow build --fused` without explicit targets builds
a standalone native executable with the same assets. With explicit runtime
targets, each target selects the packaged library for its platform and builds
a native executable that is not VM-fused. A pure-Morrow program uses
`morrow build --fused --target NAME` to fuse with a prebuilt target `morrowvm`
runtime and does not need a C compiler. When a program imports a C library,
`morrow run` builds natively in a temporary folder and runs the result. `morrow-gfx` and `morrow-gui` do not
have native window or GPU backends. These packages are also complete
distribution artifacts for the registry; their README files state the same
limits.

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

### Importing a library

`morrow check`, `morrow run` and `morrow test` read `morrow.toml` and load
dependencies for `use`. Path directories and `.mpk` files, project cache
(`.morrow/packages`) and shared cache packages, and registry packages
downloaded on demand are supported; git dependencies must be installed into
the cache first.

```toml
[dependencies]
geometry = { path = "../morrow-library" }
raylib = { path = "../libraries/raylib" }
```

```morrow
use geometry          // Rect, wider, countValid have no prefix
use raylib as rl      // rl.InitWindow, rl.Vector2, rl.LIGHTGRAY

fn main() {
    let r: Rect = { width: 4, height: 5 }
    print(r.area())   // public extend methods work on imported types
}
```

`use NAME` exposes the module's public functions, types, enums, constants,
variant paths and public `extend` methods without a prefix. `use NAME as alias`
exposes them only through `alias.Name`. The API surface is built from Morrow
source (`src/lib.morrow`), a generated `.mh` header, or C header declarations.
For a C header the loader reads typedef structs and unions, enums, `#define`
constants, function prototypes, parameters and attached comments. Function
bodies are not translated.

Project source files use the same import syntax: logical `package` declarations
in `project`/`hybrid` modes, explicit file imports in `file` mode, selected
declarations, namespace aliases, brace groups and `*` globs. See
[modules.md](modules.md) for the three OOP organization modes and the exact
resolution rules.

Multi-file project sources build in native, bytecode and fused modes. Bytecode
builds reject C-library imports with an explicit message; native builds link
packaged C libraries, and fused builds for C-library programs use the native
standalone executable with the limits described above. Pure-Morrow fused
target builds accept multiple targets (`--target NAME`, repeatable, or
`--target all`) and use prebuilt MorrowVM runtimes. Transitive dependencies are
not loaded, `morrow package` packages a single `src/lib.morrow` today, and
go-to-definition jumps to project source files and project package members,
not into dependency archives or C headers.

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

The package then contains `native/linux-x86_64/libmorrowmath.a`,
`native/linux-x86_64/libmorrowmath.so` (`.dylib` on macOS) and the public
header. If the project also has pure Morrow helpers in `src/lib.morrow`,
`morrow package` compiles them together with generated C-header binding
declarations into `bytecode/lib.mbc`; the helper functions execute in the
interpreter, bytecode VM and VM-fused executable while C declarations remain
external FFI stubs. A package without Morrow source has no bytecode module and
keeps the declaration fallback. Publish files for each supported platform under `native/<platform>/`;
the consumer selects the directory for its build target. Native builds prefer
the static archive; `--fused-vm` needs the shared library.

### Calling the library

Native `morrow build` includes the packaged C header and links the packaged
library for the target platform, so C functions declared in the header can be
called directly. `morrow run` detects a program that imports a native library,
builds a native executable in a temporary folder, runs it and removes the
folder. The bytecode build path refuses modules with C bindings, and calling a
C function in the interpreter outside a VM-fused payload reports an explicit
error. `--fused` without targets, and `--fused` with explicit targets for a
C-library program, use the native standalone executable (the output message
says it is not VM-fused). With explicit targets, each target uses only its
matching `native/<platform>/` directory; a dependency with no library for that
target fails with an error that lists the checked directories. Cross-building
a native C-library application needs target libraries, a matching C compiler
or cross compiler (`MORROW_CC_<TARGET>`, `<triple>-gcc`,
`clang --target=<triple>` or `--cc`), and any target system libraries the
archive references. A static archive is preferred; if its link fails, a
packaged shared library is used as the fallback and copied beside the output
executable.

### VM-fused C libraries (`--fused-vm`)

`morrow build --fused-vm` uses a prebuilt target runtime and never invokes a C
compiler. For each packaged C dependency it selects the target's
`native/<platform>/` directory, embeds a loadable shared library
(`.so`/`.dylib`/`.dll`, plus a JSON C ABI manifest generated from the C
headers) as reserved assets in the MPK, and appends the payload to the target
`morrowvm` runtime. At startup the runtime extracts the library and user assets
into a private temporary directory, loads the library with `dlopen` or
`LoadLibrary`, resolves each exported symbol and calls it through its FFI
layer. Paths to embedded assets passed as `char *`/`const char *` arguments are
rewritten to the extracted copies, and the directory and library handles are
cleaned up when the program exits. The executable is standalone after moving
or deleting the source project.

Supported C ABI types are signed/unsigned integers of the standard widths,
`float`/`double`, `_Bool`, `char`, `char *`/`const char *` strings (including
string returns), `char **` text lists, `int *`/`int64_t *` and other integer
array parameters, `void *` opaque handles, enum values passed as 32-bit
integers, C structs passed and returned by value (nested structs, fixed arrays,
character arrays and typedef aliases such as `Texture2D = Texture`), and
struct pointers. Struct pointers can be passed as a single struct, a list/array
of structs or an `Int` handle; pointer returns come back as opaque `Int` handles
that can be passed back to C cleanup/accessor functions. Struct fields are
accessible through imported C struct types and aliases, including nested
fields. Each manifest records the target and resolves struct size, alignment,
field offsets and padding per target from the C headers (`long` is 32-bit on
Windows and 64-bit on Unix). The call layer implements x86_64 System V, Windows
x64 and AArch64 calling conventions, including aggregate classification, stack
arguments, hidden `sret` return pointers and small-aggregate/pointer rules.
Unions, bitfields, complex numbers, unresolved layouts, callbacks/function
pointers, variadic functions, mutable array write-back and ownership transfer
are unsupported and produce an explicit call-time error naming the construct or
argument.

The Windows x64 runtime stub was fixed in v0.6.2: it previously consumed SysV
argument registers (`rdi`/`rsi`/...), misread the FFI scratch pointer as a stack
argument count and crashed before raylib initialized. It now uses the Windows
x64 positional registers and stack slots with `sret` in `rcx`. The v0.6.2
runtimes also include the VM assignment-target fix, so globals, nested fields,
indexes, map keys, `mut` writebacks and compound assignments run with the same
semantics as the interpreter. VM-fused applications also construct defaults
for uninitialized struct fields and locals, read and write uppercase-rooted
global paths such as `CONFIG.gravity`, let current-program enum and struct
names shadow same-named project modules, let user functions shadow free
builtins such as `input`, and truncate `Number` to `Int` for calls and C FFI
arguments. The `raylib-flappybird` example is verified on Linux x86_64 and
Windows x86_64 through Wine; macOS and AArch64 execution is not verified
locally.

Each target needs a prebuilt shared library. A static-only package fails with
`packaged C library NAME has no prebuilt shared library for target TARGET`, and
a missing target directory fails with `... has no native libraries for target
TARGET`; neither falls back to native compilation. System libraries that the
packaged shared library itself depends on must be installed on the target
machine. See [cli.md](cli.md#true-vm-fused-builds---fused-vm),
[spec/11](../spec/11-ffi.md#119-packaged-c-libraries) and
[spec/25](../spec/25-execution-models.md#257-true-vm-fused-executables).

### Raylib FlappyBird example

[`examples/raylib-flappybird`](../examples/raylib-flappybird) exercises real C
struct return/argument marshalling (`LoadTexture` -> `Texture2D`,
`DrawTexturePro` with `Texture2D`/`Rectangle`/`Vector2`/`Color`,
`GetFontDefault`/`MeasureTextEx`/`DrawTextEx` with `Font`, collision calls and
`Fade`) and bundled assets:

```bash
cd examples/raylib-flappybird
morrow build --fused-vm --target all --assets assets/ -o dist src/main.morrow
./dist/linux-x86_64/raylib-flappybird --test
# Windows under Wine:
WINEPREFIX=/path/to/prefix wine dist/windows-x86_64/raylib-flappybird.exe --test
```

`--test` runs a deterministic 420-frame autoplay session, writes
`flappy_bird_test.png`, prints a summary and exits. Copy the executable outside
the project directory and run it there to confirm the embedded MPK, native
library and assets are used without the source tree. The FlappyBird build and
run were verified on Linux x86_64 under Xvfb/llvmpipe and on Windows x86_64
under Wine; macOS and AArch64 execution was not verified in this environment.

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

Transitive dependencies are not installed automatically yet and are not loaded
by `use`. `morrow vm app.mpk` runs an application package; it does not link
libraries.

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
