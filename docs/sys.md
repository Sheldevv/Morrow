# Environment, processes and system (`std.sys`, `Env`, `Process`, `System`)

System access is capability-based: `main` declares the capabilities it needs
and library functions receive them as parameters. There are no hidden global
environment or process calls.

```morrow
fn main(env: Env, system: System) {
    print(env.get("HOME"))
    print(env.getOrElse("MORROW_MODE", "development"))
    print(system.osName())
    print(std.sys.arch())
    print(system.tempDir())
}
```

## `Env`

| Method | Result | Behavior |
|---|---|---|
| `get(name)` | `Option<Text>` | Variable value, or `.None` when unset |
| `getOrElse(name, fallback)` | `Text` | Value or fallback |
| `contains(name)` | `Bool` | True when the variable is set |
| `entries()` | `List<(Text, Text)>` | Sorted key/value pairs |

## `System` and `std.sys`

| Method / function | Result | Behavior |
|---|---|---|
| `system.osName()` / `std.sys.osName()` | `Text` | `linux`, `macos`, `windows` or another target name |
| `system.arch()` / `std.sys.arch()` | `Text` | Target architecture such as `x86_64` or `aarch64` |
| `system.family()` / `std.sys.family()` | `Text` | `unix`, `windows` or `wasm` (WebAssembly sandbox) |
| `system.pathSeparator()` | `Text` | Path-list separator |
| `system.lineSeparator()` | `Text` | Newline text |
| `system.executablePath()` | `Option<Text>` | Current executable path when available |
| `system.currentDir()` | `Option<Text>` | Process working directory |
| `system.tempDir()` | `Option<Text>` | Temporary directory path |
| `std.sys.pathSeparator()` / `std.sys.lineSeparator()` | `Text` | Pure namespace mirrors |

## `Process`

| Method | Result | Behavior |
|---|---|---|
| `process.run(program, args)` | `Result<ProcessOutput, IOError>` | Run to completion and capture output |
| `process.exit(code)` | `Never` (returns `Unit` in signatures) | Exit the program with a status code |
| `process.id()` | `Int` | Current process id |

`ProcessOutput` provides `exitCode()`, `success()`, `stdout()` and `stderr()`.
`Process.run` takes a program name or path and a `List<Text>` of arguments and
works on Unix and Windows; spawning a missing program returns
`IOError.NotFound`. Shell pipelines and asynchronous child handles are not yet
exposed.

## `Args`

The `Args` capability from `main(args: Args)` exposes `len()`, `get(index)`,
`all()`, `isEmpty()`, `contains(text)` and `first()`. `all()` returns the
program arguments after the script name. `std.sys` also offers the pure helpers
above for platform metadata. Native builds refuse these capabilities and
functions with `N001`; the WebAssembly sandbox uses an empty environment and
argument list. See [examples/system.morrow](../examples/system.morrow).
