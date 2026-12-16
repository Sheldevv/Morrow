# Lesson 2 — Values and variables

A **value** is a piece of data, such as a number or a word. A **variable** is a
name that holds a value.

## The basic kinds of values

Morrow has several built-in types. These four are enough to start:

| Type | Meaning | Examples |
|---|---|---|
| `Int` | a whole number | `0`, `42`, `-7` |
| `Float` | a number with a decimal point | `3.14`, `-0.5` |
| `Text` | words or characters | `"Morrow"`, `"Hello"` |
| `Bool` | true or false | `true`, `false` |

Text always goes inside double quotes. Numbers do not.

## Let and var

Use `let` to make a name that does not change:

```morrow
fn main() {
    let language = "Morrow"
    print(language)
}
```

Use `var` to make a name that can change:

```morrow
fn main() {
    var score = 0
    score = 10
    score += 5
    print(score)
}
```

`score = 10` puts a new value into `score`. `score += 5` is a short way to write
`score = score + 5`.

The type is inferred from the value. You can also write it out:

```morrow
fn main() {
    let name: Text = "Ada"
    var count: Int = 3
    print("{name} has {count} letters")
}
```

## Numbers and math

You can use `+`, `-`, `*` and `/`. Parentheses change the order:

```morrow
fn main() {
    let total = (2 + 3) * 4
    print(total)
}
```

Dividing two `Int` values gives a whole number. For a decimal result, convert to
`Float` first with `as Float`:

```morrow
fn main() {
    let whole = 7 / 2
    let decimal = (7 as Float) / (2 as Float)
    print(whole)
    print(decimal)
}
```

The result is `3` and `3.5`.

## Putting values inside text

In a quoted text, `{name}` inserts the value of a variable. This is called
**interpolation**:

```morrow
fn main() {
    let name = "Alice"
    let score = 10
    let max = 100
    print("Hello, {name}. Your score is {score}/{max}.")
}
```

You can format a `Float` with a number of decimal places:

```morrow
fn main() {
    let price = 12.5
    print("The price is {price:.2} dollars")
}
```

## A complete example

```morrow
const TAX_PERCENT: Int = 10

fn main() {
    let item = "notebook"
    var price = 20
    let tax = (price * TAX_PERCENT) / 100
    let total = price + tax
    print("Item: {item}")
    print("Price: {price}, tax: {tax}, total: {total}")
}
```

`const` is like `let`, but it is meant for a fixed value written in the program
itself.

Try changing the price and tax values. Can you print a receipt with two items?
