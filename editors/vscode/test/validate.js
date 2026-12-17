'use strict';

// Static checks for the Morrow VS Code extension, plus unit tests for the LSP
// framing helpers. No dependencies and no VS Code host are required.

const fs = require('fs');
const path = require('path');

const root = path.resolve(__dirname, '..');
let checks = 0;

function check(condition, message) {
  checks += 1;
  if (!condition) {
    throw new Error(message);
  }
}

function readJson(file) {
  const text = fs.readFileSync(file, 'utf8');
  try {
    return JSON.parse(text);
  } catch (error) {
    throw new Error(`${path.relative(root, file)}: ${error.message}`);
  }
}

function walk(directory, visit) {
  for (const entry of fs.readdirSync(directory, { withFileTypes: true })) {
    if (entry.name === 'node_modules' || entry.name === '.git') {
      continue;
    }
    const full = path.join(directory, entry.name);
    if (entry.isDirectory()) {
      walk(full, visit);
    } else {
      visit(full);
    }
  }
}

// 1. package.json and its references.
const manifest = readJson(path.join(root, 'package.json'));
check(manifest.name === 'morrow', 'package name must be morrow');
check(manifest.engines && manifest.engines.vscode, 'engines.vscode is required');
check(manifest.main === './src/extension.js', 'main must be ./src/extension.js');
check(
  Array.isArray(manifest.activationEvents) && manifest.activationEvents.includes('onLanguage:morrow'),
  'activation event onLanguage:morrow is required'
);
const contributes = manifest.contributes || {};
check((contributes.languages || []).some((language) => language.id === 'morrow'), 'language morrow is required');
check(
  (contributes.grammars || []).some(
    (grammar) => grammar.language === 'morrow' && grammar.scopeName === 'source.morrow'
  ),
  'grammar source.morrow is required'
);
const commands = (contributes.commands || []).map((command) => command.command);
check(commands.length >= 6, 'at least six commands are required');

const extensionSource = fs.readFileSync(path.join(root, 'src', 'extension.js'), 'utf8');
for (const command of commands) {
  check(
    extensionSource.includes(`registerCommand('${command}'`),
    `command ${command} has no registerCommand handler`
  );
}
for (const menu of Object.values(contributes.menus || {})) {
  for (const item of menu) {
    check(commands.includes(item.command), `menu command ${item.command} is not contributed`);
  }
}
for (const binding of contributes.keybindings || []) {
  check(commands.includes(binding.command), `keybinding command ${binding.command} is not contributed`);
}
check(extensionSource.includes("'lsp'"), 'the extension must start morrow lsp');
check(
  extensionSource.includes('createFileSystemWatcher') &&
    extensionSource.includes('workspace/didChangeWatchedFiles'),
  'the extension must watch morrow.toml and notify the language server'
);
check(
  extensionSource.includes('**/*.morrow'),
  'the extension must watch project .morrow sources'
);
check(!extensionSource.includes('vscode-languageclient'), 'no language client dependency is allowed');
check(fs.existsSync(path.join(root, 'src', 'extension.js')), 'src/extension.js must exist');

// 2. Every JSON file parses.
walk(root, (file) => {
  if (file.endsWith('.json')) {
    readJson(file);
    checks += 1;
  }
});

// 3. Every TextMate regular expression compiles.
const grammar = readJson(path.join(root, 'syntaxes', 'morrow.tmLanguage.json'));
check(grammar.scopeName === 'source.morrow', 'grammar scopeName must be source.morrow');
let regexes = 0;
function compilePatterns(value) {
  if (!value || typeof value !== 'object') {
    return;
  }
  if (Array.isArray(value)) {
    for (const item of value) {
      compilePatterns(item);
    }
    return;
  }
  for (const key of ['match', 'begin', 'end']) {
    if (typeof value[key] === 'string') {
      try {
        // eslint-disable-next-line no-new
        new RegExp(value[key]);
      } catch (error) {
        throw new Error(`invalid TextMate regex in ${key}: ${value[key]} (${error.message})`);
      }
      regexes += 1;
    }
  }
  for (const child of Object.values(value)) {
    compilePatterns(child);
  }
}
compilePatterns(grammar);
check(regexes > 30, 'the grammar must contain the full pattern set');
const includes = new Set();
(function collectIncludes(value) {
  if (Array.isArray(value)) {
    for (const item of value) {
      collectIncludes(item);
    }
    return;
  }
  if (!value || typeof value !== 'object') {
    return;
  }
  if (typeof value.include === 'string' && value.include.startsWith('#')) {
    includes.add(value.include.slice(1));
  }
  for (const child of Object.values(value)) {
    collectIncludes(child);
  }
})(grammar);
for (const name of includes) {
  check(Boolean(grammar.repository[name]), `grammar include #${name} has no repository rule`);
}
check(
  grammar.repository && grammar.repository['block-comment-nested'],
  'nested block comments need a recursive rule'
);
const grammarText = JSON.stringify(grammar);
const keywords = [
  'as', 'break', 'catch', 'comptime', 'const', 'continue', 'defer', 'distinct',
  'dyn', 'else', 'enum', 'ensures', 'extend', 'extern', 'false', 'fn', 'for',
  'if', 'in', 'let', 'loop', 'match', 'move', 'mut', 'pub', 'pure', 'region',
  'requires', 'return', 'scope', 'self', 'Self', 'static', 'throw', 'throws',
  'trait', 'true', 'type', 'unsafe', 'use', 'import', 'package', 'var', 'where', 'while', 'Unit',
  'alias', 'class', 'data', 'constructor', 'init', 'Number', 'Double', 'String', 'Integer', 'Boolean'
];
const missing = keywords.filter((keyword) => !grammarText.includes(keyword));
check(missing.length === 0, `grammar is missing keywords: ${missing.join(', ')}`);
check(grammarText.includes('interpolation'), 'string interpolation must be highlighted');
check(grammarText.includes('comment.line.documentation'), 'doc comments must be highlighted');
check(
  grammarText.includes('punctuation.definition.type.begin.morrow') &&
    grammarText.includes('entity.name.type.morrow') &&
    grammarText.includes('variable.parameter.morrow'),
  '/** ... */ doc comments must highlight tags, types and parameters'
);
check(grammarText.includes('constant.numeric.hex'), 'hex numbers must be highlighted');
check(grammarText.includes('entity.name.function'), 'functions must be highlighted');

// 4. Language configuration.
const language = readJson(path.join(root, 'language-configuration.json'));
check(language.comments && language.comments.lineComment === '//', 'line comment must be //');
check(Array.isArray(language.comments.blockComment), 'block comment must be a pair');
for (const pair of language.brackets || []) {
  check(Array.isArray(pair) && pair.length === 2, 'bracket pairs need two entries');
}
check((language.autoClosingPairs || []).length >= 3, 'auto closing pairs are required');
check(language.indentationRules && language.indentationRules.increaseIndentPattern, 'indentation rules are required');
check((language.onEnterRules || []).length >= 1, 'doc comment onEnter rules are required');

// 5. Snippets.
const snippets = readJson(path.join(root, 'snippets', 'morrow.json'));
const prefixes = [];
for (const [name, snippet] of Object.entries(snippets)) {
  check(typeof snippet.prefix === 'string' && snippet.prefix.length > 0, `${name} needs a prefix`);
  check(Array.isArray(snippet.body) && snippet.body.length > 0, `${name} needs a body`);
  prefixes.push(snippet.prefix);
}
check(new Set(prefixes).size === prefixes.length, 'snippet prefixes must be unique');
for (const required of ['fn', 'pubfn', 'main', 'let', 'var', 'if', 'match', 'for', 'type', 'enum', 'extend', 'test', 'throws']) {
  check(prefixes.includes(required), `missing snippet prefix ${required}`);
}

// 6. LSP framing.
const { encodeMessage, MessageDecoder } = require(path.join(root, 'src', 'framing.js'));
const message = { jsonrpc: '2.0', id: 1, method: 'test', params: { text: 'héllo' } };
const frame = encodeMessage(message);
const header = frame.subarray(0, frame.indexOf('\r\n\r\n')).toString('ascii');
const bodyLength = Number(/Content-Length:\s*(\d+)/.exec(header)[1]);
const body = frame.subarray(frame.indexOf('\r\n\r\n') + 4);
check(bodyLength === body.length, 'Content-Length must count bytes, not characters');
check(body.length !== JSON.stringify(message).length, 'the non-ASCII body proves byte length');
check(JSON.parse(body.toString('utf8')).params.text === 'héllo', 'the body must round-trip');

const partial = new MessageDecoder();
check(partial.push(frame.subarray(0, 9)).length === 0, 'a partial header must not emit a message');
const partialMessages = partial.push(frame.subarray(9));
check(partialMessages.length === 1, 'the rest of the frame must emit one message');
check(partialMessages[0].method === 'test', 'the decoded method must match');

const combined = new MessageDecoder();
const two = combined.push(Buffer.concat([frame, encodeMessage({ jsonrpc: '2.0', method: 'second' })]));
check(two.length === 2, 'two frames in one chunk must give two messages');
check(two[1].method === 'second', 'the second message must decode');

const split = new MessageDecoder();
const other = encodeMessage({ jsonrpc: '2.0', id: 7, result: { ok: true } });
check(split.push(other.subarray(0, other.length - 1)).length === 0, 'an incomplete body must wait');
check(split.push(other.subarray(other.length - 1)).length === 1, 'the final byte must complete the body');

// 7. README stays honest.
const readme = fs.readFileSync(path.join(root, 'README.md'), 'utf8');
check(readme.includes('morrow lsp'), 'the README must name morrow lsp');
check(readme.includes('Honest limits'), 'the README must state its limits');
check(readme.includes('morrow.toml'), 'the README must explain project dependency reloads');

console.log(`validate: ok (${checks} checks, ${regexes} grammar regexes)`);
