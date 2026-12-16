# Lesson 6 — Lists, maps and maybe-values

Real programs keep many values together. This lesson shows the three tools you
will use most: a list, a map and an optional value.

## Lists

A `List` holds values in order. You can make one with square brackets:

```morrow
fn main() {
    var names: List<Text> = ["Ada", "Grace", "Linus"]
    names.push("Margaret")
    print(names.len())
    print(names[0])
    print(names[3])
}
```

- `[Ada, Grace, ...]` is a list literal. Notice the type `List<Text>` says what
  is inside the list.
- `push` adds a value to the end.
- `len()` is the number of values.
- `names[0]` is the first value. Counting starts at `0`.
- `first()` and `last()` give option values, explained below.

Use `for` to visit every value:

```morrow
fn main() {
    let fruits = ["apple", "banana", "cherry"]
    for fruit in fruits {
        print("I like {fruit}")
    }
}
```

If you want to change each value while looping, write `for mut fruit in fruits`.

## Map and filter with closures

A **closure** is a small unnamed function. Write it with `|input| expression`:

```morrow
fn main() {
    let numbers = [1, 2, 3, 4, 5, 6]
    let doubled = numbers.map(|number| number * 2)
    let evens = numbers.filter(|number| number % 2 == 0)
    print(doubled)
    print(evens)
}
```

`map` changes every value. `filter` keeps only the values whose test is true.
Both return a new list immediately.

You can also sort with `sorted()`:

```morrow
fn main() {
    let scores = [72, 95, 61, 88]
    print(scores.sorted())
}
```

## Maps

A `Map` stores pairs: a key and a value. Use a map when you look things up by
name or number at runtime.

```morrow
fn main() {
    var ages: Map<Text, Int> = Map.new()
    ages.insert("Ada", 36)
    ages.insert("Grace", 45)
    let ada = ages.get("Ada") ?? 0
    print("Ada is {ada}")
    for (name, age) in ages.sorted() {
        print("{name}: {age}")
    }
}
```

`get` returns an optional value because the key may not exist. `??` gives a
fallback value.

## Optional values

A type with `?` means "a value of this type, or nothing". For example,
`Int?` is either `.Some(42)` or `.None`.

```morrow
fn findIndex(names: view List<Text>, wanted: Text) -> Int? {
    var index = 0
    for name in names {
        if name == wanted {
            return .Some(index)
        }
        index += 1
    }
    return .None
}

fn main() {
    let names = ["Ada", "Grace", "Linus"]
    print(findIndex(names, "Grace") ?? -1)
    print(findIndex(names, "Nobody") ?? -1)
    match findIndex(names, "Linus") {
        .Some(index) => print("Linus is at {index}")
        .None => print("not found")
    }
}
```

`??` gives a default. `match` lets you handle both cases explicitly. Only call
`unwrap()` when you are sure the value is not `.None`.
