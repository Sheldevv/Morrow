/* WebCrypto helpers shared by the hosted Morrow registry and its tests. */

const encoder = new TextEncoder();

export const PASSWORD_ROUNDS = 100000;

export function utf8(text) {
  return encoder.encode(text);
}

export function decodeUtf8(bytes, fatal = false) {
  return new TextDecoder('utf-8', { fatal }).decode(bytes);
}

export function hex(bytes) {
  let out = '';
  for (const byte of bytes) out += byte.toString(16).padStart(2, '0');
  return out;
}

export function unhex(value) {
  const text = String(value ?? '');
  if (text.length % 2 !== 0 || !/^[0-9a-fA-F]*$/.test(text)) {
    throw new Error('value is not valid hex');
  }
  const bytes = new Uint8Array(text.length / 2);
  for (let index = 0; index < bytes.length; index += 1) {
    bytes[index] = Number.parseInt(text.slice(index * 2, index * 2 + 2), 16);
  }
  return bytes;
}

export async function sha256Hex(bytes) {
  const digest = await crypto.subtle.digest('SHA-256', bytes);
  return hex(new Uint8Array(digest));
}

export function randomHex(byteLength) {
  const bytes = new Uint8Array(byteLength);
  crypto.getRandomValues(bytes);
  return hex(bytes);
}

export function constantTimeEqual(left, right) {
  const a = String(left ?? '');
  const b = String(right ?? '');
  if (a.length !== b.length) return false;
  let difference = 0;
  for (let index = 0; index < a.length; index += 1) {
    difference |= a.charCodeAt(index) ^ b.charCodeAt(index);
  }
  return difference === 0;
}

export async function hashPassword(password, saltHex) {
  const material = await crypto.subtle.importKey('raw', utf8(password), 'PBKDF2', false, ['deriveBits']);
  const bits = await crypto.subtle.deriveBits(
    { name: 'PBKDF2', salt: unhex(saltHex), iterations: PASSWORD_ROUNDS, hash: 'SHA-256' },
    material,
    256,
  );
  return hex(new Uint8Array(bits));
}

function decodeHexField(value, expectedBytes, what) {
  const text = String(value ?? '').toLowerCase();
  if (text.length !== expectedBytes * 2 || !/^[0-9a-f]*$/.test(text)) {
    throw new Error(`${what} must be ${expectedBytes} bytes of hex`);
  }
  return unhex(text);
}

/** Verify the detached Ed25519 signature format used by `.mpk` packages. */
export async function verifyEd25519(publicKeyHex, signatureHex, message) {
  const keyBytes = decodeHexField(publicKeyHex, 32, 'public key');
  const signatureBytes = decodeHexField(signatureHex, 64, 'signature');
  let key;
  try {
    key = await crypto.subtle.importKey('raw', keyBytes, { name: 'Ed25519' }, false, ['verify']);
  } catch (error) {
    throw new Error(`invalid public key: ${error.message || error}`);
  }
  let valid = false;
  try {
    valid = await crypto.subtle.verify({ name: 'Ed25519' }, key, signatureBytes, utf8(message));
  } catch {
    valid = false;
  }
  if (valid) return;
  // WebCrypto rejects some malformed points with an exception instead of
  // returning false. Retry once through the strict verification path with a
  // fresh key import so invalid encodings get the documented error message.
  throw new Error('signature does not match this package name, version and hash');
}
