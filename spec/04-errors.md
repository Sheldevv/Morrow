# 04 — Errors, failures and contracts

Status: **normative**. This chapter has one central claim: a language should not
have two error universes. Morrow has one error mechanism and two ways to use it:
typed failure propagation and an explicit `Result` value.

**Implementation status.** `enum` error types, `throws E`, `?`, `catch` (with or
without a binding), `Result<T, E>`, function types with error sets,
`requires`/`ensures` checks, `assert` and `distinct` types work in the reference
interpreter and, identically, in the bytecode VM and fused executables. The
native tier refuses `throws`, `catch`, `?` and error values with `N001`; it does
not implement a second error model. The `Error` trait, `context`, `From`
adaptation, contracts under `morrow verify`, and the panic recovery model are
design-only; they are marked below and in
[IMPLEMENTATION_STATUS.md](../IMPLEMENTATION_STATUS.md).

**One error model, four models.** A throwing call has its plain return type in
every model that supports it; `Result<T, E>` is always explicit data. `?` on a
`Result` unwraps it, `?` on a throwing call is a pass-through, and `catch`
handles both. There is no model in which `?` manufactures a `Result` or `match`
sees one.

## 4.1 The three kinds of "something went wrong"

| Kind | Meaning | Mechanism | Can be ignored? | Cost |
|---|---|---|---|---|
| **Absence** | There is no value | `Option<T>` | No (must handle) | Free (niche) |
| **Failure** | This operation did not produce a value, and the caller can reasonably continue | `T throws E` (propagated failure) or `Result<T, E>` (explicit value) | No | Propagation or return |
| **Bug** | An invariant of the program is broken | `panic` | No | Abort or unwind |

They are not interchangeable, and treating one as another is the source of most
error-handling misery in existing languages.

- Using `Option` for a failure loses the reason.
- Making every `throws` call return a `Result` makes ordinary code noisy.
- Using errors for bugs makes every call site a handler.
- Using `panic` for failures kills the process (or worse, is caught and turns
  into a corrupted state).

## 4.2 One mechanism, two forms

**E-1.** A `throws` clause is part of a *function signature*, not a value type.
A call to `fn load(path: view Text) -> Config throws IOError` has type `Config`.
On success it returns the ordinary value. On failure it raises a typed failure
that propagates to the caller. `Result<T, E>` is a separate, explicit value
type: a function returns `Result` when the failure is data that the caller is
expected to store, compare, collect, or pass on.

```morrow
// Propagated failure: the call is a Config, or it raises IOError.
fn load(path: view Text) -> Config throws IOError { ... }

// Explicit failure: the call is a Result value.
fn find(path: view Text) -> Result<Config, IOError> { ... }
```

The two forms share error values and `catch`, but they are not interchangeable.
A `throws` call is not a `Result`; `match load(path) { .Ok(c) => ... }` is a type
error. Use `catch` for a propagated failure, or define the function to return
`Result` when the failure must be inspected as a value.

Guidance (the `prefer-throws` lint is design-only): use `throws` when failure is
exceptional for this function; use `Result` when success and failure are both
ordinary results that callers combine.

### Error sets

**E-2.** `throws A, B` is an **error set**: an anonymous set of the listed enum
types. Every listed type must be an enum error type (or a built-in error type
such as `JsonError`, `IOError` or `ParseError`). An error set is not a general
union type: it may appear only in a `throws` clause, a function type, and a
`catch` binding. It cannot be stored in a field, named, or used as a parameter
type. This confines union complexity to the one place it earns its keep:
propagating heterogeneous failures without a domain-enum ceremony.

```morrow
fn import(path: view Text, fs: Fs) -> Library throws IOError, JsonError, SchemaError {
    let text = fs.readText(path)?            // IOError
    let doc = Json.parse(text)?              // JsonError
    return Library.from(doc)?                // SchemaError
}
```

**E-3.** Every call to a throwing function must be handled. The callee's error
set must be a subset of the caller's declared `throws` set, or the call must be
inside a `catch`. Otherwise the checker reports `E022` and names the missing
error. There is no implicit wrapping and no `From`/`Into` adaptation in 0.3: a
wider caller declares the callee's errors in its own list.

```morrow
fn loadConfig(path: view Text) -> Config throws IOError, JsonError {
    let text = fs.readText(path)?            // IOError is declared
    return Json.decode<Config>(text)?        // JsonError is declared
}

fn loadOr(path: view Text) -> Config {
    return loadConfig(path) catch { Config.default() }
}
```

A function may declare a wider set than it actually raises; that is widening.
It may not declare a narrower set and let a new error escape. To convert a
specific error into an application error, construct the application enum
explicitly and `throw` it from a `catch` block; this is visible code, not an
implicit conversion.

### Representation

The reference interpreter represents a failure as a private propagation signal
that carries the error enum value. There is no unwinding: the signal is an
ordinary control-flow result, and `defer` blocks run on the way out. The tagged
union layout in this paragraph is the design target for a compiled backend, not
a claim about the interpreter.

`Result<T, E>` is a tagged union laid out as `max(size_of(T), size_of(E)) + tag`,
with the niche optimisation applied where sound (`Option<&T>` and
`Option<fn>` are pointer-sized; `Result<&T, ()>` is pointer-sized). Error paths
return through a hidden out-pointer when `T` is large, exactly like a
multiple-return ABI. A failing function that only raises an error executes the
same instructions as a function returning a struct.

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

- `expr?` unwraps a `Result<T, E>` and requires `E` in the current `throws`
  set. On `.Err(e)`, `e` itself becomes the raised failure; the `Result`
  wrapper is not raised. On a call to a throwing function, `?` is allowed but
  does nothing: the call already has type `T`, and a failure has already raised
  its signal. A `?` inside the expression of an enclosing `catch` is handled by
  that `catch`. An expression that can neither produce a `Result` nor fail is
  rejected. `?` evaluates exactly once, left-to-right like any postfix
  operator.
- `expr catch (e) { block }` handles a failure. `e` has the error-set type of a
  `Result`, or the set of errors the inner expression can raise; a single-type
  set binds that enum type directly. The binding is optional:
  `expr catch { fallback }`.
- `catch` handles **both** a raised failure and a `Result` value:

```morrow
let parsed = Int.parse(text) catch { 0 }        // Result value
let loaded = loadConfig(path) catch { defaults } // raised IOError, JsonError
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
- **E-6.** A throwing call in a function whose error set does not contain the
  callee's errors is `E022`, with the fix-it "add `throws E` to the signature,
  or handle it with `catch`". `?` does not hide this: the call is checked where
  it happens.
- **E-7. (Design-only.)** `?` on `Option` in a function returning `Option` would
  propagate `.None`. The reference checker rejects it (`T050`); use `??`,
  `match`, or `if let` today.
- **E-7a.** `defer` runs when its scope exits for any reason: normal completion,
  `return`, `break`/`continue` out of the scope, a `throw`, or a propagated
  failure. Deferred blocks run in reverse order and can read the scope's
  bindings. A failure does not skip cleanup.
- **E-7b.** `return`, `break` and `continue` are ordinary control flow; they do
  not create an error. `defer` still runs, and `ensures` runs after a normal or
  early `return` that produced a value.

### `main` and errors

```morrow
fn main() throws AppError {
    let cfg = readConfig("app.toml")?
    run(cfg)?
}
```

If `main` raises an error, the runtime prints the error chain and exits with
status 1. The output is deterministic and stable (no stack addresses), so it can
be asserted in tests. A `main` with no `throws` that fails to compile keeps the
beginner path simple.

### Function types carry error sets

**E-12a.** `fn(..) -> T throws E` is a complete function type: the error set is
part of it. A function value that can fail with fewer errors is usable where a
wider error set is expected (`E1 ⊆ E2`); parameters and result types are
invariant in 0.3. A closure has an empty error set. A function value with an
empty set fits any function type with the same parameters and result.

```morrow
fn run(f: fn() -> Unit throws AppError) {
    f() catch { print("handled") }
}

fn fail() throws AppError { throw AppError.Bad }

fn main() {
    let f: fn() -> Unit throws AppError = fail
    run(f)
    run(fail)
}
```

Generic combinators over an error set (`fn retry<T, E>(..., f: fn() -> T throws E)`)
build on implemented generic functions and generic methods; type parameters
work with Result and error types, while trait bounds and generic function values
remain design-only. Generic function values report `T092`. The type model
already carries the error set, and there is no "unknown exception" type and no
erased error channel.

## 4.4 The `Error` trait

Design-only in 0.3: the reference interpreter has no trait objects for errors
and no `Error` conformance. The shape below is the target.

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
  because `E` is a type, not a hidden VM mechanism, and generic functions with
  type parameters are implemented.

### Context and traces

**E-12.** `?` records nothing. There is no automatic stack trace on the error
path, because that cost and that information should not be a surprise.

Two tools add context when you ask (both design-only in 0.3):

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
  control flow, and the type system refuses to make them look like it. The
  `Recover` capability and panic recovery are design-only in 0.3.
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
  one as `runtime` or `assumed`. It is design-only in 0.3; the interpreter
  checks contracts at run time. There is no SMT solver in v1; see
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
- **Implemented.** A throwing call has the function's ordinary result type. Its
  error set must be in the caller's `throws` set or inside a `catch` (`E022`).
  `catch` handles a raised error **and** a `Result` value. `?` unwraps a
  `Result` and passes a throwing call's value through.
- **Implemented.** Function types carry error sets, and a narrower set fits a
  wider function type. Function values and parameters (`let f = parsePort`) keep
  the set.
- **Implemented.** `requires` and `ensures` are checked at run time in the
  interpreter. `assert` panics with a message. Integer overflow and division by
  zero panic. `defer` runs on failure and on early return.
- **Partial.** Error sets (`throws A, B`) are parsed and checked as a set of
  enum types; the runtime carries one error value. Matching a multi-error `catch`
  binding with typed variant patterns is not implemented; print it or pass it on.
- **Design-only.** The `Error` trait, `context`, `From`/`Into` adaptation, error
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
| Cost on the error path | Unwind, table lookup | Unwind | Return | Propagation, no unwind |
| Works through generic code | Yes (erased) | Awkward | Yes, but viral | Yes, with declared sets |
| Works with destructors | Yes, with caveats | Yes | Yes | Yes (`defer`) |
| Error sets compose | N/A | With `throws` lists | With enum ceremony | Yes, declared sets |
| Can be forgotten | Yes | No | No | No |
| Encourages deep call stacks of handlers | Yes | Yes | No | No |

Morrow takes the checked, typed, zero-cost propagation part of exceptions and
rejects the unwinding part. The syntax is exception-shaped because that is what
people already know, and because `?` composes beautifully. A failure is an
ordinary propagation path: the reference interpreter uses a private signal, and
the design target has no unwind tables. `Result` remains available when failure
must be a value.

## 4.9 Error-message obligations

**E-18.** A diagnostic about an error set MUST name the error that is missing
from the caller's set, show both sets, and offer the two fixes: add `throws E`
or use `catch`. A diagnostic about a missing `?` on a `Result` MUST show the
`.Ok`/`.Err` match that the compiler would generate.
The implementation notes are in
[09 §9.9](09-compiler.md#99-diagnostics) and the rendered examples are in
[15 §15.4](15-tooling.md#154-what-a-good-error-looks-like).

## 4.10 Leniency and fault isolation

Leniency profiles are defined in [02 §2.10](02-types.md#210-leniency-profiles-and-conversions).
Error handling is controlled by the independent `recoverable_errors` rule
(`"explicit"`, the default, or `"isolated"`), which is enabled by the
`fault-tolerant` profile and can be enabled at any profile with
`@recoverable_errors("isolated")` or `recoverable_errors = "isolated"`.

When the effective policy is `isolated`, the predeclared builtin
`isolate(|| expr)` is available. Its closure takes no parameters and must have
a non-empty declared error set; otherwise checking reports `T030`. The result
type is `Result<T, ErrorSet>`, where `T` is the closure's result type and
`ErrorSet` is the set of declared error types its body can raise. Outside an
isolation boundary, `throws` and `?` error-set checking is unchanged (`E022`).
Calling `isolate` under the explicit policy is `E023`.

- **E-19.** `isolate` catches only recoverable, declared error signals raised
  inside its closure and returns them as `.Err(error)`. It never converts a
  failed operation into `.Ok` and never invents a fallback value.
- **E-20.** `isolate` does not catch panics, failed `assert`/contracts, checked
  integer overflow or division by zero, bounds failures, capacity/step limits,
  cancellation or process signals. Unrecoverable failures propagate and keep
  their existing behavior.
- **E-21.** The returned `Result` is an ordinary value: callers handle it with
  `match`, `isOk`/`isErr` or `unwrapOr`, or use loops for retries and `catch`
  for non-isolated fallbacks. Isolation does not suspend, restart or skip
  unrelated code automatically.
- **E-22.** Leniency never relaxes error-set checking of `throws` outside an
  isolation boundary, never weakens `catch`'s rule that it does not catch
  panics, and never changes the error value representation. The guide with
  examples is [`docs/leniency.md`](../docs/leniency.md); [27](27-leniency.md)
  covers the whole feature in depth.
