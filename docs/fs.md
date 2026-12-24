# Files and paths (`std.fs` and `Fs`)

The `Fs` capability is the only way to touch the filesystem. It comes from
`main(fs: Fs)` and every fallible operation returns `Result<..., IOError>`, so
`?` works in functions declared `throws IOError`.

```morrow
fn main(fs: Fs) throws IOError {
    let dir = "examples/.fs-demo"
    fs.createDirAll(dir)?
    let path = std.fs.join(dir, "notes.txt")
    fs.writeText(path, "alpha\n")?
    fs.appendText(path, "beta\n")?
    var reader = fs.openRead(path)?
    print(reader.readLine()?)
    reader.close()?
    print(fs.size(path)?)
    print(fs.walk(dir)?)
    fs.removeDirAll(dir)?
}
```

## Methods on `Fs`

| Method | Result | Behavior |
|---|---|---|
| `exists(path)` | `Bool` | True when the path exists |
| `isFile(path)` / `isDir(path)` | `Bool` | Kind checks; false for missing paths |
| `createDir(path)` | `Result<Unit, IOError>` | Create one directory; fails if it exists |
| `createDirAll(path)` | `Result<Unit, IOError>` | Create a directory tree |
| `removeFile(path)` | `Result<Unit, IOError>` | Remove a file |
| `removeDir(path)` | `Result<Unit, IOError>` | Remove an empty directory |
| `removeDirAll(path)` | `Result<Unit, IOError>` | Remove a directory tree |
| `listDir(path)` | `Result<List<Text>, IOError>` | Sorted entry names |
| `walk(path)` | `Result<List<Text>, IOError>` | Recursive file paths under a directory |
| `copy(from, to)` | `Result<Unit, IOError>` | Copy file contents |
| `rename(from, to)` | `Result<Unit, IOError>` | Move or rename a file |
| `size(path)` | `Result<Int, IOError>` | Size in bytes |
| `modifiedMillis(path)` | `Result<Int, IOError>` | Modification time in Unix milliseconds |
| `isReadOnly(path)` / `setReadOnly(path, flag)` | `Bool` / `Result<Unit, IOError>` | Read-only permission bit |
| `readText(path)` / `appendText(path, text)` / `writeText(path, text)` | `Result<..., IOError>` | Whole-file text helpers |
| `readBytes(path)` / `writeBytes(path, bytes)` | `Result<..., IOError>` | Whole-file byte helpers; bytes must be `0..=255` |
| `openRead(path)` | `Result<File, IOError>` | Open a buffered reader |
| `openWrite(path)` / `openAppend(path)` | `Result<File, IOError>` | Open a writer (truncate or append) |

## `File` streams

`File` is a mutable stream handle. Mutating calls require a `var` binding and
closed handles return `IOError` on further reads, writes and `close`.

| Method | Result | Behavior |
|---|---|---|
| `readLine()` | `Result<Text?, IOError>` | One line without its line ending; `.None` at EOF |
| `readAll()` | `Result<Text, IOError>` | Remaining text |
| `readBytes(count)` | `Result<Int[], IOError>` | Up to `count` bytes; empty at EOF |
| `write(text)` / `writeLine(text)` | `Result<Unit, IOError>` | Write text or a line |
| `writeBytes(bytes)` | `Result<Unit, IOError>` | Write byte values |
| `flush()` | `Result<Unit, IOError>` | Flush buffered data |
| `close()` | `Result<Unit, IOError>` | Close the handle |
| `isClosed()` | `Bool` | True after `close()` |

## Path helpers

These pure namespace functions are portable and use the host path separator for
joining and resolution.

| Function | Result | Behavior |
|---|---|---|
| `std.fs.join(a, b)` | `Text` | Join two paths; an absolute second path replaces the first |
| `std.fs.normalize(path)` | `Text` | Collapse `.` and `..` and repeated separators |
| `std.fs.resolve(base, path)` | `Text` | Resolve a relative path against a base and normalize |
| `std.fs.isAbsolute(path)` | `Bool` | Absolute path test |
| `std.fs.parent(path)` | `Option<Text>` | Parent directory, or `.None` at the root |
| `std.fs.fileName(path)` | `Option<Text>` | Final component |
| `std.fs.fileStem(path)` | `Option<Text>` | Final component without its last extension |
| `std.fs.extension(path)` | `Option<Text>` | Extension without the dot |
| `std.fs.components(path)` | `List<Text>` | Path components |
| `std.fs.separator()` | `Text` | Host path separator |

WebAssembly uses a confined in-memory filesystem. Native direct builds refuse
`Fs` with `N001`. See [examples/file-streams.morrow](../examples/file-streams.morrow)
and [examples/paths.morrow](../examples/paths.morrow).
