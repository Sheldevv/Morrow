# Lesson 5 — Functions

A **function** is a named piece of code. You write it once and call it as many
times as you need. `main` is the first function you met.

## A function with no inputs

```morrow
fn welcome() {
    print("Welcome to Morrow!")
}

fn main() {
    welcome()
    welcome()
}
```

The function `welcome` has no inputs and gives no value back. Calling
`welcome()` runs its body.

## Inputs and return values

Most functions take **parameters** (inputs) and give back a value:

```morrow
fn add(a: Int, b: Int) -> Int {
    return a + b
}

fn main() {
    let result = add(2, 3)
    print("2 + 3 = {result}")
}
```

- `a: Int` means "a parameter named `a` that holds an `Int`".
- `-> Int` means "this function returns an `Int`".
- `return` sends the value back to the caller.

For a one-line function, use an expression body:

```morrow
fn double(number: Int) -> Int = number * 2

fn main() {
    print(double(21))
}
```

## Default values

A parameter can have a default value. The caller may leave it out:

```morrow
fn greet(name: Text, punctuation: Text = "!") -> Text {
    return "Hello, {name}{punctuation}"
}

fn main() {
    print(greet("Ada"))
    print(greet("Ada", "?"))
}
```

## Text and read views

A function can take text without making a copy. Write `view Text` for a
read-only look at the value:

```morrow
fn shout(text: view Text) -> Text {
    return "{text}!"
}

fn main() {
    let message = "hello"
    print(shout(message))
}
```

`view` is a promise that the function only reads its input. It is safe to use
with large values too.

## Building a small program from functions

Functions let you give names to steps. This makes programs easier to read and
easier to fix:

```morrow
fn rectangleArea(width: Float, height: Float) -> Float {
    return width * height
}

fn describeRoom(name: Text, width: Float, height: Float) {
    let area = rectangleArea(width, height)
    print("{name} has area {area:.1} square metres")
}

fn main() {
    describeRoom("Kitchen", 3.2, 2.5)
    describeRoom("Study", 2.8, 2.4)
}
```

Try writing a function `minutesToHours(minutes: Int) -> Text` that returns a
short message such as `"2 hours and 15 minutes"`.
