# Troubleshooting

## A library file fails with "no main function"

`morrow run`, `morrow check`, `morrow test` and `morrow build` expect an
application. A library project has no `main`, so use:

```bash
morrow package .                    # check it and build the .mpk
morrow doc src/lib.morrow           # render the public API
```

`morrow package` checks a `kind = "library"` project with the same checker, but
it does not require `main`.

## An import, package or OOP mode fails

Check `[language] oop_mode` in `morrow.toml` and the diagnostic code:

| Code | Cause and fix |
|---|---|
| `T014` | A `package` declaration appears in `file` mode. Remove it or switch to `project`/`hybrid`. |
| `T006` | An imported module, package, selected declaration or glob target does not exist. Check the path, spelling and mode rules. |
| `T012` | A declaration is private or `pub(package)` outside its logical package. Make it `pub` or access it from its package. |
| `T013` | A name is ambiguous or an import/alias collides. Qualify it with a package alias or add one explicit import. |
| `M-1` | Distinct packages import each other in a cycle. Remove one import edge; discovery adds no edges, and same-package cycles are legal. |
| `P0017` | `package` must appear once, before items (after any `@file:` attributes). |
| `P0018`–`P0020` | Invalid import/glob/group/alias syntax. See [modules.md](modules.md) for accepted forms. |

`morrow build` includes multi-file project sources in native, bytecode and
fused builds. Bytecode and fused builds run the full project module semantics;
the direct native build covers its documented core and reports `N001` for other
language features. Bytecode builds and VM-fused target builds reject C-library
imports; native builds link them, and C-library `--fused` programs use the
native standalone executable. Explicit targets select each dependency's
matching `native/<platform>/` library and require a C compiler for that target.
Pure-Morrow `--fused --target NAME` and `--target all` builds use prebuilt
MorrowVM runtimes and accept multiple targets.

## A package reports missing or invalid bytecode

The dependency loader reports the package name and entry path, for example:

```text
morrow: dependency `raylib`: package `@morrow/raylib` declares a Morrow module in `metadata/package.toml` but is missing bytecode entry `bytecode/lib.mbc`; rebuild the package to include its compiled Morrow module
morrow: dependency `raylib`: package `@morrow/raylib` has invalid bytecode entry `bytecode/lib.mbc`: ...
```

Rebuild the dependency with the current `morrow package`; a native-library
project with `src/lib.morrow` then includes `bytecode/lib.mbc` containing its
Morrow helpers and C binding stubs. A native-only package with no Morrow source
has no bytecode entry and keeps its declaration fallback. An invalid bytecode
entry is never treated as an absent module or replaced by an external-function
stub.

## A native build fails with `N001`

The native backend covers a core of the language: scalars, control flow,
functions and simple data. It refuses lists, sets, maps, text formatting beyond
literals, capabilities and other features it cannot compile correctly. It
writes no executable when it refuses.

Use one of the other models:

```bash
morrow run app.morrow
morrow build --bytecode app.morrow -o app.mbc && morrow vm app.mbc
morrow build --fused app.morrow -o app
```

The fused model runs the whole language. The refusal list is the exact one in
[IMPLEMENTATION_STATUS.md](../IMPLEMENTATION_STATUS.md).

## A fused program reports "no Morrow payload"

The message starts with `morrow:` for a compiler-hosted fused executable or
`morrowvm:` for a prebuilt-runtime fused executable:

```text
morrow: this executable has no Morrow payload. `strip`, `upx` or a copy that keeps only ELF sections removed it. Rebuild with `morrow build --fused`.
morrowvm: this executable has no Morrow payload. `strip`, `upx` or a copy that keeps only executable sections removed it. Rebuild with `morrow build --fused --target TARGET`.
```

A fused executable is the VM host with the program image appended. `strip` and
`upx` rewrite a file from its ELF sections. The appended image is not a
section, so they delete it. Rebuild the program and do not run those tools on
it again.

The build removes the host's debug information before it appends the image,
so legacy `--fused` outputs are smaller than the compiler binary; the build
message reports the total size. Targeted builds use the published `morrowvm`
runtime; if the runtime is the host target, the build may strip it before
appending the payload. Foreign runtimes are never stripped or executed. See
[spec/25](../spec/25-execution-models.md).

## A fused program reports "corrupt"

The footer is intact but the payload does not match its length, checksum or
format (for example after truncation, editing or copying that cut the end).
Rebuild it. For a targeted build, check the full error text for a bytecode
compatibility failure and use the same or newer compiler and runtime release.

## A target build says "unsupported MorrowVM target"

`--target` for `--fused` accepts only the five published runtime targets:
`linux-x86_64`, `linux-aarch64`, `macos-x86_64`, `macos-aarch64`,
`windows-x86_64`, plus `all` and legacy `host`. Run `morrow target list` to see
them with their archives. Targets are validated before source loading, so fix
the target name before expecting compile diagnostics. Mixed lists of runtime
and native target names are rejected; use runtime target names for a
multi-target build. Windows AArch64 is not a published target.

## A target build cannot obtain a MorrowVM runtime

Runtime errors name the target and include the failed step:

| Message or cause | Fix |
|---|---|
| `offline build: no valid cached MorrowVM runtime` | Run once with network access without `--offline`, or point `--runtime-tag` at a cached release. |
| `automatic downloads are disabled` | Remove `--no-download` / `MORROW_NO_DOWNLOAD` or populate the cache first. |
| `release ... was not found` or `has no runtime asset` | Check the tag (`--runtime-tag`), the release assets (`morrowvm-*`) and whether the target is published. |
| `SHA-256 mismatch` or `checksum metadata does not list` | The download or `SHA256SUMS`/`release-metadata.json` is inconsistent; retry, verify the release, and check mirrors. No cache entry is kept. |
| `invalid runtime archive` | The archive is corrupt, has an unsafe path/link, exceeds limits, or does not contain the target executable. |
| `missing MORROW-FUSE-IDLE marker` | The runtime release is older than v0.6.0 or not a fused-capable `morrowvm`; use a newer runtime release. |
| `missing the MorrowVM VM-fusion marker` | `--fused-vm` needs a v0.6.2 or newer runtime with `MORROW-VMFUSE-1`; pass a compatible `--runtime-tag` or update the runtime. |
| `cannot fetch release metadata` | Network failure, GitHub rate limit or blocked API; retry, set `MORROW_RUNTIME_METADATA`/`MORROW_RELEASE_API_BASE`, or use `--offline` with a populated cache. |

The cache lives at `<cache>/runtimes/<tag>/<target>/` (`$MORROW_HOME/cache`
when `MORROW_HOME` is set). `morrow clean` prints the path; deleting that
directory removes cached runtimes. A shared mirror can use
`MORROW_RUNTIME_METADATA=/path/to/release-metadata.json` with HTTP archive URLs.
If a release publishes no checksum metadata at all, the build warns and still
validates the archive by safe extraction, executable hash and marker.

## A C-library cross-target build fails

Packaged C libraries live under `native/<platform>/`. Each `--target` selects
the directory that matches its platform and architecture, such as
`native/linux-aarch64/`, `native/macos-aarch64/`, or
`native/windows-x86_64-mingw/`. If the dependency has no directory for the
target, the error lists the checked paths:

```text
packaged C library `sample` has no native libraries for target `aarch64-linux-gnu`
(checked native/linux-aarch64/)
```

Add the target library under the matching directory. If the directory exists
but the build reports `no C compiler found for target ...`, install a cross
compiler (`aarch64-linux-gnu-gcc`, `x86_64-w64-mingw32-gcc`, or `clang` with the
target SDK), set `MORROW_CC_<TARGET>` (for example `MORROW_CC_WINDOWS_X86_64_GNU`
to `x86_64-w64-mingw32-gcc`), or pass `--cc PATH`. A static archive is tried
first; if linking fails and a shared library is packaged too, the build retries
with the shared library. Cross-compiling raylib also needs the target system
libraries or SDK that raylib uses (X11/GL on Linux, frameworks on macOS, and
MinGW system libraries on Windows). The compiler never links another
platform's archived library into the output.

## A `--fused-vm` C-library build fails

`--fused-vm` loads C libraries at runtime and never invokes a compiler. It
needs a prebuilt shared library for the requested target in each dependency's
`native/<platform>/` directory.

- `packaged C library NAME has no prebuilt shared library for target TARGET
  (checked native/.../)`: the package has only a static `.a`/`.lib` or no
  loadable shared library. Rebuild/package the dependency with a shared library
  (`.so`, `.dylib` or `.dll`) for that target, or use a native `morrow build`
  with the target toolchain.
- `packaged C library NAME has no native libraries for target TARGET (checked
  native/.../)`: add the target's `native/<platform>/` directory with its
  shared library and headers.
- A library builds and embeds but fails to load on the target with `cannot load
  native library`: the shared library's own system dependencies (X11, GL,
  libc++/MinGW runtime, frameworks) are missing on that machine. Install them
  there or statically link them into the packaged shared library. Under Wine,
  make sure Wine's own system DLL dependencies (for example `zlib1.dll` in some
  Wine builds) are present in the prefix.
- A C call reports an unsupported signature (union, bitfield, complex number,
  callback/function pointer, variadic parameter or unresolved struct layout):
  the VM FFI does not implement that construct. Use a native build for that
  function or wrap it in a C helper with supported types. Structs by value,
  nested structs, arrays, typedef aliases and struct pointers are supported.
- An embedded asset opens by relative path from C but fails with `Failed to
  open file`: build with `--assets assets/` so names preserve the relative path
  (`assets/bird.png`), or pass a path that matches the embedded asset name. The
  runtime resolves relative paths and trailing path suffixes against its private
  extraction directory; verify with `morrow inspect` or the payload's asset list
  that the asset was embedded.
- The Windows executable crashes before raylib initialization output: old
  Windows runtimes from v0.6.1 and earlier used the SysV register order in the Win64 FFI
  trampoline. Rebuild/repackage with a v0.6.2 runtime that carries this fix.
  Pure-Morrow Windows fused executables may still run on the old runtime because
  they never enter the FFI trampoline.

## A VM program panics with `assignment target is not a place`

Earlier v0.6.2 revisions accepted valid assignments during checking while the
shared evaluator did not resolve them at runtime. The updated v0.6.2 runtime
handles mutable locals, top-level/module globals, struct and nested fields,
uppercase-rooted dotted places such as `CONFIG.gravity`, list/array indexes,
`Text` and `Int` map keys, `mut` parameter/`for mut` writebacks and compound
assignments with the same semantics as `morrow run`. It also initializes
typed struct globals and locals from field defaults, resolves variable-rooted
paths before same-named modules, honors user functions shadowing free
builtins such as `input`, and applies `Number` to `Int` conversions by
truncating toward zero in calls and FFI arguments.

If a failed assignment still reaches the runtime, the panic now names the
target expression, root variable, declared type, function and source byte
span, instead of only `assignment target is not a place`. Genuinely invalid
targets are rejected during checking: assigning through a `Json` field or
index reports `T020`, and assigning to a captured closure variable reports
`M020` because closure capture is read-only.

The updated CLI uses runtime cache schema v2, so it ignores and re-downloads
an earlier cached v0.6.2 runtime automatically. If you are using an older CLI,
delete `<cache>/runtimes/v0.6.2/` (find `<cache>` with `morrow clean`; the
Linux default is `~/.cache/morrow`, or `$MORROW_HOME/cache`) and rebuild with
`--fused-vm`.

## A VM-fused Windows executable fails under Wine

Check the Wine prefix's system DLL dependencies first (for example a missing
`zlib1.dll` makes Wine's own `user32.dll` fail to load, which surfaces as
`cannot load bundled native library raylib.dll ... Module not found`). Then
confirm the runtime is v0.6.2 or newer (`MORROW-VMFUSE-1` marker) and that the
executable was built for `windows-x86_64` with the matching packaged DLL. The
v0.6.2 FFI regression fixture and `examples/raylib-flappybird` are verified
under Wine here; physical Windows hardware was not used in this environment.

## "completed with errors" in a package or doc command

The source has a type error. A library package runs the same checker as an
application. Run `morrow check` on an application copy of the file, or read
the diagnostic path and line.

## A documented type warns with `D001`

The JSDoc comment and the declaration disagree. For example, `@param {Rect[]}`
does not match a parameter declared as `Rect[]` because the checker compares
against the canonical spelling `List<Rect>`. Use the canonical spelling in the
tag, or remove the type from the tag.

## Publishing says "already exists"

Published versions are immutable. Bump `version` in `morrow.toml`, or publish
to a different registry directory.

## A plugin command is refused

The project must grant every permission the plugin declares:

```toml
[plugins]
grant = ["project-read", "project-write"]
```

The check is exact. A plugin with no grant runs only when it declares no
permissions. Permission checks are CLI policy, not an OS sandbox.

## `fmt`, `lint` or `repl` exits 2

Those commands are not implemented. They say so and exit with the usage code.
The implemented commands are listed in the
[command reference](cli.md).
