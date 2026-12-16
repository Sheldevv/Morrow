# Lesson 1 — Your first program

A **program** is a list of instructions for a computer. In this lesson you will
write a program that shows a message on the screen.

## A complete program

Create a file named `hello.morrow` and type this text:

```morrow
// This is a comment. The computer ignores it.
fn main() {
    print("Hello, world!")
}
```

Run it from a terminal:

```bash
morrow run hello.morrow
```

You will see:

```text
Hello, world!
```

## What each part means

- `// This is a comment.` — a note for people. It does nothing.
- `fn main() { ... }` — the **entry point**. Every Morrow program starts here.
  The word `fn` is short for *function*, which is a named piece of work.
- `print("Hello, world!")` — show the text between the quotes on the screen.
- The braces `{` and `}` mark the start and end of `main`.

Write one instruction on each line. You do not need a semicolon at the end.

## Show more than one line

You can call `print` as many times as you like. Each call starts a new line.

```morrow
fn main() {
    print("Hello!")
    print("This is my second line.")
    print("Goodbye.")
}
```

## Change the message

Change the text inside the quotes, save the file, and run it again. Try a
message with a number or a punctuation mark:

```morrow
fn main() {
    print("I am learning Morrow in 2026!")
}
```

## What happens when something is wrong?

Computers follow exactly what you write. If a quote or brace is missing, Morrow
shows an error with a file name and line number. Read the error, fix the line,
and run again. Errors are normal. Every programmer sees them many times a day.

Try these small experiments:

1. Remove the `)` on the `print` line and run the file. Read the error.
2. Put it back and add a second `print` line.
3. Print your own name.

Next: [Values and variables](02-values-and-variables.md).
