# 13 — Security model

Status: **normative** for the capability rules and profiles; **roadmap** for
signing infrastructure.

## 13.1 Threat model

What Morrow is designed to stop:

| Threat | Defence | Chapter |
|---|---|---|
| Memory corruption from parsing untrusted input | safe code; `unsafe` audited | [03](03-memory.md) |
| Data races in concurrent servers | uniqueness + `Shareable` | [06](06-concurrency.md) |
| A library reading files it has no business reading | capability parameters | [07](07-effects.md) |
| A plugin escaping its sandbox | plugin ABI + capability set + OS sandbox | [11](11-ffi.md), [26](26-ecosystem.md) |
| A dependency exfiltrating data | no ambient network; `deny` policy; audit | §13.4 |
| A compromised registry account rewriting a version | immutable versions + transparency log | §13.5 |
| A build that differs from the reviewed source | reproducible builds | [12 §12.6](12-modules.md#126-reproducible-builds) |
| Secrets in logs and error messages | `Redacted<T>` and lints | §13.7 |
| A script doing damage by accident | secure defaults, `profile plugin` | §13.3 |

What it does **not** stop, and never claims to:

- A dependency that was given `Net` and legitimately uses it to exfiltrate.
  Authority is bounded, not trustworthy.
- Side channels (timing, cache, power).
- A malicious compiler or a compromised toolchain.
- A bug in safe code that produces a wrong answer (correctness is not security).
- TOCTOU races in the operating system's filesystem.
- Physical access, `kill -9`, or memory inspection by another process.

## 13.2 Layers

Security is layered so that no single failure is fatal:

```text
1. Memory safety + type safety        — compiler, always on
2. No ambient authority               — capability parameters
3. Build-time policy                  — deny lists, native dependency audit
4. Runtime policy                     — capability scopes, resource limits
5. OS sandbox                         — seccomp/landlock, App Sandbox, WASI, job objects
6. Supply chain                       — lockfile, hashes, signatures, transparency log
7. Reproducibility                    — proves the binary matches the source
```

Layers 1–3 are language features; 4–7 are tooling and platform integration. A
language-only security story is incomplete, which is why the specification
includes all seven.

## 13.3 Profiles as security postures

| Profile | Intended trust | Default capabilities | Notes |
|---|---|---|---|
| `app` | the user's own program | stdout, stderr, stdin, args, clock, rng, fs (cwd) | convenient |
| `system` | infrastructure | none | every capability is explicit |
| `plugin` | untrusted third-party code | whatever the host grants | no `unsafe` if the host refuses it; resource limits |
| `script` | semi-trusted automation | same as `app` | JIT, `Any`, fast startup |
| `wasm` | untrusted web content | none; host imports only | memory isolated by the engine |
| `embedded` | physically exposed devices | clock, rng | no network by default |
| `realtime` | safety-critical loops | none | no allocation, no panic |

`profile plugin` is the important one: it is the posture for code you did not
write. Its defaults are: no filesystem, no network, no threads, no `unsafe`, a
heap limit, a fuel limit per call, and a wall-clock deadline. A host must
explicitly grant more.

## 13.4 Supply chain

- **Lockfile with content hashes** for every package (§12.3).
- **Immutable registry versions** and a transparency log for publishing.
- **Capability manifests** per package, aggregated by `morrow audit --caps`.
- **`unsafe` inventory** per package, with the safety comment, the enclosing
  function, and whether it is reachable from the package's public API. A
  dependency with 4,000 `unsafe` blocks in its parser is visible before it is
  used.
- **Native dependency report**: every C/C++ library, its version, its source
  (vendored or system), and its build flags. No silent `pkg-config` magic.
- **Yank policy**: a yanked version is reported by `morrow audit` with the
  reason, and CI can fail on it.
- **Two-person review** is a registry policy, not a language feature; the
  transparency log makes it auditable.

The honest statement: supply-chain security cannot be solved by a language. Morrow
makes the attack surface *visible* and *bounded*, which is the most a language can
do.

## 13.5 Sandboxing

Capabilities decide what the program *may* do; the OS sandbox decides what it
*can* do. The runtime translates one into the other at startup:

| Platform | Mechanism |
|---|---|
| Linux | `landlock` for filesystem, seccomp-bpf for syscalls, namespaces for network |
| macOS | App Sandbox entitlements derived from the capability set |
| Windows | Job objects, restricted tokens, AppContainer |
| Wasm | the engine's import list; no ambient access exists |
| Embedded | no OS; capabilities are the only gate |

```bash
morrow run --sandbox src/main.morrow
morrow run --sandbox=strict --profile plugin plugin.morrowc
```

**S-1.** If the platform cannot enforce a requested restriction, the runtime
refuses to start rather than silently running unsandboxed. `--sandbox=warn`
downgrades this to a warning, and prints it to stderr.

**S-2.** A capability that was granted but not declared in `morrow.toml` is a
compile error at the `main` boundary (the runtime checks the manifest before
user code runs).

## 13.6 Unsafe code as a security boundary

- `unsafe` is an effect and a capability. `profile plugin` and `profile realtime`
  forbid it; a package with `unsafe` cannot be loaded by a host that requires
  `require_no_unsafe`.
- Every `unsafe` block requires a `// SAFETY:` comment, and the audit prints it.
- The aliasing verifier (`--verify=aliasing`) and the FFI test suite are the
  dynamic defences; fuzzing at the boundary is the default CI for any package
  that declares `native = [...]`.
- A safe wrapper is a **trusted API**: it is the unit a security review reads.
  `morrow audit --trust` lists every one, with its module path and its callers.

## 13.7 Secrets and side effects

```morrow
type Config = {
    @secret
    apiKey: Text,
    endpoint: Url,
}
```

- `@secret` fields are printed as `[redacted]` by `Debug`, `Display`, `Json`
  and the logger. There is no way to accidentally log one through the standard
  formatting machinery.
- Errors are values and may be logged; `Error.message()` is checked by the
  `no-secret-in-error` lint for direct interpolation of `@secret` fields.
- Constant-time comparison lives in `std.crypto` (`Secret.eq`), not in user code.
  Comparing secrets with `==` on `Text` triggers `secret-compare` when the value
  is derived from a `@secret` field.

## 13.8 Cryptography

`std.crypto` contains a deliberately small, boring set:

| Module | Contents | Rule |
|---|---|---|
| `crypto.hash` | SHA-256, SHA-512, SHA-3, BLAKE3 | streaming API |
| `crypto.mac` | HMAC-SHA-256, BLAKE3 keyed | |
| `crypto.aead` | ChaCha20-Poly1305, AES-256-GCM | misuse-resistant API: one-shot `seal`/`open` |
| `crypto.kdf` | Argon2id, HKDF | parameters are a type, not raw ints |
| `crypto.random` | `Rng` (OS CSPRNG) | never a user-space PRNG for keys |
| `crypto.sign` | Ed25519 | |
| `crypto.pq` | ML-KEM, ML-DSA (roadmap) | flagged experimental until standardised |

**S-3.** There is no `crypto.rsa`, no `crypto.des`, no `crypto.md5`, and no way to
disable a security check. Deprecated algorithms are removed in the same release
in which the replacement lands; they are never kept "for compatibility".
**S-4.** No user-implemented constant-time primitives in safe code: there is no
guarantee the compiler will not optimise a branch. `Secret` provides the
constant-time operations, implemented in `unsafe` and audited.

## 13.9 Resource limits

A host or a `scope` can bound a computation:

```morrow
let result = Recover.run(|| {
    withLimits(Limits {
        heap: Memory.mebibytes(64),
        stack: Memory.kibibytes(256),
        fuel: 10_000_000,
        wall: Duration.seconds(2),
    }, || {
        plugin.process(input)
    })
})?
```

- Limits are checked at allocation, at suspension points, and at loop backedges
  (fuel).
- Exceeding a limit is a `LimitExceeded` error, not a panic, so the host can
  report it.
- `profile plugin` has limits on by default.

## 13.10 Security review checklist

For a package that will run with real authority:

1. `morrow audit --caps` — what can it do?
2. `morrow audit --unsafe` — where does it leave safe code, and why?
3. `morrow audit --native` — what C is in the binary?
4. `morrow audit --trust` — which safe wrappers are promises?
5. `morrow verify` — which contracts are assumed?
6. `morrow build --reproducible` twice — do the hashes match?
7. Read the `SAFETY:` comments for every block reachable from the public API.

Steps 1–6 are one command: `morrow audit --full`. Step 7 is the part no tool can
do, and the specification does not pretend otherwise.


## 13.11 Package and plugin trust today

The v0.4 ecosystem distinguishes three levels:

| Level | Check | What it proves |
|---|---|---|
| Integrity | SHA-256 per entry, manifest, index and whole package | bytes were not corrupted or edited accidentally |
| Local policy | explicit plugin API and permission checks; immutable local registry versions | the CLI refuses known-unsafe requests |
| Origin | **not implemented** | nothing; a hash is not a signature |

- **PS-1.** A package hash MUST NOT be presented as proof of authorship.
- **PS-2.** `morrow plugin install` MUST NOT execute plugin code. It only
  validates the manifest and copies files.
- **PS-3.** Plugin permission grants are explicit CLI checks, not an OS sandbox.
  A plugin runs with the user's authority. Untrusted native code needs an
  external sandbox.
- **PS-4.** Package-provided build scripts are not executed by the current
  package builder. Generators remain design-only and require sandboxing before
  they are enabled.
- **PS-5.** A future signature format MUST sign the package hash and keep signer
  metadata outside the hashed payload, so verification does not invalidate
  entry hashes.
