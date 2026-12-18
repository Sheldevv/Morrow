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
fused builds. Bytecode builds and VM-fused target builds reject C-library
imports; native builds link them, and C-library `--fused` programs use the
native standalone executable (with explicit foreign targets refused when host
packaged libraries would be linked). Pure-Morrow `--fused --target NAME` and
`--target all` builds use prebuilt MorrowVM runtimes and accept multiple
targets.

## A native build fails with `N001`

The native backend covers a core of the language: scalars, control flow,
functions and simple data. It refuses lists, maps, text formatting beyond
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
| `cannot fetch release metadata` | Network failure, GitHub rate limit or blocked API; retry, set `MORROW_RUNTIME_METADATA`/`MORROW_RELEASE_API_BASE`, or use `--offline` with a populated cache. |

The cache lives at `<cache>/runtimes/<tag>/<target>/` (`$MORROW_HOME/cache`
when `MORROW_HOME` is set). `morrow clean` prints the path; deleting that
directory removes cached runtimes. A shared mirror can use
`MORROW_RUNTIME_METADATA=/path/to/release-metadata.json` with HTTP archive URLs.
If a release publishes no checksum metadata at all, the build warns and still
validates the archive by safe extraction, executable hash and marker.

## A C-library build refuses a foreign target

Packaged C libraries live under `native/<platform>/` and are host-native.
`--fused --target` for a C-library application refuses foreign targets with
`packaged C libraries are host-native and must not be linked into a foreign
executable`; it never links host archives into a foreign binary and never
silently builds for the host. Build on the target platform with target
libraries, or use a pure-Morrow application for multi-target VM fusion. A host
runtime target builds the native executable and reports that it is not
VM-fused; a missing cross compiler is reported by the native backend.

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
