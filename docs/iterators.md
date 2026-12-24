# Lazy iterators (`Iterator<T>`)

`Iterator<T>` is a built-in generic value type. Lists, arrays, maps, sets,
queues, stacks, deques and ranges convert to iterators with `.iter()`.
Adapters such as `map`, `filter`, `take` and `chain` are lazy: they do no work
until a terminal method consumes the iterator.

```morrow
fn main() {
    let numbers = List.of(1, 2, 3, 4, 5, 6)
    let evenSquares = numbers
        .iter()
        .filter(|value| value % 2 == 0)
        .map(|value| value * value)
        .take(2)
        .toList()
    print(evenSquares)
    print(numbers.iter().skip(3).sum())
}
```

An iterator is a snapshot with value semantics. Calling `next`, `peek`, `take`
or any adapter updates only that iterator value, so pass a `var` binding or a
temporary. `Iterator.new()` creates an empty iterator and `Iterator.of(...)`
creates an iterator from fixed values. `for value in values.iter()` also works
when the iterator binding is mutable.

## Adapters

| Method | Result | Behavior |
|---|---|---|
| `next()` | `Option<T>` | Consume and return the next value, or `.None` at the end |
| `peek()` | `Option<T>` | Look at the next value without consuming it |
| `map(transform)` | `Iterator<U>` | Lazy value transformation |
| `filter(predicate)` | `Iterator<T>` | Lazy keep matching values |
| `take(count)` | `Iterator<T>` | First `count` values (clamped at the end) |
| `skip(count)` | `Iterator<T>` | Drop the first `count` values |
| `takeWhile(predicate)` | `Iterator<T>` | Take values while the predicate holds |
| `dropWhile(predicate)` | `Iterator<T>` | Drop values while the predicate holds |
| `enumerate()` | `Iterator<(Int, T)>` | Pair each value with its zero-based index |
| `chain(other)` | `Iterator<T>` | Values of this iterator followed by `other` |
| `zip(other)` | `Iterator<(T, U)>` | Pair values until the shorter iterator ends |
| `flatMap(transform)` | `Iterator<U>` | Map each value to an `Iterator<U>` and flatten |
| `collect()` | `List<T>` | Gather all values into a new list |

`chain` and `zip` need another `Iterator`; call `.iter()` on a list first.
`flatMap` callbacks return an `Iterator`, for example `List.of(1, 2).iter()`.

## Terminal operations

| Method | Result | Behavior |
|---|---|---|
| `toList()` | `List<T>` | All remaining values as a list |
| `toSet()` | `Set<T>` | Remaining values as a deduplicated set |
| `toQueue()` / `toStack()` / `toDeque()` | collection | Remaining values in a collection |
| `count()` | `Int` | Number of remaining values |
| `forEach(action)` | `Unit` | Run `action` for each value |
| `fold(initial, combine)` | `U` | Left fold from `initial` |
| `reduce(combine)` | `Option<T>` | Fold without an initial value |
| `any(predicate)` / `all(predicate)` | `Bool` | Short-circuit tests |
| `find(predicate)` | `Option<T>` | First matching value |
| `first()` / `last()` / `min()` / `max()` | `Option<T>` | Bounds and ordered extremes |
| `sum()` / `product()` | `Int` | Aggregate `Int` values |
| `join(separator)` | `Text` | Join text values with a separator |

Adapters are lazy but each terminal call walks the remaining iterator. Infinite
or very large pipelines are safe only when bounded by `take`, `find`, `any` or
similar short-circuiting operations. See [collections.md](collections.md) for
the eager methods and [regex.morrow](../examples/regex.morrow) style examples in
[iterators.morrow](../examples/iterators.morrow).
