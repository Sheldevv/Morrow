# Collections (`std.collections`)

Morrow's built-in collections are eager: `List<T>` (also written `T[]`), fixed
arrays `T[N]`, `Map<K, V>` (also written `{K: V}`), `Set<T>`, `Queue<T>`,
`Stack<T>`, `Deque<T>` and `TextBuilder` (documented in [text.md](text.md)).
The methods below are predeclared on the built-in types. The `std.collections` namespace provides pure algorithm helpers, and `.iter()` converts collections to lazy iterators. Built-in constructors also accept
explicit type arguments: `List<Int>.new()`, `List<Text>.of("a")`,
`Map<Text, Int>.new()`, `Set<Int>.new()`, `Set<Int>.of(1)`, `Queue<Int>.new()`,
`Queue<Text>.of("a")`, `Stack<Int>.new()`, `Stack<Int>.of(1, 2)`,
`Deque<Int>.new()` and `Deque<Int>.of(2, 3)`.

```morrow
fn main() {
    var values = [4, 2, 7, 2]
    print(values.indexOf(2).unwrapOr(-1))
    print(values.lastIndexOf(2).unwrapOr(-1))
    print(values.any(|value| value > 6))
    print(values.fold(0, |total, value| total + value))
    print(values.removeAt(1) ?? 0)
    values.insert(0, 9)
    values.add(11)
    print(values.remove(2))
    print(values.reversed())
    let seen: Set<Int> = Set.of(3, 1, 3)
    print(seen)
    print(seen.contains(1))
    print(seen.union(Set.of(2, 3)))
    var queue = Queue.of(2, 3)
    queue.enqueue(4)
    print(queue.dequeue().unwrapOr(0))
    print(queue)
    var stack = Stack.of(1, 2)
    stack.push(3)
    print(stack.pop().unwrapOr(0))
    var deque = Deque.of(2, 3)
    deque.pushFront(1)
    deque.pushBack(4)
    print(deque)
}
```

## `List<T>`

### Read-only methods

| Method | Result | Behavior |
|---|---|---|
| `len()` | `Int` | Number of elements; the standard length accessor |
| `isEmpty()` | `Bool` | True when the list has no elements |
| `get(index)` | `T?` | Element at `index`, or `.None` when out of bounds |
| `first()` | `T?` | First element, or `.None` when empty |
| `last()` | `T?` | Last element, or `.None` when empty |
| `contains(value)` | `Bool` | True when an equal element is present |
| `indexOf(value)` | `Int?` | First index of an equal element, or `.None` when missing |
| `lastIndexOf(value)` | `Int?` | Last index of an equal element, or `.None` when missing |
| `reversed()` | `List<T>` | New list with the elements in reverse order; the original is unchanged |
| `join(separator)` | `Text` | Displayed elements joined with `separator` |
| `sorted()` | `List<T>` | Sorted copy |
| `sortedBy(key)` | `List<T>` | Copy sorted by a key function |
| `map(f)` | `List<U>` | Eager transform of every element |
| `flatMap(f)` | `List<U>` | Eager transform where each callback returns a `List<U>`, flattened in order |
| `filter(f)` | `List<T>` | Eager copy of elements whose predicate is true |
| `any(predicate)` | `Bool` | True when the predicate is true for any element; false when empty |
| `all(predicate)` | `Bool` | True when the predicate is true for every element; true when empty |
| `find(predicate)` | `T?` | First element whose predicate is true, or `.None` |
| `findIndex(predicate)` | `Int?` | Index of the first element whose predicate is true, or `.None` |
| `count(predicate)` | `Int` | Number of elements whose predicate is true |
| `fold(initial, combine)` | `U` | Left fold from `initial`; returns `initial` when empty |
| `reduce(combine)` | `T?` | Left fold over the elements; `.None` when empty, `.Some(element)` for one element |
| `forEach(action)` | `Unit` | Calls `action` on each element in order |
| `chunked(size)` | `List<List<T>>` | Split into consecutive chunks of `size`; the final chunk can be shorter; `size <= 0` panics |
| `take(count)` | `List<T>` | First `count` elements as a new list; `count` is clamped to `0..=len()`; a negative count panics |
| `drop(count)` | `List<T>` | New list without the first `count` elements; `count` is clamped to `0..=len()`; a negative count panics |
| `toSet()` | `Set<T>` | New set with the same values, preserving first-occurrence order |
| `toQueue()` | `Queue<T>` | New queue with front at the first list element |
| `toStack()` | `Stack<T>` | New stack with the first list element at the bottom and the last at the top |
| `toDeque()` | `Deque<T>` | New deque with front at the first list element |

### Mutating methods

| Method | Result | Behavior |
|---|---|---|
| `push(value)` / `add(value)` | `Unit` | Append one element to the end; `add` is an alias of `push` and takes no index |
| `pop()` | `T?` | Remove and return the last element, or `.None` when empty |
| `insert(index, value)` | `Unit` | Insert before `index`; valid indices are `0..=len()`. An index outside that range panics; it is never clamped |
| `removeAt(index)` | `T?` | Remove and return the element at `index`, or `.None` when out of bounds |
| `remove(value)` | `Bool` | Remove the first equal element; true when one was removed |
| `clear()` | `Unit` | Remove all elements |
| `retain(predicate)` | `Unit` | Keep only elements whose predicate returns true |
| `reverse()` | `Unit` | Reverse in place |
| `sort()` | `Unit` | Sort in place; needs ordered elements |
| `sortBy(key)` | `Unit` | Sort in place by a key function |

Mutating methods need a mutable place (`var` binding, `mut` parameter, field or
index) and report `M020` on an immutable `let` place. `reverse()` changes the
list in place; `reversed()` returns a new list and leaves the receiver intact.
`add(value)` appends one element at the end, exactly like `push(value)`, without
an index argument.

`len()` and `isEmpty()` are the standard accessors for every collection.
There are no `length()` or `size()` aliases. Fixed arrays support only `len()`
and `isEmpty()`; the other list methods above are available on `List<T>`, not
on fixed arrays.

### Callback rules

- Higher-order `List` methods are eager: each call finishes before the next
  statement, and `map`/`filter`/`flatMap` return a new `List` immediately.
- Callbacks cannot use `throws`. Predicates for `any`, `all`, `find`,
  `findIndex`, `count`, `filter` and `retain` take one element and return
  `Bool`. `map`, `flatMap`, `sortBy` and `sortedBy` take one element;
  `flatMap` must return a `List`. `forEach` takes one element and its action
  must return `Unit`.
- `fold(initial, combine)` calls `combine(accumulator, element)` from left to
  right. `combine` takes two arguments and returns the new accumulator type `U`.
  `reduce(combine)` uses `combine(left, right) -> T`; it does not call the
  callback on an empty list, returns `.Some(theElement)` for a one-element list
  without calling the callback, and folds left from the first element otherwise.
- `any`, `all`, `find` and `findIndex` short-circuit as soon as the result is
  known. `count`, `forEach`, `map`, `flatMap`, `filter`, `retain`, `fold` and
  `reduce` visit all elements (except that `reduce` skips the callback for a
  single element).
- Callbacks never run for an empty list. Every higher-order `List` method is
  allowed in `pure` functions.

## `Queue<T>`

`Queue<T>` is a first-in first-out queue with value semantics. `front()` looks
at the next value, `back()` looks at the last value, and `dequeue()` removes the
front. All three return `Option`; missing or empty results are `.None`, not a
panic.

### Constructors

| Call | Result | Behavior |
|---|---|---|
| `Queue.new()` | `Queue<T>` | Empty queue; needs a type annotation (otherwise `T033`); `Queue<Int>.new()` also works |
| `Queue.of(a, b, ...)` | `Queue<T>` | Queue with arguments from front to back; `Queue<Int>.of(1, 2)` also works |

### Methods

| Method | Result | Behavior |
|---|---|---|
| `len()` | `Int` | Number of values |
| `isEmpty()` | `Bool` | True when the queue has no values |
| `contains(value)` | `Bool` | True when an equal value is present |
| `values()` | `List<T>` | Copy from front to back |
| `enqueue(value)` | `Unit` | Add one value at the back; needs a mutable place |
| `dequeue()` | `T?` | Remove and return the front value, or `.None` when empty; needs a mutable place |
| `front()` | `T?` | Front value without removing it, or `.None` |
| `back()` | `T?` | Back value without removing it, or `.None` |
| `clear()` | `Unit` | Remove all values; needs a mutable place |

## `Stack<T>`

`Stack<T>` is a last-in first-out stack with value semantics. `values()` lists
elements from bottom to top, and `peek()`/`pop()`/`push()` work at the top.

### Constructors

| Call | Result | Behavior |
|---|---|---|
| `Stack.new()` | `Stack<T>` | Empty stack; needs a type annotation (otherwise `T033`); `Stack<Int>.new()` also works |
| `Stack.of(a, b, ...)` | `Stack<T>` | Stack with the first argument at the bottom and the last at the top; `Stack<Int>.of(1, 2)` also works |

### Methods

| Method | Result | Behavior |
|---|---|---|
| `len()` | `Int` | Number of values |
| `isEmpty()` | `Bool` | True when the stack has no values |
| `contains(value)` | `Bool` | True when an equal value is present |
| `values()` | `List<T>` | Copy from bottom to top |
| `push(value)` | `Unit` | Add one value at the top; needs a mutable place |
| `pop()` | `T?` | Remove and return the top value, or `.None` when empty; needs a mutable place |
| `peek()` | `T?` | Top value without removing it, or `.None` |
| `clear()` | `Unit` | Remove all values; needs a mutable place |

## `Deque<T>`

`Deque<T>` is a double-ended queue with value semantics. `values()`, printing
and iteration go from front to back.

### Constructors

| Call | Result | Behavior |
|---|---|---|
| `Deque.new()` | `Deque<T>` | Empty deque; needs a type annotation (otherwise `T033`); `Deque<Int>.new()` also works |
| `Deque.of(a, b, ...)` | `Deque<T>` | Deque with arguments from front to back; `Deque<Int>.of(1, 2)` also works |

### Methods

| Method | Result | Behavior |
|---|---|---|
| `len()` | `Int` | Number of values |
| `isEmpty()` | `Bool` | True when the deque has no values |
| `contains(value)` | `Bool` | True when an equal value is present |
| `values()` | `List<T>` | Copy from front to back |
| `pushFront(value)` | `Unit` | Add one value at the front; needs a mutable place |
| `pushBack(value)` | `Unit` | Add one value at the back; needs a mutable place |
| `popFront()` | `T?` | Remove and return the front value, or `.None` when empty; needs a mutable place |
| `popBack()` | `T?` | Remove and return the back value, or `.None` when empty; needs a mutable place |
| `front()` | `T?` | Front value without removing it, or `.None` |
| `back()` | `T?` | Back value without removing it, or `.None` |
| `clear()` | `Unit` | Remove all values; needs a mutable place |

## `Set<T>`

`Set<T>` is a built-in generic set. It stores unique values using the same `==`
equality as `List` (linear search, including text, records, enums and nested
collections). There is no hashing or `Set` literal syntax yet. Insertion order
is preserved by `values()`, printing and `for` iteration, while set equality is
order-insensitive.

### Constructors

| Call | Result | Behavior |
|---|---|---|
| `Set.new()` | `Set<T>` | Empty set; needs a type annotation (otherwise `T033`); `Set<Int>.new()` also works |
| `Set.of(a, b, ...)` | `Set<T>` | Eager set of the arguments; duplicates collapse and the first occurrence keeps its place; `Set<Int>.of(1, 2)` also works |

### Methods

| Method | Result | Behavior |
|---|---|---|
| `len()` | `Int` | Number of elements |
| `isEmpty()` | `Bool` | True when the set has no elements |
| `contains(value)` | `Bool` | True when an equal value is present |
| `insert(value)` | `Bool` | Add one value; true when it was new, false when already present |
| `remove(value)` | `Bool` | Remove an equal value; true when one was removed, false when missing |
| `clear()` | `Unit` | Remove all values |
| `values()` | `List<T>` | Copy of the values in insertion order |
| `sorted()` | `List<T>` | Sorted copy of the values; needs ordered elements |
| `union(other)` | `Set<T>` | New set with the receiver's values followed by values from `other` that are new |
| `intersection(other)` | `Set<T>` | New set with values present in both sets, in receiver order |
| `difference(other)` | `Set<T>` | New set with receiver values not present in `other`, in receiver order |
| `symmetricDifference(other)` | `Set<T>` | New set with values in exactly one of the two sets, in receiver then other order |
| `isSubsetOf(other)` | `Bool` | True when every receiver value is in `other`; an empty set is a subset of every set |
| `isSupersetOf(other)` | `Bool` | True when every value in `other` is in the receiver |

`insert`, `remove` and `clear` need a mutable place (`M020` on an immutable
`let` set). `len`, `isEmpty`, `contains`, `values`, `sorted`, set algebra and
set comparisons are allowed in `pure` functions. `sorted()` reports `T030` when
the element type has no ordering. Sets follow value semantics: copying a set
and changing one copy does not change the other. `==` and `!=` compare sets
without regard to order. Set values can be iterated with `for item in set`,
which binds copies in insertion order and cannot change the set; `for mut` over
a `Set` reports `T034`, and indexing a set with `set[index]` reports `T030`.

JSON treats a `Set<T>` as an array: `Json.encode` writes its values in
insertion order, and `Json.decode<Set<T>>` reads an array and removes duplicate
values.

## `Map<K, V>`

| Method | Result | Behavior |
|---|---|---|
| `len()` | `Int` | Number of entries |
| `isEmpty()` | `Bool` | True when the map has no entries |
| `insert(key, value)` | `Unit` | Add or replace one entry |
| `get(key)` | `V?` | Value for `key`, or `.None` |
| `getOrElse(key, fallback)` | `V` | Value for `key`, or `fallback` when missing |
| `containsKey(key)` | `Bool` | True when the key is present |
| `containsValue(value)` | `Bool` | True when an equal value is stored under any key |
| `remove(key)` | `V?` | Remove a key and return its value, or `.None` |
| `keys()` / `values()` | `List<K>` / `List<V>` | Keys or values in insertion order |
| `entries()` | `List<(K, V)>` | Key and value pairs |
| `merge(other)` | `Map<K, V>` | New map with the receiver's entries, then entries from `other` replacing equal keys |
| `mapValues(transform)` | `Map<K, U>` | New map with the same keys; `transform(key, value) -> U` runs for every entry |
| `sorted()` | `Map<K, V>` | Copy sorted by key |
| `clear()` | `Unit` | Remove all entries; needs a mutable place (`M020`) |

Map iteration order is insertion order for `keys`, `values` and `entries`;
`sorted()` sorts by key. `containsValue` uses the same `==` equality as
`List.contains` and returns false for an empty map. `clear` is a mutating
method and needs a mutable place. Map lookup still returns `Option`; a missing
key is `.None`, not a panic. `merge` and `mapValues` leave the receiver
unchanged. `mapValues` callbacks take two arguments and cannot use `throws`.

## Semantics and safety

- Lists, maps, sets, queues, stacks and deques have value semantics. Assigning
  or passing one copies it; changing one copy does not change another.
- Equality for collection searches, set membership, `Map` keys and
  `Map.containsValue` follows `==` and works for generic element types,
  including text, nested collections, records, enums and builders. Queues,
  stacks and deques compare element by element in order.
- Missing elements are not errors: `contains` returns false, `indexOf`,
  `lastIndexOf`, `find`, queue/stack/deque end reads and `Map.get`/`Map.remove`
  return `.None`, `remove` returns false for lists and sets, and
  `Map.getOrElse` returns its fallback.
- Out-of-range reads are never clamped: `get` and `removeAt` return `.None`
  and do not change the list; `first`, `last` and `pop` return `.None` on an
  empty list. Index notation `items[i]` still panics out of bounds.
- `chunked(size)` panics when `size <= 0`; `take(count)` and `drop(count)`
  panic for a negative `count` and clamp large counts. No bounds panic happens
  for `take`/`drop` values at or above the length.
- Collection printing names the container: `Queue[...]`, `Stack[...]` with
  bottom-to-top order, `Deque[...]` and `Set{...}` use front-to-back or
  insertion order. Empty containers print `Queue[]`, `Stack[]`, `Deque[]`.
- Read-only `for` iteration over a list reads a copy, so the source list can
  still be changed. `for mut` over a list writes each element back and rejects
  every length-changing call (`push`/`add`, `pop`, `insert`, `remove`,
  `removeAt`, `clear`, `retain`) with `M030`. A `Set` is value-iterated like a
  read-only list; `for mut` over a set reports `T034`.
- `Queue`, `Stack` and `Deque` iteration is read-only snapshot iteration and
  `for mut` over them reports `T034`. Mutating a queue during read-only
  iteration does not change the snapshot being visited.
- Read-only methods, `reversed()`, `Set` algebra and queries, queue/stack/deque
  reads, `Map.containsValue`, `Map.getOrElse` and `Map.merge` can be called
  from `pure` functions.
- Callbacks for `map`, `flatMap`, `filter`, `retain`, `sortBy`, `sortedBy`,
  `any`, `all`, `find`, `findIndex`, `count`, `fold`, `reduce`, `forEach` and
  `mapValues` cannot use `throws` and run eagerly; callbacks do not run for an
  empty list or empty map.

## JSON

`Json.encode` writes lists, fixed arrays, sets, queues, stacks and deques as
JSON arrays and maps as JSON objects. `Json.decode<T>` reads the corresponding
JSON shape back into the requested built-in type, including nested collections
and collections of records and enums. A collection shape mismatch or element
type error returns `.Err`, not a panic.

## Execution models and errors

The interpreter, bytecode VM, standalone VM, fused executables and WebAssembly
share these implementations. The direct native C backend supports only its
limited list subset (`len` and `isEmpty` on its supported list types). It
refuses user generic functions, generic methods, `Queue`, `Stack`, `Deque`,
`TextBuilder`, `List` higher-order helpers, `List.add`, `chunked`/`take`/`drop`,
conversion helpers, all `Map` helpers and all `Set` values and helpers with
`N001` instead of compiling different behavior.

Wrong argument counts report `T031`. Wrong argument types and callback return
or parameter mismatches report `T030`. A callback that is not a function
reports `T030`; a callback that uses `throws` reports `T030`. An unknown method
on a fixed array or a collection reports `T032`. `Set`, `Queue`, `Stack` and
`Deque` each require one type argument (`T008`), and `.new()` without enough
type information reports `T033`. Calling a mutating method on an immutable
place reports `M020`, changing the length of a list during `for mut` iteration
reports `M030`, and `for mut` over a `Set`, `Queue`, `Stack` or `Deque`
reports `T034`.

## Current limits

Reusable collection traits or interfaces, persistent/immutable collection
types and hashing are not implemented yet; the `std.collections` namespace and
`.iter()` are built-in helpers rather than a trait protocol.
Lazy `Iterator<T>` adapters and `.collect()` are supplied by the shared iterator
protocol ([iterators.md](iterators.md)). Collections are eager and use value
semantics; set membership uses linear equality rather than hashing, and
`Set.sorted()` needs ordered elements. User generic types, traits and bounds
remain future work, but user generic functions and generic methods can operate
on these collections. See
[the standard-library roadmap](roadmap/standard-library.md) for planned work.

## Iterators and collection algorithms

Every collection has `.iter()` returning an `Iterator<T>`. Lists, sets, maps and
ranges support lazy pipelines; see [iterators.md](iterators.md).

Additional `List` methods: `sum()`, `product()`, `min()`, `max()`, `minBy(key)`,
`maxBy(key)`, `partition(predicate)` (matching and non-matching lists),
`groupBy(key)` (map from key to list of values), `distinct()`, `zip(other)`,
`enumerate()`, `windowed(size)`, `sortedDescending()`, `sortDescending()`,
`binarySearch(value)` (index or insertion point encoded as `Option` on hit and
negative/insertion result as `Int` — see `std.collections.binarySearch` for the
pure form), `intersperse(separator)` and `flatten()`.

Additional `Map` methods: `iter()`, `filter(predicate on value)`,
`mapKeys(transform)`, `invert()` (values become keys) and
`getOrInsert(key, value)` (returns the existing or inserted value).

Additional `Set` methods: `iter()`, `toList()`, `first()`, `map(transform)`,
`filter(predicate)`, `fold(initial, combine)`, `any`, `all`, `count` and
`isDisjointFrom(other)`.

Because user traits and hashing are not implemented, these helpers live as
built-in methods or functions in `std.collections` rather than a trait
protocol. The pure namespace functions are `zip`, `enumerate`, `flatten`,
`unique`, `groupBy`, `partition`, `binarySearch`, `sort`, `sortBy`, `reverse`
and `intersperse`; for example `std.collections.sort(List.of(3, 1, 2))`.
