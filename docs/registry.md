# Package registry

Morrow uses one registry API for the CLI and the website. The reference
registry is part of this repository:

- `morrow-registry` (Rust crate): storage, accounts, tokens, organizations,
  publishing, search, ownership, reports, downloads and the HTTP API.
- `morrow registry serve`: runs the API and, when given a directory or when
  `website/index.html` exists in the current directory, the Morrow website on
  the same address.

The registry is self-hosted software. A hosted copy of the website and the same
`/api/v1` API runs on FreeBuff Sites at <https://morrow-mp0kh0.freebuff.site>
(preview: <https://morrow-mp0kh0-preview.freebuff.site>). The hosted API is a
JavaScript Worker in `hosting/` backed by D1 (metadata) and R2 (archives); the
Rust `morrow-registry` crate described here is the reference implementation and
the server behind `morrow registry serve`. See [website.md](website.md) for
the deployment and local Worker tests.

## Run a registry

```bash
morrow registry serve --root .morrow-registry --bind 127.0.0.1:8787 --website website
```

| Option | Default | Meaning |
|---|---|---|
| `--root DIR` | `.morrow-registry` | Storage directory for accounts, metadata and package archives |
| `--bind ADDR` | `127.0.0.1:8787` | Listen address |
| `--website DIR` | `website` if it exists | Static website directory served at `/` |

The server is a single-process threaded HTTP/1.1 server with no external
services. For public use, put it behind a TLS reverse proxy; the CLI and
website both support `https://` registry URLs.

Storage layout under `--root`:

- `accounts.json`, `organizations.json`, `reports.json`, `packages.json`
- `packages/<name>/<version>.mpk` and metadata/signature sidecar files

State is protected by a mutex and written after each change. This design is
suitable for a small team registry or a self-hosted instance. It is not a
horizontally scalable database; see [Limitations](#limitations).

## Configure the CLI

Registry selection order: `--registry URL|DIR`, then `MORROW_REGISTRY`
(a directory or an `http(s)` URL), then the saved default registry in
`<morrow home>/config.toml`.

```toml
default_registry = "http://127.0.0.1:8787"

[registries."http://127.0.0.1:8787"]
token = "morrow_..."
username = "alice"
```

Token order: `--token`, then `MORROW_TOKEN`, then the saved login. Passwords
are sent only in login and token-creation requests; the registry stores
PBKDF2-HMAC-SHA256 password hashes and SHA-256 hashes of tokens, never plain
passwords or tokens.

```bash
morrow pkg register --username alice --password '...' --registry http://127.0.0.1:8787
morrow pkg login --username alice --password '...' --registry http://127.0.0.1:8787
morrow pkg login --token morrow_... --registry http://127.0.0.1:8787
morrow pkg whoami [--json]
morrow pkg logout
morrow pkg token create --username alice --password '...' --label ci --registry http://127.0.0.1:8787
morrow pkg token revoke TOKEN_ID
```

`register` creates the account, returns a token and saves it. `login` with a
password creates a new token and saves it. `token create` returns the token
value once. `logout` removes the saved token for the default registry.

## HTTP API

All routes are under `/api/v1`. Requests and responses are JSON except package
uploads and downloads, which are raw `.mpk` bytes. Errors use:

```json
{ "error": { "code": "not_found", "message": "package `x` does not exist" } }
```

Authenticated routes need `Authorization: Bearer <token>`. Public package
downloads never need authentication. Private packages need a token with
access.

### Health and accounts

| Method and path | Auth | Body / result |
|---|---|---|
| `GET /api/v1/health` | no | `{"status":"ok","api":"morrow-registry-v1","package_format":"1.0"}` |
| `POST /api/v1/accounts` | no | `{username, password, email?}` → `{token, token_id, user}` |
| `POST /api/v1/login` | no | `{username, password}` → `{token, token_id, user}` |
| `POST /api/v1/tokens` | no | `{username, password, label?}` → `{token, token_id, user}` |
| `DELETE /api/v1/tokens/{id}` | bearer | `{"revoked": id}` |
| `GET /api/v1/me` | bearer | `{user, packages, reports, tokens}` |
| `PATCH /api/v1/me` | bearer | `{display_name?, bio?}` → updated user |
| `GET /api/v1/users/{username}` | optional | Profile with `packages` and `organization_details` |

`GET /api/v1/me` returns package summaries the caller can manage, open reports
for those packages, and token metadata (`id`, `label`, `created_at`) without
secrets or hashes.

### Organizations

| Method and path | Auth | Body / result |
|---|---|---|
| `POST /api/v1/orgs` | bearer | `{name, display_name?}` → organization |
| `GET /api/v1/orgs/{name}` | no | `{organization, packages}` |
| `POST /api/v1/orgs/{name}/members` | bearer (creator) | `{action: "add"\|"remove", user}` → organization |

### Packages

| Method and path | Auth | Body / result |
|---|---|---|
| `GET /api/v1/packages` | optional | Query: `q`, `kind`, `category`, `keyword`, `owner`, `limit`; result `{packages, total}` |
| `POST /api/v1/packages` | bearer | Raw `.mpk` body, optional `X-Morrow-Public-Key` and `X-Morrow-Signature` headers → `{name, version, sha256, size, published, signed}` |
| `GET /api/v1/packages/{name}` | optional | Package detail: summary, versions, dependencies, docs, README, header, entries, `toolchain` for toolchain packages |
| `GET /api/v1/packages/{name}/{version}` | optional | Version metadata |
| `GET /api/v1/packages/{name}/download` | optional | Latest non-yanked version archive |
| `GET /api/v1/packages/{name}/{version}/download` | optional | One archive; headers `X-Checksum-Sha256`, and `X-Morrow-Public-Key` / `X-Morrow-Signature` when signed |
| `POST /api/v1/packages/{name}/{version}/yank` | bearer (owner) | `{reason}` → version record |
| `POST /api/v1/packages/{name}/owners` | bearer (owner) | `{action: "add"\|"remove", user}` → `{name, owners}` |

The archive SHA-256 stored by the registry is the SHA-256 of the complete
`.mpk` file. Publishing re-verifies the package's internal hash, version,
manifest metadata and optional signature before accepting it. A version is
immutable after publishing.

Example with `curl`:

```bash
curl -s http://127.0.0.1:8787/api/v1/health
curl -s http://127.0.0.1:8787/api/v1/packages?q=math
curl -s -X POST http://127.0.0.1:8787/api/v1/packages \
  -H "Authorization: Bearer $MORROW_TOKEN" \
  -H "Content-Type: application/octet-stream" \
  --data-binary @geometry-1.0.0.mpk
```

### Reports

| Method and path | Auth | Body / result |
|---|---|---|
| `POST /api/v1/reports` | optional | `{package, version?, message}` (message at least 5 characters) → report |
| `GET /api/v1/reports` | bearer | `{reports}` for packages the caller manages |
| `POST /api/v1/reports/{id}/resolve` | bearer (owner) | Resolves a report |

Reports are stored for package owners. There is no vulnerability database and
no automatic advisory feed.

### CORS and static website

API responses include CORS headers and answer `OPTIONS` preflight requests so a
website on another origin can use a registry. Non-API paths serve the
`--website` directory. Requests for paths without a file extension fall back to
`index.html` so client-side routes work. Path traversal (`..`, backslashes,
NUL) is rejected, and served files must resolve inside the website directory.

## Security model

- Passwords: PBKDF2-HMAC-SHA256 with a per-account random salt.
- Tokens: random values, stored as SHA-256 hashes; revocation is immediate.
- Integrity: SHA-256 of the archive and internal package hashes; both are
  checked on publish, download and install.
- Signatures: optional Ed25519 detached signatures over `format`, `name`,
  `version` and archive `sha256`. Verification is strict.
- Safe extraction: absolute paths, parent components and escaping paths are
  rejected. Publishing never executes anything from the archive.
- Ownership: only owners (or organization members when an organization is an
  owner) can yank versions or edit owners.
- Private packages: listed, read and downloaded only for owners and
  organization members.

## Limitations

- For the self-hosted server, storage is a file-backed state file guarded by
  one process-wide mutex. Run one server process per root directory.
- There is no built-in TLS termination, CDN, object storage or database.
- There is no package transfer endpoint for transferring ownership of an
  unpublished package, no automated malware scanning and no email delivery.
- Package download counts are totals; there is no per-day analytics history.
- The hosted instance stores metadata in D1 and archives in R2 on the FreeBuff
  Sites free tier. It has the same API and security checks as `morrow registry
  serve`, and shares its limits: no email delivery, malware scanning, per-day
  analytics or vulnerability database. There is no paid managed registry
  service with custom domains or an SLA.
