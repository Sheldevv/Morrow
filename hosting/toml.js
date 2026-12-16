/* A small TOML parser for Morrow manifests, toolchain files and metadata.
   It covers the TOML features those files use: tables, array-of-tables,
   dotted and quoted keys, basic and literal strings (single and multi-line),
   arrays, inline tables, booleans, integers and floats. Values are returned
   as plain JSON-compatible objects, arrays and primitives. */

function newTable() {
  return Object.create(null);
}

export function parseToml(text) {
  const source = String(text ?? '');
  const length = source.length;
  let pos = 0;
  const root = newTable();
  let current = root;

  function fail(message) {
    const before = source.slice(0, pos);
    const line = before.split('\n').length;
    const column = pos - before.lastIndexOf('\n');
    throw new Error(`TOML parse error at line ${line}, column ${column}: ${message}`);
  }

  function skipInline() {
    while (pos < length && (source[pos] === ' ' || source[pos] === '\t')) pos += 1;
  }

  function skipComment() {
    if (source[pos] === '#') {
      while (pos < length && source[pos] !== '\n') pos += 1;
    }
  }

  function skipBlank() {
    for (;;) {
      while (pos < length && (source[pos] === ' ' || source[pos] === '\t' || source[pos] === '\r' || source[pos] === '\n')) {
        pos += 1;
      }
      if (source[pos] === '#') {
        skipComment();
        continue;
      }
      break;
    }
  }

  function skipAllSpace() {
    for (;;) {
      while (pos < length && /\s/.test(source[pos])) pos += 1;
      if (source[pos] === '#') {
        skipComment();
        continue;
      }
      break;
    }
  }

  function expectLineEnd() {
    skipInline();
    skipComment();
    if (pos >= length) return;
    if (source[pos] === '\r' && source[pos + 1] === '\n') {
      pos += 2;
      return;
    }
    if (source[pos] === '\n') {
      pos += 1;
      return;
    }
    fail('expected a newline after the value');
  }

  function parseEscape() {
    pos += 1; // backslash
    if (pos >= length) fail('unterminated escape sequence');
    const ch = source[pos];
    pos += 1;
    switch (ch) {
      case 'b': return '\b';
      case 't': return '\t';
      case 'n': return '\n';
      case 'f': return '\f';
      case 'r': return '\r';
      case '"': return '"';
      case '\\': return '\\';
      case 'u':
      case 'U': {
        const width = ch === 'u' ? 4 : 8;
        const digits = source.slice(pos, pos + width);
        if (!new RegExp(`^[0-9a-fA-F]{${width}}$`).test(digits)) fail('invalid unicode escape');
        pos += width;
        const code = Number.parseInt(digits, 16);
        if (code > 0x10ffff) fail('unicode escape is out of range');
        return String.fromCodePoint(code);
      }
      default:
        fail(`unknown escape sequence \\${ch}`);
    }
  }

  function parseBasicString() {
    pos += 1;
    let out = '';
    while (pos < length) {
      const ch = source[pos];
      if (ch === '"') {
        pos += 1;
        return out;
      }
      if (ch === '\n' || ch === '\r') fail('unterminated string');
      if (ch === '\\') {
        out += parseEscape();
        continue;
      }
      out += ch;
      pos += 1;
    }
    fail('unterminated string');
  }

  function parseLiteralString() {
    pos += 1;
    let out = '';
    while (pos < length) {
      const ch = source[pos];
      if (ch === "'") {
        pos += 1;
        return out;
      }
      if (ch === '\n' || ch === '\r') fail('unterminated literal string');
      out += ch;
      pos += 1;
    }
    fail('unterminated literal string');
  }

  function parseMultilineBasic() {
    pos += 3;
    if (source[pos] === '\r' && source[pos + 1] === '\n') pos += 2;
    else if (source[pos] === '\n') pos += 1;
    let out = '';
    while (pos < length) {
      if (source[pos] === '"') {
        let quotes = 0;
        while (source[pos + quotes] === '"') quotes += 1;
        if (quotes >= 3) {
          if (quotes > 5) fail('too many quotes at the end of a multiline string');
          out += '"'.repeat(quotes - 3);
          pos += quotes;
          return out;
        }
        out += '"'.repeat(quotes);
        pos += quotes;
        continue;
      }
      if (source[pos] === '\\') {
        let look = pos + 1;
        while (source[look] === ' ' || source[look] === '\t') look += 1;
        if (source[look] === '\n' || (source[look] === '\r' && source[look + 1] === '\n')) {
          pos = look;
          while (pos < length && /\s/.test(source[pos])) pos += 1;
          continue;
        }
        out += parseEscape();
        continue;
      }
      out += source[pos];
      pos += 1;
    }
    fail('unterminated multiline string');
  }

  function parseMultilineLiteral() {
    pos += 3;
    if (source[pos] === '\r' && source[pos + 1] === '\n') pos += 2;
    else if (source[pos] === '\n') pos += 1;
    let out = '';
    while (pos < length) {
      if (source[pos] === "'") {
        let quotes = 0;
        while (source[pos + quotes] === "'") quotes += 1;
        if (quotes >= 3) {
          if (quotes > 5) fail('too many quotes at the end of a multiline literal string');
          out += "'".repeat(quotes - 3);
          pos += quotes;
          return out;
        }
        out += "'".repeat(quotes);
        pos += quotes;
        continue;
      }
      out += source[pos];
      pos += 1;
    }
    fail('unterminated multiline literal string');
  }

  function parseKeyPath() {
    const keys = [];
    for (;;) {
      skipInline();
      const ch = source[pos];
      if (ch === '"') {
        keys.push(parseBasicString());
      } else if (ch === "'") {
        keys.push(parseLiteralString());
      } else {
        const match = /^[A-Za-z0-9_-]+/.exec(source.slice(pos));
        if (!match) fail('expected a key');
        keys.push(match[0]);
        pos += match[0].length;
      }
      skipInline();
      if (source[pos] === '.') {
        pos += 1;
        continue;
      }
      break;
    }
    return keys;
  }

  function parseBareValue() {
    const start = pos;
    while (pos < length && !/[\s,\]}#]/.test(source[pos])) pos += 1;
    const token = source.slice(start, pos);
    if (!token) fail('expected a value');
    if (token === 'true') return true;
    if (token === 'false') return false;
    if (/^[+-]?inf$/.test(token)) return token.startsWith('-') ? -Infinity : Infinity;
    if (/^[+-]?nan$/.test(token)) return Number.NaN;
    if (/^0x[0-9a-fA-F](?:_?[0-9a-fA-F])*$/.test(token)) return Number.parseInt(token.slice(2).replaceAll('_', ''), 16);
    if (/^0o[0-7](?:_?[0-7])*$/.test(token)) return Number.parseInt(token.slice(2).replaceAll('_', ''), 8);
    if (/^0b[01](?:_?[01])*$/.test(token)) return Number.parseInt(token.slice(2).replaceAll('_', ''), 2);
    const clean = token.replaceAll('_', '');
    if (/^[+-]?[0-9]+$/.test(clean)) {
      const value = Number(clean);
      if (Number.isSafeInteger(value)) return value;
    }
    if (/^[+-]?(?:[0-9]+\.[0-9]*|\.[0-9]+)(?:[eE][+-]?[0-9]+)?$/.test(clean)
      || /^[+-]?[0-9]+[eE][+-]?[0-9]+$/.test(clean)) {
      return Number(clean);
    }
    // Dates and times are kept as their original text.
    if (/^\d{4}-\d{2}-\d{2}/.test(token) || /^\d{2}:\d{2}(?::\d{2})?/.test(token)) return token;
    fail(`invalid value \`${token}\``);
  }

  function parseArray() {
    pos += 1;
    const values = [];
    for (;;) {
      skipAllSpace();
      if (pos >= length) fail('unterminated array');
      if (source[pos] === ']') {
        pos += 1;
        return values;
      }
      values.push(parseValue());
      skipAllSpace();
      if (source[pos] === ',') {
        pos += 1;
        continue;
      }
      if (source[pos] === ']') {
        pos += 1;
        return values;
      }
      fail('expected `,` or `]` in array');
    }
  }

  function parseInlineTable() {
    pos += 1;
    const table = newTable();
    for (;;) {
      skipAllSpace();
      if (pos >= length) fail('unterminated inline table');
      if (source[pos] === '}') {
        pos += 1;
        return table;
      }
      const keys = parseKeyPath();
      skipInline();
      if (source[pos] !== '=') fail('expected `=` in inline table');
      pos += 1;
      const value = parseValue();
      assignPath(table, keys, value);
      skipAllSpace();
      if (source[pos] === ',') {
        pos += 1;
        continue;
      }
      if (source[pos] === '}') {
        pos += 1;
        return table;
      }
      fail('expected `,` or `}` in inline table');
    }
  }

  function parseValue() {
    skipInline();
    if (pos >= length) fail('expected a value');
    const ch = source[pos];
    if (ch === '"') {
      if (source.startsWith('"""', pos)) return parseMultilineBasic();
      return parseBasicString();
    }
    if (ch === "'") {
      if (source.startsWith("'''", pos)) return parseMultilineLiteral();
      return parseLiteralString();
    }
    if (ch === '[') return parseArray();
    if (ch === '{') return parseInlineTable();
    return parseBareValue();
  }

  function assignPath(table, keys, value) {
    let target = table;
    for (let index = 0; index < keys.length - 1; index += 1) {
      const key = keys[index];
      if (!(key in target)) target[key] = newTable();
      else if (typeof target[key] !== 'object' || target[key] === null || Array.isArray(target[key])) {
        fail(`key \`${key}\` is not a table`);
      }
      target = target[key];
    }
    const last = keys[keys.length - 1];
    if (Object.prototype.hasOwnProperty.call(target, last)) fail(`duplicate key \`${last}\``);
    target[last] = value;
  }

  function openTable(keys, isArray) {
    let target = root;
    for (let index = 0; index < keys.length - 1; index += 1) {
      const key = keys[index];
      let next = target[key];
      if (next === undefined) {
        next = newTable();
        target[key] = next;
      }
      if (Array.isArray(next)) next = next[next.length - 1];
      if (typeof next !== 'object' || next === null) fail(`\`${key}\` is not a table`);
      target = next;
    }
    const last = keys[keys.length - 1];
    if (isArray) {
      let list = target[last];
      if (list === undefined) {
        list = [];
        target[last] = list;
      }
      if (!Array.isArray(list)) fail(`\`${last}\` is not an array of tables`);
      const entry = newTable();
      list.push(entry);
      return entry;
    }
    let table = target[last];
    if (table === undefined) {
      table = newTable();
      target[last] = table;
    }
    if (Array.isArray(table)) table = table[table.length - 1];
    if (typeof table !== 'object' || table === null) fail(`\`${last}\` is not a table`);
    return table;
  }

  skipBlank();
  while (pos < length) {
    if (source[pos] === '[') {
      pos += 1;
      const isArray = source[pos] === '[';
      if (isArray) pos += 1;
      const keys = parseKeyPath();
      skipInline();
      if (isArray) {
        if (!source.startsWith(']]', pos)) fail('expected `]]`');
        pos += 2;
      } else {
        if (source[pos] !== ']') fail('expected `]`');
        pos += 1;
      }
      expectLineEnd();
      current = openTable(keys, isArray);
    } else {
      const keys = parseKeyPath();
      skipInline();
      if (source[pos] !== '=') fail('expected `=` after the key');
      pos += 1;
      const value = parseValue();
      expectLineEnd();
      assignPath(current, keys, value);
    }
    skipBlank();
  }
  return root;
}
