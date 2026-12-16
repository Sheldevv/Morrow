/* Registry logic backed by D1 (metadata) and R2 (`.mpk` archives).
   Follows the same API rules and data shapes as crates/morrow-registry. */

import {
  constantTimeEqual,
  hashPassword,
  randomHex,
  sha256Hex,
  utf8,
  verifyEd25519,
} from './crypto.js';
import {
  readPackage,
  readTextEntry,
  validatePackage,
  validatePackageName,
} from './mpk.js';
import { compareVersions, parseVersion, safeVersion } from './semver.js';
import { parseToml } from './toml.js';

export const API_VERSION = 'morrow-registry-v1';
export const PACKAGE_FORMAT = '1.0';

const MAX_ARCHIVE = 256 * 1024 * 1024;
const SIGNATURE_FORMAT = 'morrow-signature-v1';
const RESERVED_USERNAMES = new Set(['api', 'admin', 'packages', 'users', 'orgs', 'me', 'health']);

export class RegistryError extends Error {
  constructor(status, code, message) {
    super(message);
    this.name = 'RegistryError';
    this.status = status;
    this.code = code;
  }
}

const badRequest = (message) => new RegistryError(400, 'invalid', message);
const unauthorized = (message) => new RegistryError(401, 'unauthorized', message);
const forbidden = (message) => new RegistryError(403, 'forbidden', message);
const notFound = (message) => new RegistryError(404, 'not_found', message);
const conflict = (message) => new RegistryError(409, 'conflict', message);
const ioError = (message) => new RegistryError(500, 'io', message);

const nowSeconds = () => Math.floor(Date.now() / 1000);

const SCHEMA = `
CREATE TABLE IF NOT EXISTS accounts (username TEXT PRIMARY KEY, email TEXT, display_name TEXT, bio TEXT, created_at INTEGER NOT NULL, salt TEXT NOT NULL, password_hash TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS tokens (id TEXT PRIMARY KEY, username TEXT NOT NULL, label TEXT NOT NULL, hash TEXT NOT NULL UNIQUE, created_at INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS idx_tokens_username ON tokens (username);
CREATE INDEX IF NOT EXISTS idx_tokens_hash ON tokens (hash);
CREATE TABLE IF NOT EXISTS organizations (name TEXT PRIMARY KEY, display_name TEXT, created_by TEXT NOT NULL, created_at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS org_members (org TEXT NOT NULL, username TEXT NOT NULL, created_at INTEGER NOT NULL, PRIMARY KEY (org, username));
CREATE INDEX IF NOT EXISTS idx_org_members_username ON org_members (username);
CREATE TABLE IF NOT EXISTS packages (name TEXT PRIMARY KEY, description TEXT, kind TEXT NOT NULL, license TEXT, authors TEXT NOT NULL, keywords TEXT NOT NULL, categories TEXT NOT NULL, homepage TEXT, repository TEXT, documentation TEXT, private INTEGER NOT NULL DEFAULT 0, created_at INTEGER NOT NULL, owners TEXT NOT NULL, downloads INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS versions (package TEXT NOT NULL, version TEXT NOT NULL, sha256 TEXT NOT NULL, size INTEGER NOT NULL, yanked INTEGER NOT NULL DEFAULT 0, yank_reason TEXT, published_by TEXT NOT NULL, published_at INTEGER NOT NULL, dependencies TEXT NOT NULL, signature TEXT, PRIMARY KEY (package, version));
CREATE TABLE IF NOT EXISTS reports (id TEXT PRIMARY KEY, package TEXT NOT NULL, version TEXT, message TEXT NOT NULL, reporter TEXT, created_at INTEGER NOT NULL, resolved INTEGER NOT NULL DEFAULT 0);
`;

const schemaReady = new WeakMap();

export async function ensureSchema(env) {
  const db = env.DB;
  if (!db) throw ioError('the DB binding is not configured');
  let ready = schemaReady.get(db);
  if (!ready) {
    ready = Promise.resolve()
      .then(() => db.exec(SCHEMA))
      .catch((error) => {
        schemaReady.delete(db);
        throw error;
      });
    schemaReady.set(db, ready);
  }
  await ready;
}

async function all(env, sql, ...params) {
  const result = await env.DB.prepare(sql).bind(...params).all();
  return result.results || [];
}

async function first(env, sql, ...params) {
  return await env.DB.prepare(sql).bind(...params).first();
}

async function run(env, sql, ...params) {
  return await env.DB.prepare(sql).bind(...params).run();
}

function parseJson(value, fallback) {
  if (value === null || value === undefined) return fallback;
  try {
    return JSON.parse(value);
  } catch {
    return fallback;
  }
}

function parseJsonArray(value) {
  const parsed = parseJson(value, []);
  return Array.isArray(parsed) ? parsed : [];
}

export function validateUsername(name) {
  if (typeof name !== 'string') throw badRequest('username must be a string');
  if (name.length < 2 || name.length > 39) throw badRequest('username must be 2 to 39 characters');
  if (!/^[a-z0-9]/.test(name)) throw badRequest('username must start with a lowercase letter or digit');
  if (!/^[a-z0-9_-]+$/.test(name)) {
    throw badRequest('username may contain only lowercase letters, digits, `-` and `_`');
  }
  if (RESERVED_USERNAMES.has(name)) throw badRequest(`username \`${name}\` is reserved`);
}

async function tokenHash(token) {
  return sha256Hex(utf8(token));
}

export async function viewerName(env, token) {
  if (!token) return null;
  const row = await first(env, 'SELECT username FROM tokens WHERE hash = ?', await tokenHash(token));
  return row ? row.username : null;
}

export async function requireUser(env, token) {
  if (!token) throw unauthorized('a Bearer API token is required');
  const username = await viewerName(env, token);
  if (!username) throw unauthorized('a valid API token is required; run `morrow login --token ...`');
  return username;
}

async function loadUser(env, username) {
  if (typeof username !== 'string') return null;
  return await first(env, 'SELECT * FROM accounts WHERE username = ?', username);
}

async function membershipOrgs(env, username) {
  const rows = await all(env, 'SELECT org FROM org_members WHERE username = ? ORDER BY rowid', username);
  return rows.map((row) => row.org);
}

async function userView(env, account, own) {
  const view = { username: account.username };
  if (own && account.email !== null && account.email !== undefined) view.email = account.email;
  if (account.display_name !== null && account.display_name !== undefined) view.display_name = account.display_name;
  if (account.bio !== null && account.bio !== undefined) view.bio = account.bio;
  view.created_at = account.created_at;
  view.organizations = await membershipOrgs(env, account.username);
  return view;
}

async function issueToken(env, account, label) {
  const token = `morrow_${randomHex(24)}`;
  const tokenId = randomHex(6);
  const createdAt = nowSeconds();
  await run(
    env,
    'INSERT INTO tokens (id, username, label, hash, created_at) VALUES (?, ?, ?, ?, ?)',
    tokenId,
    account.username,
    label,
    await tokenHash(token),
    createdAt,
  );
  return { token, token_id: tokenId, user: await userView(env, account, true) };
}

export async function registerAccount(env, username, password, email) {
  validateUsername(username);
  if (typeof password !== 'string' || password.length < 8) {
    throw badRequest('password must be at least 8 characters');
  }
  const taken = await first(env, 'SELECT username FROM accounts WHERE username = ?', username)
    || await first(env, 'SELECT name FROM organizations WHERE name = ?', username);
  if (taken) throw conflict(`account \`${username}\` already exists`);
  const salt = randomHex(16);
  const passwordHash = await hashPassword(password, salt);
  const token = `morrow_${randomHex(24)}`;
  const tokenId = randomHex(6);
  const createdAt = nowSeconds();
  const storedTokenHash = await tokenHash(token);
  const storedEmail = email === undefined || email === null ? null : email;
  try {
    await env.DB.batch([
      env.DB.prepare(
        'INSERT INTO accounts (username, email, display_name, bio, created_at, salt, password_hash) VALUES (?, ?, NULL, NULL, ?, ?, ?)',
      ).bind(username, storedEmail, createdAt, salt, passwordHash),
      env.DB.prepare(
        'INSERT INTO tokens (id, username, label, hash, created_at) VALUES (?, ?, ?, ?, ?)',
      ).bind(tokenId, username, 'initial', storedTokenHash, createdAt),
    ]);
  } catch (error) {
    if (/UNIQUE|already exists|PRIMARY KEY/i.test(String(error?.message))) {
      throw conflict(`account \`${username}\` already exists`);
    }
    throw error;
  }
  const account = await loadUser(env, username);
  return { token, token_id: tokenId, user: await userView(env, account, true) };
}

export async function login(env, username, password) {
  const account = typeof username === 'string' ? await loadUser(env, username) : null;
  if (!account || typeof password !== 'string') throw unauthorized('wrong username or password');
  const actual = await hashPassword(password, account.salt);
  if (!constantTimeEqual(account.password_hash, actual)) throw unauthorized('wrong username or password');
  return await issueToken(env, account, 'login');
}

export async function createTokenFor(env, username, password, label) {
  const response = await login(env, username, password);
  const text = typeof label === 'string' ? label.trim() : '';
  await run(env, 'UPDATE tokens SET label = ? WHERE id = ?', text === '' ? 'token' : text, response.token_id);
  return response;
}

export async function revokeToken(env, token, id) {
  const actor = await requireUser(env, token);
  const row = await first(env, 'SELECT id FROM tokens WHERE id = ? AND username = ?', id, actor);
  if (!row) throw notFound(`token \`${id}\` does not exist`);
  await run(env, 'DELETE FROM tokens WHERE id = ? AND username = ?', id, actor);
  return { revoked: id };
}

async function ownerIdentities(env, username) {
  const orgs = await membershipOrgs(env, username);
  return new Set([username, ...orgs]);
}

function ownsPackage(identities, pkg) {
  if (!identities) return false;
  return parseJsonArray(pkg.owners).some((owner) => identities.has(owner));
}

function isVisible(pkg, identities) {
  if (!pkg.private) return true;
  return ownsPackage(identities, pkg);
}

function versionFromRow(row) {
  const record = {
    version: row.version,
    sha256: row.sha256,
    size: row.size,
    yanked: Boolean(row.yanked),
  };
  if (row.yank_reason !== null && row.yank_reason !== undefined) record.yank_reason = row.yank_reason;
  record.published_by = row.published_by;
  record.published_at = row.published_at;
  const dependencies = parseJson(row.dependencies, {});
  if (dependencies && Object.keys(dependencies).length > 0) record.dependencies = dependencies;
  if (row.signature !== null && row.signature !== undefined && row.signature !== '') {
    record.signature = parseJson(row.signature, null);
  }
  return record;
}

function latestVersionRecord(versions) {
  const sorted = [...versions].sort((left, right) => compareVersions(safeVersion(right.version), safeVersion(left.version)));
  return sorted.find((record) => !record.yanked) || sorted[0] || null;
}

function summaryOf(pkg, versions) {
  const latest = latestVersionRecord(versions);
  return {
    name: pkg.name,
    description: pkg.description ?? null,
    kind: pkg.kind,
    license: pkg.license ?? null,
    categories: parseJsonArray(pkg.categories),
    keywords: parseJsonArray(pkg.keywords),
    owners: parseJsonArray(pkg.owners),
    private: Boolean(pkg.private),
    downloads: pkg.downloads || 0,
    latest_version: latest ? latest.version : null,
    latest_version_time: latest ? latest.published_at : null,
    versions: versions.length,
    signed: latest ? Boolean(latest.signature) : false,
  };
}

async function loadAllVersions(env) {
  const rows = await all(env, 'SELECT * FROM versions');
  const map = new Map();
  for (const row of rows) {
    const list = map.get(row.package);
    if (list) list.push(versionFromRow(row));
    else map.set(row.package, [versionFromRow(row)]);
  }
  return map;
}

async function loadPackageVersions(env, name) {
  const rows = await all(env, 'SELECT * FROM versions WHERE package = ?', name);
  return rows.map(versionFromRow);
}

export function reportView(row) {
  const report = { id: row.id, package: row.package };
  if (row.version !== null && row.version !== undefined) report.version = row.version;
  report.message = row.message;
  if (row.reporter !== null && row.reporter !== undefined) report.reporter = row.reporter;
  report.created_at = row.created_at;
  report.resolved = Boolean(row.resolved);
  return report;
}

export async function getMe(env, token) {
  if (!token) throw unauthorized('a Bearer API token is required');
  const username = await viewerName(env, token);
  if (!username) throw unauthorized('invalid API token');
  const account = await loadUser(env, username);
  if (!account) throw unauthorized('invalid API token');
  const user = await userView(env, account, true);
  const identities = await ownerIdentities(env, username);
  const versionsMap = await loadAllVersions(env);
  const packageRows = await all(env, 'SELECT * FROM packages ORDER BY name');
  const packages = packageRows
    .filter((pkg) => ownsPackage(identities, pkg))
    .map((pkg) => summaryOf(pkg, versionsMap.get(pkg.name) || []));
  const byName = new Map(packageRows.map((pkg) => [pkg.name, pkg]));
  const reports = (await all(env, 'SELECT * FROM reports ORDER BY created_at DESC'))
    .filter((report) => {
      const pkg = byName.get(report.package);
      return pkg ? ownsPackage(identities, pkg) : false;
    })
    .map(reportView);
  const tokens = await all(
    env,
    'SELECT id, label, created_at FROM tokens WHERE username = ? ORDER BY rowid',
    username,
  );
  return { user, packages, reports, tokens };
}

export async function updateProfile(env, token, displayName, bio) {
  const actor = await requireUser(env, token);
  const account = await loadUser(env, actor);
  if (!account) throw unauthorized('invalid API token');
  let nextDisplay = account.display_name;
  let nextBio = account.bio;
  if (displayName !== undefined) {
    const trimmed = displayName.trim();
    nextDisplay = trimmed === '' ? null : trimmed;
  }
  if (bio !== undefined) {
    const trimmed = bio.trim();
    nextBio = trimmed === '' ? null : trimmed;
  }
  await run(env, 'UPDATE accounts SET display_name = ?, bio = ? WHERE username = ?', nextDisplay, nextBio, actor);
  const updated = await loadUser(env, actor);
  return await userView(env, updated, true);
}

async function organizationView(env, row) {
  const view = { name: row.name };
  if (row.display_name !== null && row.display_name !== undefined) view.display_name = row.display_name;
  view.created_by = row.created_by;
  view.created_at = row.created_at;
  const members = await all(env, 'SELECT username FROM org_members WHERE org = ? ORDER BY rowid', row.name);
  view.members = members.map((member) => member.username);
  return view;
}

async function organizationsForUser(env, username) {
  const rows = await all(
    env,
    'SELECT o.* FROM organizations o JOIN org_members m ON m.org = o.name WHERE m.username = ? ORDER BY m.rowid',
    username,
  );
  const views = [];
  for (const row of rows) views.push(await organizationView(env, row));
  return views;
}

export async function userProfile(env, viewerToken, username) {
  const account = typeof username === 'string' ? await loadUser(env, username) : null;
  if (!account) throw notFound(`user \`${username}\` does not exist`);
  const viewer = await viewerName(env, viewerToken);
  const own = viewer === username;
  const identities = viewer ? await ownerIdentities(env, viewer) : null;
  const view = await userView(env, account, own);
  const versionsMap = await loadAllVersions(env);
  const packageRows = await all(env, 'SELECT * FROM packages ORDER BY name');
  view.packages = packageRows
    .filter((pkg) => parseJsonArray(pkg.owners).includes(username))
    .filter((pkg) => isVisible(pkg, identities))
    .map((pkg) => summaryOf(pkg, versionsMap.get(pkg.name) || []));
  view.organization_details = await organizationsForUser(env, username);
  return view;
}

export async function createOrganization(env, token, name, displayName) {
  validateUsername(name);
  const actor = await requireUser(env, token);
  const taken = await first(env, 'SELECT username FROM accounts WHERE username = ?', name)
    || await first(env, 'SELECT name FROM organizations WHERE name = ?', name);
  if (taken) throw conflict(`name \`${name}\` is already taken`);
  const createdAt = nowSeconds();
  const cleanDisplay = typeof displayName === 'string' && displayName.trim() !== '' ? displayName.trim() : null;
  try {
    await env.DB.batch([
      env.DB.prepare(
        'INSERT INTO organizations (name, display_name, created_by, created_at) VALUES (?, ?, ?, ?)',
      ).bind(name, cleanDisplay, actor, createdAt),
      env.DB.prepare(
        'INSERT INTO org_members (org, username, created_at) VALUES (?, ?, ?)',
      ).bind(name, actor, createdAt),
    ]);
  } catch (error) {
    if (/UNIQUE|already exists|PRIMARY KEY/i.test(String(error?.message))) {
      throw conflict(`name \`${name}\` is already taken`);
    }
    throw error;
  }
  const row = await first(env, 'SELECT * FROM organizations WHERE name = ?', name);
  return await organizationView(env, row);
}

export async function organizationInfo(env, name) {
  const row = await first(env, 'SELECT * FROM organizations WHERE name = ?', name);
  if (!row) throw notFound(`organization \`${name}\` does not exist`);
  const versionsMap = await loadAllVersions(env);
  const packageRows = await all(env, 'SELECT * FROM packages ORDER BY name');
  const packages = packageRows
    .filter((pkg) => parseJsonArray(pkg.owners).includes(name))
    .filter((pkg) => !pkg.private)
    .map((pkg) => summaryOf(pkg, versionsMap.get(pkg.name) || []));
  return { organization: await organizationView(env, row), packages };
}

export async function editOrganizationMembers(env, token, name, action, user) {
  const actor = await requireUser(env, token);
  const row = await first(env, 'SELECT * FROM organizations WHERE name = ?', name);
  if (!row) throw notFound(`organization \`${name}\` does not exist`);
  if (!(await all(env, 'SELECT username FROM org_members WHERE org = ? AND username = ?', name, actor)).length) {
    throw forbidden(`\`${actor}\` is not a member of \`${name}\``);
  }
  if (!(await loadUser(env, user))) throw notFound(`user \`${user}\` does not exist`);
  if (action === 'add') {
    const existing = await first(env, 'SELECT username FROM org_members WHERE org = ? AND username = ?', name, user);
    if (!existing) {
      await run(env, 'INSERT INTO org_members (org, username, created_at) VALUES (?, ?, ?)', name, user, nowSeconds());
    }
  } else if (action === 'remove') {
    if (user === row.created_by) throw badRequest('the organization creator cannot be removed');
    await run(env, 'DELETE FROM org_members WHERE org = ? AND username = ?', name, user);
  } else {
    throw badRequest(`unknown action \`${action}\`; use \`add\` or \`remove\``);
  }
  const updated = await first(env, 'SELECT * FROM organizations WHERE name = ?', name);
  return await organizationView(env, updated);
}

function compareNames(left, right) {
  return left < right ? -1 : left > right ? 1 : 0;
}

export async function searchPackages(env, viewerToken, query) {
  const viewer = await viewerName(env, viewerToken);
  const identities = viewer ? await ownerIdentities(env, viewer) : null;
  const versionsMap = await loadAllVersions(env);
  const rows = await all(env, 'SELECT * FROM packages ORDER BY name');
  const needle = String(query.q || '').trim().toLowerCase();
  const kindFilter = query.kind ? String(query.kind).toLowerCase() : null;
  const categoryFilter = query.category ? String(query.category) : null;
  const keywordFilter = query.keyword ? String(query.keyword) : null;
  const ownerFilter = query.owner ? String(query.owner) : null;
  const packages = rows
    .filter((pkg) => isVisible(pkg, identities))
    .filter((pkg) => {
      if (kindFilter !== null && pkg.kind !== kindFilter) return false;
      const categories = parseJsonArray(pkg.categories);
      const keywords = parseJsonArray(pkg.keywords);
      if (categoryFilter !== null && !categories.some((value) => String(value).toLowerCase() === categoryFilter.toLowerCase())) return false;
      if (keywordFilter !== null && !keywords.some((value) => String(value).toLowerCase() === keywordFilter.toLowerCase())) return false;
      if (ownerFilter !== null && !parseJsonArray(pkg.owners).includes(ownerFilter)) return false;
      if (needle === '') return true;
      const haystack = `${pkg.name} ${pkg.description || ''} ${keywords.join(' ')} ${categories.join(' ')}`.toLowerCase();
      return haystack.includes(needle);
    })
    .map((pkg) => summaryOf(pkg, versionsMap.get(pkg.name) || []));
  packages.sort((left, right) => (right.downloads - left.downloads) || compareNames(left.name, right.name));
  const total = packages.length;
  if (query.limit !== undefined && query.limit !== null) packages.splice(Math.max(0, query.limit));
  return { packages, total };
}

function archiveKey(name, version) {
  return `packages/${name}/${String(version).replaceAll('/', '_')}.mpk`;
}

export async function packageDetail(env, viewerToken, name) {
  const viewer = await viewerName(env, viewerToken);
  const identities = viewer ? await ownerIdentities(env, viewer) : null;
  const pkg = await first(env, 'SELECT * FROM packages WHERE name = ?', name);
  if (!pkg || !isVisible(pkg, identities)) throw notFound(`package \`${name}\` does not exist`);
  const versions = (await loadPackageVersions(env, name))
    .sort((left, right) => compareVersions(safeVersion(right.version), safeVersion(left.version)));
  const latest = latestVersionRecord(versions);
  let docsMarkdown = null;
  let apiHeader = null;
  let readme = null;
  let toolchain = null;
  let entryPaths = [];
  if (latest && env.FILES) {
    try {
      const object = await env.FILES.get(archiveKey(name, latest.version));
      if (object) {
        const reader = await readPackage(new Uint8Array(await object.arrayBuffer()));
        entryPaths = reader.entryPaths;
        const shortName = name.startsWith('@') ? name.slice(name.indexOf('/') + 1) : name;
        docsMarkdown = (await readTextEntry(reader, `docs/${name}.md`))
          ?? (await readTextEntry(reader, `docs/${shortName}.md`));
        const headerText = (await readTextEntry(reader, `headers/${name}.mh`))
          ?? (await readTextEntry(reader, `headers/${shortName}.mh`));
        if (headerText !== null) {
          try {
            apiHeader = JSON.parse(headerText);
          } catch {
            apiHeader = null;
          }
        }
        readme = await readTextEntry(reader, 'README.md');
        const toolchainText = await readTextEntry(reader, 'toolchain.toml');
        if (toolchainText !== null) {
          try {
            toolchain = JSON.parse(JSON.stringify(parseToml(toolchainText)));
          } catch {
            toolchain = null;
          }
        }
      }
    } catch {
      // A broken archive still shows its registry metadata; details stay empty.
      docsMarkdown = null;
      apiHeader = null;
      readme = null;
      toolchain = null;
      entryPaths = [];
    }
  }
  const detail = {
    ...summaryOf(pkg, versions),
    authors: parseJsonArray(pkg.authors),
    homepage: pkg.homepage ?? null,
    repository: pkg.repository ?? null,
    documentation: pkg.documentation ?? null,
    created_at: pkg.created_at,
    all_versions: versions,
  };
  if (docsMarkdown !== null) detail.docs_markdown = docsMarkdown;
  if (apiHeader !== null) detail.api_header = apiHeader;
  if (readme !== null) detail.readme = readme;
  if (toolchain !== null) detail.toolchain = toolchain;
  detail.entry_paths = entryPaths;
  return detail;
}

export async function versionDetail(env, viewerToken, name, version) {
  const viewer = await viewerName(env, viewerToken);
  const identities = viewer ? await ownerIdentities(env, viewer) : null;
  const pkg = await first(env, 'SELECT * FROM packages WHERE name = ?', name);
  if (!pkg || !isVisible(pkg, identities)) throw notFound(`package \`${name}\` does not exist`);
  const row = await first(env, 'SELECT * FROM versions WHERE package = ? AND version = ?', name, version);
  if (!row) throw notFound(`\`${name}\` has no version \`${version}\``);
  const record = versionFromRow(row);
  return {
    name,
    version: record.version,
    sha256: record.sha256,
    size: record.size,
    yanked: record.yanked,
    yank_reason: record.yank_reason ?? null,
    published_by: record.published_by,
    published_at: record.published_at,
    dependencies: record.dependencies ?? {},
    signature: record.signature ?? null,
    private: Boolean(pkg.private),
    kind: pkg.kind,
    download_url: `/api/v1/packages/${name}/${record.version}/download`,
  };
}

export async function downloadPackage(env, viewerToken, name, version) {
  const viewer = await viewerName(env, viewerToken);
  const identities = viewer ? await ownerIdentities(env, viewer) : null;
  const pkg = await first(env, 'SELECT * FROM packages WHERE name = ?', name);
  if (!pkg || !isVisible(pkg, identities)) throw notFound(`package \`${name}\` does not exist`);
  let resolved = version;
  if (resolved === null || resolved === undefined) {
    const latest = latestVersionRecord(await loadPackageVersions(env, name));
    if (!latest) throw notFound(`package \`${name}\` has no versions`);
    resolved = latest.version;
  }
  const row = await first(env, 'SELECT * FROM versions WHERE package = ? AND version = ?', name, resolved);
  if (!row) throw notFound(`\`${name}\` has no version \`${resolved}\``);
  if (!env.FILES) throw ioError('the FILES binding is not configured');
  const key = archiveKey(name, resolved);
  const object = await env.FILES.get(key);
  if (!object) throw ioError(`cannot read stored archive \`${key}\``);
  const bytes = new Uint8Array(await object.arrayBuffer());
  if ((await sha256Hex(bytes)) !== row.sha256) {
    throw ioError(`stored archive for \`${name}\` ${resolved} does not match its recorded hash`);
  }
  try {
    await run(env, 'UPDATE packages SET downloads = downloads + 1 WHERE name = ?', name);
  } catch {
    // The download counter is best effort and must not hide the archive.
  }
  return { bytes, record: versionFromRow(row) };
}

export async function publishPackage(env, request, token) {
  const actor = await requireUser(env, token);
  const buffer = await request.arrayBuffer();
  const bytes = new Uint8Array(buffer);
  if (bytes.byteLength === 0) throw badRequest('package archive is empty');
  if (bytes.byteLength > MAX_ARCHIVE) throw badRequest(`package archive is larger than ${MAX_ARCHIVE} bytes`);
  let pkg;
  try {
    pkg = await readPackage(bytes);
  } catch (error) {
    throw badRequest(`invalid package: ${error.message || error}`);
  }
  try {
    await validatePackage(pkg);
  } catch (error) {
    throw badRequest(`package failed verification: ${error.message || error}`);
  }
  const info = pkg.manifest.package;
  const name = info.name;
  const version = info.version;
  try {
    validatePackageName(name);
  } catch (error) {
    throw badRequest(error.message || String(error));
  }
  try {
    parseVersion(version);
  } catch (error) {
    throw badRequest(`invalid version: ${error.message || error}`);
  }
  const archiveSha = await sha256Hex(bytes);

  let signature = null;
  const publicKey = (request.headers.get('x-morrow-public-key') || '').trim();
  const signatureHex = (request.headers.get('x-morrow-signature') || '').trim();
  if (publicKey !== '' || signatureHex !== '') {
    const record = {
      format: SIGNATURE_FORMAT,
      package: name,
      version,
      sha256: archiveSha,
      public_key: publicKey.toLowerCase(),
      signature: signatureHex.toLowerCase(),
      publisher: actor,
    };
    try {
      const message = `${SIGNATURE_FORMAT}\n${name}\n${version}\n${archiveSha}`;
      await verifyEd25519(record.public_key, record.signature, message);
    } catch (error) {
      throw badRequest(`invalid signature: ${error.message || error}`);
    }
    signature = record;
  }

  const existing = await first(env, 'SELECT * FROM packages WHERE name = ?', name);
  const identities = await ownerIdentities(env, actor);
  if (existing) {
    if (!ownsPackage(identities, existing)) throw forbidden(`\`${actor}\` is not an owner of \`${name}\``);
    const duplicate = await first(env, 'SELECT version FROM versions WHERE package = ? AND version = ?', name, version);
    if (duplicate) throw conflict(`\`${name}\` ${version} is already published; published versions are immutable`);
  }
  if (!env.FILES) throw ioError('the FILES binding is not configured');
  const key = archiveKey(name, version);
  if (await env.FILES.head(key)) throw conflict(`archive for \`${name}\` ${version} already exists`);
  const owners = existing ? parseJsonArray(existing.owners) : [actor];
  const publishedAt = nowSeconds();
  const size = bytes.byteLength;
  const dependencies = pkg.manifest.dependencies || {};
  const signatureJson = signature ? JSON.stringify(signature) : null;
  const dependenciesJson = JSON.stringify(dependencies);

  try {
    await env.FILES.put(key, bytes, {
      httpMetadata: { contentType: 'application/octet-stream' },
    });
  } catch (error) {
    throw ioError(`cannot store archive: ${error.message || error}`);
  }
  try {
    const versionStatement = env.DB.prepare(
      'INSERT INTO versions (package, version, sha256, size, yanked, yank_reason, published_by, published_at, dependencies, signature) VALUES (?, ?, ?, ?, 0, NULL, ?, ?, ?, ?)',
    ).bind(name, version, archiveSha, size, actor, publishedAt, dependenciesJson, signatureJson);
    let packageStatement;
    if (existing) {
      packageStatement = env.DB.prepare(
        'UPDATE packages SET description = ?, kind = ?, license = ?, authors = ?, keywords = ?, categories = ?, homepage = ?, repository = ?, documentation = ?, private = ? WHERE name = ?',
      ).bind(
        info.description ?? null,
        info.kind,
        info.license ?? null,
        JSON.stringify(info.authors || []),
        JSON.stringify(info.keywords || []),
        JSON.stringify(info.categories || []),
        info.homepage ?? null,
        info.repository ?? null,
        info.documentation ?? null,
        info.private ? 1 : 0,
        name,
      );
    } else {
      packageStatement = env.DB.prepare(
        'INSERT INTO packages (name, description, kind, license, authors, keywords, categories, homepage, repository, documentation, private, created_at, owners, downloads) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 0)',
      ).bind(
        name,
        info.description ?? null,
        info.kind,
        info.license ?? null,
        JSON.stringify(info.authors || []),
        JSON.stringify(info.keywords || []),
        JSON.stringify(info.categories || []),
        info.homepage ?? null,
        info.repository ?? null,
        info.documentation ?? null,
        info.private ? 1 : 0,
        publishedAt,
        JSON.stringify(owners),
      );
    }
    await env.DB.batch([packageStatement, versionStatement]);
  } catch (error) {
    try {
      await env.FILES.delete(key);
    } catch {
      /* best effort cleanup */
    }
    if (/UNIQUE|PRIMARY KEY|constraint/i.test(String(error?.message))) {
      throw conflict(`\`${name}\` ${version} is already published; published versions are immutable`);
    }
    throw error;
  }
  const record = {
    version,
    sha256: archiveSha,
    size,
    yanked: false,
    published_by: actor,
    published_at: publishedAt,
  };
  if (Object.keys(dependencies).length > 0) record.dependencies = dependencies;
  if (signature) record.signature = signature;
  return { record, name, version, sha256: archiveSha, size, signed: Boolean(signature) };
}

export async function yankVersion(env, token, name, version, reason) {
  const actor = await requireUser(env, token);
  if (typeof reason !== 'string' || reason.trim() === '') throw badRequest('yanking a version needs a reason');
  const pkg = await first(env, 'SELECT * FROM packages WHERE name = ?', name);
  if (!pkg) throw notFound(`package \`${name}\` does not exist`);
  if (!ownsPackage(await ownerIdentities(env, actor), pkg)) throw forbidden(`\`${actor}\` is not an owner of \`${name}\``);
  const row = await first(env, 'SELECT * FROM versions WHERE package = ? AND version = ?', name, version);
  if (!row) throw notFound(`\`${name}\` has no version \`${version}\``);
  const trimmed = reason.trim();
  await run(env, 'UPDATE versions SET yanked = 1, yank_reason = ? WHERE package = ? AND version = ?', trimmed, name, version);
  return versionFromRow({ ...row, yanked: 1, yank_reason: trimmed });
}

export async function editOwners(env, token, name, action, user) {
  const actor = await requireUser(env, token);
  const targetUser = await first(env, 'SELECT username FROM accounts WHERE username = ?', user);
  const targetOrg = targetUser ? null : await first(env, 'SELECT name FROM organizations WHERE name = ?', user);
  if (!targetUser && !targetOrg) throw notFound(`user or organization \`${user}\` does not exist`);
  const pkg = await first(env, 'SELECT * FROM packages WHERE name = ?', name);
  if (!pkg) throw notFound(`package \`${name}\` does not exist`);
  if (!ownsPackage(await ownerIdentities(env, actor), pkg)) throw forbidden(`\`${actor}\` is not an owner of \`${name}\``);
  const owners = parseJsonArray(pkg.owners);
  if (action === 'add') {
    if (!owners.includes(user)) owners.push(user);
  } else if (action === 'remove') {
    if (!owners.includes(user)) throw notFound(`\`${user}\` is not an owner of \`${name}\``);
    if (owners.length === 1) throw badRequest('a package must keep at least one owner');
    owners.splice(owners.indexOf(user), 1);
  } else {
    throw badRequest(`unknown action \`${action}\`; use \`add\` or \`remove\``);
  }
  await run(env, 'UPDATE packages SET owners = ? WHERE name = ?', JSON.stringify(owners), name);
  return { name, owners };
}

export async function accountPackages(env, token) {
  const actor = await requireUser(env, token);
  const identities = await ownerIdentities(env, actor);
  const versionsMap = await loadAllVersions(env);
  const rows = await all(env, 'SELECT * FROM packages ORDER BY name');
  return rows
    .filter((pkg) => ownsPackage(identities, pkg))
    .map((pkg) => summaryOf(pkg, versionsMap.get(pkg.name) || []));
}

export async function submitReport(env, viewerToken, packageName, version, message) {
  if (typeof message !== 'string' || message.trim().length < 5) {
    throw badRequest('a report needs a short description (at least 5 characters)');
  }
  const viewer = await viewerName(env, viewerToken);
  const identities = viewer ? await ownerIdentities(env, viewer) : null;
  const pkg = await first(env, 'SELECT * FROM packages WHERE name = ?', packageName);
  if (!pkg || !isVisible(pkg, identities)) throw notFound(`package \`${packageName}\` does not exist`);
  const versionValue = version === undefined ? null : version;
  if (versionValue !== null) {
    const row = await first(env, 'SELECT version FROM versions WHERE package = ? AND version = ?', packageName, versionValue);
    if (!row) throw notFound(`\`${packageName}\` has no version \`${versionValue}\``);
  }
  const report = {
    id: randomHex(8),
    package: packageName,
    version: versionValue,
    message: message.trim(),
    reporter: viewer,
    created_at: nowSeconds(),
    resolved: 0,
  };
  await run(
    env,
    'INSERT INTO reports (id, package, version, message, reporter, created_at, resolved) VALUES (?, ?, ?, ?, ?, ?, 0)',
    report.id,
    report.package,
    report.version,
    report.message,
    report.reporter,
    report.created_at,
  );
  return reportView(report);
}

export async function reportsForOwner(env, token) {
  const actor = await requireUser(env, token);
  const identities = await ownerIdentities(env, actor);
  const packages = await all(env, 'SELECT * FROM packages');
  const byName = new Map(packages.map((pkg) => [pkg.name, pkg]));
  return (await all(env, 'SELECT * FROM reports ORDER BY created_at DESC'))
    .filter((report) => {
      const pkg = byName.get(report.package);
      return pkg ? ownsPackage(identities, pkg) : false;
    })
    .map(reportView);
}

export async function resolveReport(env, token, id) {
  const actor = await requireUser(env, token);
  const report = await first(env, 'SELECT * FROM reports WHERE id = ?', id);
  if (!report) throw notFound(`report \`${id}\` does not exist`);
  const pkg = await first(env, 'SELECT * FROM packages WHERE name = ?', report.package);
  if (!pkg || !ownsPackage(await ownerIdentities(env, actor), pkg)) {
    throw forbidden('only a package owner can resolve its reports');
  }
  await run(env, 'UPDATE reports SET resolved = 1 WHERE id = ?', id);
  return reportView({ ...report, resolved: 1 });
}
