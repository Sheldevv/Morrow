# Lesson 3 — Making choices

Programs often need to do different things in different situations. The `if`
statement chooses one path.

## True or false

A comparison produces a `Bool` value:

- `a == b` — equal
- `a != b` — not equal
- `a < b` — less than
- `a > b` — greater than
- `a <= b` — less than or equal
- `a >= b` — greater than or equal

You can join conditions with `&&` (and), `||` (or) and `!` (not).

## If and else

```morrow
fn main() {
    let age = 20
    if age >= 18 {
        print("You are an adult.")
    } else {
        print("You are a child.")
    }
}
```

Only the code in the chosen braces runs. You can add more tests with `else if`:

```morrow
fn main() {
    let temperature = 15
    if temperature >= 30 {
        print("It is hot.")
    } else if temperature >= 15 {
        print("It is pleasant.")
    } else {
        print("It is cold.")
    }
}
```

Morrow checks the tests from top to bottom. It runs the first branch that is
true and skips the rest.

## Conditions with text and booleans

Text values can be compared too:

```morrow
fn main() {
    let answer = "yes"
    if answer == "yes" {
        print("You said yes.")
    }
}
```

A `Bool` variable can be used directly in an `if`:

```morrow
fn main() {
    let isReady = true
    if isReady {
        print("Ready to go!")
    } else {
        print("Not ready yet.")
    }
}
```

## An if expression

An `if` can also produce a value:

```morrow
fn main() {
    let score = 75
    let result = if score >= 50 { "pass" } else { "fail" }
    print("Result: {result}")
}
```

Both branches must give the same type of value. Here both give `Text`.

## Combine conditions

```morrow
fn main() {
    let age = 22
    let hasTicket = true
    if age >= 18 && hasTicket {
        print("Welcome to the show!")
    } else {
        print("Sorry, you cannot enter.")
    }
}
```

Try writing a program that prints a grade for a score:

- 90 or more: `A`
- 80 or more: `B`
- 70 or more: `C`
- anything else: `Keep practising`
