# CLI plugins

Plugins extend the `morrow` command with new commands. They are external
executables described by `plugin.toml`. The CLI never loads plugin code into
its own process: it reads the manifest, checks the API version and permissions,
then starts the entry as a child process with no shell.

Plugins and [toolchains](toolchains.md) are different things:

| | Plugin | Toolchain |
|---|---|---|
| Purpose | Add commands to `morrow` | Provide compilers, VMs, linkers, SDKs |
| Selected by | Invoking the plugin command | `--toolchain`, project pin, `morrow build` / `morrow run` |
| Manifest | `plugin.toml` in the plugin directory | `toolchain.toml` in a `kind = "toolchain"` package |
| Package kind | `.mpk` with kind `toolchain` or a directory | `.mpk` with kind `toolchain` |
| Permissions | Declared in `plugin.toml`, granted in `[plugins] grant` | Declared in `toolchain.toml`, granted in `[toolchain] grant` |

## Plugin manifest

```toml
[plugin]
name = "demo"
version = "0.1.0"
api = 1
entry = "bin/demo"
description = "Example plugin command"
permissions = ["project-read"]
```

- `name`, `version`, `api` and `entry` are required. `api` must be `1`, the
  plugin API implemented by this CLI; a different number is rejected with a
  clear error before anything runs.
- `entry` is a path inside the plugin directory. It must be executable and
  must resolve inside the plugin directory. Symlinks that escape the directory
  are rejected.
- `permissions` is a list of permission names. Any identifier made of letters,
  digits, `-`, `_`, `:` and `.` is valid. The CLI does not know a fixed set of
  plugin permission names; it only enforces that every declared permission is
  also granted by the project. Common names are `project-read`,
  `project-write`, `network` and `process`.
- Unknown top-level sections and keys are ignored for forward compatibility.

## Discovery and installation

```bash
morrow plugin list
morrow plugin install DIR_OR_MPK [--force]
morrow plugin info NAME
morrow plugin remove NAME
```

Plugins are discovered in this order:

1. Directories listed in `MORROW_PLUGIN_HOME` (a path list).
2. `<morrow home>/plugins` (Unix `~/.morrow/plugins` when no home override is
   set).
3. `<current project>/.morrow/plugins`.

Installing copies the plugin directory or safely extracts a `.mpk` archive into
the user plugin directory. Installation verifies the manifest and never runs
the plugin. `--force` replaces an existing plugin with the same name.

## Running and permissions

A plugin command becomes available as `morrow <name>` and appears in
`morrow help` when installed. Before the entry runs, the CLI compares declared
permissions with grants in the project manifest:

```toml
[plugins]
grant = ["project-read"]
```

If any declared permission is missing, the command refuses to start the
plugin and lists the missing permissions.

The plugin receives:

- Arguments after the command name, unchanged (no shell).
- Working directory: the current directory.
- `MORROW_PLUGIN_API`, `MORROW_PLUGIN_NAME`, `MORROW_PROJECT_DIR`
- `MORROW_PERMISSIONS`: comma-separated granted permissions

Permission checks are CLI policy, not an operating-system sandbox. A plugin
runs with the rights of the user who started `morrow`.

## Limits

- Plugins cannot register new build targets with the native backend yet; they
  add top-level CLI commands.
- Plugins are not fetched from the registry by `morrow plugin install`; install
  a local directory or a downloaded `.mpk`.
- Plugin-provided documentation is limited to the short description and usage
  shown by `morrow help`; there is no `morrow plugin doc` command.
