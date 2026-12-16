/* Semantic version parsing and ordering for the hosted registry.
   Mirrors crates/morrow-package/src/semver.rs. */

export function parseVersion(text) {
  const original = String(text ?? '').trim();
  const trimmed = original.startsWith('v') ? original.slice(1) : original;
  const withoutBuild = trimmed.split('+')[0];
  let core = withoutBuild;
  let prerelease = null;
  const dash = withoutBuild.indexOf('-');
  if (dash >= 0) {
    core = withoutBuild.slice(0, dash);
    const pre = withoutBuild.slice(dash + 1);
    if (pre === '') throw new Error(`invalid version \`${original}\`: empty pre-release tag`);
    prerelease = pre;
  }
  const parts = core.split('.');
  if (parts.length === 0 || parts.length > 3) {
    throw new Error(`invalid version \`${original}\`: expected major.minor.patch`);
  }
  const numbers = [0, 0, 0];
  for (let index = 0; index < parts.length; index += 1) {
    const part = parts[index];
    if (part === '' || !/^[0-9]+$/.test(part)) {
      throw new Error(`invalid version \`${original}\`: \`${part}\` is not a number`);
    }
    const value = Number(part);
    if (!Number.isSafeInteger(value)) {
      throw new Error(`invalid version \`${original}\`: number is too large`);
    }
    numbers[index] = value;
  }
  if (prerelease !== null && prerelease.split('.').some((identifier) => identifier === '')) {
    throw new Error(`invalid version \`${original}\`: empty pre-release identifier`);
  }
  return { major: numbers[0], minor: numbers[1], patch: numbers[2], prerelease };
}

function compareNumbers(left, right) {
  return left < right ? -1 : left > right ? 1 : 0;
}

function comparePrerelease(left, right) {
  if (left === null && right === null) return 0;
  if (left === null) return 1;
  if (right === null) return -1;
  const a = left.split('.');
  const b = right.split('.');
  const length = Math.min(a.length, b.length);
  for (let index = 0; index < length; index += 1) {
    const x = a[index];
    const y = b[index];
    const xNumeric = /^[0-9]+$/.test(x);
    const yNumeric = /^[0-9]+$/.test(y);
    let order;
    if (xNumeric && yNumeric) order = compareNumbers(Number(x), Number(y));
    else if (xNumeric) order = -1;
    else if (yNumeric) order = 1;
    else order = x < y ? -1 : x > y ? 1 : 0;
    if (order !== 0) return order;
  }
  return compareNumbers(a.length, b.length);
}

export function compareVersions(left, right) {
  const order = compareNumbers(left.major, right.major)
    || compareNumbers(left.minor, right.minor)
    || compareNumbers(left.patch, right.patch);
  if (order !== 0) return order;
  return comparePrerelease(left.prerelease, right.prerelease);
}

export function safeVersion(text) {
  try {
    return parseVersion(text);
  } catch {
    return { major: 0, minor: 0, patch: 0, prerelease: null };
  }
}
