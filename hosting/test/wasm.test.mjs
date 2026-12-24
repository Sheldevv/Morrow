import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(HERE, '../..');

await import('../../website/assets/morrow-wasm.js');

const bytes = fs.readFileSync(path.join(ROOT, 'website/wasm/morrow.wasm'));
const { instance } = await WebAssembly.instantiate(bytes, {});
const runtime = globalThis.MorrowWasm.createRuntime(instance);

const normalize = (text) => String(text).replace(/\r\n/g, '\n').trimEnd();

function formatTestOutput(result) {
  const lines = [`running ${result.tests.length} test(s)`];
  for (const outcome of result.tests) {
    lines.push(`test ${outcome.name} ... ${outcome.passed ? 'ok' : 'FAILED'}`);
    if (!outcome.passed && outcome.message) lines.push(`  ${outcome.message}`);
    if (outcome.passed && outcome.stdout) lines.push(outcome.stdout.trimEnd());
  }
  const failed = result.tests.filter((outcome) => !outcome.passed).length;
  lines.push(failed ? `${failed} failed, ${result.tests.length - failed} passed` : `${result.tests.length} passed`);
  return lines.join('\n');
}

test('WebAssembly compiler exposes the playground ABI', () => {
  const module = new WebAssembly.Module(bytes);
  assert.deepEqual(WebAssembly.Module.imports(module), []);
  const exports = WebAssembly.Module.exports(module).map((entry) => entry.name);
  for (const name of ['memory', 'morrow_alloc', 'morrow_free', 'morrow_run', 'morrow_run_engine', 'morrow_result_ptr', 'morrow_result_len']) {
    assert.ok(exports.includes(name), `missing export ${name}`);
  }
});

test('every manifest example compiles and runs with the interpreter and bytecode VM', () => {
  const manifest = fs
    .readFileSync(path.join(ROOT, 'examples/manifest.tsv'), 'utf8')
    .split('\n')
    .map((line) => line.trim())
    .filter((line) => line && !line.startsWith('#'))
    .map((line) => {
      const [name, mode, args, expected] = line.split('\t');
      return { name, mode, args, expected };
    });
  assert.ok(manifest.length >= 29, 'expected at least 29 examples');

  const results = new Map();
  for (const engine of ['interpreter', 'vm']) {
    const outputs = new Map();
    for (const entry of manifest) {
      const source = fs.readFileSync(path.join(ROOT, `examples/${entry.name}.morrow`), 'utf8');
      const result = runtime.run(source, { engine });
      assert.equal(result.engine, engine, entry.name);
      let output;
      if (entry.mode === 'run') {
        assert.equal(result.ok, true, `${engine} ${entry.name}: ${result.diagnostics || result.stderr}`);
        assert.equal(result.mode, 'run', `${engine} ${entry.name}`);
        assert.equal(result.exit_code, 0, `${engine} ${entry.name}`);
        assert.equal(result.stderr, '', `${engine} ${entry.name}`);
        const expected = entry.name === 'args'
          ? 'argument count: 0'
          : normalize(fs.readFileSync(path.join(ROOT, entry.expected), 'utf8'));
        assert.equal(normalize(result.stdout), expected, `${engine} ${entry.name} stdout`);
        output = normalize(result.stdout);
      } else if (entry.mode === 'test') {
        assert.equal(result.ok, true, `${engine} ${entry.name}: ${result.diagnostics}`);
        assert.equal(result.mode, 'test', `${engine} ${entry.name}`);
        assert.equal(result.tests.length, 2, `${engine} ${entry.name}`);
        const expected = normalize(fs.readFileSync(path.join(ROOT, entry.expected), 'utf8'));
        assert.equal(normalize(formatTestOutput(result)), expected, `${engine} ${entry.name} test output`);
        output = normalize(formatTestOutput(result));
      } else {
        assert.equal(result.ok, true, `${engine} ${entry.name}: ${result.diagnostics || result.stderr}`);
        assert.match(result.stdout, /assets: words\.txt/);
        assert.match(result.stdout, /words: 16/);
        assert.match(result.stdout, /missing: false/);
        output = normalize(result.stdout);
      }
      outputs.set(entry.name, output);
    }
    results.set(engine, outputs);
  }
  assert.deepEqual(results.get('vm'), results.get('interpreter'), 'VM and interpreter outputs differ');
});

test('standard input is passed to the interpreter and bytecode VM', () => {
  const greeting = 'use std.io\n\nfn main() {\n    let name: Text = input("What\'s your name? ")\n    print("Hello, {name}!")\n}\n';
  for (const engine of ['interpreter', 'vm']) {
    const result = runtime.run(greeting, { engine, stdin: 'Ada\r\n' });
    assert.equal(result.ok, true, `${engine}: ${result.diagnostics || result.stderr}`);
    assert.equal(result.exit_code, 0, engine);
    assert.equal(normalize(result.stdout), "What's your name? Hello, Ada!", engine);
    assert.equal(result.stderr, '', engine);
  }

  const lines = 'use std.io\n\nfn main() {\n    let first = readLine() ?? "none"\n    print(first)\n    match readLine() {\n        .None => print("done")\n        .Some(line) => print(line)\n    }\n    print(readAll())\n}\n';
  for (const engine of ['interpreter', 'vm']) {
    const result = runtime.run(lines, { engine, stdin: 'one\ntwo\nrest' });
    assert.equal(result.ok, true, `${engine}: ${result.diagnostics || result.stderr}`);
    assert.equal(result.exit_code, 0, engine);
    assert.equal(normalize(result.stdout), 'one\ntwo\nrest', engine);
  }

  for (const engine of ['interpreter', 'vm']) {
    const eof = runtime.run(greeting, { engine });
    assert.equal(eof.exit_code, 101, engine);
    assert.match(eof.stderr, /input: unexpected end of input/, engine);

    const empty = runtime.run('fn main() {\n    print(readAll().len())\n    print(readLine().isNone())\n}\n', { engine });
    assert.equal(empty.ok, true, `${engine}: ${empty.diagnostics || empty.stderr}`);
    assert.equal(normalize(empty.stdout), '0\ntrue', engine);
  }
});

test('browser file capability uses an isolated in-memory filesystem', () => {
  for (const engine of ['interpreter', 'vm']) {
    const write = runtime.run(
      'fn main(fs: Fs) throws IOError {\n    fs.writeText("playground-temp.txt", "data")?\n    print(fs.exists("playground-temp.txt"))\n}\n',
      { engine },
    );
    assert.equal(write.ok, true, write.diagnostics || write.stderr);
    assert.equal(normalize(write.stdout), 'true');

    const check = runtime.run(
      'fn main(fs: Fs) {\n    print(fs.exists("playground-temp.txt"))\n    print(fs.exists("examples/words.txt"))\n}\n',
      { engine },
    );
    assert.equal(check.ok, true, check.diagnostics || check.stderr);
    assert.equal(normalize(check.stdout), 'false\ntrue');
  }
});

test('native engine generates C and reports native diagnostics', () => {
  const generated = runtime.run('fn main() {\n    print("native")\n}\n', { engine: 'native' });
  assert.equal(generated.ok, true, generated.diagnostics);
  assert.equal(generated.mode, 'native');
  assert.equal(generated.engine, 'native');
  assert.match(generated.c_source, /int main\(/);
  assert.match(generated.c_source, /native/);

  const refused = runtime.run(
    'fn positive(x: Int) -> Int requires x > 0 { return x }\nfn main() { print(positive(1)) }\n',
    { engine: 'native' },
  );
  assert.equal(refused.ok, false);
  assert.equal(refused.mode, 'native');
  assert.match(refused.diagnostics, /error\[N001\]/);

  const typeError = runtime.run('fn main() {\n    let x: Int = "text"\n}\n', { engine: 'native' });
  assert.equal(typeError.ok, false);
  assert.match(typeError.diagnostics, /error\[T\d+\]/);
});

test('compile errors return rendered diagnostics', () => {
  const parseError = runtime.run('fn main( {');
  assert.equal(parseError.ok, false);
  assert.equal(parseError.mode, 'check');
  assert.match(parseError.diagnostics, /error\[P0002\]/);
  assert.match(parseError.diagnostics, /main\.morrow:1:/);

  const typeError = runtime.run('fn main() {\n    let x: Int = "text"\n    print(x)\n}\n');
  assert.equal(typeError.ok, false);
  assert.match(typeError.diagnostics, /error\[T\d+\]/);
  assert.match(typeError.diagnostics, /main\.morrow:2:/);

  const noMain = runtime.run('fn helper() {}\n');
  assert.equal(noMain.ok, false);
  assert.match(noMain.diagnostics, /error\[T001\]/);

  const empty = runtime.run('');
  assert.equal(empty.ok, false);
  assert.match(empty.diagnostics, /error\[T001\]/);
});

test('runtime failures and failing tests report errors', () => {
  const panic = runtime.run('fn main() {\n    assert(false, "kaboom")\n}\n');
  assert.equal(panic.ok, false);
  assert.equal(panic.mode, 'run');
  assert.equal(panic.exit_code, 101);
  assert.match(panic.stderr, /kaboom/);

  const tests = runtime.run('@test\nfn fails() {\n    assert(false, "bad math")\n}\n');
  assert.equal(tests.mode, 'test');
  assert.equal(tests.ok, false);
  assert.equal(tests.exit_code, 1);
  assert.equal(tests.tests.length, 1);
  assert.equal(tests.tests[0].passed, false);
  assert.match(tests.tests[0].message || '', /bad math/);
});
