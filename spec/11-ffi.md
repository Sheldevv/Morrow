# 11 — Interoperability

Status: **normative** for the C ABI and the safety rules; **design sketch** for
binding generators and the plugin ABI.

## 11.1 The boundary principle

> Foreign code is where the compiler stops believing you. The syntax should make
> that boundary obvious, narrow, and easy to audit.

Three rules follow:

1. **All foreign calls are `unsafe` unless a wrapper has been declared safe.**
   The wrapper is a promise by its author, listed by `morrow audit --trust`.
2. **Ownership crossing the boundary is explicit.** A foreign pointer is not a
   Morrow value; it is a `Foreign<T>` handle with an owner and a drop function.
3. **The ABI is C.** Every foreign language is reached through C or through an
   embedding API. There is no illusion of a shared object model.

## 11.2 C

```morrow
@link("raylib")
extern c "raylib.h" as rl {
    type WindowHandle                       // opaque: layout never seen

    @own(UnloadImage)                       // destructor for Foreign<ImageHandle>
    type ImageHandle

    fn InitWindow(width: Int, height: Int, title: CStr)
    fn WindowShouldClose() -> Bool
    fn BeginDrawing()
    fn EndDrawing()
    fn CloseWindow()

    fn LoadImage(fileName: CStr) -> Foreign<ImageHandle>
    fn UnloadImage(image: Foreign<ImageHandle>)
}
```

- `extern c "header.h"` declares a header to bind. `morrow bindgen` parses it
  with libclang and generates the declarations; the block can also be written by
  hand, and the two are checked for agreement.
- `@link("raylib")` records the native library. The build system reports a
  missing library with the platform-specific package name.
- **X-1.** A call to an `extern` function is an unsafe operation. Safe code
  reaches it through a wrapper. `@own(freeFn)` on an `extern` type names the C
  destructor used when a `Foreign<T>` handle is dropped; a handle without
  `@own` is affine and the wrapper must free it explicitly:

```morrow
// The window is process-global state, not an owned resource, so it gets an
// explicit close rather than a destructor: a destructor could run after the
// graphics context is gone, and close would then touch freed state.
// `Box` is affine, so `Window` cannot be copied; `close` consumes it and a
// second close is a compile error rather than a use-after-free.
type WindowToken = distinct Unit
pub type Window = { token: Box<WindowToken> }

pub fn open(width: Int, height: Int, title: &Text) -> Window {
    let cTitle = CStr.from(title)            // allocates; freed by the CStr value
    unsafe {
        // SAFETY: InitWindow is called once per process; the title outlives the
        // call; raylib documents that it does not retain the pointer.
        rl.InitWindow(width, height, cTitle)
    }
    return Window { token: Box.new(WindowToken(())) }
}

pub fn loadImage(path: &Text) -> Foreign<ImageHandle> {
    let cPath = CStr.from(path)
    unsafe {
        // SAFETY: cPath is NUL-terminated and valid for the call; LoadImage
        // returns a handle owned by the caller, freed by @own(UnloadImage).
        return rl.LoadImage(cPath)
    }
}

pub fn close(window: Window) {
    // SAFETY: `window` is a token produced by a successful `open`, and it is
    // consumed here, so no second close can use it.
    unsafe { rl.CloseWindow() }
}
```

The wrapper is the unit of trust. Its documentation states the invariant, and
`morrow audit --trust` lists it with the `unsafe` block it contains.

### Type mapping

| C | Morrow | Notes |
|---|---|---|
| `int8_t` … `uint64_t` | `i8` … `u64` | `int`/`long` are target-dependent; bindgen inserts the target check |
| `size_t` | `usize` | |
| `float`, `double` | `f32`, `f64` | |
| `_Bool` | `Bool` | values other than 0/1 are UB at the boundary; bindgen inserts a normalisation |
| `char*` | `CStr` (NUL-terminated view) | not `Text`; conversion is explicit and fallible (`Text.fromUtf8`) |
| `uint8_t*`, `len` | `&[u8]` | the slice is valid for the call only |
| `void*` | `Foreign<Unit>` or `Ptr<u8>` | |
| `struct` | `@layout(c) type` | layout checked by `morrow check --abi` |
| `enum` | `@layout(c) enum` with explicit discriminants | |
| function pointer | `extern fn(..) -> ..` | non-null; `Option` for nullable |
| union | `union` type, fields accessible only in `unsafe` | |

**X-2.** `Text` is UTF-8 and not NUL-terminated; `CStr` is NUL-terminated and not
necessarily UTF-8. There is no implicit conversion in either direction, because
the conversion can fail and can allocate.

**X-3.** `@layout(c)` types are checked field by field against the platform C
ABI, including padding and alignment. `morrow check --abi --target=...` runs the
check for every target in the build matrix; a mismatch is an error, not a
warning.

### Nullability and out-parameters

C pointers are nullable; Morrow pointers are not. The binding is explicit:

```morrow
extern c {
    fn getenv(name: CStr) -> Option<CStr>            // NULL → None
    fn snprintf(buf: mut [u8], size: usize, fmt: CStr, ...) -> Int
    fn init(config: Option<&Config>) -> Bool
}
```

`Option<&T>` is ABI-identical to a nullable pointer. Variadic C functions are
declared with `...` and called only in `unsafe`; the compiler cannot check the
argument types, so every variadic call is documented as such.

### Structs with pointers

A C struct containing pointers is not `mobile` and not `shareable`; the binding
generator marks it. Passing it across a task boundary requires `unsafe` and a
documented external synchronisation argument.

### C-layout product types

`@cstruct("Vector2")` and `extern c type Vector2 = { x: Float, y: Float }` mark
a product type as C-layout intent. Both imply `@struct`; `@struct` together
with either is redundant (`P0025`). Fields must be `Int`, `Float`, `Bool`,
`Char` or a nested `@cstruct` type (`T016`), in declaration order.

The reference toolchain checks these declarations and keeps value semantics,
but calling C is **not implemented** and the native direct backend refuses
product types with `N001`. Therefore no padding, alignment, `sizeof` or ABI
offset is emitted yet. Generated headers and C calls remain design-only; the
supported foreign declaration path today is `.mh` / C-header parsing for
dependency libraries (see `docs/libraries.md`).

Custom conversion hooks are an unresolved design. With no inheritance,
`override` has no meaning and is not a keyword; a future hook would be an
explicit named declaration, not an override. No implicit conversion is added
by `@struct` or `@cstruct`.

## 11.3 C++

C++ interop is deliberately not automatic. There is no stable ABI, templates
cannot be instantiated from the outside, and exceptions must not cross.

- `morrow bindgen cpp` parses headers with libclang and generates a **C shim**
  for the subset it can express: free functions, methods on non-template
  classes, plain structs, `std::string`/`std::vector` by value through generated
  converters. Templates must be instantiated in the shim.
- The shim is C++ source generated into `build/cpp/`, compiled by the C++
  toolchain, and linked like any C library.
- C++ exceptions are caught inside the shim and converted to an error code; the
  shim never lets an exception escape into Morrow.
- C++ ownership follows the C rules: raw pointers need an explicit owner, and
  `std::unique_ptr<T>` maps to `Foreign<T>` with `delete`.

**X-4.** "C++ interoperability" means "a generated C ABI for the parts you
declared". It is not a promise that arbitrary C++ types work.

## 11.4 Callbacks

```morrow
@c-callback
fn onEvent(event: CEvent, user: Foreign<Unit>) -> Int { ... }

extern c {
    fn setCallback(cb: extern fn(CEvent, Foreign<Unit>) -> Int, user: Foreign<Unit>)
}
```

- A `@c-callback` function MUST NOT panic or unwind across the boundary. The
  compiler wraps it in a catch-and-abort shim (`abort-on-unwind`), so a panic in a
  callback terminates the process rather than corrupting the C caller.
- The callback must be `extern`-ABI compatible: `@layout(c)` arguments, no
  generics, no `throws`, no `Text` by value.
- A callback that outlives the registration is a use-after-free; the wrapper type
  owns the registration and unregisters in `Drop`. This is the only safe
  pattern, and the docs show it.

## 11.5 Rust, Swift, Java, Python, JavaScript, Wasm

| Language | Mechanism | What is guaranteed |
|---|---|---|
| **Rust** | `extern "C"` on both sides; `#[no_mangle]` exports; C ABI types only | layout of `@layout(c)`; no unwinding across; ownership by explicit free |
| **Swift** | `@_cdecl` exports and C ABI; `@layout(c)` structs | same as C |
| **C++** | generated C shim (§11.3) | declared subset |
| **Java / Kotlin** | JNI through generated bindings; Morrow as a library loaded by the JVM, or the JVM embedded as a host | object lifetimes are explicit handles; no shared GC |
| **Python** | embedding API ([10 §10.7](10-runtime.md#107-embeds-and-hosts)); or a C extension module that embeds the runtime | GIL is not shared; conversions are explicit |
| **JavaScript** | Wasm module with a typed JS wrapper; or Node-API bindings to the embedding API | memory is copied at the boundary unless shared memory is requested |
| **WebAssembly** | `--target wasm32`, imports/exports via the component model | no threads by default; no `block` |

**X-5.** No transparent interop with a managed runtime is promised. A managed
object is not a Morrow value; the boundary is a function call with explicit
conversions. The alternative (a shared object model) would force Morrow to adopt
another runtime's semantics, which contradicts the entire premise.

### Wasm

```morrow
extern wasm "./math.wasm" as math {
    fn det(a: f64, b: f64, c: f64, d: f64) -> f64
}
```

Wasm imports and exports are typed; the linker validates the module's function
signatures at load time. The component model's resource types map to `Foreign<T>`
with explicit destruction. `profile wasm` forbids `block`, `Process`, `Dyn`, and
defaults to a single-threaded scheduler.

## 11.6 Plugin ABI

This section is about **runtime** plugins loaded by an embedding host. It is not
the CLI toolchain plugin contract: `morrow` plugins are separate child processes
defined in [26 §26.6](26-ecosystem.md#266-cli-plugins), never loaded code.

Dynamic plugins need a stable ABI; the language ABI is not stable
([20 §20.5](20-evolution.md#205-abi-policy)). Morrow therefore defines a small one:

```c
// morrow-abi v1 — C, stable within a major version.
typedef struct MorrowPluginV1 {
    uint32_t abi_version;
    const char* name;
    const char* version;
    MorrowCapSet caps;                  // what the plugin was granted
    MorrowValue (*invoke)(MorrowValue* args, uint32_t n);
    void (*release)(MorrowValue v);
    MorrowError (*last_error)(void);
} MorrowPluginV1;
```

- `morrow-abi` is generated from a schema in the compiler repository, versioned
  independently, and frozen per major version. It covers: scalars, `Text`
  (length-prefixed UTF-8), byte slices, structs of those, and opaque handles.
- The host grants a capability set per plugin. The plugin cannot obtain more
  authority than the ABI hands it, and the OS sandbox enforces the same set.
- A version mismatch is detected from `abi_version` before any plugin code runs.
- Plugins are loaded only through `Dyn`, which also enforces a policy: allowed
  paths, maximum heap, maximum tasks, and whether `unsafe` code is permitted
  (checked by re-verifying the plugin's interface metadata).

**X-6.** Plugins that contain `unsafe` blocks are marked in their package
metadata. A host can refuse them (`Dyn.policy(require_no_unsafe: true)`), which is
the only practical way to load third-party native code with a bounded trust
budget.

## 11.7 Binding generation

```bash
morrow bindgen c --header include/foo.h --out src/foo_bindings.morrow \
    --link foo --allowlist foo_.* --overrides foo.overrides.toml
```

- Generated bindings are ordinary source, committed to the repository and
  reviewed. Regeneration is deterministic: same header, same output.
- `--overrides` supplies ownership (`@own(free)`), nullability, array lengths,
  and safety annotations that C headers cannot express.
- The generator refuses to guess: an unknown pointer becomes `Ptr<u8>` with a
  `TODO` comment and a compile error until annotated. Silent guesses are how FFI
  layers become unsound.
- **X-7.** Bindings are checked by `morrow check --abi` against the target's C
  ABI, and the check is part of the default test suite of every package that
  declares native dependencies.

## 11.8 Safety summary

| Boundary | Guarantee | Who owns the proof |
|---|---|---|
| Safe Morrow | full ([03 §3.9](03-memory.md#39-guarantees-and-where-they-stop)) | compiler |
| `unsafe` block | as documented by its `SAFETY:` comment | author, audited |
| Safe FFI wrapper | as documented by its API contract | author, audited, listed by `--trust` |
| Raw FFI call | none | caller |
| Plugin ABI | ABI-level type safety and capability limits | compiler + host + OS sandbox |
| Managed-runtime embedding | conversions only | host integrator |


## 11.9 Packaged C libraries

A C library is distributed as a `.mpk` with `[package] kind = "native-library"`.
The archive contains platform directories and headers, for example:

```text
raylib.mpk
├── manifest
├── bytecode/lib.mbc          optional pure Morrow helpers + binding stubs
├── native/linux-x86_64/libraylib.so
├── native/linux-x86_64/libraylib.a
├── native/windows-x86_64/raylib.dll
├── headers/raylib.mh
├── headers/raylib.h
└── docs/
```

When a native-library project supplies pure Morrow helpers, its packaged
`bytecode/lib.mbc` contains those real implementations plus generated external
stubs for the C declarations. Loaders select this module instead of synthetic
header stubs; missing or corrupt expected bytecode is an error naming the
package and entry.

- **X-8.** A consumer selects a `native/<platform>/` directory compatible with
  its target. A platform may provide a static library, a dynamic library or both.
- **X-9.** The package format does not make a C library callable. A Morrow
  binding still needs an `extern` block and the safety wrapper described above.
  The reference toolchain rejects `extern` with `P0100`; packaging a library is
  distribution, not FFI implementation.
- **X-10.** Native code is listed by `morrow inspect` and is part of the package
  hash. Package signatures, when implemented, cover the whole archive including
  native binaries.
- **X-11.** A compiler must not silently link a platform directory for a
  different architecture. The target name is part of the path and the package
  metadata.
- **X-12.** In `--fused-vm` mode a packaged C library is loaded at runtime from
  its target's prebuilt shared library in `native/<platform>/`, embedded with a
  version 2 C ABI manifest derived from the headers. The manifest records the
  target and resolved struct layouts (`size`, `align`, field offsets and field
  types) computed for that target. Missing or static-only target libraries are
  errors, not reasons to invoke a native compiler. The runtime preserves
  relative embedded asset paths (for example `assets/bird.png` from
  `--assets assets/`), extracts the library and user assets into a private
  temporary directory, loads and calls the library with target ABI conventions,
  resolves relative asset paths passed to C functions to extracted copies
  (including trailing-suffix fallback for older packs), and removes the
  directory on exit.
- **X-13.** Runtime FFI supports scalar integers of standard widths and
  signedness, `float`/`double`, `_Bool`, `char`, C strings as input and return,
  `char **`, integer arrays/pointers, `void *` opaque handles, enum values as
  32-bit integers, C structs passed and returned by value (including nested
  structs, fixed-size arrays, character arrays and typedef aliases such as
  `Texture2D = Texture`), pointers to C structs, and pointer/string/path
  returns. Struct-pointer arguments accept a single struct, a list/array of
  structs or an opaque `Int` pointer handle; returned struct/opaque pointers are
  exposed as `Int` handles for passing back to C accessor/cleanup functions.
  Struct fields MUST be accessible through imported C struct types and aliases,
  including nested fields. Struct layouts MUST follow target ABI rules for size,
  alignment and padding (for example `long` is 32-bit on Windows and 64-bit on
  Unix); calling conventions MUST implement x86_64 System V (INTEGER/SSE/MEMORY
  classification, hidden `sret` pointer, stack slots), Windows x64 (positional
  register slots, small 1/2/4/8-byte aggregates by value, larger aggregates by
  pointer, hidden return pointer in `rcx`) and AArch64 (HFA in `v` registers,
  aggregates up to 16 bytes in `x` registers, larger aggregates by reference,
  hidden return pointer in `x8`). Temporary strings/arrays/struct copies MUST
  remain valid for the duration of the call and returned values MUST be copied
  into Morrow values. Unions, bitfields, complex numbers, unresolved struct
  layouts, callbacks/function-pointer fields, variadic functions, mutable array
  write-back and ownership transfer are unsupported and MUST be reported as
  explicit call-time errors naming the function or argument rather than guessed.
  Existing native `--fused`, native and bytecode behavior is unchanged.
