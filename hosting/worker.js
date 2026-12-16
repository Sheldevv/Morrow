/* Morrow website and package registry Worker for FreeBuff Sites.
   Serves the static site from the ASSETS binding and the `/api/v1` registry
   API from D1 (metadata) and R2 (`.mpk` archives). The API matches
   crates/morrow-registry so the Morrow CLI can publish and install against the
   hosted site. */

import {
  API_VERSION,
  PACKAGE_FORMAT,
  RegistryError,
  createOrganization,
  createTokenFor,
  downloadPackage,
  editOrganizationMembers,
  editOwners,
  ensureSchema,
  getMe,
  login,
  organizationInfo,
  packageDetail,
  publishPackage,
  registerAccount,
  reportsForOwner,
  resolveReport,
  revokeToken,
  searchPackages,
  submitReport,
  updateProfile,
  userProfile,
  versionDetail,
  yankVersion,
} from './registry.js';

const CORS_HEADERS = {
  'Access-Control-Allow-Origin': '*',
  'Access-Control-Allow-Headers': 'Authorization, Content-Type, X-Morrow-Signature, X-Morrow-Public-Key',
  'Access-Control-Allow-Methods': 'GET, HEAD, POST, PUT, PATCH, DELETE, OPTIONS',
  'Access-Control-Expose-Headers': 'X-Checksum-Sha256, X-Morrow-Public-Key, X-Morrow-Signature, Content-Disposition',
  'X-Content-Type-Options': 'nosniff',
};

function apiHeaders(extra = {}) {
  return new Headers({ ...CORS_HEADERS, ...extra });
}

function jsonResponse(status, value) {
  return new Response(JSON.stringify(value), {
    status,
    headers: apiHeaders({ 'Content-Type': 'application/json' }),
  });
}

function errorResponse(error) {
  return jsonResponse(error.status, { error: { code: error.code, message: error.message } });
}

function bearerToken(request) {
  const header = request.headers.get('authorization');
  if (!header) return '';
  const match = /^Bearer\s+(\S.*)$/i.exec(header.trim());
  return match ? match[1].trim() : '';
}

async function readJson(request) {
  let text;
  try {
    text = await request.text();
  } catch {
    throw new RegistryError(400, 'invalid', 'cannot read the request body');
  }
  if (text.trim() === '') throw new RegistryError(400, 'invalid', 'the request body must be JSON');
  let value;
  try {
    value = JSON.parse(text);
  } catch {
    throw new RegistryError(400, 'invalid', 'the request body is not valid JSON');
  }
  if (value === null || typeof value !== 'object' || Array.isArray(value)) {
    throw new RegistryError(400, 'invalid', 'the request body must be a JSON object');
  }
  return value;
}

function fieldString(body, key, optional = false) {
  const value = body[key];
  if (value === undefined || value === null) {
    if (optional) return undefined;
    throw new RegistryError(400, 'invalid', `field \`${key}\` is required`);
  }
  if (typeof value !== 'string') {
    throw new RegistryError(400, 'invalid', `field \`${key}\` must be a string`);
  }
  return value;
}

function decodeSegment(segment) {
  try {
    return decodeURIComponent(segment);
  } catch {
    return segment;
  }
}

function limitValue(raw) {
  if (raw === null || raw === undefined) return undefined;
  if (!/^[0-9]+$/.test(raw)) return undefined;
  const value = Number(raw);
  return Number.isSafeInteger(value) ? value : undefined;
}

function queryValue(url, name) {
  const value = url.searchParams.get(name);
  return value === null ? undefined : value;
}

async function downloadResponse(env, request, token, name, version) {
  const { bytes, record } = await downloadPackage(env, token, name, version);
  const headers = apiHeaders({
    'Content-Type': 'application/octet-stream',
    'Content-Disposition': `attachment; filename="${name}-${record.version}.mpk"`,
    'Content-Length': String(bytes.byteLength),
    'X-Checksum-Sha256': record.sha256,
  });
  if (record.signature) {
    headers.set('X-Morrow-Public-Key', record.signature.public_key);
    headers.set('X-Morrow-Signature', record.signature.signature);
  }
  return new Response(request.method === 'HEAD' ? null : bytes, { status: 200, headers });
}

async function handleApi(request, env, url) {
  if (request.method === 'OPTIONS') {
    return new Response(null, { status: 204, headers: apiHeaders() });
  }
  const segments = url.pathname.split('/').filter(Boolean).map(decodeSegment);
  if (segments.length < 2 || segments[0] !== 'api' || segments[1] !== 'v1') {
    throw new RegistryError(404, 'not_found', `no API route for \`${url.pathname}\``);
  }
  const route = segments.slice(2);
  const method = request.method === 'HEAD' ? 'GET' : request.method;
  const token = bearerToken(request);

  if (method === 'GET' && route.length === 1 && route[0] === 'health') {
    return jsonResponse(200, { api: API_VERSION, package_format: PACKAGE_FORMAT, status: 'ok' });
  }

  await ensureSchema(env);

  // Accounts and tokens
  if (method === 'POST' && route.length === 1 && route[0] === 'accounts') {
    const body = await readJson(request);
    const username = fieldString(body, 'username');
    const password = fieldString(body, 'password');
    const email = fieldString(body, 'email', true);
    return jsonResponse(201, await registerAccount(env, username, password, email));
  }
  if (method === 'POST' && route.length === 1 && route[0] === 'login') {
    const body = await readJson(request);
    const username = fieldString(body, 'username');
    const password = fieldString(body, 'password');
    return jsonResponse(200, await login(env, username, password));
  }
  if (method === 'POST' && route.length === 1 && route[0] === 'tokens') {
    const body = await readJson(request);
    const username = fieldString(body, 'username');
    const password = fieldString(body, 'password');
    const label = fieldString(body, 'label', true) ?? '';
    return jsonResponse(201, await createTokenFor(env, username, password, label));
  }
  if (method === 'DELETE' && route.length === 2 && route[0] === 'tokens') {
    return jsonResponse(200, await revokeToken(env, token, route[1]));
  }
  if (method === 'GET' && route.length === 1 && route[0] === 'me') {
    return jsonResponse(200, await getMe(env, token));
  }
  if (method === 'PATCH' && route.length === 1 && route[0] === 'me') {
    const body = await readJson(request);
    const displayName = fieldString(body, 'display_name', true);
    const bio = fieldString(body, 'bio', true);
    return jsonResponse(200, await updateProfile(env, token, displayName, bio));
  }
  if (method === 'GET' && route.length === 2 && route[0] === 'users') {
    return jsonResponse(200, await userProfile(env, token, route[1]));
  }

  // Organizations
  if (method === 'POST' && route.length === 1 && route[0] === 'orgs') {
    const body = await readJson(request);
    const name = fieldString(body, 'name');
    const displayName = fieldString(body, 'display_name', true);
    return jsonResponse(201, await createOrganization(env, token, name, displayName));
  }
  if (method === 'GET' && route.length === 2 && route[0] === 'orgs') {
    return jsonResponse(200, await organizationInfo(env, route[1]));
  }
  if (method === 'POST' && route.length === 3 && route[0] === 'orgs' && route[2] === 'members') {
    const body = await readJson(request);
    const action = fieldString(body, 'action');
    const user = fieldString(body, 'user');
    return jsonResponse(200, await editOrganizationMembers(env, token, route[1], action, user));
  }

  // Packages
  if (method === 'GET' && route.length === 1 && route[0] === 'packages') {
    const query = {
      q: url.searchParams.get('q') || '',
      kind: queryValue(url, 'kind'),
      category: queryValue(url, 'category'),
      keyword: queryValue(url, 'keyword'),
      owner: queryValue(url, 'owner'),
      limit: limitValue(url.searchParams.get('limit')),
    };
    return jsonResponse(200, await searchPackages(env, token, query));
  }
  if (method === 'POST' && route.length === 1 && route[0] === 'packages') {
    const result = await publishPackage(env, request, token);
    return jsonResponse(201, {
      name: result.name,
      version: result.version,
      sha256: result.sha256,
      size: result.size,
      published: true,
      signed: result.signed,
    });
  }
  if (method === 'GET' && route.length === 2 && route[0] === 'packages') {
    return jsonResponse(200, await packageDetail(env, token, route[1]));
  }
  if (method === 'GET' && route.length === 3 && route[0] === 'packages' && route[2] === 'download') {
    return await downloadResponse(env, request, token, route[1], null);
  }
  if (method === 'GET' && route.length === 3 && route[0] === 'packages') {
    return jsonResponse(200, await versionDetail(env, token, route[1], route[2]));
  }
  if (method === 'GET' && route.length === 4 && route[0] === 'packages' && route[3] === 'download') {
    return await downloadResponse(env, request, token, route[1], route[2]);
  }
  if (method === 'POST' && route.length === 4 && route[0] === 'packages' && route[3] === 'yank') {
    const body = await readJson(request);
    const reason = fieldString(body, 'reason');
    return jsonResponse(200, await yankVersion(env, token, route[1], route[2], reason));
  }
  if (method === 'POST' && route.length === 3 && route[0] === 'packages' && route[2] === 'owners') {
    const body = await readJson(request);
    const action = fieldString(body, 'action');
    const user = fieldString(body, 'user');
    return jsonResponse(200, await editOwners(env, token, route[1], action, user));
  }

  // Reports
  if (method === 'POST' && route.length === 1 && route[0] === 'reports') {
    const body = await readJson(request);
    const packageName = fieldString(body, 'package');
    const version = fieldString(body, 'version', true);
    const message = fieldString(body, 'message');
    return jsonResponse(201, await submitReport(env, token, packageName, version, message));
  }
  if (method === 'GET' && route.length === 1 && route[0] === 'reports') {
    return jsonResponse(200, { reports: await reportsForOwner(env, token) });
  }
  if (method === 'POST' && route.length === 3 && route[0] === 'reports' && route[2] === 'resolve') {
    return jsonResponse(200, await resolveReport(env, token, route[1]));
  }

  throw new RegistryError(404, 'not_found', `no API route for ${request.method} ${url.pathname}`);
}

async function serveAsset(request, env, url) {
  if (!env.ASSETS) {
    return new Response('The static site assets are not configured.', {
      status: 500,
      headers: { 'Content-Type': 'text/plain' },
    });
  }
  const response = await env.ASSETS.fetch(request);
  if (
    response.status === 404
    && (request.method === 'GET' || request.method === 'HEAD')
    && !/\.[A-Za-z0-9]+$/.test(url.pathname)
  ) {
    const fallbackUrl = new URL('/', url);
    const fallback = await env.ASSETS.fetch(
      new Request(fallbackUrl.toString(), { method: request.method, headers: request.headers }),
    );
    if (fallback.status === 200) return fallback;
  }
  return response;
}

export default {
  async fetch(request, env) {
    const url = new URL(request.url);
    const path = url.pathname;
    if (path === '/api' || path.startsWith('/api/')) {
      try {
        const response = await handleApi(request, env, url);
        if (request.method === 'HEAD') {
          return new Response(null, { status: response.status, headers: response.headers });
        }
        return response;
      } catch (error) {
        if (error instanceof RegistryError) return errorResponse(error);
        console.error('morrow registry error:', error);
        const message = error && error.message ? String(error.message) : 'internal registry error';
        return jsonResponse(500, { error: { code: 'io', message } });
      }
    }
    return await serveAsset(request, env, url);
  },
};
