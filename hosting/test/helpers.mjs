/* Test-only helpers: build `.mpk` archives in the real container format and
   create Ed25519 test signatures with Node's crypto module. */

import { createHash, generateKeyPairSync, sign } from 'node:crypto';
import { deflateRawSync } from 'node:zlib';

const HEADER_LEN = 160;

function sha256(data) {
  return createHash('sha256').update(data).digest();
}

export function sha256Hex(data) {
  return createHash('sha256').update(data).digest('hex');
}

function u16(value) {
  const buffer = Buffer.alloc(2);
  buffer.writeUInt16LE(value, 0);
  return buffer;
}

function u32(value) {
  const buffer = Buffer.alloc(4);
  buffer.writeUInt32LE(value, 0);
  return buffer;
}

function u64(value) {
  const buffer = Buffer.alloc(8);
  buffer.writeBigUInt64LE(BigInt(value), 0);
  return buffer;
}

export function makeManifest({
  name,
  version = '1.0.0',
  kind = 'library',
  description = `Test package ${name}`,
  license = 'MIT',
  authors = ['Alice'],
  keywords = ['test'],
  categories = ['tools'],
  homepage,
  repository,
  documentation,
  isPrivate = false,
  dependencies = '',
}) {
  const lines = [
    '[package]',
    `name = "${name}"`,
    `version = "${version}"`,
    `kind = "${kind}"`,
    `description = "${description}"`,
    `license = "${license}"`,
    `authors = [${authors.map((value) => `"${value}"`).join(', ')}]`,
    `keywords = [${keywords.map((value) => `"${value}"`).join(', ')}]`,
    `categories = [${categories.map((value) => `"${value}"`).join(', ')}]`,
    `private = ${isPrivate ? 'true' : 'false'}`,
  ];
  if (homepage) lines.push(`homepage = "${homepage}"`);
  if (repository) lines.push(`repository = "${repository}"`);
  if (documentation) lines.push(`documentation = "${documentation}"`);
  if (dependencies) lines.push('', '[dependencies]', dependencies);
  return `${lines.join('\n')}\n`;
}

function encodeIndex(entries) {
  const parts = [u32(entries.length)];
  for (const entry of entries) {
    const path = Buffer.from(entry.path, 'utf8');
    parts.push(
      u32(path.length),
      path,
      Buffer.from([entry.method, 0, 0, 0]),
      u64(entry.offset),
      u64(entry.storedLen),
      u64(entry.originalLen),
      entry.hash,
    );
  }
  parts.push(Buffer.from('MPKEND!!', 'ascii'));
  return Buffer.concat(parts);
}

/** Build an `.mpk` archive with the same layout as PackageBuilder::write. */
export function buildMPK({ manifest, entries = {}, compress = true }) {
  const manifestBytes = Buffer.from(manifest, 'utf8');
  const all = new Map();
  for (const [entryPath, value] of Object.entries(entries)) {
    all.set(entryPath, Buffer.isBuffer(value) ? value : Buffer.from(value, 'utf8'));
  }
  all.set('manifest', manifestBytes);

  const paths = [...all.keys()].sort();
  const dataStart = HEADER_LEN + manifestBytes.length;
  const chunks = [];
  const indexEntries = [];
  let cursor = dataStart;
  for (const entryPath of paths) {
    const original = all.get(entryPath);
    if (entryPath === 'manifest') {
      indexEntries.push({
        path: entryPath,
        offset: HEADER_LEN,
        storedLen: manifestBytes.length,
        originalLen: manifestBytes.length,
        method: 0,
        hash: sha256(original),
      });
      continue;
    }
    let method = 0;
    let stored = original;
    if (compress) {
      const compressed = deflateRawSync(original);
      if (compressed.length < original.length) {
        method = 1;
        stored = compressed;
      }
    }
    chunks.push(stored);
    indexEntries.push({
      path: entryPath,
      offset: cursor,
      storedLen: stored.length,
      originalLen: original.length,
      method,
      hash: sha256(original),
    });
    cursor += stored.length;
  }

  const indexBytes = encodeIndex(indexEntries);
  const indexOffset = cursor;
  const output = Buffer.alloc(indexOffset + indexBytes.length);
  output.write('MORROWPK', 0, 'ascii');
  u16(1).copy(output, 8);
  u16(0).copy(output, 10);
  u32(0).copy(output, 12);
  u64(HEADER_LEN).copy(output, 16);
  u64(manifestBytes.length).copy(output, 24);
  u64(indexOffset).copy(output, 32);
  u64(indexBytes.length).copy(output, 40);
  sha256(manifestBytes).copy(output, 48);
  sha256(indexBytes).copy(output, 80);
  manifestBytes.copy(output, HEADER_LEN);
  let dataCursor = dataStart;
  for (const chunk of chunks) {
    chunk.copy(output, dataCursor);
    dataCursor += chunk.length;
  }
  indexBytes.copy(output, indexOffset);
  const packageHash = sha256(output);
  packageHash.copy(output, 112);
  return output;
}

/** Create an Ed25519 key pair and a signer for `morrow-signature-v1`. */
export function makeSigner() {
  const { publicKey, privateKey } = generateKeyPairSync('ed25519');
  const publicKeyHex = publicKey.export({ format: 'der', type: 'spki' }).subarray(-32).toString('hex');
  return {
    publicKeyHex,
    sign(name, version, archiveSha256) {
      const message = `morrow-signature-v1\n${name}\n${version}\n${archiveSha256}`;
      return sign(null, Buffer.from(message, 'utf8'), privateKey).toString('hex');
    },
  };
}
