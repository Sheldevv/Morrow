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
fused builds. Bytecode builds still reject C-library imports; native builds
link them, and fused builds for C-library programs use the native standalone
executable.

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

The message is:

```text
morrow: this executable has no Morrow payload. `strip`, `upx` or a copy that keeps only ELF sections removed it. Rebuild with `morrow build --fused`.
```

A fused executable is the VM host with the program image appended. `strip` and
`upx` rewrite a file from its ELF sections. The appended image is not a
section, so they delete it. Rebuild the program and do not run those tools on
it again.

The build already removes the host's debug information before it appends the
image, so the file is already small: about 7 MiB from a debug compiler and
about 3 MiB from a release compiler. See
[spec/25](../spec/25-execution-models.md).

## A fused program reports "corrupt"

The footer is intact but the payload does not match its length or checksum.
The file was cut, edited or copied in a way that damaged the payload. Rebuild
it.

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
