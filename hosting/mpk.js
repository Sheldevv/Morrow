/* Reader and validator for Morrow `.mpk` archives. Mirrors the container
   reader in crates/morrow-package/src/container.rs and manifest.rs. */

import { decodeUtf8, hex, sha256Hex } from './crypto.js';
import { parseVersion } from './semver.js';
import { parseToml } from './toml.js';

export const FORMAT_MAJOR = 1;
export const FORMAT_MINOR = 0;
export const MAGIC = 'MORROWPK';
export const HEADER_LEN = 160;
const INDEX_END = 'MPKEND!!';
const HASH_OFFSET = 112;
const MAX_ENTRIES = 4096;
const MAX_ENTRY = 256 * 1024 * 1024;
const MAX_PACKAGE = 1024 * 1024 * 1024;

const KIND_ALIASES = {
  application: 'application',
  app: 'application',
  executable: 'application',
  bin: 'application',
  library: 'library',
  lib: 'library',
  'morrow-library': 'library',
  'native-library': 'native-library',
  native: 'native-library',
  'c-library': 'native-library',
  toolchain: 'toolchain',
  tool: 'toolchain',
  plugin: 'toolchain',
  'development-dependency': 'toolchain',
};

function fail(message) {
  throw new Error(message);
}

function has(object, key) {
  return object !== null && object !== undefined && Object.prototype.hasOwnProperty.call(object, key);
}

function validNameSegment(segment) {
  return segment !== '.' && segment !== '..' && /^[A-Za-z0-9._-]+$/.test(segment);
}

export function validatePackageName(name) {
  if (typeof name !== 'string') fail('package name must be a string');
  if (name.length === 0 || name.length > 128) fail('package name must be 1 to 128 characters');
  if (name.startsWith('@')) {
    const parts = name.slice(1).split('/');
    if (parts.length !== 2 || !validNameSegment(parts[0]) || !validNameSegment(parts[1])) {
      fail(`package name \`${name}\` is not a valid \`@publisher/name\` identifier`);
    }
    return;
  }
  if (!validNameSegment(name)) {
    fail(`package name \`${name}\` may contain only letters, digits, \`-\`, \`_\` and \`.\``);
  }
}

export function validateRelativePath(path, what = 'entry') {
  if (typeof path !== 'string' || path.length === 0) fail(`${what} path is empty`);
  if (path.includes('\0')) fail(`${what} path contains a NUL byte`);
  if (path.startsWith('/') || path.startsWith('\\')) fail(`${what} path must be relative`);
  if (path.includes('\\')) fail(`${what} path uses a backslash; use \`/\``);
  for (const segment of path.split('/')) {
    if (segment === '' || segment === '.') fail(`${what} path has an empty or \`.\` segment: \`${path}\``);
    if (segment === '..') fail(`${what} path contains \`..\`: \`${path}\``);
  }
}

function parseKind(value) {
  if (value === undefined) return 'application';
  if (typeof value !== 'string') fail('`package.kind` must be a string');
  const kind = KIND_ALIASES[value];
  if (!kind) fail(`unknown package kind \`${value}\`; use application, library, native-library or toolchain`);
  return kind;
}

function optionalString(table, key) {
  if (!has(table, key)) return null;
  if (typeof table[key] !== 'string') fail(`\`${key}\` must be a string`);
  return table[key];
}

function stringList(table, key) {
  if (!has(table, key)) return [];
  const value = table[key];
  if (!Array.isArray(value) || value.some((item) => typeof item !== 'string')) {
    fail(`\`${key}\` must be an array of strings`);
  }
  return value.slice();
}

function parseDependencies(value, label) {
  if (value === undefined) return {};
  if (typeof value !== 'object' || value === null || Array.isArray(value)) {
    fail(`${label} must be a table`);
  }
  const dependencies = {};
  for (const [name, raw] of Object.entries(value)) {
    validatePackageName(name);
    let spec;
    if (typeof raw === 'string') {
      spec = { version: raw };
    } else if (raw !== null && typeof raw === 'object' && !Array.isArray(raw)) {
      const sourceCount = ['path', 'git', 'registry'].filter((key) => has(raw, key)).length;
      if (sourceCount > 1) {
        fail(`dependency \`${name}\` names more than one of path, git and registry`);
      }
      const asString = (key) => (typeof raw[key] === 'string' ? raw[key] : undefined);
      const version = asString('version');
      const path = asString('path');
      const git = asString('git');
      const registry = asString('registry');
      const rev = asString('rev');
      const tag = asString('tag');
      const branch = asString('branch');
      const representationText = asString('representation');
      let representation = 'nested';
      if (representationText === 'extracted' || representationText === 'directory') representation = 'extracted';
      else if (representationText === undefined || representationText === 'nested' || representationText === 'archive') representation = 'nested';
      else fail(`dependency \`${name}\` has unknown representation \`${representationText}\``);
      const refs = [rev, tag, branch].filter((item) => item !== undefined);
      if (refs.length > 1) {
        fail(`dependency \`${name}\` names more than one of rev, tag and branch`);
      }
      if (git === undefined && refs.length > 0) {
        fail(`dependency \`${name}\` uses rev, tag or branch without \`git\``);
      }
      spec = {};
      if (version !== undefined) spec.version = version;
      if (path !== undefined) spec.path = path;
      if (git !== undefined) spec.git = git;
      if (registry !== undefined) spec.registry = registry;
      if (rev !== undefined) spec.rev = rev;
      if (tag !== undefined) spec.tag = tag;
      if (branch !== undefined) spec.branch = branch;
      spec.representation = representation;
    } else {
      fail(`dependency \`${name}\` must be a version string or a table`);
    }
    if (spec.version === undefined && spec.path === undefined && spec.git === undefined && spec.registry === undefined) {
      fail(`dependency \`${name}\` needs a version, path, git URL or registry`);
    }
    dependencies[name] = spec;
  }
  return dependencies;
}

/** Parse and validate the manifest TOML stored as the `manifest` entry. */
export function parseManifest(root) {
  const packageValue = root ? root.package : undefined;
  if (packageValue === undefined || packageValue === null || typeof packageValue !== 'object' || Array.isArray(packageValue)) {
    fail('manifest needs a `[package]` table');
  }
  if (typeof packageValue.name !== 'string') fail('manifest needs a string `name`');
  const name = packageValue.name;
  validatePackageName(name);
  if (typeof packageValue.version !== 'string') fail('manifest needs a string `version`');
  const version = packageValue.version;
  if (version.trim() === '') fail('`package.version` must not be empty');
  try {
    parseVersion(version);
  } catch (error) {
    fail(`\`package.version\` is not semver: ${error.message || error}`);
  }
  const info = {
    name,
    version,
    kind: parseKind(packageValue.kind),
  };
  const edition = optionalString(packageValue, 'edition');
  if (edition !== null) info.edition = edition;
  const description = optionalString(packageValue, 'description');
  if (description !== null) info.description = description;
  const license = optionalString(packageValue, 'license');
  if (license !== null) info.license = license;
  info.authors = stringList(packageValue, 'authors');
  info.keywords = stringList(packageValue, 'keywords');
  info.categories = stringList(packageValue, 'categories');
  const homepage = optionalString(packageValue, 'homepage');
  if (homepage !== null) info.homepage = homepage;
  const repository = optionalString(packageValue, 'repository');
  if (repository !== null) info.repository = repository;
  const documentation = optionalString(packageValue, 'documentation');
  if (documentation !== null) info.documentation = documentation;
  if (has(packageValue, 'private') && typeof packageValue.private !== 'boolean') {
    fail('`package.private` must be a boolean');
  }
  info.private = packageValue.private === true;

  const devValue = has(root, 'dev-dependencies') ? root['dev-dependencies'] : root.dev_dependencies;
  const manifest = {
    package: info,
    dependencies: parseDependencies(root.dependencies, 'dependencies'),
    dev_dependencies: parseDependencies(devValue, 'dev-dependencies'),
  };
  return manifest;
}

function readU16(bytes, offset) {
  return bytes[offset] | (bytes[offset + 1] << 8);
}

function readU32(bytes, offset) {
  return (bytes[offset] | (bytes[offset + 1] << 8) | (bytes[offset + 2] << 16) | (bytes[offset + 3] << 24)) >>> 0;
}

function readU64(bytes, offset) {
  const view = new DataView(bytes.buffer, bytes.byteOffset + offset, 8);
  const value = view.getBigUint64(0, true);
  if (value > BigInt(Number.MAX_SAFE_INTEGER)) fail('package number is too large');
  return Number(value);
}

class Cursor {
  constructor(bytes) {
    this.bytes = bytes;
    this.position = 0;
  }

  take(count) {
    const end = this.position + count;
    if (count < 0 || end > this.bytes.length) fail('package index is truncated');
    const slice = this.bytes.subarray(this.position, end);
    this.position = end;
    return slice;
  }

  u8() {
    return this.take(1)[0];
  }

  u16() {
    const slice = this.take(2);
    return slice[0] | (slice[1] << 8);
  }

  u32() {
    const slice = this.take(4);
    return (slice[0] | (slice[1] << 8) | (slice[2] << 16) | (slice[3] << 24)) >>> 0;
  }

  u64() {
    const slice = this.take(8);
    const view = new DataView(slice.buffer, slice.byteOffset, 8);
    const value = view.getBigUint64(0, true);
    if (value > BigInt(Number.MAX_SAFE_INTEGER)) fail('package index value is too large');
    return Number(value);
  }

  remaining() {
    return this.bytes.length - this.position;
  }
}

function decodeIndex(indexBytes, header) {
  const cursor = new Cursor(indexBytes);
  const count = cursor.u32();
  if (count === 0 || count > MAX_ENTRIES) fail(`invalid package entry count ${count}`);
  const entries = new Map();
  for (let index = 0; index < count; index += 1) {
    const pathLength = cursor.u32();
    if (pathLength === 0 || pathLength > 4096) fail('invalid entry path length');
    const pathBytes = cursor.take(pathLength);
    let path;
    try {
      path = decodeUtf8(pathBytes, true);
    } catch {
      fail('entry path is not UTF-8');
    }
    validateRelativePath(path, 'entry');
    const method = cursor.u8();
    if (method !== 0 && method !== 1) fail(`entry \`${path}\` uses unknown compression method ${method}`);
    const flags = cursor.u8();
    if (flags !== 0) fail(`entry \`${path}\` uses unknown flags`);
    const reserved = cursor.u16();
    if (reserved !== 0) fail(`entry \`${path}\` has a nonzero reserved field`);
    const offset = cursor.u64();
    const storedLen = cursor.u64();
    const originalLen = cursor.u64();
    const hashBytes = cursor.take(32);
    if (originalLen > MAX_ENTRY) fail(`entry \`${path}\` is larger than ${MAX_ENTRY} bytes`);
    if (storedLen > MAX_ENTRY) fail(`stored entry \`${path}\` is larger than ${MAX_ENTRY} bytes`);
    const end = offset + storedLen;
    if (!Number.isSafeInteger(end) || offset < HEADER_LEN || end > header.indexOffset) {
      fail(`entry \`${path}\` points outside the data area`);
    }
    if (entries.has(path)) fail(`duplicate package entry \`${path}\``);
    entries.set(path, {
      path,
      offset,
      storedLen,
      originalLen,
      method,
      hashHex: hex(hashBytes),
    });
  }
  const endMarker = cursor.take(8);
  let marker = '';
  for (const byte of endMarker) marker += String.fromCharCode(byte);
  if (marker !== INDEX_END) fail('package index has no end marker');
  if (cursor.remaining() !== 0) fail('package index has trailing bytes');
  const manifest = entries.get('manifest');
  if (!manifest) fail('package has no `manifest` entry');
  if (manifest.offset !== header.manifestOffset || manifest.storedLen !== header.manifestLen) {
    fail('`manifest` entry does not match the header');
  }
  return entries;
}

/** Parse a `.mpk` archive header, manifest and index without inflating data. */
export async function readPackage(input) {
  const bytes = input instanceof Uint8Array ? input : new Uint8Array(input);
  if (bytes.length < HEADER_LEN) fail('package is shorter than its header');
  for (let index = 0; index < MAGIC.length; index += 1) {
    if (bytes[index] !== MAGIC.charCodeAt(index)) fail('not a Morrow package: wrong magic bytes');
  }
  const major = readU16(bytes, 8);
  const minor = readU16(bytes, 10);
  if (major !== FORMAT_MAJOR || minor > FORMAT_MINOR) {
    fail(`unsupported package format version ${major}.${minor}`);
  }
  const flags = readU32(bytes, 12);
  if (flags !== 0) fail(`package uses unknown format flags 0x${flags.toString(16).padStart(8, '0')}`);
  const header = {
    manifestOffset: readU64(bytes, 16),
    manifestLen: readU64(bytes, 24),
    indexOffset: readU64(bytes, 32),
    indexLen: readU64(bytes, 40),
    manifestHashHex: hex(bytes.subarray(48, 80)),
    indexHashHex: hex(bytes.subarray(80, 112)),
    packageHashHex: hex(bytes.subarray(112, 144)),
  };
  if (bytes.length > MAX_PACKAGE) fail(`package is larger than ${MAX_PACKAGE} bytes`);
  if (header.manifestOffset !== HEADER_LEN) fail('manifest must start directly after the header');
  if (header.manifestLen > MAX_ENTRY) fail('manifest is too large');
  const manifestEnd = header.manifestOffset + header.manifestLen;
  if (!Number.isSafeInteger(manifestEnd) || manifestEnd > bytes.length) fail('manifest is truncated');
  const indexEnd = header.indexOffset + header.indexLen;
  if (!Number.isSafeInteger(indexEnd)) fail('index length overflows');
  if (indexEnd !== bytes.length) fail('index must end at the end of the package');
  if (header.indexOffset < manifestEnd) fail('index overlaps the manifest');

  const manifestBytes = bytes.subarray(header.manifestOffset, manifestEnd);
  if ((await sha256Hex(manifestBytes)) !== header.manifestHashHex) fail('manifest checksum mismatch');
  const indexBytes = bytes.subarray(header.indexOffset, indexEnd);
  if ((await sha256Hex(indexBytes)) !== header.indexHashHex) fail('index checksum mismatch');

  const manifestText = decodeUtf8(manifestBytes);
  let rawManifest;
  try {
    rawManifest = parseToml(manifestText);
  } catch (error) {
    fail(`invalid package manifest: ${error.message || error}`);
  }
  const manifest = parseManifest(rawManifest);
  const entries = decodeIndex(indexBytes, header);
  return {
    bytes,
    header,
    manifest,
    entries,
    entryPaths: [...entries.keys()],
    packageHashHex: header.packageHashHex,
  };
}

async function inflateRaw(input, limit) {
  const stream = new DecompressionStream('deflate-raw');
  const writer = stream.writable.getWriter();
  const reader = stream.readable.getReader();
  const writing = (async () => {
    try {
      await writer.write(input);
      await writer.close();
    } catch {
      /* the reader reports the failure */
    }
  })();
  const chunks = [];
  let total = 0;
  try {
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      total += value.byteLength;
      if (total > limit) {
        try {
          await reader.cancel();
        } catch {
          /* ignore */
        }
        throw new Error('uncompressed data is larger than declared');
      }
      chunks.push(value);
    }
  } finally {
    await writing;
  }
  const output = new Uint8Array(total);
  let offset = 0;
  for (const chunk of chunks) {
    output.set(chunk, offset);
    offset += chunk.byteLength;
  }
  return output;
}

export async function readEntry(pkg, path) {
  const entry = pkg.entries.get(path);
  if (!entry) fail(`package has no entry \`${path}\``);
  const stored = pkg.bytes.subarray(entry.offset, entry.offset + entry.storedLen);
  let data;
  if (entry.method === 0) {
    data = stored;
  } else {
    try {
      data = await inflateRaw(stored, entry.originalLen);
    } catch (error) {
      fail(`cannot inflate \`${path}\`: ${error.message || error}`);
    }
  }
  if (data.byteLength !== entry.originalLen) fail(`entry \`${path}\` has the wrong uncompressed length`);
  if ((await sha256Hex(data)) !== entry.hashHex) fail(`entry \`${path}\` checksum mismatch`);
  return data;
}

export async function readTextEntry(pkg, path) {
  try {
    return decodeUtf8(await readEntry(pkg, path));
  } catch {
    return null;
  }
}

/** Check the internal package hash and every entry hash and length. */
export async function validatePackage(pkg) {
  const copy = pkg.bytes.slice();
  if (copy.length < HASH_OFFSET + 32) fail('package is truncated');
  copy.fill(0, HASH_OFFSET, HASH_OFFSET + 32);
  if ((await sha256Hex(copy)) !== pkg.packageHashHex) fail('package checksum mismatch');
  for (const path of pkg.entryPaths) await readEntry(pkg, path);
  return pkg;
}
