# Core helpers (`std.core`)

Morrow has built-in `Option`, `Result` and `Range` types. Their pure helper
methods are predeclared on those types: no import is needed, and there is no
`std.core` namespace yet. This page documents the current methods.

```morrow
enum CoreError { Bad }

fn find(flag: Bool) -> Int? {
    if flag { return .Some(4) }
    return .None
}

fn main() {
    let found = find(true)
    print(found.map(|value| value + 1).unwrapOr(0))
    print(found.filter(|value| value > 3).unwrapOr(0))
    print(find(false).orElse(found).unwrapOr(0))

    let ok: Result<Int, CoreError> = .Ok(10)
    print(ok.map(|value| value + 5).unwrapOr(0))
    print(ok.ok().unwrapOr(0))

    let range = 1..4
    print(range.start())
    print(range.contains(4))
    print(range.len())
}
```

## `Option<T>`

| Method | Result | Behavior |
|---|---|---|
| `isSome()` | `Bool` | True for `.Some` |
| `isNone()` | `Bool` | True for `.None` |
| `unwrapOr(fallback)` | `T` | The value, or `fallback` for `.None` |
| `unwrapOrElse(fallback)` | `T` | The value, or call `fallback: fn() -> T` for `.None`; returns `fallback()` |
| `unwrap()` | `T` | The value; panics on `.None` |
| `map(transform)` | `Option<U>` | Apply `transform: fn(T) -> U` to `.Some`; `.None` stays `.None` without calling `transform` |
| `filter(predicate)` | `Option<T>` | Keep `.Some` when `predicate: fn(T) -> Bool` is true; otherwise `.None` |
| `andThen(transform)` | `Option<U>` | Apply `transform: fn(T) -> Option<U>` to `.Some`; `.None` stays `.None` without calling `transform` |
| `orElse(fallback)` | `Option<T>` | The receiver for `.Some`, or the alternative `Option<T>` for `.None` |

`orElse` takes an `Option<T>` value, not a callback, and does not evaluate any
work beyond the argument. Its result has the receiver's option type;
`Option<Option<T>>` is rejected as before. `unwrapOrElse` takes a nullary
callback; the callback runs only for `.None`, and a panic inside it propagates
normally.

## `Result<T, E>`

| Method | Result | Behavior |
|---|---|---|
| `isOk()` | `Bool` | True for `.Ok` |
| `isErr()` | `Bool` | True for `.Err` |
| `ok()` | `Option<T>` | `.Some(value)` for `.Ok`; `.None` for `.Err` |
| `err()` | `Option<E>` | `.Some(error)` for `.Err`; `.None` for `.Ok` |
| `unwrapOr(fallback)` | `T` | The success value, or `fallback` for `.Err` |
| `unwrapOrElse(fallback)` | `T` | The success value, or call `fallback: fn(E) -> T` for `.Err`; returns the success value without calling the callback |
| `map(transform)` | `Result<U, E>` | Apply `transform: fn(T) -> U` to `.Ok`; `.Err` is unchanged without calling `transform` |
| `mapErr(transform)` | `Result<T, F>` | Apply `transform: fn(E) -> F` to `.Err`; `.Ok` is unchanged without calling `transform` |
| `andThen(transform)` | `Result<U, E>` | Apply `transform: fn(T) -> Result<U, E>` to `.Ok`; `.Err` is unchanged without calling `transform` |

`Result.andThen` requires the callback Result to use the same error type (or a
subset of its error set). The error type `E` must be an enum, as for any
`Result<T, E>` type. `mapErr` may change the error type to another enum `F`.
`ok`, `err`, `unwrapOrElse`, `mapErr` and `map` callbacks follow the same
no-call rule for the arm they do not handle: an `.Ok` callback is not called
for `.Err`, and an `.Err` callback is not called for `.Ok`.

## Range

| Method | Result | Behavior |
|---|---|---|
| `start()` | `Int` | The start bound |
| `end()` | `Int` | The end bound |
| `isInclusive()` | `Bool` | True for `a..=b`; false for `a..b` |
| `contains(value)` | `Bool` | True when `value` is in the range; follows the same bounds as `for` iteration |
| `len()` | `Int` | Number of values the range iterates: `max(0, end - start)` for `a..b`, and `max(0, end - start + 1)` for `a..=b` |

A range with a start that is not below the end (for example `3..0`) has no
elements, so `contains` is false for every value and `len()` is `0`. `len()`
does not overflow for very large bounds.

## Purity, execution models and errors

The helpers do not perform I/O and can be called from `pure` functions when the
callback is pure. Callbacks must take the documented number of arguments,
must not use `throws`, and must return the type shown above; a callback
returning the wrong type or a `Result.andThen` callback using another error
type reports `T030`. Wrong argument counts, including callback arity, report
`T031`. An unknown method reports `T032`. A panic inside a callback propagates
normally.

The interpreter, bytecode VM, standalone VM, fused executables and WebAssembly
share these implementations. The direct native C backend refuses these method
calls with `N001` instead of compiling different behavior.

## Current limits

`?` on `Option` (the `try` operator remains Result/error based), `toList`, a
`std.core` module namespace, `Pair`, `Comparable`, `Iterable` and `Clone`
traits, and user-defined traits are not implemented yet. The built-in lazy
`Iterator<T>` type and its adapters live in [iterators.md](iterators.md).
User generic functions and generic methods can call these helpers, but user
generic types and trait bounds remain future work. See
[the standard-library roadmap](roadmap/standard-library.md) for planned work.

## Additional combinators and `std.core` helpers

`Option` adds `okOr(error)`, `contains(value)`, `mapOr(fallback, transform)`,
`zip(other)`, `or(alternative)`, `expect(message)` and `inspect(action)`.
`Result` adds `unwrap()`, `expect(message)`, `mapOr(fallback, transform)`,
`or(alternative)` and `inspect(action)`. `inspect` runs its callback only for
the present arm and returns the original value unchanged. `Range` adds
`isEmpty()`, `values()`, `iter()`, `first()` and `last()`; a range can be used
directly in lazy iterator pipelines.

The `std.core` namespace provides pure utilities that cannot be methods:

| Function | Result | Behavior |
|---|---|---|
| `std.core.toText(value)` | `Text` | Format a value as text |
| `std.core.typeName(value)` | `Text` | Static type name of a value |
| `std.core.identity(value)` | `T` | Return the argument unchanged |
| `std.core.compare(left, right)` | `Int` | `-1`, `0` or `1` for ordered values (Int, Float, Text, Char, Bool) |

Conversions such as `Int.toFloat`, `Float.toInt`/`roundToInt`/`floorToInt`/
`ceilToInt`, `Bool.toInt`/`toText`, `Int.toText`, `Char.toInt`/`toUpper`/
`toLower` are available as methods; `Float.toInt` truncates toward zero and
`roundToInt` rounds halves away from zero, both returning `Option<Int>` for
non-finite values. `contains`, `compare` and equality follow value equality.
