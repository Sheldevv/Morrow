import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { pbkdf2Sync } from 'node:crypto';
import { parseToml } from '../toml.js';
import { parseVersion, compareVersions } from '../semver.js';
import {
  parseManifest,
  readPackage,
  readTextEntry,
  validatePackage,
  validateRelativePath,
} from '../mpk.js';
import { constantTimeEqual, hashPassword, utf8, verifyEd25519 } from '../crypto.js';
import { buildMPK, makeManifest, makeSigner, sha256Hex } from './helpers.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const plain = (value) => JSON.parse(JSON.stringify(value));

test('TOML parser handles manifests, inline tables and toolchain files', () => {
  const parsed = parseToml(`
# comment
[package]
name = "geometry"
version = "1.2.0"
private = false
authors = ["Ada Lovelace", "Grace Hopper"]
description = """
Line one
Line two"""
literal = 'raw \\n text'

[dependencies]
units = "^1.0"
helpers = { path = "../helpers", version = "0.3" }
upstream = { git = "https://example.com/lib.git", tag = "v2.0.0" }

[toolchain]
use = "tiny@0.2.0"
grant = ["execute"]

[compiler.env]
A = "b"
`);
  const value = plain(parsed);
  assert.equal(value.package.name, 'geometry');
  assert.equal(value.package.version, '1.2.0');
  assert.equal(value.package.private, false);
  assert.deepEqual(value.package.authors, ['Ada Lovelace', 'Grace Hopper']);
  assert.equal(value.package.description, 'Line one\nLine two');
  assert.equal(value.package.literal, 'raw \\n text');
  assert.equal(value.dependencies.units, '^1.0');
  assert.deepEqual(value.dependencies.helpers, { path: '../helpers', version: '0.3' });
  assert.equal(value.dependencies.upstream.git, 'https://example.com/lib.git');
  assert.equal(value.toolchain.use, 'tiny@0.2.0');
  assert.deepEqual(value.toolchain.grant, ['execute']);
  assert.deepEqual(value.compiler.env, { A: 'b' });
  assert.throws(() => parseToml('[package\nname = "x"'), /TOML parse error/);
  assert.throws(() => parseToml('a = 1\na = 2'), /duplicate key/);
  const arrayTables = plain(parseToml(`
[[items]]
name = "one"
[[items]]
name = "two"
`));
  assert.deepEqual(arrayTables.items, [{ name: 'one' }, { name: 'two' }]);
});

test('semver parser and ordering match the Rust rules', () => {
  const order = ['1.0.0-alpha', '1.0.0-alpha.1', '1.0.0-beta', '1.0.0', '1.0.1', '1.1.0', '1.10.0', '2.0.0'];
  const parsed = order.map(parseVersion);
  for (let index = 0; index < parsed.length - 1; index += 1) {
    assert.ok(compareVersions(parsed[index], parsed[index + 1]) < 0, `${order[index]} < ${order[index + 1]}`);
  }
  assert.deepEqual(plain(parseVersion('v1.2')), { major: 1, minor: 2, patch: 0, prerelease: null });
  assert.equal(parseVersion('1.2.3+build.5').patch, 3);
  assert.equal(parseVersion('1.2.3-rc.1').prerelease, 'rc.1');
  for (const bad of ['', '1.2.3.4', '1.x.0', '1.2.3-', '1.2.3-a..b']) {
    assert.throws(() => parseVersion(bad), /invalid version|is not a number|empty/);
  }
});

test('package reader validates built archives and rejects tampering', async () => {
  const manifest = makeManifest({
    name: 'demo',
    version: '1.2.3',
    description: 'Demo package',
    dependencies: 'units = "^1.0"\nhelpers = { path = "../helpers" }\n',
  });
  const header = JSON.stringify({ format: 1, package: { name: 'demo', version: '1.2.3' }, items: [] });
  const archive = buildMPK({
    manifest,
    entries: {
      'README.md': '# Demo\n\nHello.\n',
      'docs/demo.md': '# Demo docs\n',
      'headers/demo.mh': header,
      'bytecode/lib.mbc': 'MORROWBC',
    },
  });
  const pkg = await readPackage(new Uint8Array(archive));
  await validatePackage(pkg);
  assert.equal(pkg.manifest.package.name, 'demo');
  assert.equal(pkg.manifest.package.version, '1.2.3');
  assert.deepEqual(pkg.manifest.dependencies.units, { version: '^1.0' });
  assert.deepEqual(pkg.manifest.dependencies.helpers, { path: '../helpers', representation: 'nested' });
  assert.deepEqual(pkg.entryPaths, ['README.md', 'bytecode/lib.mbc', 'docs/demo.md', 'headers/demo.mh', 'manifest']);
  assert.equal(await readTextEntry(pkg, 'README.md'), '# Demo\n\nHello.\n');
  assert.equal(await readTextEntry(pkg, 'missing'), null);

  const tampered = Buffer.from(archive);
  const position = tampered.indexOf(Buffer.from('MORROWBC'));
  assert.ok(position > 0);
  tampered[position] ^= 0xff;
  const broken = await readPackage(new Uint8Array(tampered));
  await assert.rejects(() => validatePackage(broken), /checksum mismatch/);

  const badMagic = Buffer.from(archive);
  badMagic[0] = 0;
  await assert.rejects(() => readPackage(new Uint8Array(badMagic)), /wrong magic/);
  await assert.rejects(() => readPackage(new Uint8Array(archive.subarray(0, 100))), /shorter than its header/);
});

test('package manifest validation rejects bad names, kinds and paths', () => {
  assert.throws(() => parseManifest(plain(parseToml(makeManifest({ name: '../evil' })))), /package name/);
  assert.throws(() => parseManifest(plain(parseToml(makeManifest({ name: 'demo', kind: 'plugin-magic' })))), /unknown package kind/);
  assert.throws(() => parseManifest(plain(parseToml(makeManifest({ name: 'demo', version: '1.x' })))), /not semver/);
  assert.throws(() => parseManifest(plain(parseToml('[package]\nname = "demo"\n'))), /string `version`/);
  const alias = parseManifest(plain(parseToml(makeManifest({ name: 'demo', kind: 'c-library' }))));
  assert.equal(alias.package.kind, 'native-library');
  for (const bad of ['../x', '/abs', 'a\\b', 'a//b', './a', '', 'a/\0b']) {
    assert.throws(() => validateRelativePath(bad), /path/);
  }
  validateRelativePath('docs/demo.md');
  validateRelativePath('a/b-c_d.txt');
  for (const bad of ['@morrow', '@morrow/', '@/gfx', '@morrow/gfx/more', '@morrow/..', '@morrow/a b', '@mor row/gfx', '@morrow/@gfx']) {
    assert.throws(() => parseManifest(plain(parseToml(makeManifest({ name: bad })))), /package name/);
  }
  for (const good of ['@morrow/gfx', '@morrow/gui', '@morrow/raylib', '@acme/a-b_c.d']) {
    assert.equal(parseManifest(plain(parseToml(makeManifest({ name: good })))).package.name, good);
  }
});

test('reader accepts a real archive and signature produced by the Morrow CLI', async () => {
  const archive = fs.readFileSync(path.join(HERE, 'fixtures', 'geometry-1.0.0.mpk.bin'));
  const signature = JSON.parse(
    fs.readFileSync(path.join(HERE, 'fixtures', 'geometry-1.0.0.mpk.sig.json'), 'utf8'),
  );
  const pkg = await readPackage(new Uint8Array(archive));
  await validatePackage(pkg);
  assert.equal(pkg.manifest.package.name, 'geometry');
  assert.equal(pkg.manifest.package.kind, 'library');
  assert.ok(pkg.entryPaths.includes('headers/geometry.mh'));
  const header = JSON.parse(await readTextEntry(pkg, 'headers/geometry.mh'));
  assert.equal(header.format, 1);
  assert.equal(sha256Hex(archive), signature.sha256);
  const message = `morrow-signature-v1\ngeometry\n1.0.0\n${signature.sha256}`;
  await verifyEd25519(signature.public_key, signature.signature, message);
  await assert.rejects(
    () => verifyEd25519(signature.public_key, signature.signature, 'morrow-signature-v1\ngeometry\n1.0.0\n' + '0'.repeat(64)),
    /signature does not match/,
  );
});

test('signatures and password hashing work with WebCrypto', async () => {
  const signer = makeSigner();
  const hash = 'ab'.repeat(32);
  const signature = signer.sign('demo', '1.0.0', hash);
  await verifyEd25519(signer.publicKeyHex, signature, `morrow-signature-v1\ndemo\n1.0.0\n${hash}`);
  await assert.rejects(
    () => verifyEd25519(signer.publicKeyHex, signature, `morrow-signature-v1\ndemo\n1.0.1\n${hash}`),
    /signature does not match/,
  );
  await assert.rejects(() => verifyEd25519('ff', signature, 'x'), /public key/);
  await assert.rejects(() => verifyEd25519(signer.publicKeyHex, '00', 'x'), /signature/);

  const salt = '00112233445566778899aabbccddeeff';
  const actual = await hashPassword('correct horse', salt);
  const expected = pbkdf2Sync(Buffer.from('correct horse', 'utf8'), Buffer.from(salt, 'hex'), 100000, 32, 'sha256').toString('hex');
  assert.equal(actual, expected);
  assert.ok(constantTimeEqual(actual, expected));
  assert.ok(!constantTimeEqual(actual, `${expected.slice(0, -2)}00`));
  assert.ok(!constantTimeEqual(actual, 'short'));
  assert.equal(utf8('abc').length, 3);
});
