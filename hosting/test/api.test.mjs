/* End-to-end test for the hosted website and registry Worker.
   Run against `npx wrangler dev --config hosting/wrangler.jsonc` (local D1/R2)
   or against a deployed site with MORROW_TEST_BASE=https://... */

import test from 'node:test';
import assert from 'node:assert/strict';
import { buildMPK, makeManifest, makeSigner, sha256Hex } from './helpers.mjs';

const BASE = (process.env.MORROW_TEST_BASE || 'http://127.0.0.1:8788').replace(/\/$/, '');

async function call(pathname, { method = 'GET', token, body, raw, headers = {} } = {}) {
  const finalHeaders = { ...headers };
  if (token) finalHeaders.Authorization = `Bearer ${token}`;
  let payload;
  if (raw !== undefined) payload = raw;
  else if (body !== undefined) {
    finalHeaders['Content-Type'] = 'application/json';
    payload = JSON.stringify(body);
  }
  const response = await fetch(`${BASE}${pathname}`, { method, headers: finalHeaders, body: payload });
  const buffer = Buffer.from(await response.arrayBuffer());
  const text = buffer.toString('utf8');
  let data = null;
  if (text) {
    try {
      data = JSON.parse(text);
    } catch {
      data = text;
    }
  }
  return { status: response.status, headers: response.headers, data, text, buffer };
}

test('Morrow website and hosted registry API', async (t) => {
  const run = `${Date.now().toString(36).slice(-5)}${Math.floor(Math.random() * 46656).toString(36).padStart(3, '0')}`;
  const alice = `alice_${run}`;
  const bob = `bob_${run}`;
  const carol = `carol_${run}`;
  const orgName = `studio_${run}`;
  const demoName = `demo_${run}`;
  const toolName = `tool_${run}`;
  const secretName = `secret_${run}`;
  const state = {};

  await t.test('static website, health, CORS and route errors', async () => {
    const home = await call('/');
    assert.equal(home.status, 200);
    assert.match(home.headers.get('content-type') || '', /text\/html/);
    assert.match(home.text, /<main id="main"/);
    const script = await call('/assets/app.js');
    assert.equal(script.status, 200);
    assert.match(script.text, /Morrow website single-page app/);
    const versions = await call('/data/versions.json');
    assert.equal(versions.status, 200);
    assert.equal(versions.data.schema, 'morrow-docs-versions-v1');
    const examples = await call('/data/examples.json');
    assert.equal(examples.status, 200);
    assert.equal(examples.data.schema, 'morrow-examples-v1');
    assert.ok(examples.data.examples.length >= 29);
    assert.ok(examples.data.examples.some((example) => example.name === 'hello' && example.source.includes('fn main')));
    const wasm = await call('/wasm/morrow.wasm');
    assert.equal(wasm.status, 200);
    assert.match(wasm.headers.get('content-type') || '', /application\/wasm/);
    assert.equal(wasm.buffer[0], 0x00);
    assert.equal(wasm.buffer[1], 0x61);
    assert.equal(wasm.buffer[2], 0x73);
    assert.equal(wasm.buffer[3], 0x6d);
    const monacoLoader = await call('/vendor/monaco/vs/loader.js');
    assert.equal(monacoLoader.status, 200);
    assert.match(monacoLoader.headers.get('content-type') || '', /javascript/);
    const monacoEditor = await call('/vendor/monaco/vs/editor/editor.main.js');
    assert.equal(monacoEditor.status, 200);
    assert.match(monacoEditor.text, /Version: 0\.52\.2/);
    const monacoWorker = await call('/vendor/monaco/worker.js');
    assert.equal(monacoWorker.status, 200);
    const playgroundWorker = await call('/assets/morrow-worker.js');
    assert.equal(playgroundWorker.status, 200);
    assert.match(playgroundWorker.headers.get('content-type') || '', /javascript/);
    assert.match(playgroundWorker.text, /importScripts\('morrow-wasm\.js'\)/);
    const spa = await call('/docs/overview');
    assert.equal(spa.status, 200);
    assert.match(spa.text, /<main id="main"/);

    const health = await call('/api/v1/health');
    assert.equal(health.status, 200);
    assert.deepEqual(health.data, { api: 'morrow-registry-v1', package_format: '1.0', status: 'ok' });
    assert.equal(health.headers.get('access-control-allow-origin'), '*');
    assert.equal(health.headers.get('x-content-type-options'), 'nosniff');
    const options = await call('/api/v1/packages', { method: 'OPTIONS' });
    assert.equal(options.status, 204);
    assert.match(options.headers.get('access-control-allow-methods') || '', /POST/);
    const missing = await call('/api/v1/does-not-exist');
    assert.equal(missing.status, 404);
    assert.equal(missing.data.error.code, 'not_found');
    assert.equal(missing.headers.get('access-control-allow-origin'), '*');
    const badJson = await call('/api/v1/accounts', {
      method: 'POST',
      raw: '{oops',
      headers: { 'Content-Type': 'application/json' },
    });
    assert.equal(badJson.status, 400);
    assert.equal(badJson.data.error.code, 'invalid');
    const empty = await call('/api/v1/packages');
    assert.equal(empty.status, 200);
    assert.ok(Array.isArray(empty.data.packages));
    assert.equal(typeof empty.data.total, 'number');
  });

  await t.test('accounts, tokens, sessions and profiles', async () => {
    const anonymous = await call('/api/v1/me');
    assert.equal(anonymous.status, 401);

    const registered = await call('/api/v1/accounts', {
      method: 'POST',
      body: { username: alice, password: 'password one', email: 'alice@example.org' },
    });
    assert.equal(registered.status, 201);
    assert.match(registered.data.token, /^morrow_[0-9a-f]{48}$/);
    assert.equal(registered.data.user.username, alice);
    assert.equal(registered.data.user.email, 'alice@example.org');
    assert.deepEqual(registered.data.user.organizations, []);
    state.aliceToken = registered.data.token;
    state.aliceInitialToken = registered.data.token;
    state.aliceInitialTokenId = registered.data.token_id;

    const duplicate = await call('/api/v1/accounts', { method: 'POST', body: { username: alice, password: 'password one' } });
    assert.equal(duplicate.status, 409);
    for (const bad of [
      { username: 'Bad Name', password: 'password one' },
      { username: 'admin', password: 'password one' },
      { username: alice, password: 'short' },
    ]) {
      const response = await call('/api/v1/accounts', { method: 'POST', body: bad });
      assert.equal(response.status, 400);
      assert.equal(response.data.error.code, 'invalid');
    }

    const bobAccount = await call('/api/v1/accounts', { method: 'POST', body: { username: bob, password: 'password two' } });
    assert.equal(bobAccount.status, 201);
    assert.equal(bobAccount.data.user.email, undefined);
    state.bobToken = bobAccount.data.token;
    const carolAccount = await call('/api/v1/accounts', { method: 'POST', body: { username: carol, password: 'password three' } });
    assert.equal(carolAccount.status, 201);
    state.carolToken = carolAccount.data.token;

    const wrongLogin = await call('/api/v1/login', { method: 'POST', body: { username: alice, password: 'wrong password' } });
    assert.equal(wrongLogin.status, 401);
    assert.match(wrongLogin.data.error.message, /wrong username or password/);
    const login = await call('/api/v1/login', { method: 'POST', body: { username: alice, password: 'password one' } });
    assert.equal(login.status, 200);
    assert.notEqual(login.data.token, registered.data.token);
    assert.equal(login.data.user.email, 'alice@example.org');
    state.aliceLoginTokenId = login.data.token_id;

    const ciToken = await call('/api/v1/tokens', {
      method: 'POST',
      body: { username: alice, password: 'password one', label: 'ci' },
    });
    assert.equal(ciToken.status, 201);
    state.ciToken = ciToken.data.token;
    state.ciTokenId = ciToken.data.token_id;

    const me = await call('/api/v1/me', { token: state.ciToken });
    assert.equal(me.status, 200);
    assert.equal(me.data.user.username, alice);
    assert.ok(me.data.tokens.some((token) => token.id === state.ciTokenId && token.label === 'ci'));
    assert.ok(me.data.tokens.every((token) => token.hash === undefined && token.token === undefined));
    assert.deepEqual(me.data.packages, []);
    assert.deepEqual(me.data.reports, []);

    const profile = await call('/api/v1/me', {
      method: 'PATCH',
      token: state.aliceToken,
      body: { display_name: ' Alice Example ', bio: 'Builds packages.' },
    });
    assert.equal(profile.status, 200);
    assert.equal(profile.data.display_name, 'Alice Example');
    assert.equal(profile.data.bio, 'Builds packages.');

    const publicProfile = await call(`/api/v1/users/${alice}`);
    assert.equal(publicProfile.status, 200);
    assert.equal(publicProfile.data.display_name, 'Alice Example');
    assert.equal(publicProfile.data.email, undefined);
    assert.deepEqual(publicProfile.data.organizations, []);
    const ownProfile = await call(`/api/v1/users/${alice}`, { token: state.aliceToken });
    assert.equal(ownProfile.data.email, 'alice@example.org');
    assert.equal((await call('/api/v1/users/nobody-here')).status, 404);

    const revoke = await call(`/api/v1/tokens/${state.ciTokenId}`, { method: 'DELETE', token: state.aliceToken });
    assert.equal(revoke.status, 200);
    assert.deepEqual(revoke.data, { revoked: state.ciTokenId });
    assert.equal((await call('/api/v1/me', { token: state.ciToken })).status, 401);
    const unknownRevoke = await call('/api/v1/tokens/deadbeef0000', { method: 'DELETE', token: state.aliceToken });
    assert.equal(unknownRevoke.status, 404);
    const crossRevoke = await call(`/api/v1/tokens/${state.aliceInitialTokenId}`, { method: 'DELETE', token: state.bobToken });
    assert.equal(crossRevoke.status, 404);
  });

  await t.test('publishing, search, package detail, versions and downloads', async () => {
    const signer = makeSigner();
    const manifest100 = makeManifest({
      name: demoName,
      version: '1.0.0',
      description: 'Demo package for the hosted registry tests',
      keywords: ['registry', `kw${run}`],
      homepage: 'https://example.org/demo',
      repository: 'https://github.com/example/demo',
      documentation: 'https://example.org/demo/docs',
    });
    const archive100 = buildMPK({
      manifest: manifest100,
      entries: {
        'README.md': '# Demo\n\nHello from the hosted registry.\n',
        [`docs/${demoName}.md`]: '# Demo 1.0.0\n\nGenerated API documentation.\n',
        [`headers/${demoName}.mh`]: JSON.stringify({ format: 1, package: { name: demoName, version: '1.0.0', kind: 'library' }, items: [] }),
        'bytecode/lib.mbc': 'MORROWBC',
      },
    });
    const sha100 = sha256Hex(archive100);
    const sig100 = signer.sign(demoName, '1.0.0', sha100);
    state.archive100 = archive100;
    state.sha100 = sha100;
    state.signer = signer;
    state.sig100 = sig100;

    const unsignedPublish = await call('/api/v1/packages', { method: 'POST', raw: archive100 });
    assert.equal(unsignedPublish.status, 401);
    const invalidPublish = await call('/api/v1/packages', {
      method: 'POST',
      token: state.aliceToken,
      raw: Buffer.from('not a package'),
    });
    assert.equal(invalidPublish.status, 400);
    assert.match(invalidPublish.data.error.message, /invalid package/);
    const badSignature = await call('/api/v1/packages', {
      method: 'POST',
      token: state.aliceToken,
      raw: archive100,
      headers: { 'X-Morrow-Public-Key': signer.publicKeyHex, 'X-Morrow-Signature': '00'.repeat(64) },
    });
    assert.equal(badSignature.status, 400);
    assert.match(badSignature.data.error.message, /invalid signature/);

    const published = await call('/api/v1/packages', {
      method: 'POST',
      token: state.aliceToken,
      raw: archive100,
      headers: { 'X-Morrow-Public-Key': signer.publicKeyHex, 'X-Morrow-Signature': sig100, 'Content-Type': 'application/octet-stream' },
    });
    assert.equal(published.status, 201);
    assert.deepEqual(published.data, {
      name: demoName,
      version: '1.0.0',
      sha256: sha100,
      size: archive100.length,
      published: true,
      signed: true,
    });

    const duplicate = await call('/api/v1/packages', { method: 'POST', token: state.aliceToken, raw: archive100 });
    assert.equal(duplicate.status, 409);
    assert.match(duplicate.data.error.message, /immutable/);

    const archive110 = buildMPK({
      manifest: makeManifest({ name: demoName, version: '1.1.0', description: 'Demo package for the hosted registry tests' }),
      entries: { 'README.md': '# Demo 1.1.0\n', [`docs/${demoName}.md`]: '# Demo 1.1.0 docs\n' },
    });
    const forbiddenPublish = await call('/api/v1/packages', { method: 'POST', token: state.bobToken, raw: archive110 });
    assert.equal(forbiddenPublish.status, 403);
    assert.match(forbiddenPublish.data.error.message, /not an owner/);

    const search = await call(`/api/v1/packages?q=demo_${run}`);
    assert.equal(search.status, 200);
    assert.equal(search.data.total, 1);
    const summary = search.data.packages[0];
    assert.equal(summary.name, demoName);
    assert.equal(summary.latest_version, '1.0.0');
    assert.equal(summary.signed, true);
    assert.equal(summary.versions, 1);
    assert.equal(summary.kind, 'library');
    assert.deepEqual(summary.owners, [alice]);
    assert.equal(summary.private, false);
    assert.equal(summary.description, 'Demo package for the hosted registry tests');
    assert.deepEqual(summary.categories, ['tools']);
    assert.ok(summary.keywords.includes(`kw${run}`));
    assert.equal((await call(`/api/v1/packages?keyword=kw${run}`)).data.total, 1);
    assert.equal((await call('/api/v1/packages?category=tools&kind=library')).data.packages.some((pkg) => pkg.name === demoName), true);
    assert.equal((await call('/api/v1/packages?kind=toolchain')).data.packages.some((pkg) => pkg.name === demoName), false);
    assert.equal((await call(`/api/v1/packages?owner=${alice}`)).data.packages.some((pkg) => pkg.name === demoName), true);
    assert.equal((await call(`/api/v1/packages?owner=${bob}`)).data.packages.some((pkg) => pkg.name === demoName), false);
    assert.equal((await call(`/api/v1/packages?q=demo_${run}&limit=0`)).data.packages.length, 0);
    assert.equal((await call(`/api/v1/packages?q=nomatchxyz`)).data.total, 0);

    const qualifiedName = `@morrow/qualified_${run}`;
    const qualifiedArchive = buildMPK({
      manifest: makeManifest({ name: qualifiedName, version: '0.1.0', kind: 'library', description: 'Qualified test package' }),
      entries: {
        'README.md': '# Qualified\n',
        [`docs/${qualifiedName}.md`]: '# Qualified docs\n',
        [`headers/${qualifiedName}.mh`]: JSON.stringify({ format: 1, package: { name: qualifiedName, version: '0.1.0', kind: 'library' }, items: [] }),
      },
    });
    const qualifiedPublished = await call('/api/v1/packages', { method: 'POST', token: state.aliceToken, raw: qualifiedArchive });
    assert.equal(qualifiedPublished.status, 201);
    assert.equal(qualifiedPublished.data.name, qualifiedName);
    state.qualifiedName = qualifiedName;
    const qualifiedDetail = await call(`/api/v1/packages/${encodeURIComponent(qualifiedName)}`);
    assert.equal(qualifiedDetail.status, 200);
    assert.equal(qualifiedDetail.data.name, qualifiedName);
    assert.equal(qualifiedDetail.data.readme, '# Qualified\n');
    assert.equal(qualifiedDetail.data.docs_markdown, '# Qualified docs\n');
    assert.equal(qualifiedDetail.data.api_header.format, 1);
    const qualifiedDownload = await call(`/api/v1/packages/${encodeURIComponent(qualifiedName)}/download`);
    assert.equal(qualifiedDownload.status, 200);
    assert.equal(Buffer.compare(qualifiedDownload.buffer, qualifiedArchive), 0);
    assert.equal((await call(`/api/v1/packages?q=${encodeURIComponent(qualifiedName)}`)).data.packages.some((pkg) => pkg.name === qualifiedName), true);

    const detail = await call(`/api/v1/packages/${demoName}`);
    assert.equal(detail.status, 200);
    assert.equal(detail.data.name, demoName);
    assert.equal(detail.data.license, 'MIT');
    assert.deepEqual(detail.data.authors, ['Alice']);
    assert.equal(detail.data.homepage, 'https://example.org/demo');
    assert.equal(detail.data.repository, 'https://github.com/example/demo');
    assert.equal(detail.data.documentation, 'https://example.org/demo/docs');
    assert.equal(detail.data.readme, '# Demo\n\nHello from the hosted registry.\n');
    assert.match(detail.data.docs_markdown, /Generated API documentation/);
    assert.equal(detail.data.api_header.format, 1);
    assert.equal(detail.data.all_versions.length, 1);
    assert.ok(detail.data.entry_paths.includes('README.md'));
    assert.ok(detail.data.entry_paths.includes('manifest'));
    assert.ok(detail.data.entry_paths.includes('headers/' + demoName + '.mh'));
    assert.equal(detail.data.toolchain, undefined);

    const version = await call(`/api/v1/packages/${demoName}/1.0.0`);
    assert.equal(version.status, 200);
    assert.equal(version.data.sha256, sha100);
    assert.equal(version.data.size, archive100.length);
    assert.equal(version.data.yanked, false);
    assert.equal(version.data.yank_reason, null);
    assert.equal(version.data.published_by, alice);
    assert.deepEqual(version.data.dependencies, {});
    assert.equal(version.data.private, false);
    assert.equal(version.data.kind, 'library');
    assert.equal(version.data.download_url, `/api/v1/packages/${demoName}/1.0.0/download`);
    assert.equal(version.data.signature.format, 'morrow-signature-v1');
    assert.equal(version.data.signature.package, demoName);
    assert.equal(version.data.signature.version, '1.0.0');
    assert.equal(version.data.signature.sha256, sha100);
    assert.equal(version.data.signature.public_key, signer.publicKeyHex);
    assert.equal(version.data.signature.signature, sig100);
    assert.equal(version.data.signature.publisher, alice);

    const download = await call(`/api/v1/packages/${demoName}/1.0.0/download`);
    assert.equal(download.status, 200);
    assert.equal(download.headers.get('content-type'), 'application/octet-stream');
    assert.match(download.headers.get('content-disposition') || '', new RegExp(`filename="${demoName}-1\\.0\\.0\\.mpk"`));
    assert.equal(download.headers.get('x-checksum-sha256'), sha100);
    assert.equal(download.headers.get('x-morrow-public-key'), signer.publicKeyHex);
    assert.equal(download.headers.get('x-morrow-signature'), sig100);
    assert.equal(Buffer.compare(download.buffer, archive100), 0);
    const latestDownload = await call(`/api/v1/packages/${demoName}/download`);
    assert.equal(latestDownload.status, 200);
    assert.equal(Buffer.compare(latestDownload.buffer, archive100), 0);
    const head = await call(`/api/v1/packages/${demoName}/1.0.0/download`, { method: 'HEAD' });
    assert.equal(head.status, 200);
    assert.equal(head.buffer.length, 0);
    assert.equal(head.headers.get('content-length'), String(archive100.length));
    assert.equal(head.headers.get('x-checksum-sha256'), sha100);

    const archive110Signed = await call('/api/v1/packages', { method: 'POST', token: state.aliceToken, raw: archive110 });
    assert.equal(archive110Signed.status, 201);
    assert.equal(archive110Signed.data.signed, false);
    assert.equal(archive110Signed.data.version, '1.1.0');
    state.archive110 = archive110;
    const detail110 = await call(`/api/v1/packages/${demoName}`);
    assert.equal(detail110.data.latest_version, '1.1.0');
    assert.equal(detail110.data.signed, false);
    assert.deepEqual(detail110.data.all_versions.map((entry) => entry.version), ['1.1.0', '1.0.0']);
    assert.ok(detail110.data.downloads >= 3);
    assert.equal(detail110.data.readme, '# Demo 1.1.0\n');
    assert.equal((await call(`/api/v1/packages/${demoName}/1.1.0`)).data.signature, null);
    const latest110 = await call(`/api/v1/packages/${demoName}/download`);
    assert.equal(Buffer.compare(latest110.buffer, archive110), 0);
    assert.equal(latest110.headers.get('x-morrow-signature'), null);
  });

  await t.test('toolchain packages expose parsed toolchain metadata', async () => {
    const toolchainToml = `[toolchain]
name = "tiny"
version = "0.2.0"
kind = "script"
description = "Tiny test toolchain"
hosts = ["linux-x86_64"]
targets = ["linux-x86_64", "windows-x86_64"]
permissions = ["execute"]

[compiler]
kind = "script"
command = "bin/compile.sh"

[vm]
kind = "command"
command = "bin/run.sh"
`;
    const archive = buildMPK({
      manifest: makeManifest({ name: toolName, version: '0.2.0', kind: 'toolchain', description: 'Tiny test toolchain' }),
      entries: {
        'toolchain.toml': toolchainToml,
        'bin/compile.sh': '#!/bin/sh\nexit 0\n',
        'bin/run.sh': '#!/bin/sh\nexit 0\n',
      },
    });
    const published = await call('/api/v1/packages', { method: 'POST', token: state.aliceToken, raw: archive });
    assert.equal(published.status, 201);
    const detail = await call(`/api/v1/packages/${toolName}`);
    assert.equal(detail.status, 200);
    assert.equal(detail.data.kind, 'toolchain');
    assert.equal(detail.data.toolchain.toolchain.name, 'tiny');
    assert.equal(detail.data.toolchain.toolchain.version, '0.2.0');
    assert.deepEqual(detail.data.toolchain.toolchain.hosts, ['linux-x86_64']);
    assert.deepEqual(detail.data.toolchain.toolchain.permissions, ['execute']);
    assert.equal(detail.data.toolchain.compiler.command, 'bin/compile.sh');
    assert.equal(detail.data.toolchain.vm.kind, 'command');
    assert.equal((await call(`/api/v1/packages/${toolName}/0.2.0`)).data.kind, 'toolchain');
  });

  await t.test('yanking hides a version from latest but keeps downloads', async () => {
    const archive200 = buildMPK({
      manifest: makeManifest({ name: demoName, version: '2.0.0', description: 'Demo 2.0.0' }),
      entries: { 'README.md': '# Demo 2.0.0\n' },
    });
    state.archive200 = archive200;
    const published = await call('/api/v1/packages', { method: 'POST', token: state.aliceToken, raw: archive200 });
    assert.equal(published.status, 201);

    const bobYank = await call(`/api/v1/packages/${demoName}/2.0.0/yank`, { method: 'POST', token: state.bobToken, body: { reason: 'nope' } });
    assert.equal(bobYank.status, 403);
    const noReason = await call(`/api/v1/packages/${demoName}/2.0.0/yank`, { method: 'POST', token: state.aliceToken, body: { reason: '   ' } });
    assert.equal(noReason.status, 400);
    const missingReason = await call(`/api/v1/packages/${demoName}/2.0.0/yank`, { method: 'POST', token: state.aliceToken, body: {} });
    assert.equal(missingReason.status, 400);
    const unknownVersion = await call(`/api/v1/packages/${demoName}/9.9.9/yank`, { method: 'POST', token: state.aliceToken, body: { reason: 'x' } });
    assert.equal(unknownVersion.status, 404);

    const yank110 = await call(`/api/v1/packages/${demoName}/1.1.0/yank`, {
      method: 'POST',
      token: state.aliceToken,
      body: { reason: 'Broken release' },
    });
    assert.equal(yank110.status, 200);
    assert.equal(yank110.data.yanked, true);
    assert.equal(yank110.data.yank_reason, 'Broken release');
    const yank200 = await call(`/api/v1/packages/${demoName}/2.0.0/yank`, {
      method: 'POST',
      token: state.aliceToken,
      body: { reason: 'Superseded' },
    });
    assert.equal(yank200.status, 200);

    const detail = await call(`/api/v1/packages/${demoName}`);
    assert.equal(detail.data.latest_version, '1.0.0');
    assert.equal(detail.data.signed, true);
    assert.equal(detail.data.versions, 3);
    assert.deepEqual(detail.data.all_versions.map((entry) => entry.version), ['2.0.0', '1.1.0', '1.0.0']);
    assert.equal(detail.data.all_versions[0].yanked, true);
    assert.equal(detail.data.all_versions[0].yank_reason, 'Superseded');
    const latest = await call(`/api/v1/packages/${demoName}/download`);
    assert.equal(Buffer.compare(latest.buffer, state.archive100), 0);
    const stillThere = await call(`/api/v1/packages/${demoName}/1.1.0/download`);
    assert.equal(stillThere.status, 200);
    assert.equal(Buffer.compare(stillThere.buffer, state.archive110), 0);
    const version = await call(`/api/v1/packages/${demoName}/2.0.0`);
    assert.equal(version.data.yanked, true);
    assert.equal(version.data.yank_reason, 'Superseded');
  });

  await t.test('owners can be added and removed with safeguards', async () => {
    const addBob = await call(`/api/v1/packages/${demoName}/owners`, {
      method: 'POST',
      token: state.aliceToken,
      body: { action: 'add', user: bob },
    });
    assert.equal(addBob.status, 200);
    assert.deepEqual(addBob.data, { name: demoName, owners: [alice, bob] });
    const unknownOwner = await call(`/api/v1/packages/${demoName}/owners`, {
      method: 'POST',
      token: state.aliceToken,
      body: { action: 'add', user: 'missing-user-xyz' },
    });
    assert.equal(unknownOwner.status, 404);
    const badAction = await call(`/api/v1/packages/${demoName}/owners`, {
      method: 'POST',
      token: state.aliceToken,
      body: { action: 'transfer', user: bob },
    });
    assert.equal(badAction.status, 400);

    const archive150 = buildMPK({
      manifest: makeManifest({ name: demoName, version: '1.5.0', description: 'Demo 1.5.0' }),
      entries: { 'README.md': '# Demo 1.5.0\n' },
    });
    const bobPublish = await call('/api/v1/packages', { method: 'POST', token: state.bobToken, raw: archive150 });
    assert.equal(bobPublish.status, 201);
    assert.equal(bobPublish.data.signed, false);
    const detail150 = await call(`/api/v1/packages/${demoName}`);
    assert.equal(detail150.data.latest_version, '1.5.0');
    assert.equal(detail150.data.versions, 4);

    const removeAlice = await call(`/api/v1/packages/${demoName}/owners`, {
      method: 'POST',
      token: state.bobToken,
      body: { action: 'remove', user: alice },
    });
    assert.equal(removeAlice.status, 200);
    assert.deepEqual(removeAlice.data.owners, [bob]);
    const aliceYankAfterRemoval = await call(`/api/v1/packages/${demoName}/1.0.0/yank`, {
      method: 'POST',
      token: state.aliceToken,
      body: { reason: 'should fail' },
    });
    assert.equal(aliceYankAfterRemoval.status, 403);
    const removeLast = await call(`/api/v1/packages/${demoName}/owners`, {
      method: 'POST',
      token: state.bobToken,
      body: { action: 'remove', user: bob },
    });
    assert.equal(removeLast.status, 400);
    assert.match(removeLast.data.error.message, /at least one owner/);
    const addAlice = await call(`/api/v1/packages/${demoName}/owners`, {
      method: 'POST',
      token: state.bobToken,
      body: { action: 'add', user: alice },
    });
    assert.equal(addAlice.status, 200);
    assert.deepEqual(addAlice.data.owners, [bob, alice]);
  });

  await t.test('private packages stay visible only to owners', async () => {
    const archive = buildMPK({
      manifest: makeManifest({ name: secretName, version: '0.1.0', isPrivate: true, description: 'Private package' }),
      entries: { 'README.md': '# Secret\n' },
    });
    state.secretArchive = archive;
    const published = await call('/api/v1/packages', { method: 'POST', token: state.aliceToken, raw: archive });
    assert.equal(published.status, 201);
    assert.equal((await call(`/api/v1/packages?q=${secretName}`)).data.total, 0);
    assert.equal((await call(`/api/v1/packages?q=${secretName}`, { token: state.aliceToken })).data.total, 1);
    assert.equal((await call(`/api/v1/packages?q=${secretName}`, { token: state.bobToken })).data.total, 0);
    assert.equal((await call(`/api/v1/packages/${secretName}`)).status, 404);
    assert.equal((await call(`/api/v1/packages/${secretName}`, { token: state.bobToken })).status, 404);
    const own = await call(`/api/v1/packages/${secretName}`, { token: state.aliceToken });
    assert.equal(own.status, 200);
    assert.equal(own.data.private, true);
    assert.equal((await call(`/api/v1/packages/${secretName}/download`)).status, 404);
    assert.equal((await call(`/api/v1/packages/${secretName}/download`, { token: state.bobToken })).status, 404);
    const download = await call(`/api/v1/packages/${secretName}/download`, { token: state.aliceToken });
    assert.equal(download.status, 200);
    assert.equal(Buffer.compare(download.buffer, archive), 0);
    const report = await call('/api/v1/reports', {
      method: 'POST',
      body: { package: secretName, message: 'Cannot see this.' },
    });
    assert.equal(report.status, 404);
  });

  await t.test('organizations act as publishers and members get access', async () => {
    const anonymous = await call('/api/v1/orgs', { method: 'POST', body: { name: orgName } });
    assert.equal(anonymous.status, 401);
    const invalid = await call('/api/v1/orgs', { method: 'POST', token: state.aliceToken, body: { name: 'Bad Org' } });
    assert.equal(invalid.status, 400);
    const created = await call('/api/v1/orgs', {
      method: 'POST',
      token: state.aliceToken,
      body: { name: orgName, display_name: 'Studio' },
    });
    assert.equal(created.status, 201);
    assert.equal(created.data.name, orgName);
    assert.equal(created.data.display_name, 'Studio');
    assert.equal(created.data.created_by, alice);
    assert.deepEqual(created.data.members, [alice]);
    assert.equal((await call('/api/v1/orgs', { method: 'POST', token: state.aliceToken, body: { name: orgName } })).status, 409);
    assert.equal((await call('/api/v1/orgs', { method: 'POST', token: state.aliceToken, body: { name: bob } })).status, 409);

    const info = await call(`/api/v1/orgs/${orgName}`);
    assert.equal(info.status, 200);
    assert.equal(info.data.organization.name, orgName);
    assert.deepEqual(info.data.packages, []);
    assert.equal((await call('/api/v1/orgs/missing-org-xyz')).status, 404);

    const bobAddsHimself = await call(`/api/v1/orgs/${orgName}/members`, {
      method: 'POST',
      token: state.bobToken,
      body: { action: 'add', user: bob },
    });
    assert.equal(bobAddsHimself.status, 403);
    const addBob = await call(`/api/v1/orgs/${orgName}/members`, {
      method: 'POST',
      token: state.aliceToken,
      body: { action: 'add', user: bob },
    });
    assert.equal(addBob.status, 200);
    assert.deepEqual(addBob.data.members, [alice, bob]);
    const addMissing = await call(`/api/v1/orgs/${orgName}/members`, {
      method: 'POST',
      token: state.aliceToken,
      body: { action: 'add', user: 'missing-user-xyz' },
    });
    assert.equal(addMissing.status, 404);
    const removeCreator = await call(`/api/v1/orgs/${orgName}/members`, {
      method: 'POST',
      token: state.aliceToken,
      body: { action: 'remove', user: alice },
    });
    assert.equal(removeCreator.status, 400);
    const badAction = await call(`/api/v1/orgs/${orgName}/members`, {
      method: 'POST',
      token: state.aliceToken,
      body: { action: 'promote', user: bob },
    });
    assert.equal(badAction.status, 400);
    const carolEdit = await call(`/api/v1/orgs/${orgName}/members`, {
      method: 'POST',
      token: state.carolToken,
      body: { action: 'add', user: carol },
    });
    assert.equal(carolEdit.status, 403);

    const addOrgOwner = await call(`/api/v1/packages/${secretName}/owners`, {
      method: 'POST',
      token: state.aliceToken,
      body: { action: 'add', user: orgName },
    });
    assert.equal(addOrgOwner.status, 200);
    assert.deepEqual(addOrgOwner.data.owners, [alice, orgName]);
    const bobSecret = await call(`/api/v1/packages/${secretName}`, { token: state.bobToken });
    assert.equal(bobSecret.status, 200);
    const bobYank = await call(`/api/v1/packages/${secretName}/0.1.0/yank`, {
      method: 'POST',
      token: state.bobToken,
      body: { reason: 'Organization test' },
    });
    assert.equal(bobYank.status, 200);

    const addOrgTopublic = await call(`/api/v1/packages/${demoName}/owners`, {
      method: 'POST',
      token: state.bobToken,
      body: { action: 'add', user: orgName },
    });
    assert.equal(addOrgTopublic.status, 200);
    const orgInfo = await call(`/api/v1/orgs/${orgName}`);
    assert.deepEqual(orgInfo.data.packages.map((pkg) => pkg.name), [demoName]);
    assert.equal(orgInfo.data.packages[0].name, demoName);

    const aliceProfile = await call(`/api/v1/users/${alice}`);
    assert.ok(aliceProfile.data.organization_details.some((org) => org.name === orgName));
    const bobProfile = await call(`/api/v1/users/${bob}`);
    assert.ok(bobProfile.data.organization_details.some((org) => org.name === orgName));

    const bobLeaves = await call(`/api/v1/orgs/${orgName}/members`, {
      method: 'POST',
      token: state.bobToken,
      body: { action: 'remove', user: bob },
    });
    assert.equal(bobLeaves.status, 200);
    assert.deepEqual(bobLeaves.data.members, [alice]);
    assert.equal((await call(`/api/v1/packages/${secretName}`, { token: state.bobToken })).status, 404);
    state.orgName = orgName;
  });

  await t.test('reports, resolution and final account views', async () => {
    const report = await call('/api/v1/reports', {
      method: 'POST',
      body: { package: demoName, version: '1.0.0', message: 'This looks broken' },
    });
    assert.equal(report.status, 201);
    assert.equal(report.data.package, demoName);
    assert.equal(report.data.version, '1.0.0');
    assert.equal(report.data.message, 'This looks broken');
    assert.equal(report.data.reporter, undefined);
    assert.equal(report.data.resolved, false);
    state.reportId = report.data.id;

    const short = await call('/api/v1/reports', { method: 'POST', body: { package: demoName, message: 'bad' } });
    assert.equal(short.status, 400);
    const unknownPackage = await call('/api/v1/reports', { method: 'POST', body: { package: 'missing-pkg-xyz', message: 'Broken thing' } });
    assert.equal(unknownPackage.status, 404);
    const unknownVersion = await call('/api/v1/reports', {
      method: 'POST',
      body: { package: demoName, version: '9.9.9', message: 'Broken thing' },
    });
    assert.equal(unknownVersion.status, 404);

    assert.equal((await call('/api/v1/reports')).status, 401);
    const list = await call('/api/v1/reports', { token: state.aliceToken });
    assert.equal(list.status, 200);
    assert.ok(list.data.reports.some((item) => item.id === state.reportId && item.resolved === false));

    const carolResolve = await call(`/api/v1/reports/${state.reportId}/resolve`, { method: 'POST', token: state.carolToken });
    assert.equal(carolResolve.status, 403);
    const resolve = await call(`/api/v1/reports/${state.reportId}/resolve`, { method: 'POST', token: state.aliceToken });
    assert.equal(resolve.status, 200);
    assert.equal(resolve.data.resolved, true);
    const resolveAgain = await call(`/api/v1/reports/${state.reportId}/resolve`, { method: 'POST', token: state.bobToken });
    assert.equal(resolveAgain.status, 200);
    const missingResolve = await call('/api/v1/reports/deadbeef00000000/resolve', { method: 'POST', token: state.aliceToken });
    assert.equal(missingResolve.status, 404);

    const second = await call('/api/v1/reports', { method: 'POST', body: { package: demoName, message: 'Another problem here' } });
    assert.equal(second.status, 201);
    assert.equal(second.data.version, undefined);
    const resolveSecond = await call(`/api/v1/reports/${second.data.id}/resolve`, { method: 'POST', token: state.bobToken });
    assert.equal(resolveSecond.status, 200);

    const me = await call('/api/v1/me', { token: state.aliceToken });
    assert.equal(me.status, 200);
    assert.equal(me.data.user.username, alice);
    assert.equal(me.data.user.display_name, 'Alice Example');
    assert.ok(me.data.user.organizations.includes(state.orgName));
    assert.deepEqual(me.data.packages.map((pkg) => pkg.name).sort(), [demoName, secretName, state.qualifiedName, toolName].sort());
    assert.ok(me.data.reports.some((item) => item.id === state.reportId && item.resolved === true));
    assert.ok(me.data.tokens.length >= 2);
    assert.ok(me.data.tokens.every((token) => token.label && token.id && token.created_at));

    const profile = await call(`/api/v1/users/${alice}`);
    assert.equal(profile.status, 200);
    assert.deepEqual(profile.data.packages.map((pkg) => pkg.name).sort(), [demoName, state.qualifiedName, toolName].sort());
    assert.equal(profile.data.packages.some((pkg) => pkg.name === secretName), false);
    assert.ok(profile.data.organization_details.some((org) => org.name === state.orgName));

    const bobPackages = await call('/api/v1/me', { token: state.bobToken });
    assert.equal(bobPackages.status, 200);
    assert.ok(bobPackages.data.packages.some((pkg) => pkg.name === demoName));
    assert.equal(bobPackages.data.packages.some((pkg) => pkg.name === secretName), false);
  });
});
