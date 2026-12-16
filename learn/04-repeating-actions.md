# Lesson 4 — Repeating actions

A computer is good at doing the same thing many times. A **loop** repeats a
block of code.

## For and ranges

A **range** of numbers is written with `..` or `..=`:

- `0..4` gives `0, 1, 2, 3` (the end is not included).
- `1..=4` gives `1, 2, 3, 4` (the end is included).

Use `for` to repeat once for each number in a range:

```morrow
fn main() {
    for number in 1..=5 {
        print("Count: {number}")
    }
}
```

This prints five lines, from `Count: 1` to `Count: 5`.

## Adding up numbers

A variable can collect work across loop passes. Make it with `var`:

```morrow
fn main() {
    var total = 0
    for number in 1..=10 {
        total += number
    }
    print("The total is {total}")
}
```

The program starts with `total = 0`. On each pass it adds the next number.
At the end the total is `55`.

## While

A `while` loop repeats as long as a condition is true:

```morrow
fn main() {
    var number = 3
    while number > 0 {
        print(number)
        number -= 1
    }
    print("Lift off!")
}
```

Be careful: if the condition never becomes false, the loop never stops.

## Break and continue

`break` leaves the loop early. `continue` skips to the next pass:

```morrow
fn main() {
    for number in 1..=10 {
        if number == 4 {
            continue
        }
        if number == 7 {
            break
        }
        print(number)
    }
}
```

This prints `1`, `2`, `3`, `5`, `6`. The number `4` is skipped, and the loop
stops when it reaches `7`.

## A complete example: a small times table

```morrow
fn main() {
    let base = 3
    for step in 1..=5 {
        let answer = base * step
        print("{base} x {step} = {answer}")
    }
}
```

Try changing the base and the number of steps. Then try printing only the even
products with `continue`.
