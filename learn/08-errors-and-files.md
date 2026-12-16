# Lesson 8 — Errors and files

Not every operation succeeds. A file may be missing. Text may not be a number.
Morrow asks you to say what should happen when something fails.

## Creating and handling an error

Define an error as an enum, then use `throw` to signal it. A function that can
throw writes `throws` after its return type.

```morrow
enum AgeError {
    Negative
    TooLarge
}

fn checkAge(age: Int) -> Int throws AgeError {
    if age < 0 {
        throw AgeError.Negative
    }
    if age > 150 {
        throw AgeError.TooLarge
    }
    return age
}

fn main() {
    let good = checkAge(30) catch {
        0
    }
    let bad = checkAge(-5) catch (error) {
        print("Problem: {error}")
        -1
    }
    print("{good} {bad}")
}
```

`catch` handles the error. The version `catch { fallback }` ignores the error
details. The version `catch (error) { ... }` lets you inspect the error.

Inside a function, `?` passes an error up to the caller instead of handling it:

```morrow
enum NameError {
    Empty
}

fn nonEmpty(text: view Text) -> Text throws NameError {
    if text.trim().len() == 0 {
        throw NameError.Empty
    }
    return text.trim()
}

fn greet(name: view Text) -> Text throws NameError {
    let clean = nonEmpty(name)?
    return "Hello, {clean}!"
}

fn main() {
    let message = greet("  Ada  ") catch {
        "Hello, stranger!"
    }
    print(message)
}
```

`?` means "if this fails, stop and send the error to my caller". The caller
decides how to recover.

## Reading and writing files

File access needs the `Fs` capability. Put `fs: Fs` in the parameters of
`main`. This tells the compiler that the program may use files. The `Fs` value
works like a permission handle.

```morrow
fn main(fs: Fs) {
    let path = "target/learn-notes.txt"
    fs.writeText(path, "first line\nsecond line\n") catch {
        print("Could not write the file.")
        return
    }
    let text = fs.readText(path) catch {
        print("Could not read the file.")
        return
    }
    print("The file has {text.lines().len()} lines:")
    for line in text.lines() {
        print("| {line}")
    }
}
```

`writeText` replaces the file contents. `readText` returns the text. `\n`
means "new line". `lines()` splits text into a list of lines.

Wrapping an operation in `catch` turns a possible failure into a safe result,
so this program never crashes just because the file is unavailable.

## Parsing numbers

Converting text to a number can fail too. `Int.parse` can be handled with
`catch`:

```morrow
fn main() {
    let good = Int.parse("42") catch {
        0
    }
    let bad = Int.parse("not a number") catch {
        0
    }
    print("{good} {bad}")
}
```

Practice: change the file path, write two lines of your own, and print each
line with a number in front of it.
