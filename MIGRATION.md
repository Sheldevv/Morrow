# Migrating from Morrow v0.1

The redesign is a breaking change. This guide lists each change, why it was
made, and how to convert a program. The old programs are kept in
[`examples/v0.1/`](examples/v0.1/).

## Quick reference

| v0.1 | Redesigned | Notes |
|---|---|---|
| `shape: &Point` | `shape: view Point` | `&T` is still accepted, but the formatter and docs use `view T` |
| `fn f(self: &Point)` | `fn f(self: view Point)` | Read-only borrow |
| `fn f(self: mut Point)` | unchanged | Write borrow |
| `Option<Text>` | `Text?` | Both spellings check the same type |
| `0..<n` | `0..n` | Exclusive range |
| `0..=n` | unchanged | Inclusive range |
| `List.of(1, 2, 3)` | `[1, 2, 3]` | `List.of` still works |
| `Point { x: 1, y: 2 }` | `{ x: 1, y: 2 }` | The named form still works; a literal converts when fields match exactly |
| `counts.get("a")` | `counts["a"]` | Map index returns `Option`, so `counts["a"] ?? 0` is the short form |
| `catch (e) { ... }` | `catch { ... }` or `catch (e) { ... }` | The binding is optional |
| `arr |>` | `arr \|> f` | See the pipeline forms below |

## Records and maps

An object literal is always a record. Quotes do not change its kind:

```morrow
let user = { "name": "Ada", age: 36, active: true }
```

Use a map for keys that are not fixed in the source:

```morrow
var scores = map { "Ada": 42, "Grace": 51 }
scores["Linus"] = 37
```

A record converts to a declared `type` only at a typed boundary and only when
the field names and types match exactly. Extra or missing fields are errors.
The value does not gain nominal identity by having the same shape; the
annotation is what gives it that identity.

## Pipelines

These three forms are different:

```morrow
values |> sum              // sum(values)
values |> clamp(0, 10)     // clamp(values, 0, 10)
values |> .map(double)     // values.map(double)
values |> obj.m(a)         // obj.m(values, a)
```

`|>` is left-associative, runs left to right, and binds tighter than `catch`
and looser than `??`. Collection calls stay eager.

## Option and JSON

`None` in a record field is omitted when encoded; `Some(Json.Null)` writes
`null`; a standalone `None` writes `null`. Decoding a missing field uses its
default; an explicit `null` is `None` for ordinary types and `Some(Json.Null)`
for `Json?`.

```morrow
type User = { name: Text, email: Text? = .None }

let user = Json.decode<User>(text)?
let email = user.email ?? "no email"
```

There is one JSON API: `Json.parse`, `Json.stringify`, `Json.encode`,
`Json.decode<T>`, `Json.Null`, and the accessors `has`, `text`, `int`, `float`,
`bool`, `array`, `object`, `at`, `require`. The old lowercase `json.parse` and
the `Value` type are gone.

## Iteration

`for item in items` binds an immutable copy. A write to the binding, or to a
field of the copy, is an error. Change the collection through a place:

```morrow
for index in 0..items.len() {
    items[index].value += 1
}
```

## Not supported yet

`shape` was removed from v1. Traits, monomorphised generic functions, regions,
a full borrow checker, modules and the native backend are not implemented.
`morrow` reports this instead of pretending; see
[`IMPLEMENTATION_STATUS.md`](IMPLEMENTATION_STATUS.md).

## What did not change

Brace blocks, optional semicolons, `let`/`var`/`const`, `fn`, `type`, `enum`,
`extend`, `match`, `throws`/`?`, contracts, capabilities, `@test`, and the
CLI commands. Programs that do not use borrows, `List.of`, or ranges run
unchanged.
