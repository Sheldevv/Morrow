# 04 — Errors, failures and contracts

Status: **normative**. This chapter has one central claim: a language should not
have two error universes. Morrow has one.

**Implementation status.** `enum` error types, `throws E`, `?`, `catch` (with or
without a binding), `Result<T, E>`, `requires`/`ensures` checks, `assert` and
`distinct` types work in the reference interpreter. Error sets, the `Error`
trait, `context`, `From` adaptation, contracts under `morrow verify`, and the
panic recovery model are design-only; they are marked below and in
[IMPLEMENTATION_STATUS.md](../IMPLEMENTATION_STATUS.md).

## 4.1 The three kinds of "something went wrong"

| Kind | Meaning | Mechanism | Can be ignored? | Cost |
|---|---|---|---|---|
| **Absence** | There is no value | `Option<T>` | No (must handle) | Free (niche) |
| **Failure** | This operation did not produce a value, and the caller can reasonably continue | `Result<T, E>` ≡ `T throws E` | No | Return value |
| **Bug** | An invariant of the program is broken | `panic` | No | Abort or unwind |

They are not interchangeable, and treating one as another is the source of most
error-handling misery in existing languages.

- Using `Option` for a failure loses the reason.
- Using exceptions for absence makes control flow invisible.
- Using errors for bugs makes every call site a handler.
- Using `panic` for failures kills the process (or worse, is caught and turns
  into a corrupted state).

## 4.2 One type

**E-1.** `T throws E` and `Result<T, E>` are **the same type**. There is no
conversion, no wrapper, no `?` between universes, no boxing. The syntax differs
because it reads better in different positions:

```morrow
fn readConfig(path: view Text) -> Config throws IOError, ParseError { ... }

fn readConfigOr(path: view Text) -> Result<Config, IOError | ParseError> { ... }
```

Both lines declare the identical type. `throws` is a postfix notation for the
result type, chosen because signatures stay readable when the interesting part is
the success type:

```morrow
// The `throws` form says: this returns a Config, or fails.
fn load(path: view Text) -> Config throws IOError

// The Result form says: the failure is the value.
fn find(path: view Text) -> Result<Config, IOError>
```

Guidance (the `prefer-throws` lint is design-only): use `throws` when failure is
exceptional-for-this-function; use `Result` when the result is stored, compared,
collected, or passed to generic code. They are the same type, so switching is a
mechanical edit.

### Error sets

**E-2.** `throws A, B` is an **error set**: an anonymous tagged union of the
listed types. The types must be distinct and must implement `Error`. An error set
is not a general union type: it may appear only in a `throws` clause, a `catch`
binding, and a `match` on that binding. It cannot be stored in a field, named,
or used as a parameter type. This confines union complexity to the one place it
earns its keep: propagating heterogeneous failures without a domain-enum
ceremony.

```morrow
fn import(path: view Text, fs: Fs) -> Library throws IOError, JsonError, SchemaError {
    let text = fs.readText(path)?            // IOError
    let doc = Json.parse(text)?              // JsonError
    return Library.from(doc)?                // SchemaError
}
```

**E-3. (Design-only.)** Error-set adaptation at `?`: if the callee's set is a subset of the
caller's set, the error widens with no annotation and no cost beyond the tag.
Otherwise the programmer must provide `Into` (or use `catch`). The diagnostic
lists the two sets and the missing `Into` impl.

```morrow
extend AppError : From<IOError> {
    fn from(e: IOError) -> AppError = .Io(e)
}
```

`From` is the only one-way conversion trait. There is no implicit narrowing and
no implicit stringification of errors.

### Representation

`Result<T, E>` is a tagged union laid out as `max(size_of(T), size_of(E)) + tag`,
with the niche optimisation applied where sound (`Option<&T>` and
`Option<fn>` are pointer-sized; `Result<&T, ()>` is pointer-sized). Error paths
return through a hidden out-pointer when `T` is large, exactly like a
multiple-return ABI; there is **no unwinding** on the `throws` path. A failing
function that only returns an error executes the same instructions as a function
returning a struct.

## 4.3 Propagation and catching

```morrow
fn retry<T>(net: Net, url: view Text, attempts: Int) -> Response throws HttpError {
    var lastError: Option<HttpError> = .None
    for _ in 0..attempts {
        match http.get(url, net) {
            .Ok(response) => return response
            .Err(e) => lastError = .Some(e)
        }
    }
    throw lastError.unwrap()
}
```

- `expr?` propagates an error from the current function. It is an expression of
  type `T` when `expr` is `Result<T, _>`. It evaluates exactly once, evaluates
  left-to-right like any postfix operator, and is *not* a hidden branch to a
  labelled block: the MIR shows a normal early return.
- `expr catch (e) { block }` handles a failure. `e` has the error-set type of
  `expr`; a single-type set binds that type directly. The binding is optional:
  `expr catch { fallback }`.
- `catch` handles **both** a thrown error and a `Result` value. A call that
  returns `Result` reads like a call that `throws`, because they are the same
  type:

```morrow
let parsed = Int.parse(text) catch { 0 }
let checked = Int.parse(text) catch (e) { 0 }
```

- `catch` binds to the nearest `catch`, not to the nearest function, so it
  composes with closures:

```morrow
let parsed = items.map(|s| Int.parse(s) catch (e) { 0 })
```

- **E-4.** `catch` does not catch panics, cancellation, or process signals.
  Those are not errors.
- **E-5.** A `catch` block may not `return` from the enclosing function if the
  `catch` appears in a closure; `return` returns from the closure. This trips
  people coming from JavaScript; the diagnostic explains it with an example.
- **E-6.** `?` in a function whose error set is empty is an error with the
  fix-it "add `throws E` to the signature, or handle it with `catch`".
- **E-7.** `?` on `Option` is allowed in a function returning `Option`: it
  propagates `.None`. The compiler rejects `?` on `Option` in a `Result`
  function, because the missing error value would be a lie.

### `main` and errors

```morrow
fn main() throws AppError {
    let cfg = readConfig("app.toml")?
    run(cfg)?
}
```

If `main` returns an error, the runtime prints the error chain and exits with
status 1. The output is deterministic and stable (no stack addresses), so it can
be asserted in tests. A `main` with no `throws` that fails to compile keeps the
beginner path simple.

### Function types carry error sets

**E-12a.** `fn(..) -> T throws E` is a complete function type: the error set is
part of it, and `S-10` gives the subtyping rule (fewer errors is a subtype). A
closure that can fail has such a type; a function value with an empty error set
can be passed anywhere. Combinators are generic over the set:

```morrow
fn retry<T, E>(attempts: Int, action: fn() -> T throws E) -> T throws E
fn withDeadline<T, E>(limit: Duration, body: fn() -> T throws E) -> T throws E, Timeout
fn map<T, U, E>(items: view List<T>, f: fn(view T) -> U throws E) -> List<U> throws E
```

This is the rule that makes the async examples type-check: `withDeadline` in
[17.14](17-examples.md#1714-async-programming) returns both the body's error set
and `Timeout`, and the caller must handle both. There is no "unknown exception"
type and no erased error channel.

## 4.4 The `Error` trait

```morrow
// Design-only: the reference interpreter does not provide the `Error` trait.
pub trait Error {
    /// Human-readable, lowercase, no trailing period, no stack trace.
    fn message(self: view Self) -> Text
    /// A stable machine-readable identifier. Never localised.
    fn code(self: view Self) -> ErrorCode { ErrorCode.OTHER }
    /// The underlying cause, if any.
    fn source(self: view Self) -> Option<view dyn Error> { .None }
}
```

Rules for library authors (checked by lints, reviewed by convention):

- **E-8.** A public function MUST fail with a named enum type, not `Text`.
  `throws Text` is rejected, not merely discouraged: the checker requires an
  enum error type. The fix is a small enum. Stringly errors have no representable
  type in the reference implementation.
- **E-9.** An error type SHOULD be an enum whose variants distinguish *recovery
  strategies*, not every possible cause. Causes belong in `source()`.
- **E-10.** `Debug` output of an error MUST NOT contain secrets. The std
  `Redacted<T>` wrapper and the `redact` attribute on fields handle this; the
  formatter prints `[redacted]`.
- **E-11.** Errors are values. They are cheap to construct (no allocation for
  `enum` payloads), comparable, and serialisable. This is what makes
  `throws` composable with generic code: `fn retry<E>(...) throws E` works
  because `E` is a type, not a hidden VM mechanism.

### Context and traces

**E-12.** `?` records nothing. There is no automatic stack trace on the error
path, because that cost and that information should not be a surprise.

Two tools add context when you ask:

```morrow
// A context frame: cheap (one small allocation) and part of the error chain.
let text = fs.readText(path).context("reading {path}")?

// A debug backtrace on std errors, off by default:
//   morrow run --backtrace=on
```

`WithContext<E>` implements `Error`, `source()` returns the inner error, and
`message()` is the frame. Application entry points usually erase to
`Box<dyn Error>`:

```morrow
fn main() -> Unit throws Box<dyn Error> { ... }
```

This is the only place a trait object appears in ordinary error handling, and it
is explicit. Note that `Box<dyn Error>` needs `dyn Error` to be object-safe; it
is (`message`, `code` and `source` take `&self`).

## 4.5 Panic: bugs, not failures

```morrow
fn at(self: view List<T>, index: usize) -> view T {
    if index >= self.len { panic("index {index} out of bounds for length {self.len}") }
    return unsafe { Ptr.read(&self.ptr[index]) }   // SAFETY: bounds checked above
}

assert(workers > 0, "worker count must be positive")
unreachable("state machine has no transition for {state}")
```

- `panic(message)` has type `Never` and the effect `panic`.
- `panic` runs destructors **only if the profile unwinds**. In `app` it unwinds
  the current task, then aborts if unhandled; in `system`/`embedded`/`core` it
  aborts immediately (destructors of the *current frame* still run via the
  cleanup ladder before the abort, because the compiler emits them inline).
- **E-13.** Safe code cannot catch a panic. Only a task boundary, a `scope`
  boundary, or FFI boundary with the `Recover` capability can. Panics are not
  control flow, and the type system refuses to make them look like it.
- **E-14.** A panic message MUST be a static explanation of a broken invariant.
  The linter rejects `panic("error")` and `panic(e.toText())` as
  `panic-message-unhelpful`.
- **E-15.** `assert` is a panic with a message; `debug.assert` is compiled out
  when `--check=release`. `debug.assert` is for expensive invariants that have
  already been tested; `assert` is for cheap ones.
- **E-16.** An integer overflow, a failed bounds check, a shift by an
  out-of-range amount, and integer division by zero all panic. They do not wrap,
  trap silently, or become undefined behaviour. `--overflow=wrap` exists for
  code that needs it, and marks the binary as such in `morrow inspect`.

The consequence is a clear rule for reviewers: **a `panic` in a library is a
claim that the caller violated a documented contract; a `throws` in a library is
a claim that the world can be wrong.** Both are legitimate; confusing them is a
design smell the linter can flag (`panic-in-parser`-style rules are left to
`morrow lint --rules lib`).

### Interaction with FFI and async

- A panic must not cross an FFI boundary. The compiler wraps every
  `@c-callback` and every `extern` entry point with a catch-and-abort shim. The
  `abort-on-unwind` test is part of the C interop suite ([11 §11.4](11-ffi.md#114-callbacks)).
- In async code, a panic in a task fails that task's scope: the scope cancels
  its siblings and re-panics in the parent ([06 §6.4](06-concurrency.md#64-failure-and-cancellation)).
- A panic never leaves a `Mutex` permanently locked in an inconsistent state
  without a mark: `Mutex` is poisoned (a runtime flag), and locking a poisoned
  mutex returns `LockError.Poisoned` unless the caller uses `.lockUnchecked()`.
  This is the one place where panic recovery semantics matter to safe code, and
  it is explicit.

## 4.6 Contracts

Contracts are part of the function type, checked where they can be, tested where
they cannot.

```morrow
type Port = distinct Int requires 1..=65535

fn withdraw(self: mut Account, amount: Money) -> Money
    requires amount <= self.balance
    requires amount > 0
    ensures result == old(self.balance) - amount
{
    self.balance -= amount
    return self.balance
}
```

- `requires` is a *precondition*. `ensures` is a postcondition; inside it,
  `result` is the return value and `old(expr)` is the value of `expr` at entry.
- **E-17.** Policy: `requires`/`ensures` are checked at run time in `--check=debug`
  (the default for `morrow run` and `morrow test`), and **removed** in
  `--check=release`. They are never *assumed* by the optimiser, so a violated
  precondition cannot cause memory unsafety — only a wrong answer, which is what
  a contract violation is.
- `@alwaysCheck` on a function forces checks in release. Use it on security
  boundaries.
- `morrow verify` statically discharges obligations it can prove with constant
  folding, interval analysis, and linear arithmetic; it reports every remaining
  one as `runtime` or `assumed`. There is no SMT solver in v1; see
  [07 §7.7](07-effects.md#77-verification).
- A `distinct` type's `requires` is a refinement: it is checked at every
  constructor, and the checker treats it as a fact about values of that type.
  `Port(70000)` is a compile error when the argument is a constant, and a
  retained runtime check when it is not. This is the feature that makes
  "parse, don't validate" the default style: after `Port.from(text)?`, no
  downstream code needs to range-check a port again.

### Type invariants (experimental)

```morrow
type SortedList<T: Ord> = {
    items: List<T>
} invariant items.isSorted()
```

Checked after construction and after any call that takes `mut SortedList<T>`, in
debug builds. It is experimental because the cost is not yet bounded for large
types; it is specified here so that the syntax is reserved and the semantics are
not accidentally invented by a library. See
[22 §22.6](22-limitations.md#226-unresolved-decisions).

## 4.7 Implementation notes

The reference interpreter implements this model in a deliberately smaller
form:

- **Implemented.** Error values are enum values. `throws E` requires a declared
  enum type (or a built-in error type such as `JsonError`, `IOError` or
  `ParseError`). A function body may `throw`, may propagate with `?`, and may
  handle with `catch`, with or without a binding.
- **Implemented.** `catch` handles a thrown error **and** a `Result` value, so
  `Int.parse(text) catch { 0 }` and `Json.parse(text)?` behave as written above.
- **Implemented.** `requires` and `ensures` are checked at run time in the
  interpreter. `assert` panics with a message. Integer overflow and division by
  zero panic.
- **Partial.** Error sets (`throws A, B`) are parsed and checked as a set of
  enum types; the runtime tag carries one error value.
- **Design-only.** The `Error` trait, `context`, `From` adaptation, error
  backtraces, and catching panics. The reference interpreter has no unwinder and
  no trait objects for errors.
- **Design-only.** `?` on `Option`. The checker rejects it today; use `??`,
  `match`, or `if let`.
- **Design-only.** Refinement `requires` clauses on `distinct` types, and the
  `morrow verify` pass. A plain `distinct` type and function contracts work.

## 4.8 Why not exceptions as they exist elsewhere?

| Property | Unchecked exceptions (Java, C#, Python) | Checked exceptions (Java) | `Result` only (Rust) | Morrow (`throws` + `?` + `catch`) |
|---|---|---|---|---|
| Visible in the signature | No | Yes | Yes | Yes, and inferred for private code |
| Cost on the happy path | Zero | Zero | Zero | Zero |
| Cost on the error path | Unwind, table lookup | Unwind | Return | Return |
| Works through generic code | Yes (erased) | Awkward | Yes, but viral | Yes, sets unify |
| Works with destructors | Yes, with caveats | Yes | Yes | Yes (cleanup ladder) |
| Error sets compose | N/A | With `throws` lists | With enum ceremony | Yes, anonymous sets |
| Can be forgotten | Yes | No | No | No |
| Encourages deep call stacks of handlers | Yes | Yes | No | No |

Morrow takes the checked, typed, zero-cost-return part of exceptions and rejects
the unwinding part. The syntax is exception-shaped because that is what people
already know, and because `?` composes beautifully; the implementation is a
return, which is what systems code needs.

## 4.9 Error-message obligations

**E-18.** A diagnostic about an error type MUST name the missing conversion,
show both sets, and offer the `Into` impl or the `catch`. A diagnostic about a
missing `?` MUST show the `.Ok`/`.Err` match that the compiler would generate.
The implementation notes are in
[09 §9.9](09-compiler.md#99-diagnostics) and the rendered examples are in
[15 §15.4](15-tooling.md#154-what-a-good-error-looks-like).
