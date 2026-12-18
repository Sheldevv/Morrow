/* Morrow website single-page app: documentation, package registry, accounts,
   downloads from GitHub Releases and community pages. No dependencies. */
(() => {
  'use strict';

  const API_BASE = (location.protocol === 'http:' || location.protocol === 'https:')
    ? location.origin
    : 'http://127.0.0.1:8787';
  const REPO = 'Sheldevv/Morrow';
  const GITHUB_API = `https://api.github.com/repos/${REPO}`;
  const REPO_URL = `https://github.com/${REPO}`;
  const main = document.getElementById('main');
  const toastElement = document.getElementById('toast');

  const state = {
    token: localStorage.getItem('morrow_token') || '',
    user: null,
    versions: null,
    docsCache: {},
    docsChannel: localStorage.getItem('morrow_docs_channel') || 'dev',
    releases: null,
    releasesAt: 0,
    selectedRelease: null,
    downloadPlatform: null,
    metadataCache: {},
    renderToken: 0,
    examples: null,
    monacoPromise: null,
    morrowRuntime: null,
    morrowRuntimePromise: null,
    playground: null,
    playgroundCleanup: null,
    playgroundEdits: {},
    playgroundExample: 'hello',
    playgroundEngine: 'vm',
  };
  try { state.user = JSON.parse(localStorage.getItem('morrow_user') || 'null'); } catch { state.user = null; }

  const $ = (selector, root = document) => root.querySelector(selector);
  const $$ = (selector, root = document) => Array.from(root.querySelectorAll(selector));

  function esc(value) {
    return String(value ?? '').replace(/[&<>"']/g, (character) => ({
      '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;',
    }[character]));
  }

  function safeUrl(url) {
    if (!url) return '';
    const text = String(url).trim();
    if (/^https?:\/\//i.test(text) || /^mailto:/i.test(text) || text.startsWith('#') || text.startsWith('/') || /^\.{0,2}\//.test(text)) {
      return text;
    }
    return '';
  }

  function formatDate(unixSeconds) {
    if (!unixSeconds) return 'unknown date';
    return new Date(unixSeconds * 1000).toLocaleDateString(undefined, { year: 'numeric', month: 'short', day: 'numeric' });
  }

  function formatBytes(bytes) {
    if (bytes === null || bytes === undefined) return '';
    if (bytes < 1024) return `${bytes} B`;
    if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
    return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
  }

  function initials(name) {
    return String(name || '?').slice(0, 2).toUpperCase();
  }

  function toast(message, kind = '') {
    toastElement.textContent = message;
    toastElement.className = `toast show ${kind}`;
    clearTimeout(toast._timer);
    toast._timer = setTimeout(() => { toastElement.className = 'toast'; }, 4200);
  }

  async function copyText(text, label = 'Copied to clipboard') {
    try {
      await navigator.clipboard.writeText(text);
      toast(label, 'success');
    } catch {
      toast('Copy failed. Select the text and copy it manually.', 'error');
    }
  }

  async function api(path, options = {}) {
    const headers = {};
    const token = options.token !== undefined ? options.token : state.token;
    if (token) headers.Authorization = `Bearer ${token}`;
    if (options.body !== undefined) headers['Content-Type'] = 'application/json';
    let response;
    try {
      response = await fetch(`${API_BASE}/api/v1${path}`, {
        method: options.method || 'GET',
        headers,
        body: options.body !== undefined ? JSON.stringify(options.body) : undefined,
      });
    } catch {
      throw new Error('The package registry is not reachable at this address. Start it with `morrow registry serve` and reload.');
    }
    const text = await response.text();
    let data = null;
    if (text) {
      try { data = JSON.parse(text); } catch { data = text; }
    }
    if (!response.ok) {
      const message = (data && data.error && data.error.message) || `${response.status} ${response.statusText}`;
      const error = new Error(message);
      error.status = response.status;
      throw error;
    }
    return data;
  }

  /* ---------- markdown rendering for package READMEs and release notes ---------- */

  function mdInline(text) {
    const stash = [];
    let value = esc(text);
    value = value.replace(/`([^`]+)`/g, (_, code) => {
      stash.push(`<code>${code}</code>`);
      return `\u0000${stash.length - 1}\u0000`;
    });
    value = value.replace(/\[([^\]]+)\]\(([^)\s]+)(?:\s+&quot;[^&]*&quot;)?\)/g, (_, label, url) => {
      const safe = safeUrl(url);
      if (!safe) return label;
      const external = /^https?:\/\//i.test(safe);
      stash.push(`<a href="${esc(safe)}"${external ? ' target="_blank" rel="noopener"' : ''}>${label}</a>`);
      return `\u0000${stash.length - 1}\u0000`;
    });
    value = value.replace(/\*\*([^*]+)\*\*/g, '<strong>$1</strong>');
    value = value.replace(/(?<![\w*])\*([^*\s][^*]*?)\*(?![\w*])/g, '<em>$1</em>');
    value = value.replace(/~~([^~]+)~~/g, '<del>$1</del>');
    for (let pass = 0; pass < 3; pass += 1) {
      value = value.replace(/\u0000(\d+)\u0000/g, (_, index) => stash[Number(index)] ?? '');
    }
    return value;
  }

  function mdToHtml(markdown) {
    if (!markdown) return '';
    const fences = [];
    let text = String(markdown).replace(/\r\n/g, '\n');
    text = text.replace(/```([^\n`]*)\n([\s\S]*?)```/g, (_, language, code) => {
      const label = String(language || '').trim().split(/\s+/)[0] || '';
      const klass = label ? ` class="language-${esc(label)}"` : '';
      fences.push(`<pre><code${klass}>${esc(code.replace(/\n$/, ''))}</code></pre>`);
      return `\n\n\u0000FENCE${fences.length - 1}\u0000\n\n`;
    });
    const lines = text.split('\n');
    const out = [];
    let paragraph = [];
    let listKind = null;
    let listItems = [];
    let quote = [];

    const flushParagraph = () => {
      if (paragraph.length) { out.push(`<p>${mdInline(paragraph.join(' '))}</p>`); paragraph = []; }
    };
    const flushList = () => {
      if (listKind && listItems.length) {
        out.push(`<${listKind}>${listItems.map((item) => `<li>${mdInline(item)}</li>`).join('')}</${listKind}>`);
      }
      listKind = null;
      listItems = [];
    };
    const flushQuote = () => {
      if (quote.length) { out.push(`<blockquote>${mdToHtml(quote.join('\n'))}</blockquote>`); quote = []; }
    };
    const flushAll = () => { flushParagraph(); flushList(); flushQuote(); };

    let index = 0;
    while (index < lines.length) {
      const line = lines[index];
      const fence = line.trim().match(/^\u0000FENCE(\d+)\u0000$/);
      if (fence) {
        flushAll();
        out.push(fences[Number(fence[1])]);
        index += 1;
        continue;
      }
      const heading = line.match(/^(#{1,6})\s+(.*?)\s*#*\s*$/);
      if (heading) {
        flushAll();
        const level = heading[1].length;
        out.push(`<h${level}>${mdInline(heading[2])}</h${level}>`);
        index += 1;
        continue;
      }
      if (/^\s*((\*|-|_)\s*){3,}$/.test(line)) {
        flushAll();
        out.push('<hr>');
        index += 1;
        continue;
      }
      if (/^\s*\|/.test(line) && index + 1 < lines.length && /^\s*\|?\s*:?-{2,}:?\s*(\|\s*:?-{2,}:?\s*)+\|?\s*$/.test(lines[index + 1])) {
        flushAll();
        const cellsOf = (row) => row.trim().replace(/^\|/, '').replace(/\|$/, '').split('|').map((cell) => cell.trim());
        const header = cellsOf(line);
        const aligns = cellsOf(lines[index + 1]).map((cell) => cell.startsWith(':') && cell.endsWith(':') ? 'center' : cell.endsWith(':') ? 'right' : 'left');
        index += 2;
        const rows = [];
        while (index < lines.length && /^\s*\|/.test(lines[index])) { rows.push(cellsOf(lines[index])); index += 1; }
        out.push(`<div class="table-wrap"><table><thead><tr>${header.map((cell, i) => `<th style="text-align:${aligns[i] || 'left'}">${mdInline(cell)}</th>`).join('')}</tr></thead><tbody>`);
        for (const row of rows) {
          out.push(`<tr>${row.map((cell, i) => `<td style="text-align:${aligns[i] || 'left'}">${mdInline(cell)}</td>`).join('')}</tr>`);
        }
        out.push('</tbody></table></div>');
        continue;
      }
      if (line.startsWith('>')) {
        flushParagraph(); flushList();
        quote.push(line.replace(/^>\s?/, ''));
        index += 1;
        continue;
      }
      const unordered = line.match(/^\s*[-*+]\s+(.*)$/);
      const ordered = line.match(/^\s*\d+[.)]\s+(.*)$/);
      if (unordered || ordered) {
        flushParagraph(); flushQuote();
        const kind = unordered ? 'ul' : 'ol';
        if (listKind !== kind) { flushList(); listKind = kind; }
        listItems.push((unordered || ordered)[1]);
        index += 1;
        continue;
      }
      if (!line.trim()) { flushAll(); index += 1; continue; }
      flushList(); flushQuote();
      paragraph.push(line.trim());
      index += 1;
    }
    flushAll();
    return out.join('\n');
  }

  /* ---------- syntax highlighting and playground ---------- */

  const MORROW_KEYWORDS = new Set([
    'as', 'break', 'catch', 'comptime', 'const', 'continue', 'defer', 'distinct', 'dyn', 'else',
    'enum', 'ensures', 'extend', 'extern', 'false', 'fn', 'for', 'if', 'in', 'let', 'loop', 'match',
    'move', 'mut', 'pub', 'pure', 'region', 'requires', 'return', 'scope', 'self', 'Self', 'static',
    'throw', 'throws', 'trait', 'true', 'type', 'unsafe', 'use', 'var', 'where', 'while', 'Unit',
  ]);
  const MORROW_BUILTINS = new Set(['print', 'eprintln', 'panic', 'assert']);

  function highlightMorrowSource(source) {
    const text = String(source ?? '');
    let out = '';
    let index = 0;
    const emit = (klass, value) => { out += klass ? `<span class="${klass}">${esc(value)}</span>` : esc(value); };
    const scanString = (start, quote, escapes) => {
      let cursor = start + 1;
      while (cursor < text.length) {
        const ch = text[cursor];
        if (escapes && ch === '\\') { cursor += 2; continue; }
        if (ch === quote) { cursor += 1; break; }
        cursor += 1;
      }
      return cursor;
    };
    while (index < text.length) {
      const ch = text[index];
      const next = text[index + 1] || '';
      if (/\s/.test(ch)) {
        const start = index;
        while (index < text.length && /\s/.test(text[index])) index += 1;
        emit('', text.slice(start, index));
        continue;
      }
      if (ch === '/' && next === '/') {
        const start = index;
        while (index < text.length && text[index] !== '\n') index += 1;
        emit('tok-com', text.slice(start, index));
        continue;
      }
      if (ch === '/' && next === '*') {
        const start = index;
        index += 2;
        let depth = 1;
        while (index < text.length && depth > 0) {
          if (text[index] === '/' && text[index + 1] === '*') { depth += 1; index += 2; }
          else if (text[index] === '*' && text[index + 1] === '/') { depth -= 1; index += 2; }
          else index += 1;
        }
        emit('tok-com', text.slice(start, index));
        continue;
      }
      if ((ch === 'r' || ch === 'b') && next === '"' && !/[A-Za-z0-9_]/.test(text[index - 1] || '')) {
        const end = scanString(index + 1, '"', ch === 'b');
        emit('tok-str', text.slice(index, end));
        index = end;
        continue;
      }
      if (ch === '"') {
        const end = scanString(index, '"', true);
        emit('tok-str', text.slice(index, end));
        index = end;
        continue;
      }
      if (ch === "'") {
        const charMatch = text.slice(index).match(/^'(?:[^'\\]|\\.)'/);
        if (charMatch) { emit('tok-str', charMatch[0]); index += charMatch[0].length; continue; }
        const labelMatch = text.slice(index).match(/^'[A-Za-z_][A-Za-z0-9_]*/);
        if (labelMatch) { emit('tok-label', labelMatch[0]); index += labelMatch[0].length; continue; }
      }
      if (ch === '@') {
        const match = text.slice(index).match(/^@[A-Za-z_][A-Za-z0-9_]*/);
        if (match) { emit('tok-attr', match[0]); index += match[0].length; continue; }
      }
      if (/[0-9]/.test(ch)) {
        const match = text.slice(index).match(/^(?:0[xX][0-9a-fA-F_]+|0[oO][0-7_]+|0[bB][01_]+|\d[\d_]*(?:\.\d[\d_]*)?(?:[eE][+-]?\d[\d_]*)?)[A-Za-z0-9_]*/);
        if (match) { emit('tok-num', match[0]); index += match[0].length; continue; }
      }
      if (/[A-Za-z_]/.test(ch)) {
        const match = text.slice(index).match(/^[A-Za-z_][A-Za-z0-9_]*/);
        const word = match[0];
        let probe = index + word.length;
        while (probe < text.length && (text[probe] === ' ' || text[probe] === '\t')) probe += 1;
        let klass = '';
        if (MORROW_KEYWORDS.has(word)) klass = 'tok-kw';
        else if (MORROW_BUILTINS.has(word)) klass = 'tok-fn';
        else if (/^[A-Z]/.test(word)) klass = 'tok-type';
        else if (text[probe] === '(') klass = 'tok-fn';
        emit(klass, word);
        index += word.length;
        continue;
      }
      emit('', ch);
      index += 1;
    }
    return out;
  }

  function highlightMorrowCode(root = main) {
    $$('pre code.language-morrow', root).forEach((block) => {
      if (block.dataset.highlighted === '1') return;
      block.innerHTML = highlightMorrowSource(block.textContent || '');
      block.dataset.highlighted = '1';
    });
  }

  const morrowMonarchLanguage = {
    defaultToken: '',
    tokenPostfix: '.morrow',
    keywords: [...MORROW_KEYWORDS],
    builtins: [...MORROW_BUILTINS],
    tokenizer: {
      root: [
        [/\/\/.*$/, 'comment'],
        [/\/\*/, 'comment', '@blockComment'],
        [/@[A-Za-z_][A-Za-z0-9_]*/, 'annotation'],
        [/r"/, 'string', '@rawString'],
        [/b"/, 'string', '@string'],
        [/"/, 'string', '@string'],
        [/'(?:[^'\\]|\\.)'/, 'string'],
        [/'[A-Za-z_][A-Za-z0-9_]*/, 'annotation'],
        [/0[xX][0-9a-fA-F_]+[A-Za-z0-9_]*/, 'number.hex'],
        [/0[oO][0-7_]+[A-Za-z0-9_]*/, 'number.octal'],
        [/0[bB][01_]+[A-Za-z0-9_]*/, 'number.binary'],
        [/\d[\d_]*\.\d[\d_]*(?:[eE][+-]?\d[\d_]*)?[A-Za-z0-9_]*/, 'number.float'],
        [/\d[\d_]*(?:[eE][+-]?\d[\d_]*)?[A-Za-z0-9_]*/, 'number'],
        [/[A-Z][A-Za-z0-9_]*/, { cases: { '@keywords': 'keyword', '@default': 'type.identifier' } }],
        [/[a-z_][A-Za-z0-9_]*(?=\s*\()/, { cases: { '@keywords': 'keyword', '@builtins': 'predefined', '@default': 'function.call' } }],
        [/[a-z_][A-Za-z0-9_]*/, { cases: { '@keywords': 'keyword', '@builtins': 'predefined', '@default': 'identifier' } }],
        [/[{}()\[\]]/, '@brackets'],
        [/[;,.]/, 'delimiter'],
        [/[+\-*/%=!<>&|^~?]+/, 'operator'],
      ],
      blockComment: [
        [/[^/*]+/, 'comment'],
        [/\/\*/, 'comment', '@push'],
        [/\*\//, 'comment', '@pop'],
        [/[/*]/, 'comment'],
      ],
      string: [
        [/\\./, 'string.escape'],
        [/"/, 'string', '@pop'],
        [/[^\\"]+/, 'string'],
      ],
      rawString: [
        [/"/, 'string', '@pop'],
        [/[^"]+/, 'string'],
      ],
    },
  };

  function registerMorrowLanguage(monaco) {
    if (monaco.languages.getLanguages().some((language) => language.id === 'morrow')) return;
    monaco.languages.register({ id: 'morrow', extensions: ['.morrow'], aliases: ['Morrow', 'morrow'] });
    monaco.languages.setLanguageConfiguration('morrow', {
      comments: { lineComment: '//', blockComment: ['/*', '*/'] },
      brackets: [['{', '}'], ['(', ')'], ['[', ']']],
      autoClosingPairs: [
        { open: '{', close: '}' }, { open: '(', close: ')' }, { open: '[', close: ']' },
        { open: '"', close: '"', notIn: ['string'] },
      ],
      surroundingPairs: [
        { open: '{', close: '}' }, { open: '(', close: ')' }, { open: '[', close: ']' },
        { open: '"', close: '"' },
      ],
      indentationRules: { increaseIndentPattern: /^.*\{[^}"']*$/, decreaseIndentPattern: /^\s*\}/ },
      wordPattern: /[A-Za-z_][A-Za-z0-9_]*/,
    });
    monaco.languages.setMonarchTokensProvider('morrow', morrowMonarchLanguage);
    monaco.editor.defineTheme('morrow-dark', {
      base: 'vs-dark',
      inherit: true,
      rules: [
        { token: 'comment', foreground: '64748b', fontStyle: 'italic' },
        { token: 'keyword', foreground: '93c5fd' },
        { token: 'type.identifier', foreground: '5eead4' },
        { token: 'string', foreground: '6ee7b7' },
        { token: 'string.escape', foreground: 'a7f3d0' },
        { token: 'number', foreground: 'fbbf24' },
        { token: 'annotation', foreground: 'c4b5fd' },
        { token: 'predefined', foreground: 'fcd34d' },
        { token: 'function.call', foreground: 'fcd34d' },
        { token: 'operator', foreground: '94a3b8' },
        { token: 'delimiter', foreground: '94a3b8' },
        { token: 'identifier', foreground: 'e6edf7' },
      ],
      colors: {
        'editor.background': '#080d18',
        'editor.foreground': '#e6edf7',
        'editorLineNumber.foreground': '#475569',
        'editorLineNumber.activeForeground': '#94a3b8',
        'editor.lineHighlightBackground': '#111a2d99',
        'editorCursor.foreground': '#34d399',
        'editor.selectionBackground': '#34d39933',
        'editor.inactiveSelectionBackground': '#34d39922',
        'editorIndentGuide.background1': '#1e293b',
        'editorWhitespace.foreground': '#334155',
        'editorBracketMatch.background': '#34d39922',
        'editorBracketMatch.border': '#34d399',
        'editorGutter.background': '#080d18',
        'editorWidget.background': '#111a2d',
        'editorWidget.border': '#334155',
      },
    });
  }

  function loadScript(src) {
    return new Promise((resolve, reject) => {
      const script = document.createElement('script');
      script.src = src;
      script.async = true;
      script.onload = () => resolve();
      script.onerror = () => reject(new Error('Could not load the editor script.'));
      document.head.appendChild(script);
    });
  }

  function ensureMonaco() {
    if (window.__morrowMonaco) return Promise.resolve(window.__morrowMonaco);
    if (!state.monacoPromise) {
      state.monacoPromise = (async () => {
        const base = new URL('vendor/monaco/', location.href).href.replace(/\/$/, '');
        if (!document.querySelector('link[data-morrow-monaco]')) {
          const link = document.createElement('link');
          link.rel = 'stylesheet';
          link.href = `${base}/vs/editor/editor.main.css`;
          link.dataset.morrowMonaco = '1';
          document.head.appendChild(link);
        }
        window.MonacoEnvironment = {
          baseUrl: `${base}/`,
          getWorkerUrl: () => new URL('vendor/monaco/worker.js', location.href).href,
        };
        await loadScript(`${base}/vs/loader.js`);
        await new Promise((resolve, reject) => {
          window.require.config({ paths: { vs: `${base}/vs` } });
          window.require(['vs/editor/editor.main'], resolve, reject);
        });
        registerMorrowLanguage(window.monaco);
        window.__morrowMonaco = window.monaco;
        return window.monaco;
      })().catch((error) => { state.monacoPromise = null; throw error; });
    }
    return state.monacoPromise;
  }

  async function loadExamples() {
    if (state.examples) return state.examples;
    const response = await fetch(new URL('data/examples.json', location.href));
    if (!response.ok) throw new Error('Example programs are missing. Run `python3 tools/build_website.py`.');
    state.examples = await response.json();
    return state.examples;
  }

  const PLAYGROUND_ENGINES = {
    vm: 'Bytecode VM',
    interpreter: 'Interpreter',
    native: 'Native C output',
  };

  function createWorkerRuntime() {
    return new Promise((resolve, reject) => {
      let worker;
      try {
        worker = new Worker(new URL('assets/morrow-worker.js', location.href));
      } catch (error) {
        reject(new Error(`Cannot start the playground worker: ${error.message}`));
        return;
      }
      let nextId = 1;
      const pending = new Map();
      const rejectPending = (error) => {
        for (const entry of pending.values()) entry.reject(error);
        pending.clear();
      };
      const request = (message) => new Promise((resolveRequest, rejectRequest) => {
        const id = nextId;
        nextId += 1;
        pending.set(id, { resolve: resolveRequest, reject: rejectRequest });
        worker.postMessage({ ...message, id });
      });
      worker.addEventListener('message', (event) => {
        const message = event.data || {};
        const entry = pending.get(message.id);
        if (!entry) return;
        pending.delete(message.id);
        if (message.error) entry.reject(new Error(message.error));
        else entry.resolve(message.ready ? true : message.result);
      });
      worker.addEventListener('error', (event) => {
        event.preventDefault();
        rejectPending(new Error(event.message || 'The playground worker stopped.'));
      });
      worker.addEventListener('messageerror', () => {
        rejectPending(new Error('The playground worker sent an unreadable message.'));
      });
      request({ type: 'init' })
        .then(() => {
          resolve({
            worker,
            run: (source, options = {}) => request({
              type: 'run',
              source,
              engine: options.engine || state.playgroundEngine || 'vm',
              stdin: options.stdin || '',
            }),
          });
        })
        .catch((error) => {
          worker.terminate();
          state.morrowRuntime = null;
          state.morrowRuntimePromise = null;
          reject(error);
        });
    });
  }

  function loadMorrowRuntime() {
    if (state.morrowRuntime) return Promise.resolve(state.morrowRuntime);
    if (!state.morrowRuntimePromise) {
      state.morrowRuntimePromise = createWorkerRuntime()
        .then((runtime) => { state.morrowRuntime = runtime; return runtime; })
        .catch((error) => { state.morrowRuntimePromise = null; throw error; });
    }
    return state.morrowRuntimePromise;
  }

  function formatPlaygroundResult(result) {
    if (result.diagnostics) {
      return { text: result.diagnostics.trimEnd(), error: true, status: 'compile error' };
    }
    if (result.mode === 'native') {
      return { text: (result.c_source || '(no C output)').trimEnd(), error: false, status: 'C generated' };
    }
    if (result.mode === 'test') {
      const tests = result.tests || [];
      const lines = [`running ${tests.length} test(s)`];
      for (const outcome of tests) {
        lines.push(`test ${outcome.name} ... ${outcome.passed ? 'ok' : 'FAILED'}`);
        if (!outcome.passed && outcome.message) lines.push(`  ${outcome.message}`);
        if (outcome.passed && outcome.stdout) lines.push(outcome.stdout.replace(/\n$/, ''));
      }
      const failed = tests.filter((outcome) => !outcome.passed).length;
      lines.push(failed ? `${failed} failed, ${tests.length - failed} passed` : `${tests.length} passed`);
      return { text: lines.join('\n'), error: failed > 0, status: failed ? 'tests failed' : 'tests passed' };
    }
    let text = result.stdout || '';
    if (result.stderr) text += (text && !text.endsWith('\n') ? '\n' : '') + result.stderr;
    if (!text) text = result.exit_code === 0 ? '(no output)' : `(exit code ${result.exit_code})`;
    return { text: text.replace(/\n$/, ''), error: !result.ok || result.exit_code !== 0, status: result.ok ? 'ok' : `exit ${result.exit_code}` };
  }

  function setPlaygroundOutput(session, text, { error = false, status = 'ready', badge = '' } = {}) {
    if (state.playground !== session) return;
    const output = document.getElementById('playground-output-code');
    const outputBox = document.getElementById('playground-output');
    const statusBadge = document.getElementById('playground-status');
    if (output) output.textContent = text;
    if (outputBox) outputBox.classList.toggle('error', Boolean(error));
    if (statusBadge) {
      statusBadge.textContent = status;
      statusBadge.className = `badge ${badge}`.trim();
    }
  }

  async function viewPlayground(isCurrent) {
    document.title = 'Playground — Morrow';
    main.innerHTML = `
      <p class="eyebrow">Playground</p>
      <h1>Try Morrow online</h1>
      <p class="lead">Pick an example, edit it, and press <strong>Run</strong>. Programs run in a Web Worker in your browser with WebAssembly: choose the bytecode VM, the interpreter or the native C generator. Edits are temporary: they stay in this tab until you reload, and nothing is uploaded.</p>
      ${loadingHtml('Loading the editor and the Morrow compiler')}`;
    let payload;
    try {
      payload = await loadExamples();
    } catch (error) {
      if (!isCurrent()) return;
      main.innerHTML = `<p class="eyebrow">Playground</p><h1>Try Morrow online</h1><div class="panel">${errorPanel('Cannot load the examples', error.message, 'retry')}</div>`;
      document.getElementById('retry-button')?.addEventListener('click', () => render());
      return;
    }
    if (!isCurrent()) return;
    const examples = payload.examples || [];
    if (!examples.length) {
      main.innerHTML = `<p class="eyebrow">Playground</p><h1>Try Morrow online</h1><div class="empty">No examples are available. Run <code>python3 tools/build_website.py</code>.</div>`;
      return;
    }
    if (!examples.some((example) => example.name === state.playgroundExample)) state.playgroundExample = examples[0].name;
    const session = { examples, current: state.playgroundExample, editor: null, edits: state.playgroundEdits };
    state.playground = session;

    main.innerHTML = `
      <p class="eyebrow">Playground</p>
      <h1>Try Morrow online</h1>
      <p class="lead">Pick an example, edit it, and press <strong>Run</strong>. Programs run in a Web Worker in your browser with WebAssembly: choose the bytecode VM, the interpreter or the native C generator. Edits are temporary: they stay in this tab until you reload, and nothing is uploaded.</p>
      <div class="playground-toolbar">
        <div class="field">
          <label for="playground-example">Example</label>
          <select id="playground-example">
            ${examples.map((example) => `<option value="${esc(example.name)}"${example.name === session.current ? ' selected' : ''}>${esc(example.name)}${example.description ? ` — ${esc(example.description)}` : ''}</option>`).join('')}
          </select>
        </div>
        <div class="field">
          <label for="playground-engine">Engine</label>
          <select id="playground-engine">
            <option value="vm"${state.playgroundEngine === 'vm' ? ' selected' : ''}>Bytecode VM</option>
            <option value="interpreter"${state.playgroundEngine === 'interpreter' ? ' selected' : ''}>Interpreter</option>
            <option value="native"${state.playgroundEngine === 'native' ? ' selected' : ''}>Native C output</option>
          </select>
        </div>
        <div class="field playground-stdin-field">
          <label for="playground-stdin">Standard input</label>
          <textarea id="playground-stdin" rows="2" spellcheck="false" placeholder="Text passed to input() and readLine()"></textarea>
        </div>
        <button class="btn primary" id="playground-run" type="button" disabled>Run</button>
        <button class="btn" id="playground-reset" type="button">Reset example</button>
        <span class="muted small">Ctrl+Enter runs the code. Edits are not saved.</span>
      </div>
      <div class="playground-shell">
        <div class="playground-editor-card">
          <div id="playground-editor" class="playground-editor" aria-label="Morrow source editor"></div>
          <div class="playground-loading" id="playground-loading">${loadingHtml('Loading Monaco editor and compiler')}</div>
        </div>
        <section class="playground-output-card" aria-label="Program output">
          <div class="playground-output-head"><h2>Output</h2><span class="badge" id="playground-status">loading</span></div>
          <pre class="playground-output" id="playground-output"><code id="playground-output-code">Loading editor and compiler...</code></pre>
          <p class="muted small playground-note" id="playground-note"></p>
        </section>
      </div>`;

    const select = document.getElementById('playground-example');
    const engineSelect = document.getElementById('playground-engine');
    const runButton = document.getElementById('playground-run');
    const resetButton = document.getElementById('playground-reset');
    const sourceFor = (name) => {
      const example = examples.find((entry) => entry.name === name) || examples[0];
      return Object.prototype.hasOwnProperty.call(session.edits, name) ? session.edits[name] : example.source;
    };
    const updateNote = () => {
      const example = examples.find((entry) => entry.name === session.current) || examples[0];
      const note = document.getElementById('playground-note');
      const engineLabel = PLAYGROUND_ENGINES[state.playgroundEngine] || state.playgroundEngine;
      if (note) note.textContent = `${example.file}${example.mode === 'test' ? ' · runs @test functions' : ''} · ${engineLabel}`;
      if (resetButton) resetButton.disabled = !Object.prototype.hasOwnProperty.call(session.edits, session.current);
    };

    const runPlayground = async () => {
      if (!session.editor || state.playground !== session) return;
      runButton.disabled = true;
      const engine = state.playgroundEngine;
      const engineLabel = PLAYGROUND_ENGINES[engine] || engine;
      setPlaygroundOutput(session, `Running with ${engineLabel}...`, { status: 'running' });
      try {
        const runtime = await loadMorrowRuntime();
        if (state.playground !== session || !session.editor) return;
        const stdinField = document.getElementById('playground-stdin');
        const stdin = stdinField ? stdinField.value : '';
        const result = await runtime.run(session.editor.getValue(), { engine, stdin });
        if (state.playground !== session) return;
        const formatted = formatPlaygroundResult(result);
        setPlaygroundOutput(session, formatted.text, {
          error: formatted.error,
          status: formatted.status,
          badge: formatted.error ? 'danger' : 'accent',
        });
      } catch (error) {
        setPlaygroundOutput(session, `Cannot run the program: ${error.message}`, { error: true, status: 'failed', badge: 'danger' });
      } finally {
        if (state.playground === session) runButton.disabled = false;
      }
    };

    runButton.addEventListener('click', runPlayground);

    select.addEventListener('change', () => {
      session.current = select.value;
      state.playgroundExample = select.value;
      if (session.editor) session.editor.setValue(sourceFor(session.current));
      const example = examples.find((entry) => entry.name === session.current) || examples[0];
      setPlaygroundOutput(session, `Loaded ${example.file}. Press Run to execute it.`, { status: 'ready' });
      updateNote();
    });

    if (engineSelect) {
      engineSelect.addEventListener('change', () => {
        state.playgroundEngine = engineSelect.value;
        const engineLabel = PLAYGROUND_ENGINES[state.playgroundEngine] || state.playgroundEngine;
        setPlaygroundOutput(session, `Engine: ${engineLabel}. Press Run to execute ${session.current}.morrow.`, { status: 'ready' });
        updateNote();
      });
    }

    resetButton.addEventListener('click', () => {
      delete session.edits[session.current];
      const example = examples.find((entry) => entry.name === session.current) || examples[0];
      if (session.editor) session.editor.setValue(example.source);
      setPlaygroundOutput(session, `Restored ${example.file}.`, { status: 'ready' });
      updateNote();
      toast(`Restored ${example.file}`, 'success');
    });

    updateNote();
    try {
      const [monaco] = await Promise.all([ensureMonaco(), loadMorrowRuntime()]);
      if (!isCurrent() || state.playground !== session) return;
      const container = document.getElementById('playground-editor');
      if (!container) return;
      document.getElementById('playground-loading')?.remove();
      const editor = monaco.editor.create(container, {
        value: sourceFor(session.current),
        language: 'morrow',
        theme: 'morrow-dark',
        automaticLayout: true,
        minimap: { enabled: false },
        fontSize: 14,
        lineHeight: 22,
        tabSize: 4,
        insertSpaces: true,
        scrollBeyondLastLine: false,
        smoothScrolling: true,
        padding: { top: 12, bottom: 12 },
        renderWhitespace: 'selection',
        fixedOverflowWidgets: true,
        ariaLabel: 'Morrow source editor',
      });
      session.editor = editor;
      const cleanup = () => {
        try { editor.dispose(); } catch { /* already disposed */ }
        if (state.playground === session) state.playground = null;
        session.editor = null;
      };
      state.playgroundCleanup = cleanup;
      editor.onDidChangeModelContent(() => {
        const example = examples.find((entry) => entry.name === session.current) || examples[0];
        const value = editor.getValue();
        if (value === example.source) delete session.edits[session.current];
        else session.edits[session.current] = value;
        updateNote();
      });
      editor.addCommand(monaco.KeyMod.CtrlCmd | monaco.KeyCode.Enter, () => { runPlayground(); });
      runButton.disabled = false;
      updateNote();
      setPlaygroundOutput(session, `Ready. Press Run (or Ctrl+Enter) to execute ${session.current}.morrow.`, { status: 'ready' });
      window.setTimeout(() => { if (state.playground === session && session.editor) editor.layout(); }, 0);
    } catch (error) {
      if (!isCurrent() || state.playground !== session) return;
      runButton.disabled = true;
      setPlaygroundOutput(session, `Cannot load the editor or compiler: ${error.message}`, { error: true, status: 'failed', badge: 'danger' });
    }
  }

  /* ---------- shared render helpers ---------- */

  function loadingHtml(message = 'Loading') {
    return `<p class="loading"><span class="spinner"></span>${esc(message)}...</p>`;
  }

  function errorPanel(title, message, retry = '') {
    return `<div class="notice error"><strong>${esc(title)}</strong><p>${esc(message)}</p>${retry ? `<button class="btn small" id="retry-button" type="button">Try again</button>` : ''}</div>`;
  }

  const KIND_LABELS = {
    application: 'Application', library: 'Morrow library', 'native-library': 'Morrow C library', toolchain: 'Toolchain',
  };

  function kindBadge(kind) {
    const label = KIND_LABELS[kind] || kind || 'Package';
    return `<span class="badge blue">${esc(label)}</span>`;
  }

  function tierBadge(tier) {
    const map = {
      'fully-tested': ['accent', 'Fully tested'],
      'compiled-and-smoke-tested': ['blue', 'Compiled and smoke-tested'],
      'experimental': ['warn', 'Experimental'],
    };
    const [style, label] = map[tier] || ['', tier || 'Unverified'];
    return `<span class="badge ${style}">${esc(label)}</span>`;
  }

  function packageCard(pkg) {
    const name = encodeURIComponent(pkg.name);
    return `<a class="card card-link pkg-card" href="#/packages/${name}">
      <div class="pkg-top"><span class="pkg-name">${esc(pkg.name)}</span>${kindBadge(pkg.kind)}</div>
      <p class="pkg-desc">${esc(pkg.description || 'No description')}</p>
      <div class="badge-row">
        <span class="badge">v${esc(pkg.latest_version || '0.0.0')}</span>
        ${pkg.signed ? '<span class="badge accent">Signed</span>' : ''}
        ${pkg.private ? '<span class="badge warn">Private</span>' : ''}
      </div>
      <div class="pkg-meta"><span>${esc(pkg.downloads)} downloads</span><span>${esc(pkg.versions)} version${pkg.versions === 1 ? '' : 's'}</span><span>${esc((pkg.owners || []).join(', '))}</span></div>
    </a>`;
  }

  function packageGrid(packages, emptyMessage) {
    if (!packages || !packages.length) return `<div class="empty">${esc(emptyMessage)}</div>`;
    return `<div class="pkg-grid">${packages.map(packageCard).join('')}</div>`;
  }

  function saveAuth(auth) {
    state.token = auth.token;
    state.user = auth.user;
    localStorage.setItem('morrow_token', auth.token);
    localStorage.setItem('morrow_user', JSON.stringify(auth.user));
    updateNavAccount();
  }

  function clearAuth() {
    state.token = '';
    state.user = null;
    localStorage.removeItem('morrow_token');
    localStorage.removeItem('morrow_user');
    updateNavAccount();
  }

  function updateNavAccount() {
    const link = document.getElementById('nav-account');
    if (link) link.textContent = state.user ? state.user.username : 'Sign in';
  }

  async function refreshRegistryStatus() {
    const pill = document.getElementById('registry-status');
    const label = document.getElementById('registry-status-text');
    if (!pill || !label) return;
    pill.classList.remove('online', 'offline');
    try {
      const health = await api('/health', { token: '' });
      pill.classList.add('online');
      label.textContent = `Registry online · ${health.api}`;
    } catch {
      pill.classList.add('offline');
      label.textContent = 'Registry offline';
    }
  }

  /* ---------- routing ---------- */

  function parseHash() {
    let raw = location.hash.replace(/^#/, '') || '/';
    let anchor = '';
    const second = raw.indexOf('#', 1);
    if (second >= 0) { anchor = raw.slice(second + 1); raw = raw.slice(0, second); }
    const [pathPart, queryPart = ''] = raw.split('?');
    const params = {};
    new URLSearchParams(queryPart).forEach((value, key) => { params[key] = value; });
    const path = pathPart.startsWith('/') ? pathPart : `/${pathPart}`;
    return { path, params, anchor };
  }

  function segment(value) {
    try { return decodeURIComponent(value); } catch { return value; }
  }

  let renderCounter = 0;

  async function render() {
    renderCounter += 1;
    const token = renderCounter;
    state.renderToken = token;
    const isCurrent = () => state.renderToken === token && renderCounter === token;
    if (state.playgroundCleanup) {
      const cleanup = state.playgroundCleanup;
      state.playgroundCleanup = null;
      cleanup();
    }
    state.playground = null;
    const { path, params, anchor } = parseHash();
    const parts = path.split('/').filter(Boolean).map(segment);
    document.getElementById('site-nav')?.classList.remove('open');
    document.querySelectorAll('.site-nav a').forEach((link) => link.classList.remove('active'));
    const activeRoot = parts[0] || 'home';
    const navKey = ['playground', 'learn', 'docs', 'packages', 'downloads', 'community', 'account'].includes(activeRoot) ? activeRoot : 'home';
    document.querySelector(`.site-nav a[data-route="${navKey}"]`)?.classList.add('active');
    document.title = 'Morrow — the language, packages and tools';
    try {
      if (parts.length === 0) await viewHome(isCurrent);
      else if (parts[0] === 'playground') await viewPlayground(isCurrent);
      else if (parts[0] === 'learn') await viewDocs(params, parts.slice(1).join('/'), anchor, isCurrent, 'learn');
      else if (parts[0] === 'docs') await viewDocs(params, parts.slice(1).join('/'), anchor, isCurrent, 'docs');
      else if (parts[0] === 'packages' && parts.length > 1) await viewPackage(parts.slice(1).join('/'), params, isCurrent);
      else if (parts[0] === 'packages') await viewPackages(params, isCurrent);
      else if (parts[0] === 'downloads') await viewDownloads(isCurrent);
      else if (parts[0] === 'community') await viewCommunity(isCurrent);
      else if (parts[0] === 'account') await viewAccount(isCurrent);
      else if (parts[0] === 'publisher' && parts[1]) await viewPublisher(parts[1], isCurrent);
      else await viewNotFound(path);
    } catch (error) {
      if (!isCurrent()) return;
      main.innerHTML = `<div class="panel">${errorPanel('Something went wrong', error.message)}</div>`;
    }
    if (anchor && isCurrent()) {
      requestAnimationFrame(() => {
        const target = document.getElementById(anchor);
        if (target) target.scrollIntoView({ behavior: 'smooth', block: 'start' });
      });
    } else if (isCurrent()) {
      window.scrollTo({ top: 0, behavior: 'instant' in window ? 'instant' : 'auto' });
    }
  }

  function viewNotFound(path) {
    main.innerHTML = `<div class="panel"><p class="eyebrow">404</p><h1>Page not found</h1>
      <p class="lead">No page matches <code>${esc(path)}</code>.</p>
      <div class="btn-row"><a class="btn primary" href="#/">Go home</a><a class="btn" href="#/docs">Read the docs</a></div></div>`;
  }
  /* ---------- home ---------- */

  async function viewHome(isCurrent) {
    main.innerHTML = `
      <section class="hero">
        <div>
          <p class="eyebrow">The Morrow programming language</p>
          <h1>Small language.<br><span class="grad">Five execution models.</span></h1>
          <p class="lead">Morrow is a statically typed language with explicit capabilities, a clean C-style syntax and one toolchain for source, native code, bytecode, fused executables and compiler-free VM-fused applications. Packages, toolchains and plugins share one <code>.mpk</code> format and one registry API.</p>
          <div class="btn-row hero-actions">
            <a class="btn primary" href="#/playground">Try it online</a>
            <a class="btn" href="#/learn">Learn from zero</a>
            <a class="btn" href="#/docs/docs/getting-started">Get started</a>
            <a class="btn ghost" href="#/downloads">Download Morrow</a>
            <a class="btn ghost" href="#/packages">Browse packages</a>
          </div>
          <div class="hero-search">
            <form class="search-box" id="home-docs-search" role="search">
              <input id="home-docs-input" type="search" placeholder="Search documentation: packages, VM, capabilities..." aria-label="Search documentation">
              <button class="btn" type="submit">Search docs</button>
            </form>
          </div>
          <div class="hero-search">
            <form class="search-box" id="home-packages-search" role="search">
              <input id="home-packages-input" type="search" placeholder="Search packages: math, tools, toolchain..." aria-label="Search packages">
              <button class="btn" type="submit">Search packages</button>
            </form>
          </div>
        </div>
        <div class="hero-code" aria-label="Morrow example">
<span class="c">// one source, five ways to run it</span><br>
<span class="k">fn</span> <span class="f">main</span>() {<br>
&nbsp;&nbsp;<span class="f">print</span>(<span class="s">"Hello from Morrow!"</span>)<br>
}<br><br>
<span class="c">$ morrow run hello.morrow</span><br>
<span class="c">$ morrow build hello.morrow</span><br>
<span class="c">$ morrow build hello.morrow --bytecode -o hello.mbc</span><br>
<span class="c">$ morrowvm hello.mbc</span><br>
<span class="c">$ morrow build hello.morrow --fused -o hello</span><br>
<span class="c">$ morrow build --fused --target all hello.morrow -o dist</span><br>
<span class="c">$ morrow build --fused-vm --target all hello.morrow -o dist-vm</span>
        </div>
      </section>

      <div class="stat-strip">
        <div class="stat"><strong>5</strong><span>execution models</span></div>
        <div class="stat"><strong>4</strong><span>package kinds in one format</span></div>
        <div class="stat"><strong>1.0</strong><span><code>.mpk</code> package format</span></div>
        <div class="stat"><strong id="home-version">latest</strong><span>Morrow version</span></div>
      </div>

      <section class="section" id="home-features">
        <div class="section-head"><div><p class="eyebrow">Language</p><h2>Core characteristics</h2></div>
          <a href="#/docs/spec/00-vision">Read the specification</a></div>
        <div class="grid cols-3">
          <div class="card"><span class="feature-icon">01 / types</span><h3>Static types with inference</h3><p>Integers, floats, strings, booleans, arrays, maps, records and enums. <code>let</code> infers the type; functions declare it. Generics and traits are specified as planned work, not finished features.</p></div>
          <div class="card"><span class="feature-icon">02 / effects</span><h3>Capabilities and effects</h3><p>Authority is an explicit parameter. <code>Args</code>, <code>Fs</code> and read-only <code>Assets</code> are checked by the compiler, so a function without them cannot read files or assets.</p></div>
          <div class="card"><span class="feature-icon">03 / execution</span><h3>One semantics, five models</h3><p>The interpreter, native backend, MorrowVM bytecode, fused executables and true VM-fused executables all run the same language. A fused executable embeds bytecode and a VM host; it is not native code. <code>--fused-vm</code> combines a prebuilt v0.6.1 MorrowVM runtime with an embedded MPK payload for five official targets and never invokes a local C compiler.</p></div>
          <div class="card"><span class="feature-icon">04 / packages</span><h3>Unified <code>.mpk</code> packages</h3><p>Applications, Morrow libraries, Morrow C libraries and toolchains use one versioned archive with headers, docs, dependencies, integrity hashes and optional signatures.</p></div>
          <div class="card"><span class="feature-icon">05 / toolchains</span><h3>Declarative toolchains</h3><p>Write a compiler or VM in Morrow, ship native binaries, or mix both in a hybrid toolchain. Components run only when the toolchain declares a permission and the project grants it.</p></div>
          <div class="card"><span class="feature-icon">06 / C packages</span><h3>C libraries in the ecosystem</h3><p>The <code>native-library</code> package kind stores platform C libraries and headers. Native builds link packaged C libraries through header declarations. <code>--fused-vm</code> embeds a target shared library plus a C ABI manifest, extracts it at runtime and calls supported scalar/string/list/pointer signatures through runtime FFI; missing or static-only target libraries fail clearly. Structs by value, callbacks and variadics are not supported by the VM FFI.</p></div>
        </div>
      </section>

      <section class="section" id="home-packages">
        <div class="section-head"><div><p class="eyebrow">Registry</p><h2>Packages and tools</h2></div>
          <a href="#/packages">Browse all packages</a></div>
        <div id="home-packages-list">${loadingHtml('Reading the registry')}</div>
      </section>

      <section class="section" id="home-execution">
        <div class="section-head"><div><p class="eyebrow">Workflow</p><h2>From source to distribution</h2></div>
          <a href="#/docs/docs/cli">CLI reference</a></div>
        <div class="grid cols-4">
          <div class="card"><span class="feature-icon">interpreter</span><h3><code>morrow run</code></h3><p>Checks and runs a source file directly. Best for small scripts, tests and quick iteration.</p></div>
          <div class="card"><span class="feature-icon">native</span><h3><code>morrow build</code></h3><p>Emits C and compiles it with the host C compiler. Targets are listed by <code>morrow target list</code>.</p></div>
          <div class="card"><span class="feature-icon">bytecode</span><h3><code>morrow build --bytecode</code></h3><p>Produces a validated <code>.mbc</code> image for <code>morrowvm</code>, the standalone virtual machine.</p></div>
          <div class="card"><span class="feature-icon">fused</span><h3><code>morrow build --fused</code></h3><p>Appends bytecode and assets to a host binary, or use <code>--target linux-x86_64</code>, repeated targets or <code>--target all</code> to fuse with checksum-verified prebuilt MorrowVM runtimes. One standalone file per target, with no C compiler and no runtime to install.</p></div>
          <div class="card"><span class="feature-icon">vm-fused</span><h3><code>morrow build --fused-vm</code></h3><p>True VM fusion: a prebuilt target MorrowVM runtime plus an embedded MPK payload, printed explicitly and assembled without any C compiler or SDK. Supports pure Morrow and packaged C shared libraries for all five targets, release mode, assets, offline builds and <code>--runtime-tag</code>.</p></div>
        </div>
      </section>

      <section class="section" id="home-downloads">
        <div class="section-head"><div><p class="eyebrow">Downloads</p><h2>Get Morrow</h2></div>
          <a href="#/downloads">All downloads and checksums</a></div>
        <div id="home-download-summary">${loadingHtml('Reading GitHub Releases')}</div>
      </section>

      <section class="section" id="home-community">
        <div class="section-head"><div><p class="eyebrow">Community</p><h2>Publishers, organizations and contributors</h2></div>
          <a href="#/community">Community hub</a></div>
        <div class="grid cols-3">
          <a class="card card-link" href="#/community"><h3>Publishers and organizations</h3><p>Package owners are developer accounts or organizations. Public packages download without an account; publishing and private packages need a token.</p></a>
          <a class="card card-link" href="#/docs/docs/packages"><h3>Publish a package</h3><p>Create a library, run <code>morrow pkg publish</code>, and add a signature with <code>morrow pkg keygen</code> and <code>--sign</code>.</p></a>
          <a class="card card-link" href="${REPO_URL}" target="_blank" rel="noopener"><h3>Contribute on GitHub</h3><p>Specification, compiler crates, editor extensions and examples live in one repository. Read <a href="#/docs/docs/contributing">how to contribute</a>.</p></a>
        </div>
      </section>`;

    document.getElementById('home-docs-search').addEventListener('submit', (event) => {
      event.preventDefault();
      const query = document.getElementById('home-docs-input').value.trim();
      location.hash = query ? `#/docs?q=${encodeURIComponent(query)}` : '#/docs';
    });
    document.getElementById('home-packages-search').addEventListener('submit', (event) => {
      event.preventDefault();
      const query = document.getElementById('home-packages-input').value.trim();
      location.hash = query ? `#/packages?q=${encodeURIComponent(query)}` : '#/packages';
    });

    try {
      const versions = await loadVersions();
      if (isCurrent()) document.getElementById('home-version').textContent = `v${versions.current}`;
    } catch { /* docs data is optional on the home page */ }

    try {
      const data = await api('/packages?limit=6', { token: '' });
      if (!isCurrent()) return;
      const list = [...data.packages].sort((left, right) => (right.downloads - left.downloads) || left.name.localeCompare(right.name));
      document.getElementById('home-packages-list').innerHTML = list.length
        ? `${packageGrid(list)}<p class="muted small" style="margin-top:0.8rem">${data.total} package${data.total === 1 ? '' : 's'} on this registry.</p>`
        : `<div class="empty"><strong>No packages published yet.</strong><p>Publish the first one with <code>morrow pkg publish .</code> from a project directory.</p><a class="btn small" href="#/docs/docs/packages">Package guide</a></div>`;
    } catch (error) {
      if (!isCurrent()) return;
      document.getElementById('home-packages-list').innerHTML = `<div class="notice"><strong>The registry is not answering.</strong> ${esc(error.message)} <a href="#/docs/docs/registry">Registry setup</a></div>`;
    }

    loadReleases().then((releases) => {
      if (!isCurrent()) return;
      const target = document.getElementById('home-download-summary');
      if (!target) return;
      if (!releases.length) {
        target.innerHTML = `<div class="notice">No GitHub Release has been published yet. <a href="${REPO_URL}/releases" target="_blank" rel="noopener">Check releases on GitHub</a> or <a href="#/docs/docs/installation">build from source</a>.</div>`;
        return;
      }
      const latest = releases.find((release) => !release.prerelease && !release.draft) || releases[0];
      const assets = (latest.assets || []).filter((asset) => /^(morrow|morrowvm)-(linux|macos|windows)-(x86_64|aarch64)\.(tar\.gz|zip)$/.test(asset.name));
      target.innerHTML = `<div class="panel"><div class="row between">
        <div><h3 style="margin-bottom:0.2rem">Morrow ${esc(latest.tag_name)}</h3>
        <p class="muted small" style="margin:0">${assets.length} CLI archive${assets.length === 1 ? '' : 's'} · published ${esc(formatDate(Date.parse(latest.published_at) / 1000))}${latest.prerelease ? ' · pre-release' : ''}</p></div>
        <div class="btn-row"><a class="btn primary" href="#/downloads">Choose a platform</a><a class="btn" href="${esc(latest.html_url)}" target="_blank" rel="noopener">Release on GitHub</a></div>
      </div><div class="badge-row" style="margin-top:0.8rem">${assets.map((asset) => `<span class="badge">${esc(asset.name)}</span>`).join('')}</div></div>`;
    }).catch((error) => {
      if (!isCurrent()) return;
      const target = document.getElementById('home-download-summary');
      if (target) target.innerHTML = `<div class="notice">GitHub Releases could not be loaded: ${esc(error.message)}. <a href="${REPO_URL}/releases" target="_blank" rel="noopener">Open releases on GitHub</a>.</div>`;
    });
  }

  /* ---------- documentation ---------- */

  async function loadVersions() {
    if (state.versions) return state.versions;
    let response;
    try {
      response = await fetch(new URL('data/versions.json', location.href));
    } catch {
      throw new Error('Documentation data is missing. Run `python3 tools/build_website.py`.');
    }
    if (!response.ok) throw new Error('Documentation data is missing. Run `python3 tools/build_website.py`.');
    state.versions = await response.json();
    return state.versions;
  }

  async function loadDocs(channelId) {
    if (state.docsCache[channelId]) return state.docsCache[channelId];
    const versions = await loadVersions();
    const channel = versions.channels.find((entry) => entry.id === channelId)
      || versions.channels.find((entry) => entry.id === 'stable')
      || versions.channels.find((entry) => entry.id === 'dev')
      || versions.channels[0];
    const response = await fetch(new URL(channel.docs, location.href));
    if (!response.ok) throw new Error(`Documentation for the ${channel.id} channel could not be loaded.`);
    const payload = await response.json();
    state.docsCache[channelId] = payload;
    return payload;
  }

  function stripHtml(html) {
    const container = document.createElement('div');
    container.innerHTML = html || '';
    return (container.textContent || '').replace(/\s+/g, ' ').trim();
  }

  function highlight(text, query) {
    if (!query) return esc(text);
    const pattern = query.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
    return esc(text).replace(new RegExp(pattern, 'gi'), (match) => `<mark>${match}</mark>`);
  }

  function docSearch(docs, query) {
    const needle = query.trim().toLowerCase();
    if (!needle) return [];
    return docs.map((doc) => {
      const text = stripHtml(doc.html);
      const haystack = `${doc.title} ${doc.summary} ${text}`.toLowerCase();
      if (!haystack.includes(needle)) return null;
      let score = 1;
      if (doc.title.toLowerCase().includes(needle)) score += 6;
      if ((doc.summary || '').toLowerCase().includes(needle)) score += 2;
      const lower = text.toLowerCase();
      const at = lower.indexOf(needle);
      const start = Math.max(0, at - 80);
      const snippet = `${start > 0 ? '...' : ''}${text.slice(start, start + 220)}${start + 220 < text.length ? '...' : ''}`;
      return { doc, score, snippet };
    }).filter(Boolean).sort((left, right) => right.score - left.score || left.doc.title.localeCompare(right.doc.title));
  }

  async function viewDocs(params, docId, anchor, isCurrent, area = 'docs') {
    const isLearn = area === 'learn';
    const areaPrefix = isLearn ? 'learn' : 'docs';
    const areaName = isLearn ? 'Learn' : 'Documentation';
    main.innerHTML = loadingHtml(isLearn ? 'Loading lessons' : 'Loading documentation');
    const versions = await loadVersions();
    let channelId = params.version || state.docsChannel || 'stable';
    if (!versions.channels.some((channel) => channel.id === channelId)) {
      channelId = versions.channels.some((channel) => channel.id === 'stable') ? 'stable' : versions.channels[0]?.id || 'dev';
    }
    state.docsChannel = channelId;
    localStorage.setItem('morrow_docs_channel', channelId);
    const payload = await loadDocs(channelId);
    if (!isCurrent()) return;
    const areaSections = payload.sections.filter((section) =>
      isLearn ? section.id === 'learn' : section.id !== 'learn');
    const areaIds = new Set(areaSections.flatMap((section) => section.docs));
    const docs = payload.docs.filter((doc) => areaIds.has(doc.id));
    const docMap = Object.fromEntries(docs.map((doc) => [doc.id, doc]));
    const routeId = (id) => (isLearn && id.startsWith('learn/') ? id.slice(6) : id);
    const docHref = (id, channel, suffix = '') => `#/${areaPrefix}/${routeId(id)}?version=${encodeURIComponent(channel)}${suffix}`;
    const lookupId = docId ? (isLearn && !docId.startsWith('learn/') ? `learn/${docId}` : docId) : '';
    const query = (params.q || '').trim();
    const selected = lookupId ? docMap[lookupId] : null;
    document.title = selected
      ? `${selected.title} — Morrow ${isLearn ? 'Learn' : 'docs'}`
      : `${areaName} — Morrow`;

    const versionOptions = versions.channels.map((channel) =>
      `<option value="${esc(channel.id)}"${channel.id === channelId ? ' selected' : ''}>${esc(channel.label)}</option>`).join('');
    const navHtml = areaSections.map((section) => `
      <div class="docs-nav-section">
        <h4>${esc(section.title)}</h4>
        ${section.docs.map((id) => {
          const doc = docMap[id];
          if (!doc) return '';
          return `<a href="${esc(docHref(doc.id, channelId))}" class="${doc.id === selected?.id ? 'active' : ''}">${esc(doc.title)}</a>`;
        }).join('')}
      </div>`).join('');

    let bodyHtml = '';
    let tocHtml = '';
    if (query) {
      const results = docSearch(docs, query);
      document.title = `Search: ${query} — Morrow ${isLearn ? 'Learn' : 'docs'}`;
      bodyHtml = `<div class="docs-article">
        <p class="eyebrow">${areaName} search</p>
        <h1>${results.length} result${results.length === 1 ? '' : 's'} for &ldquo;${esc(query)}&rdquo;</h1>
        ${results.length ? results.map(({ doc, snippet }) => `<div class="search-result">
          <a href="${esc(docHref(doc.id, channelId))}">${highlight(doc.title, query)}</a>
          <div class="muted small">${esc(doc.section)} · ${esc(doc.source)}</div>
          <p>${highlight(snippet, query)}</p>
        </div>`).join('') : `<div class="empty">No ${isLearn ? 'lesson' : 'documentation page'} matches <strong>${esc(query)}</strong>. Try a shorter term.</div>`}
      </div>`;
    } else if (selected) {
      const section = areaSections.find((entry) => entry.docs.includes(selected.id));
      const order = section ? section.docs.filter((id) => docMap[id]) : [];
      const position = order.indexOf(selected.id);
      const previous = position > 0 ? docMap[order[position - 1]] : null;
      const next = position >= 0 && position < order.length - 1 ? docMap[order[position + 1]] : null;
      const isExamplesChapter = selected.id === 'spec/17-examples';
      const designNotice = !isLearn && String(selected.id || '').startsWith('spec/')
        ? (isExamplesChapter
          ? `<div class="notice"><strong>Runnable chapter.</strong> All 23 programs in this chapter run with the current toolchain. Each section says what is still future design. Try them in the <a href="#/playground">Playground</a>.</div>`
          : `<div class="notice"><strong>Specification document.</strong> Examples in the specification are design sketches unless marked as current; many use APIs that are not implemented yet. Runnable programs are in the <a href="#/playground">Playground</a> and the <a href="#/docs/spec/17-examples">example chapter</a>.</div>`)
        : '';
      bodyHtml = `<article class="docs-article">
        <div class="docs-meta">${esc(section ? section.title : selected.section)} · ${esc(selected.source)}</div>
        ${designNotice}
        ${selected.html}
        <hr>
        <div class="row between">
          <div>${previous ? `<a href="${esc(docHref(previous.id, channelId))}">&larr; ${esc(previous.title)}</a>` : ''}</div>
          <div>${next ? `<a href="${esc(docHref(next.id, channelId))}">${esc(next.title)} &rarr;</a>` : ''}</div>
        </div>
      </article>`;
      const headings = selected.headings || [];
      if (headings.length) {
        tocHtml = `<h4>On this page</h4>${headings.map((heading) =>
          `<a class="level-${heading.level}" href="${esc(docHref(selected.id, channelId))}#${esc(heading.id)}">${esc(heading.text)}</a>`).join('')}`;
      }
    } else if (docId) {
      bodyHtml = `<div class="docs-article"><p class="eyebrow">Not found</p><h1>${isLearn ? 'Lesson not found' : 'Document not found'}</h1>
        <p>No document has the id <code>${esc(docId)}</code> in the ${esc(channelId)} channel.</p>
        <a class="btn" href="#/${areaPrefix}?version=${esc(channelId)}">${isLearn ? 'All lessons' : 'All documentation'}</a></div>`;
    } else if (isLearn) {
      bodyHtml = `<div class="docs-article">
        <p class="eyebrow">Learn Morrow · ${esc(payload.version)}</p>
        <h1>Learn Morrow from zero</h1>
        <p class="lead">Short, friendly lessons for people who have never programmed. Every lesson uses only features that work today. Start with lesson 1 and go in order.</p>
        ${areaSections.map((section) => `${isLearn ? '' : `<h2>${esc(section.title)}</h2>`}<div class="docs-grid">${section.docs.map((id) => {
          const doc = docMap[id];
          if (!doc) return '';
          return `<a class="card card-link" href="${esc(docHref(doc.id, channelId))}"><h3>${esc(doc.title)}</h3><p class="muted small">${esc(doc.summary || '')}</p></a>`;
        }).join('')}</div>`).join('')}
      </div>`;
    } else {
      bodyHtml = `<div class="docs-article">
        <p class="eyebrow">Documentation · ${esc(payload.version)}</p>
        <h1>Morrow documentation</h1>
        <p class="lead">Guides, the language specification, project documents and generated API reference. Use search on the left or pick a section below. New to programming? Start in <a href="#/learn">Learn</a>.</p>
        ${areaSections.map((section) => `<h2>${esc(section.title)}</h2><div class="docs-grid">${section.docs.map((id) => {
          const doc = docMap[id];
          if (!doc) return '';
          return `<a class="card card-link" href="${esc(docHref(doc.id, channelId))}"><h3>${esc(doc.title)}</h3><p class="muted small">${esc(doc.summary || '')}</p></a>`;
        }).join('')}</div>`).join('')}
      </div>`;
    }

    main.innerHTML = `
      <div class="docs-toolbar">
        <div><p class="eyebrow">${areaName}</p><h1 style="margin-bottom:0.2rem">${query ? 'Search' : selected ? esc(selected.title) : (isLearn ? 'Learn Morrow' : 'Morrow docs')}</h1></div>
        <div class="row"><label for="docs-version" style="margin:0">Version</label><select id="docs-version" aria-label="Documentation version">${versionOptions}</select></div>
      </div>
      <div class="docs-shell">
        <aside class="docs-sidebar">
          <form class="docs-search" id="docs-search-form" role="search">
            <input id="docs-search-input" type="search" value="${esc(query)}" placeholder="${isLearn ? 'Search lessons' : 'Search docs'}" aria-label="Search ${isLearn ? 'lessons' : 'documentation'}">
          </form>
          ${navHtml}
        </aside>
        <div class="docs-main">${bodyHtml}</div>
        <aside class="docs-toc"></aside>
      </div>`;
    if (tocHtml) $('.docs-toc').innerHTML = tocHtml;
    highlightMorrowCode(main);

    document.getElementById('docs-search-form').addEventListener('submit', (event) => {
      event.preventDefault();
      const value = document.getElementById('docs-search-input').value.trim();
      location.hash = value
        ? `#/${areaPrefix}?q=${encodeURIComponent(value)}&version=${encodeURIComponent(channelId)}`
        : `#/${areaPrefix}?version=${encodeURIComponent(channelId)}`;
    });
    document.getElementById('docs-version').addEventListener('change', (event) => {
      const chosen = event.target.value;
      state.docsChannel = chosen;
      localStorage.setItem('morrow_docs_channel', chosen);
      const suffix = query
        ? `?q=${encodeURIComponent(query)}&version=${encodeURIComponent(chosen)}`
        : `?version=${encodeURIComponent(chosen)}`;
      const selectedPart = selected && !query ? `/${routeId(selected.id)}` : '';
      location.hash = `#/${areaPrefix}${selectedPart}${suffix}`;
      render();
    });
  }

  /* ---------- packages ---------- */

  async function viewPackages(params, isCurrent) {
    const query = params.q || '';
    const kind = params.kind || '';
    const owner = params.owner || '';
    main.innerHTML = `
      <p class="eyebrow">Registry</p>
      <h1>Packages</h1>
      <p class="lead">Applications, Morrow libraries, Morrow C libraries and toolchains. The list comes from the same registry API that <code>morrow pkg search</code> uses.</p>
      <form class="toolbar" id="package-filter">
        <div class="field grow"><label for="package-q">Search</label><input id="package-q" type="search" value="${esc(query)}" placeholder="Name, description, keyword"></div>
        <div class="field"><label for="package-kind">Kind</label><select id="package-kind">
          <option value="">All kinds</option>
          ${Object.entries(KIND_LABELS).map(([value, label]) => `<option value="${value}"${value === kind ? ' selected' : ''}>${esc(label)}</option>`).join('')}
        </select></div>
        <div class="field"><label for="package-owner">Owner</label><input id="package-owner" value="${esc(owner)}" placeholder="User or organization"></div>
        <button class="btn primary" type="submit">Search</button>
      </form>
      <div id="package-results">${loadingHtml('Searching packages')}</div>`;

    document.getElementById('package-filter').addEventListener('submit', (event) => {
      event.preventDefault();
      const next = new URLSearchParams();
      const nextQuery = document.getElementById('package-q').value.trim();
      const nextKind = document.getElementById('package-kind').value;
      const nextOwner = document.getElementById('package-owner').value.trim();
      if (nextQuery) next.set('q', nextQuery);
      if (nextKind) next.set('kind', nextKind);
      if (nextOwner) next.set('owner', nextOwner);
      const suffix = next.toString();
      location.hash = `#/packages${suffix ? `?${suffix}` : ''}`;
    });

    const results = document.getElementById('package-results');
    const search = new URLSearchParams();
    if (query) search.set('q', query);
    if (kind) search.set('kind', kind);
    if (owner) search.set('owner', owner);
    search.set('limit', '100');
    try {
      const data = await api(`/packages?${search.toString()}`, { token: state.token });
      if (!isCurrent()) return;
      results.innerHTML = `<p class="muted small">${data.total} package${data.total === 1 ? '' : 's'}</p>${packageGrid(data.packages, 'No packages match these filters.')}`;
    } catch (error) {
      if (!isCurrent()) return;
      results.innerHTML = errorPanel('Registry unavailable', error.message, 'retry');
      document.getElementById('retry-button')?.addEventListener('click', () => render());
    }
  }

  function depSummary(spec) {
    if (spec === null || spec === undefined) return '*';
    if (typeof spec === 'string') return spec;
    if (typeof spec !== 'object') return String(spec);
    const parts = [];
    if (spec.version) parts.push(spec.version);
    if (spec.path) parts.push(`path ${spec.path}`);
    if (spec.git) parts.push(`git ${spec.git}`);
    if (spec.rev) parts.push(`rev ${spec.rev}`);
    if (spec.tag) parts.push(`tag ${spec.tag}`);
    if (spec.branch) parts.push(`branch ${spec.branch}`);
    if (spec.registry) parts.push(`registry ${spec.registry}`);
    if (spec.dev) parts.push('dev');
    return parts.length ? parts.join(' · ') : '*';
  }

  function renderToolchain(toolchain) {
    if (!toolchain) {
      return `<div class="notice">This toolchain package has no readable <code>toolchain.toml</code> in its latest archive.</div>`;
    }
    const info = toolchain.toolchain || {};
    const components = ['compiler', 'vm', 'linker', 'assembler', 'sdk']
      .map((key) => ({ key, data: toolchain[key] }))
      .filter((entry) => entry.data);
    const list = (values) => (Array.isArray(values) && values.length
      ? values.map((value) => `<code>${esc(value)}</code>`).join(' ')
      : '<span class="muted">any</span>');
    const sdk = toolchain.sdk
      ? `<code>${esc(toolchain.sdk.name || 'sdk')}</code>${toolchain.sdk.version ? ` ${esc(toolchain.sdk.version)}` : ''}`
      : '<span class="muted">none</span>';
    const permissions = Array.isArray(info.permissions) && info.permissions.length
      ? info.permissions.map((value) => `<code>${esc(value)}</code>`).join(' ')
      : '<span class="muted">none requested</span>';
    return `
      <h2 id="toolchain-details">Toolchain details</h2>
      <div class="toolchain-grid">
        <div class="card"><h4>Identity</h4><p style="margin:0"><strong>${esc(info.name || 'unknown')}</strong> ${esc(info.version || '')} · kind <code>${esc(info.kind || 'unknown')}</code></p>${info.description ? `<p class="muted small" style="margin-top:0.4rem">${esc(info.description)}</p>` : ''}</div>
        <div class="card"><h4>Host platforms</h4><p style="margin:0">${list(info.hosts)}</p></div>
        <div class="card"><h4>Target platforms</h4><p style="margin:0">${list(info.targets)}</p></div>
        <div class="card"><h4>SDK</h4><p style="margin:0">${sdk}</p></div>
        <div class="card"><h4>Permissions requested</h4><p style="margin:0">${permissions}</p></div>
        <div class="card"><h4>Components</h4>${components.length ? components.map(({ key, data }) =>
          `<p style="margin:0 0 0.35rem"><code>${esc(key)}</code> · ${esc(data.kind || 'native')} · <code>${esc(data.command || '')}</code>${Array.isArray(data.args) && data.args.length ? ` <span class="muted">${esc(data.args.join(' '))}</span>` : ''}</p>`).join('') : '<p class="muted" style="margin:0">No compiler or VM component declared.</p>'}</div>
      </div>
      <p class="muted small" style="margin-top:0.7rem">A toolchain does not run during install. A project grants declared permissions with <code>[toolchain] grant = [...]</code> in <code>morrow.toml</code>. <a href="#/docs/docs/toolchains">Toolchain guide</a></p>
      <details style="margin-top:0.7rem"><summary class="muted small">Parsed toolchain.toml</summary><pre>${esc(JSON.stringify(toolchain, null, 2))}</pre></details>`;
  }

  async function downloadPackage(name, version) {
    try {
      const headers = {};
      if (state.token) headers.Authorization = `Bearer ${state.token}`;
      const response = await fetch(`${API_BASE}/api/v1/packages/${encodeURIComponent(name)}/${encodeURIComponent(version)}/download`, { headers });
      if (!response.ok) {
        let message = `HTTP ${response.status}`;
        try {
          const data = await response.json();
          message = (data.error && data.error.message) || message;
        } catch { /* keep the status text */ }
        throw new Error(message);
      }
      const blob = await response.blob();
      const url = URL.createObjectURL(blob);
      const link = document.createElement('a');
      link.href = url;
      link.download = `${name}-${version}.mpk`;
      document.body.appendChild(link);
      link.click();
      link.remove();
      URL.revokeObjectURL(url);
      toast(`Downloaded ${name} ${version}.mpk`, 'success');
    } catch (error) {
      toast(`Download failed: ${error.message}`, 'error');
    }
  }

  async function viewPackage(name, params, isCurrent) {
    main.innerHTML = loadingHtml(`Loading ${name}`);
    let detail;
    try {
      detail = await api(`/packages/${encodeURIComponent(name)}`, { token: state.token });
    } catch (error) {
      if (!isCurrent()) return;
      const hint = error.status === 404
        ? 'This package does not exist on this registry, or it is private and you are not signed in with access.'
        : error.message;
      main.innerHTML = `<div class="crumbs"><a href="#/packages">Packages</a> / <span>${esc(name)}</span></div>${errorPanel(`Cannot load ${name}`, hint)}
        <div class="btn-row" style="margin-top:1rem"><button class="btn" id="retry-button" type="button">Try again</button><a class="btn ghost" href="#/packages">Back to packages</a></div>`;
      document.getElementById('retry-button')?.addEventListener('click', () => render());
      return;
    }
    if (!isCurrent()) return;
    document.title = `${detail.name} — Morrow packages`;
    const versions = detail.all_versions || [];
    const latest = detail.latest_version || (versions[0] && versions[0].version) || '0.0.0';
    const latestRecord = versions.find((record) => record.version === latest) || versions[0] || null;
    const canManage = Boolean(state.user && (detail.owners || []).includes(state.user.username));
    const external = (url) => { const safe = safeUrl(url); return safe ? `<a href="${esc(safe)}" target="_blank" rel="noopener">${esc(safe)}</a>` : '<span class="muted">none</span>'; };

    const versionRows = versions.map((record) => {
      const deps = Object.entries(record.dependencies || {});
      const signature = record.signature;
      return `<tr class="version-row${record.yanked ? ' yanked' : ''}" id="version-${esc(record.version)}">
        <td><code>${esc(record.version)}</code>${record.version === latest ? ' <span class="badge accent">latest</span>' : ''}${record.yanked ? ' <span class="badge danger">yanked</span>' : ''}${record.yanked && record.yank_reason ? `<div class="muted small">${esc(record.yank_reason)}</div>` : ''}</td>
        <td>${esc(formatDate(record.published_at))}<div class="muted small">by ${esc(record.published_by)}</div></td>
        <td>${esc(formatBytes(record.size))}</td>
        <td>${deps.length ? deps.map(([depName, spec]) => `<code>${esc(depName)}</code> ${esc(depSummary(spec))}`).join('<br>') : '<span class="muted">none</span>'}</td>
        <td>${signature ? '<span class="badge accent">Signed</span>' : '<span class="badge">Unsigned</span>'}</td>
        <td><div class="row"><button class="btn small" type="button" data-download="${esc(detail.name)}@${esc(record.version)}">Download</button>${canManage && !record.yanked ? `<button class="btn small danger" type="button" data-yank="${esc(record.version)}">Yank</button>` : ''}</div></td>
      </tr>`;
    }).join('');

    const signatureRows = versions.map((record) => {
      const signature = record.signature;
      return `<div class="panel">
        <div class="row between"><h3 style="margin:0"><code>${esc(record.version)}</code></h3>${signature ? '<span class="badge accent">Signed</span>' : '<span class="badge">Unsigned</span>'}</div>
        <p class="muted small">SHA-256 of the <code>.mpk</code> archive:</p>
        <div class="sig-box">${esc(record.sha256)}</div>
        ${signature ? `<dl class="kv" style="margin-top:0.8rem">
          <dt>Format</dt><dd><code>${esc(signature.format)}</code></dd>
          <dt>Signer public key</dt><dd><code>${esc(signature.public_key)}</code></dd>
          <dt>Signature</dt><dd><code>${esc(signature.signature)}</code></dd>
          ${signature.publisher ? `<dt>Publisher</dt><dd>${esc(signature.publisher)}</dd>` : ''}
          ${signature.signed_at ? `<dt>Signed at</dt><dd>${esc(signature.signed_at)}</dd>` : ''}
        </dl>
        <p class="muted small" style="margin-top:0.6rem">The signature covers <code>format</code>, <code>name</code>, <code>version</code> and <code>sha256</code>. Verify after download:</p>
        <pre><code>morrow pkg verify ${esc(detail.name)}-${esc(record.version)}.mpk --public-key ${esc(signature.public_key)}</code></pre>` : '<p class="muted small">No publisher signature is attached to this version. The registry still checks the archive SHA-256 and its own integrity hashes.</p>'}
        <p class="muted small" style="margin-bottom:0">Registry metadata checks: archive hash matches the manifest, entries pass safe-extraction checks, published versions are immutable.</p>
      </div>`;
    }).join('');

    const ownerControls = (detail.owners || []).map((owner) => `<span class="badge">${esc(owner)}${canManage ? ` <button class="btn small danger" type="button" data-remove-owner="${esc(owner)}" title="Remove owner" style="padding:0 0.35rem;margin-left:0.2rem">x</button>` : ''}</span>`).join(' ');

    main.innerHTML = `
      <div class="crumbs"><a href="#/packages">Packages</a> / <span class="mono">${esc(detail.name)}</span></div>
      <div class="detail-head">
        <div>
          <div class="detail-title"><h1>${esc(detail.name)}</h1>${kindBadge(detail.kind)}${detail.signed ? '<span class="badge accent">Signed releases</span>' : ''}${detail.private ? '<span class="badge warn">Private</span>' : ''}</div>
          <div class="detail-meta">
            <span>Latest <strong>v${esc(latest)}</strong></span>
            <span>${esc(detail.downloads)} download${detail.downloads === 1 ? '' : 's'}</span>
            <span>${versions.length} version${versions.length === 1 ? '' : 's'}</span>
            <span>First published ${esc(formatDate(detail.created_at))}</span>
            ${detail.license ? `<span>License ${esc(detail.license)}</span>` : ''}
          </div>
          <p class="lead" style="margin-top:0.7rem">${esc(detail.description || 'No description provided.')}</p>
          <div class="btn-row">
            <button class="btn primary" type="button" data-download="${esc(detail.name)}@${esc(latest)}">Download ${esc(detail.name)}-${esc(latest)}.mpk</button>
            <button class="btn" type="button" data-copy="morrow pkg add ${esc(detail.name)}">Copy install command</button>
          </div>
        </div>
        <div class="panel" style="min-width:min(320px, 100%)">
          <dl class="kv">
            <dt>Owners</dt><dd>${ownerControls || '<span class="muted">none</span>'}</dd>
            <dt>Authors</dt><dd>${esc((detail.authors || []).join(', ') || 'not listed')}</dd>
            <dt>License</dt><dd>${esc(detail.license || 'not listed')}</dd>
            <dt>Homepage</dt><dd>${external(detail.homepage)}</dd>
            <dt>Repository</dt><dd>${external(detail.repository)}</dd>
            <dt>Documentation</dt><dd>${external(detail.documentation)}</dd>
            <dt>Verified by</dt><dd>${detail.signed ? 'Publisher signature' : 'Hash checks only'}</dd>
          </dl>
          ${canManage ? `<form id="add-owner-form" class="row" style="margin-top:0.8rem"><input id="add-owner-name" placeholder="Add owner username" aria-label="Add owner username"><button class="btn small" type="submit">Add owner</button></form>
          <form id="yank-form" class="row" style="margin-top:0.6rem"><select id="yank-version" aria-label="Version to yank">${versions.filter((record) => !record.yanked).map((record) => `<option value="${esc(record.version)}">${esc(record.version)}</option>`).join('')}</select><button class="btn small danger" type="submit">Yank version</button></form>` : ''}
        </div>
      </div>

      <div class="tabs" role="tablist">
        <button type="button" class="active" data-tab="overview" role="tab">Overview</button>
        <button type="button" data-tab="api" role="tab">API documentation</button>
        <button type="button" data-tab="versions" role="tab">Versions (${versions.length})</button>
        <button type="button" data-tab="verify" role="tab">Verify &amp; security</button>
      </div>

      <section class="tab-panel active" id="tab-overview" role="tabpanel">
        ${detail.kind === 'toolchain' ? `<section id="toolchain-panel">${renderToolchain(detail.toolchain)}</section>` : ''}
        <div class="two-col">
          <div class="panel">
            <h2 id="readme" style="margin-top:0">About this package</h2>
            ${detail.readme ? `<div class="markdown">${mdToHtml(detail.readme)}</div>` : '<p class="muted">This package has no README.</p>'}
          </div>
          <div class="stack">
            <div class="panel">
              <h3 style="margin-top:0">Use it</h3>
              <p class="muted small">Add the dependency to a Morrow project:</p>
              <pre><code>morrow pkg add ${esc(detail.name)}</code></pre>
              <p class="muted small">Or download the archive and verify it:</p>
              <pre><code>morrow pkg download ${esc(detail.name)}@${esc(latest)}
morrow pkg verify ${esc(detail.name)}-${esc(latest)}.mpk</code></pre>
            </div>
            <div class="panel">
              <h3 style="margin-top:0">Dependencies <span class="muted small">(latest)</span></h3>
              ${latestRecord && Object.keys(latestRecord.dependencies || {}).length ? `<ul>${Object.entries(latestRecord.dependencies).map(([depName, spec]) => `<li><a href="#/packages/${encodeURIComponent(depName)}"><code>${esc(depName)}</code></a> ${esc(depSummary(spec))}</li>`).join('')}</ul>` : '<p class="muted" style="margin-bottom:0">No dependencies in the latest version.</p>'}
            </div>
            <div class="panel">
              <h3 style="margin-top:0">Compatibility</h3>
              <dl class="kv">
                <dt>Package kind</dt><dd>${esc(KIND_LABELS[detail.kind] || detail.kind)}</dd>
                <dt>Package format</dt><dd>Morrow <code>.mpk</code> 1.0</dd>
                <dt>Latest version</dt><dd><code>${esc(latest)}</code></dd>
                ${detail.kind === 'toolchain' && detail.toolchain ? `<dt>Hosts</dt><dd>${esc(((detail.toolchain.toolchain || {}).hosts || []).join(', ') || 'any')}</dd><dt>Targets</dt><dd>${esc(((detail.toolchain.toolchain || {}).targets || []).join(', ') || 'any')}</dd>` : '<dt>Install</dt><dd><code>morrow pkg install</code></dd>'}
              </dl>
            </div>
          </div>
        </div>
      </section>

      <section class="tab-panel" id="tab-api" role="tabpanel">
        <div class="panel">
          <h2 style="margin-top:0">Generated API documentation</h2>
          ${detail.docs_markdown ? `<div class="markdown">${mdToHtml(detail.docs_markdown)}</div>` : '<p class="muted">No rendered API documentation is stored in the latest archive. Library packages built with <code>morrow package</code> include generated headers and Markdown docs.</p>'}
          ${detail.api_header ? `<details style="margin-top:1rem"><summary>Machine-readable header (<code>.mh</code>)</summary><pre><code>${esc(JSON.stringify(detail.api_header, null, 2))}</code></pre></details>` : ''}
          <h3>Archive entries</h3>
          ${(detail.entry_paths || []).length ? `<pre><code>${esc(detail.entry_paths.join('\n'))}</code></pre>` : '<p class="muted">No entries listed.</p>'}
        </div>
      </section>

      <section class="tab-panel" id="tab-versions" role="tabpanel">
        <div class="panel">
          <h2 style="margin-top:0">Version history</h2>
          <div class="table-wrap"><table>
            <thead><tr><th>Version</th><th>Published</th><th>Size</th><th>Dependencies</th><th>Signature</th><th>Actions</th></tr></thead>
            <tbody>${versionRows || '<tr><td colspan="6" class="muted">No versions found.</td></tr>'}</tbody>
          </table></div>
          <p class="muted small">Published versions are immutable. A yanked version stays downloadable for existing lockfiles but is skipped for new installs.</p>
        </div>
      </section>

      <section class="tab-panel" id="tab-verify" role="tabpanel">
        <div class="panel">
          <h2 style="margin-top:0">Integrity and signatures</h2>
          <p class="muted">Every archive is checked against its internal package hash and the SHA-256 recorded by the registry. Optional Ed25519 signatures sign the package name, version and archive SHA-256.</p>
          ${signatureRows || '<p class="muted">No versions to verify.</p>'}
        </div>
        <div class="panel">
          <h2 style="margin-top:0">Report a package</h2>
          <p class="muted small">Reports go to the package owners. Malware, licence problems and broken releases can be reported here. No account is required.</p>
          <form id="report-form">
            <div class="form-grid">
              <div class="field"><label for="report-version">Version (optional)</label><select id="report-version"><option value="">All / latest</option>${versions.map((record) => `<option value="${esc(record.version)}">${esc(record.version)}</option>`).join('')}</select></div>
              <div class="field wide"><label for="report-message">What is wrong?</label><textarea id="report-message" required minlength="5" placeholder="Describe the problem (at least 5 characters)"></textarea></div>
            </div>
            <button class="btn" type="submit">Send report</button>
          </form>
        </div>
      </section>`;

    highlightMorrowCode(main);

    const openTab = (tabName) => {
      $$('.tabs button').forEach((button) => button.classList.toggle('active', button.dataset.tab === tabName));
      $$('.tab-panel').forEach((panel) => panel.classList.toggle('active', panel.id === `tab-${tabName}`));
    };
    $$('.tabs button').forEach((button) => button.addEventListener('click', () => openTab(button.dataset.tab)));
    if (params.tab) openTab(params.tab);

    $$('[data-copy]', main).forEach((button) => button.addEventListener('click', () => copyText(button.dataset.copy)));
    main.addEventListener('click', async (event) => {
      const download = event.target.closest('[data-download]');
      if (download) {
        const [pkgName, pkgVersion] = download.dataset.download.split('@');
        downloadPackage(pkgName, pkgVersion);
        return;
      }
      const yank = event.target.closest('[data-yank]');
      if (yank) {
        const reason = window.prompt(`Reason for yanking ${detail.name} ${yank.dataset.yank}:`, 'Broken release');
        if (!reason) return;
        try {
          await api(`/packages/${encodeURIComponent(detail.name)}/${encodeURIComponent(yank.dataset.yank)}/yank`, { method: 'POST', body: { reason } });
          toast(`Yanked ${yank.dataset.yank}`, 'success');
          render();
        } catch (error) { toast(`Yank failed: ${error.message}`, 'error'); }
        return;
      }
      const remove = event.target.closest('[data-remove-owner]');
      if (remove) {
        if (!window.confirm(`Remove owner ${remove.dataset.removeOwner} from ${detail.name}?`)) return;
        try {
          await api(`/packages/${encodeURIComponent(detail.name)}/owners`, { method: 'POST', body: { action: 'remove', user: remove.dataset.removeOwner } });
          toast('Owner removed', 'success');
          render();
        } catch (error) { toast(`Cannot remove owner: ${error.message}`, 'error'); }
      }
    });

    const addOwnerForm = document.getElementById('add-owner-form');
    if (addOwnerForm) {
      addOwnerForm.addEventListener('submit', async (event) => {
        event.preventDefault();
        const user = document.getElementById('add-owner-name').value.trim();
        if (!user) return;
        try {
          await api(`/packages/${encodeURIComponent(detail.name)}/owners`, { method: 'POST', body: { action: 'add', user } });
          toast(`Added owner ${user}`, 'success');
          render();
        } catch (error) { toast(`Cannot add owner: ${error.message}`, 'error'); }
      });
    }
    const yankForm = document.getElementById('yank-form');
    if (yankForm) {
      yankForm.addEventListener('submit', async (event) => {
        event.preventDefault();
        const version = document.getElementById('yank-version').value;
        const reason = window.prompt(`Reason for yanking ${detail.name} ${version}:`, 'Broken release');
        if (!reason) return;
        try {
          await api(`/packages/${encodeURIComponent(detail.name)}/${encodeURIComponent(version)}/yank`, { method: 'POST', body: { reason } });
          toast(`Yanked ${version}`, 'success');
          render();
        } catch (error) { toast(`Yank failed: ${error.message}`, 'error'); }
      });
    }
    document.getElementById('report-form').addEventListener('submit', async (event) => {
      event.preventDefault();
      const version = document.getElementById('report-version').value;
      const message = document.getElementById('report-message').value.trim();
      const body = { package: detail.name, message };
      if (version) body.version = version;
      try {
        await api('/reports', { method: 'POST', body });
        document.getElementById('report-message').value = '';
        toast('Report sent to the package owners', 'success');
      } catch (error) { toast(`Report failed: ${error.message}`, 'error'); }
    });
  }
  /* ---------- downloads ---------- */

  const DOWNLOAD_TARGETS = [
    { platform: 'linux', arch: 'x86_64', label: 'Linux x86_64' },
    { platform: 'linux', arch: 'aarch64', label: 'Linux ARM64' },
    { platform: 'macos', arch: 'x86_64', label: 'macOS Intel' },
    { platform: 'macos', arch: 'aarch64', label: 'macOS Apple silicon' },
    { platform: 'windows', arch: 'x86_64', label: 'Windows x86_64' },
  ];

  function detectTarget() {
    const agent = (navigator.userAgent || '').toLowerCase();
    let platform = 'linux';
    if (agent.includes('win')) platform = 'windows';
    else if (agent.includes('mac')) platform = 'macos';
    const arch = /arm64|aarch64/.test(agent) ? 'aarch64' : 'x86_64';
    return DOWNLOAD_TARGETS.find((target) => target.platform === platform && target.arch === arch) || DOWNLOAD_TARGETS[0];
  }

  async function loadReleases(force = false) {
    if (!force && state.releases && Date.now() - state.releasesAt < 5 * 60 * 1000) return state.releases;
    let response;
    try {
      response = await fetch(`${GITHUB_API}/releases?per_page=20`, { headers: { Accept: 'application/vnd.github+json' } });
    } catch {
      throw new Error('GitHub could not be reached from this browser.');
    }
    if (!response.ok) {
      const remaining = response.headers.get('x-ratelimit-remaining');
      const hint = response.status === 403 && remaining === '0'
        ? 'The unauthenticated GitHub API rate limit is used up. Try again later.'
        : `GitHub returned HTTP ${response.status}.`;
      throw new Error(hint);
    }
    const releases = await response.json();
    state.releases = releases;
    state.releasesAt = Date.now();
    return releases;
  }

  async function loadReleaseChecksums(release) {
    if (state.metadataCache[release.id]) return state.metadataCache[release.id];
    const result = { metadata: null, checksums: {} };
    const metadataAsset = (release.assets || []).find((asset) => asset.name === 'release-metadata.json');
    if (metadataAsset) {
      try {
        const response = await fetch(metadataAsset.browser_download_url);
        if (response.ok) {
          result.metadata = await response.json();
          for (const artifact of result.metadata.artifacts || []) {
            result.checksums[artifact.file] = artifact.sha256;
          }
        }
      } catch { /* fall back to SHA256SUMS */ }
    }
    const sumsAsset = (release.assets || []).find((asset) => asset.name === 'SHA256SUMS');
    if (sumsAsset) {
      try {
        const response = await fetch(sumsAsset.browser_download_url);
        if (response.ok) {
          for (const line of (await response.text()).split('\n')) {
            const match = line.trim().match(/^([0-9a-fA-F]{64})\s+\*?(.+)$/);
            if (match) result.checksums[match[2]] = match[1].toLowerCase();
          }
        }
      } catch { /* checksums stay unknown */ }
    }
    state.metadataCache[release.id] = result;
    return result;
  }

  function releaseAsset(release, filename) {
    return (release.assets || []).find((asset) => asset.name === filename) || null;
  }

  function artifactInfo(release, checksums, filename) {
    const metadataArtifact = (checksums.metadata?.artifacts || []).find((artifact) => artifact.file === filename);
    const sha256 = (metadataArtifact && metadataArtifact.sha256) || checksums.checksums[filename] || '';
    const tier = (metadataArtifact && metadataArtifact.tier) || '';
    return { sha256, tier };
  }

  async function viewDownloads(isCurrent) {
    main.innerHTML = `
      <p class="eyebrow">Releases</p>
      <h1>Downloads</h1>
      <p class="lead">Binaries come straight from GitHub Releases. This page reads the release list, artifacts and checksums from the GitHub API; it does not keep its own copy of release data.</p>
      <div id="downloads-body">${loadingHtml('Reading GitHub Releases')}</div>`;

    const body = document.getElementById('downloads-body');
    let releases;
    try {
      releases = await loadReleases();
    } catch (error) {
      if (!isCurrent()) return;
      body.innerHTML = `${errorPanel('GitHub Releases are unavailable', error.message, 'retry')}
        <div class="panel" style="margin-top:1rem"><h3 style="margin-top:0">Build from source</h3>
        <p>You need a Rust toolchain and a C compiler for native builds:</p>
        <pre><code>git clone https://github.com/${REPO}.git
cd Morrow
cargo build --release --workspace --bins
./target/release/morrow --version</code></pre>
        <p class="muted small">See <a href="#/docs/docs/installation">installation</a> for all options.</p></div>`;
      document.getElementById('retry-button')?.addEventListener('click', () => { delete state.releases; render(); });
      return;
    }
    if (!isCurrent()) return;

    if (!releases.length) {
      body.innerHTML = `<div class="notice">No GitHub Release exists yet for this repository. <a href="${REPO_URL}/releases" target="_blank" rel="noopener">Open releases on GitHub</a>.</div>
        <div class="panel" style="margin-top:1rem"><h3 style="margin-top:0">Build from source</h3>
        <pre><code>git clone https://github.com/${REPO}.git
cd Morrow
cargo build --release --workspace --bins
./target/release/morrow --version</code></pre>
        <p class="muted small">Release archives follow the names <code>morrow-linux-x86_64.tar.gz</code>, <code>morrow-windows-x86_64.zip</code> and similar. See <a href="#/docs/docs/installation">installation</a>.</p></div>`;
      return;
    }

    const latestStable = releases.find((release) => !release.prerelease && !release.draft) || releases[0];
    const chosenTag = new URLSearchParams((location.hash.split('?')[1] || '').split('#')[0]).get('release');
    const release = releases.find((entry) => entry.tag_name === chosenTag) || latestStable;
    const target = state.downloadPlatform || detectTarget();
    state.downloadPlatform = target;
    const extension = target.platform === 'windows' ? 'zip' : 'tar.gz';
    const cliName = `morrow-${target.platform}-${target.arch}.${extension}`;
    const vmName = `morrowvm-${target.platform}-${target.arch}.${extension}`;
    const version = release.tag_name.replace(/^v/, '');
    const vscodeName = `morrow-vscode-${version}.vsix`;
    const zedName = `morrow-zed-${version}.tar.gz`;
    const checksums = await loadReleaseChecksums(release);
    if (!isCurrent()) return;

    const releaseOptions = releases.map((entry) => {
      const marks = [];
      if (entry.tag_name === latestStable.tag_name) marks.push('latest');
      if (entry.prerelease) marks.push('pre-release');
      if (entry.draft) marks.push('draft');
      return `<option value="${esc(entry.tag_name)}"${entry.tag_name === release.tag_name ? ' selected' : ''}>${esc(entry.tag_name)}${marks.length ? ` (${marks.join(', ')})` : ''}</option>`;
    }).join('');

    const assetCard = (kindLabel, description, filename) => {
      const asset = releaseAsset(release, filename);
      if (!asset) {
        return `<div class="download-card"><div><h4>${esc(kindLabel)}</h4><p class="muted small" style="margin:0">${esc(description)}</p><p class="muted small" style="margin:0.3rem 0 0">No archive named <code>${esc(filename)}</code> in this release.</p></div></div>`;
      }
      const info = artifactInfo(release, checksums, filename);
      return `<div class="download-card">
        <div style="min-width:0">
          <div class="row"><h4>${esc(kindLabel)}</h4>${info.tier ? tierBadge(info.tier) : '<span class="badge">Unverified</span>'}</div>
          <p class="muted small" style="margin:0 0 0.3rem">${esc(description)} · ${esc(filename)} · ${esc(formatBytes(asset.size))}</p>
          ${info.sha256 ? `<div class="hash">SHA-256: ${esc(info.sha256)}</div>` : '<div class="muted small">No checksum published for this artifact.</div>'}
        </div>
        <div class="btn-row">
          ${info.sha256 ? `<button class="btn small" type="button" data-copy-hash="${esc(info.sha256)}">Copy SHA-256</button>` : ''}
          <a class="btn primary" href="${esc(asset.browser_download_url)}" rel="noopener">Download</a>
        </div>
      </div>`;
    };

    const otherAssets = (release.assets || []).filter((asset) => !/^morrow(-vm)?-/.test(asset.name) && asset.name !== 'release-metadata.json');
    const previous = releases.filter((entry) => entry.tag_name !== release.tag_name);

    body.innerHTML = `
      <div class="panel">
        <div class="row between" style="margin-bottom:0.9rem">
          <div><div class="row"><h2 style="margin:0">Morrow ${esc(release.tag_name)}</h2>${release.prerelease ? '<span class="badge warn">Pre-release</span>' : '<span class="badge accent">Stable</span>'}${release.tag_name === latestStable.tag_name ? '<span class="badge blue">Latest</span>' : ''}</div>
          <p class="muted small" style="margin:0.25rem 0 0">Published ${esc(release.published_at ? formatDate(Date.parse(release.published_at) / 1000) : 'unknown')} · <a href="${esc(release.html_url)}" target="_blank" rel="noopener">View on GitHub</a></p></div>
          <div><label for="release-select" style="margin-bottom:0.25rem">Release</label><select id="release-select">${releaseOptions}</select></div>
        </div>
        <div class="platform-picker" role="group" aria-label="Platform and architecture">
          ${DOWNLOAD_TARGETS.map((entry) => `<button type="button" data-platform="${entry.platform}" data-arch="${entry.arch}" class="${entry.platform === target.platform && entry.arch === target.arch ? 'active' : ''}">${esc(entry.label)}</button>`).join('')}
        </div>
        ${assetCard('Morrow CLI', 'morrow, morrowvm and morrow-lsp with README and LICENSE', cliName)}
        ${assetCard('MorrowVM', 'standalone virtual machine for .mbc bytecode images', vmName)}
        ${assetCard('Morrow for VS Code', 'VS Code extension package (.vsix)', vscodeName)}
        ${assetCard('Morrow for Zed', 'Zed extension archive with source, manifest, extension and grammar', zedName)}
        ${otherAssets.length ? `<details style="margin-top:0.8rem"><summary class="muted small">Other release assets (${otherAssets.length})</summary><ul>${otherAssets.map((asset) => `<li><a href="${esc(asset.browser_download_url)}" rel="noopener">${esc(asset.name)}</a> <span class="muted small">${esc(formatBytes(asset.size))}</span></li>`).join('')}</ul></details>` : ''}
        <p class="muted small" style="margin-top:0.8rem">Support tiers: <span class="badge accent">Fully tested</span> means built and tested with the full suite in CI. <span class="badge blue">Compiled and smoke-tested</span> means built on a native runner and checked with CLI, VM, fused and fused-host marker smoke tests. <span class="badge warn">Experimental</span> means built but not verified for release use. Unsupported platforms are not listed.</p>
      </div>

      <div class="two-col" style="margin-top:1rem">
        <div class="panel">
          <h2 style="margin-top:0">Verify the download</h2>
          <p class="muted small">Compare the SHA-256 shown on this page with the file you downloaded. Releases also publish <code>SHA256SUMS</code> and <code>release-metadata.json</code>.</p>
          <h3>Linux</h3>
          <pre><code>sha256sum ${esc(cliName)}</code></pre>
          <h3>macOS</h3>
          <pre><code>shasum -a 256 ${esc(cliName)}</code></pre>
          <h3>Windows PowerShell</h3>
          <pre><code>Get-FileHash .\\${esc(cliName)} -Algorithm SHA256</code></pre>
          <p class="muted small">Extract the archive, then run <code>morrow --version</code> and <code>morrowvm --version</code>.</p>
        </div>
        <div class="stack">
          <div class="panel">
            <h2 style="margin-top:0">Previous releases</h2>
            ${previous.length ? previous.slice(0, 8).map((entry) => `<div class="row between" style="padding:0.3rem 0;border-bottom:1px solid var(--border)"><div><a href="#/downloads?release=${encodeURIComponent(entry.tag_name)}"><strong>${esc(entry.tag_name)}</strong></a>${entry.prerelease ? ' <span class="badge warn">Pre-release</span>' : ''}<div class="muted small">${esc(entry.published_at ? formatDate(Date.parse(entry.published_at) / 1000) : '')}</div></div><a class="small" href="${esc(entry.html_url)}" target="_blank" rel="noopener">GitHub</a></div>`).join('') : '<p class="muted" style="margin:0">No earlier releases.</p>'}
          </div>
          <div class="panel">
            <h2 style="margin-top:0">Editor integrations</h2>
            <ul>
              <li><strong>Language server</strong>: <code>morrow lsp</code>, or the standalone <code>morrow-lsp</code> binary in every archive.</li>
              <li><strong>VS Code</strong>: extension source in <code>editors/vscode</code>. Build the <code>.vsix</code> locally or install the folder in development mode.</li>
              <li><strong>Zed</strong>: extension in <code>editors/zed</code> with the tree-sitter grammar in <code>editors/tree-sitter-morrow</code>.</li>
            </ul>
            <a href="#/docs/docs/editors">Editor setup guide</a>
          </div>
        </div>
      </div>

      <section class="section">
        <div class="section-head"><h2>Release notes</h2><a href="${REPO_URL}/releases" target="_blank" rel="noopener">All releases on GitHub</a></div>
        <div class="release-notes">${release.body ? mdToHtml(release.body) : '<p class="muted">This release has no notes.</p>'}</div>
      </section>`;

    document.getElementById('release-select').addEventListener('change', (event) => {
      location.hash = `#/downloads?release=${encodeURIComponent(event.target.value)}`;
    });
    $$('.platform-picker button').forEach((button) => button.addEventListener('click', () => {
      state.downloadPlatform = { platform: button.dataset.platform, arch: button.dataset.arch };
      render();
    }));
    $$('[data-copy-hash]', main).forEach((button) => button.addEventListener('click', () => copyText(button.dataset.copyHash, 'SHA-256 copied')));
  }

  /* ---------- account and dashboard ---------- */

  function renderAuth(message = '') {
    main.innerHTML = `
      <p class="eyebrow">Developer account</p>
      <h1>Sign in to Morrow</h1>
      <p class="lead">An account lets you publish packages, manage owners and organizations, create API tokens and read reports for packages you own. Public downloads never need an account.</p>
      ${message ? `<div class="notice warn">${esc(message)}</div>` : ''}
      <div class="grid cols-3" style="margin-top:1.2rem">
        <form class="panel" id="login-form">
          <h3 style="margin-top:0">Sign in</h3>
          <div class="field"><label for="login-username">Username</label><input id="login-username" autocomplete="username" required></div>
          <div class="field"><label for="login-password">Password</label><input id="login-password" type="password" autocomplete="current-password" required></div>
          <button class="btn primary" type="submit">Sign in</button>
        </form>
        <form class="panel" id="register-form">
          <h3 style="margin-top:0">Create an account</h3>
          <div class="field"><label for="register-username">Username</label><input id="register-username" autocomplete="username" required pattern="[a-z0-9][a-z0-9_\\-]{1,38}" title="2 to 39 lowercase letters, digits, hyphens or underscores"></div>
          <div class="field"><label for="register-password">Password (at least 8 characters)</label><input id="register-password" type="password" autocomplete="new-password" required minlength="8"></div>
          <div class="field"><label for="register-email">Email (optional)</label><input id="register-email" type="email" autocomplete="email"></div>
          <button class="btn primary" type="submit">Create account</button>
        </form>
        <form class="panel" id="token-login-form">
          <h3 style="margin-top:0">Use an API token</h3>
          <p class="muted small">Paste a token created with <code>morrow pkg login --token</code> or on this page.</p>
          <div class="field"><label for="token-value">API token</label><input id="token-value" type="password" autocomplete="off" required placeholder="morrow_..."></div>
          <button class="btn" type="submit">Use token</button>
        </form>
      </div>
      <div class="panel" style="margin-top:1.2rem">
        <h3 style="margin-top:0">Command line</h3>
        <pre><code>morrow pkg register --username you --password '...' --registry ${esc(API_BASE)}
morrow pkg login --username you --password '...' --registry ${esc(API_BASE)}
morrow pkg token create --username you --password '...' --label laptop --registry ${esc(API_BASE)}</code></pre>
      </div>`;

    document.getElementById('login-form').addEventListener('submit', async (event) => {
      event.preventDefault();
      try {
        const auth = await api('/login', {
          method: 'POST',
          token: '',
          body: { username: document.getElementById('login-username').value.trim(), password: document.getElementById('login-password').value },
        });
        saveAuth(auth);
        toast(`Signed in as ${auth.user.username}`, 'success');
        render();
      } catch (error) { toast(error.message, 'error'); }
    });
    document.getElementById('register-form').addEventListener('submit', async (event) => {
      event.preventDefault();
      try {
        const email = document.getElementById('register-email').value.trim();
        const body = { username: document.getElementById('register-username').value.trim(), password: document.getElementById('register-password').value };
        if (email) body.email = email;
        const auth = await api('/accounts', { method: 'POST', token: '', body });
        saveAuth(auth);
        toast(`Welcome, ${auth.user.username}`, 'success');
        render();
      } catch (error) { toast(error.message, 'error'); }
    });
    document.getElementById('token-login-form').addEventListener('submit', async (event) => {
      event.preventDefault();
      const value = document.getElementById('token-value').value.trim();
      try {
        const data = await api('/me', { token: value });
        saveAuth({ token: value, user: data.user });
        toast(`Signed in as ${data.user.username}`, 'success');
        render();
      } catch (error) { toast(error.message, 'error'); }
    });
  }

  async function viewAccount(isCurrent) {
    if (!state.token) { renderAuth(); return; }
    main.innerHTML = loadingHtml('Loading your dashboard');
    let data;
    try {
      data = await api('/me');
    } catch (error) {
      if (!isCurrent()) return;
      if (error.status === 401) {
        clearAuth();
        renderAuth('Your saved token is no longer valid. Sign in again.');
        return;
      }
      main.innerHTML = `<div class="panel">${errorPanel('Cannot load your account', error.message, 'retry')}</div>`;
      document.getElementById('retry-button')?.addEventListener('click', () => render());
      return;
    }
    if (!isCurrent()) return;
    const user = data.user;
    state.user = user;
    localStorage.setItem('morrow_user', JSON.stringify(user));
    updateNavAccount();
    document.title = `${user.username} — Morrow dashboard`;

    main.innerHTML = `
      <div class="row between" style="align-items:flex-start;margin-bottom:1.2rem">
        <div class="row" style="align-items:center">
          <span class="avatar">${esc(initials(user.display_name || user.username))}</span>
          <div><p class="eyebrow" style="margin-bottom:0.1rem">Dashboard</p><h1 style="margin:0">${esc(user.display_name || user.username)}</h1>
          <p class="muted small" style="margin:0"><code>@${esc(user.username)}</code> · joined ${esc(formatDate(user.created_at))}${user.email ? ` · ${esc(user.email)}` : ''}</p></div>
        </div>
        <div class="btn-row"><a class="btn small" href="#/publisher/${encodeURIComponent(user.username)}">Public profile</a><button class="btn small danger" id="logout-button" type="button">Sign out</button></div>
      </div>
      ${user.bio ? `<p class="lead">${esc(user.bio)}</p>` : ''}
      <div class="account-grid">
        <nav class="account-nav panel" aria-label="Dashboard sections">
          <h3 style="margin-top:0">Account</h3>
          <div class="stack">
            <a href="#/account" data-scroll="account-profile">Profile</a>
            <a href="#/account" data-scroll="account-packages">Packages (${(data.packages || []).length})</a>
            <a href="#/account" data-scroll="account-orgs">Organizations (${(user.organizations || []).length})</a>
            <a href="#/account" data-scroll="account-tokens">API tokens (${(data.tokens || []).length})</a>
            <a href="#/account" data-scroll="account-reports">Security reports (${(data.reports || []).length})</a>
            <a href="#/account" data-scroll="account-cli">Publish from the CLI</a>
          </div>
          <hr>
          <p class="muted small" style="margin-bottom:0">Registry<br><code style="overflow-wrap:anywhere">${esc(API_BASE)}</code></p>
        </nav>
        <div class="stack">
          <section class="panel" id="account-profile">
            <h2 style="margin-top:0">Profile</h2>
            <form id="profile-form">
              <div class="form-grid">
                <div class="field"><label for="profile-display">Display name</label><input id="profile-display" value="${esc(user.display_name || '')}" placeholder="Optional"></div>
                <div class="field"><label for="profile-email">Email</label><input id="profile-email" value="${esc(user.email || '')}" disabled><span class="muted small">Contact the registry administrator to change email.</span></div>
                <div class="field wide"><label for="profile-bio">Bio</label><textarea id="profile-bio" placeholder="What do you build?">${esc(user.bio || '')}</textarea></div>
              </div>
              <button class="btn primary" type="submit">Save profile</button>
            </form>
          </section>

          <section class="panel" id="account-packages">
            <h2 style="margin-top:0">Packages you manage</h2>
            <p class="muted small">Analytics below are totals stored by the registry: downloads and version count per package. The registry does not record per-day time series.</p>
            ${(data.packages || []).length ? `<div class="table-wrap"><table><thead><tr><th>Package</th><th>Kind</th><th>Latest</th><th>Downloads</th><th>Versions</th><th>Flags</th><th></th></tr></thead><tbody>
              ${data.packages.map((pkg) => `<tr><td><a href="#/packages/${encodeURIComponent(pkg.name)}"><code>${esc(pkg.name)}</code></a></td><td>${kindBadge(pkg.kind)}</td><td><code>${esc(pkg.latest_version || '-')}</code></td><td>${esc(pkg.downloads)}</td><td>${esc(pkg.versions)}</td><td>${pkg.private ? '<span class="badge warn">Private</span> ' : ''}${pkg.signed ? '<span class="badge accent">Signed</span>' : ''}</td><td><a class="btn small" href="#/packages/${encodeURIComponent(pkg.name)}?tab=versions">Manage</a></td></tr>`).join('')}
            </tbody></table></div>` : '<div class="empty">You do not manage any packages yet. Publish one from a project directory with <code>morrow pkg publish .</code>.</div>'}
          </section>

          <section class="panel" id="account-orgs">
            <h2 style="margin-top:0">Organizations</h2>
            <p class="muted small">Organizations are publisher identities. Packages can add an organization name to their owners.</p>
            <div id="account-org-list"><p class="loading"><span class="spinner"></span>Loading organizations...</p></div>
            <hr>
            <form id="create-org-form" class="form-grid">
              <div class="field"><label for="org-name">Organization name</label><input id="org-name" required placeholder="lowercase-name"></div>
              <div class="field"><label for="org-display">Display name</label><input id="org-display" placeholder="Optional"></div>
              <div class="field wide"><button class="btn" type="submit">Create organization</button></div>
            </form>
          </section>

          <section class="panel" id="account-tokens">
            <h2 style="margin-top:0">API tokens</h2>
            <div id="token-created"></div>
            ${(data.tokens || []).length ? `<div class="table-wrap"><table><thead><tr><th>Label</th><th>Token id</th><th>Created</th><th></th></tr></thead><tbody>
              ${data.tokens.map((token) => `<tr><td>${esc(token.label || 'unnamed')}</td><td><code>${esc(token.id)}</code></td><td>${esc(formatDate(token.created_at))}</td><td><button class="btn small danger" type="button" data-revoke-token="${esc(token.id)}">Revoke</button></td></tr>`).join('')}
            </tbody></table></div>` : '<p class="muted">No tokens were created for this account yet.</p>'}
            <hr>
            <form id="create-token-form" class="form-grid">
              <div class="field"><label for="token-label">New token label</label><input id="token-label" placeholder="laptop" required></div>
              <div class="field"><label for="token-password">Password (to confirm)</label><input id="token-password" type="password" autocomplete="current-password" required></div>
              <div class="field wide"><button class="btn primary" type="submit">Create token</button></div>
            </form>
            <p class="muted small" style="margin-bottom:0">Tokens are shown once when they are created. Use <code>morrow pkg token revoke</code> or the button above to revoke one.</p>
          </section>

          <section class="panel" id="account-reports">
            <h2 style="margin-top:0">Security reports</h2>
            ${(data.reports || []).length ? data.reports.map((report) => `<div class="report-item${report.resolved ? ' resolved' : ''}">
              <div class="row between"><div><strong><a href="#/packages/${encodeURIComponent(report.package)}">${esc(report.package)}</a></strong>${report.version ? ` <code>${esc(report.version)}</code>` : ''} ${report.resolved ? '<span class="badge accent">Resolved</span>' : '<span class="badge warn">Open</span>'}</div>
              <span class="muted small">${esc(formatDate(report.created_at))}</span></div>
              <p style="margin:0.4rem 0">${esc(report.message)}</p>
              <div class="row between"><span class="muted small">Reported by ${esc(report.reporter || 'a visitor')}</span>${report.resolved ? '' : `<button class="btn small" type="button" data-resolve-report="${esc(report.id)}">Mark resolved</button>`}</div>
            </div>`).join('') : '<p class="muted" style="margin-bottom:0">No reports for packages you manage. Reports sent from package pages appear here.</p>'}
          </section>

          <section class="panel" id="account-cli">
            <h2 style="margin-top:0">Publish from the CLI</h2>
            <pre><code>morrow pkg login --username ${esc(user.username)} --password '...' --registry ${esc(API_BASE)}
morrow pkg publish . --sign ~/.morrow/keys/publisher.key</code></pre>
            <p class="muted small" style="margin-bottom:0">See <a href="#/docs/docs/packages">package development</a> and <a href="#/docs/docs/registry">registry API</a>.</p>
          </section>
        </div>
      </div>`;

    document.getElementById('logout-button').addEventListener('click', () => {
      clearAuth();
      toast('Signed out');
      render();
    });
    $$('[data-scroll]', main).forEach((link) => link.addEventListener('click', (event) => {
      event.preventDefault();
      document.getElementById(link.dataset.scroll)?.scrollIntoView({ behavior: 'smooth', block: 'start' });
    }));
    document.getElementById('profile-form').addEventListener('submit', async (event) => {
      event.preventDefault();
      try {
        const updated = await api('/me', { method: 'PATCH', body: { display_name: document.getElementById('profile-display').value.trim(), bio: document.getElementById('profile-bio').value.trim() } });
        state.user = { ...state.user, ...updated };
        localStorage.setItem('morrow_user', JSON.stringify(state.user));
        toast('Profile saved', 'success');
        render();
      } catch (error) { toast(error.message, 'error'); }
    });
    document.getElementById('create-token-form').addEventListener('submit', async (event) => {
      event.preventDefault();
      try {
        const created = await api('/tokens', {
          method: 'POST',
          token: '',
          body: { username: user.username, password: document.getElementById('token-password').value, label: document.getElementById('token-label').value.trim() },
        });
        document.getElementById('token-created').innerHTML = `<div class="notice success"><strong>New token: ${esc(created.label || 'token')}</strong>
          <div class="sig-box" style="margin:0.5rem 0">${esc(created.token)}</div>
          <div class="row"><button class="btn small" type="button" id="copy-new-token">Copy token</button><span class="muted small">This value is shown only once.</span></div></div>`;
        document.getElementById('copy-new-token').addEventListener('click', () => copyText(created.token, 'Token copied'));
        // Keep the current session token; the new token belongs to the same user.
        toast('Token created', 'success');
        const refreshed = await api('/me');
        data.tokens = refreshed.tokens || data.tokens;
        render();
        return;
      } catch (error) { toast(error.message, 'error'); }
    });
    $$('[data-revoke-token]', main).forEach((button) => button.addEventListener('click', async () => {
      if (!window.confirm('Revoke this token? Any CLI or CI job using it will stop working.')) return;
      try {
        await api(`/tokens/${encodeURIComponent(button.dataset.revokeToken)}`, { method: 'DELETE' });
        toast('Token revoked', 'success');
        render();
      } catch (error) { toast(error.message, 'error'); }
    }));
    $$('[data-resolve-report]', main).forEach((button) => button.addEventListener('click', async () => {
      try {
        await api(`/reports/${encodeURIComponent(button.dataset.resolveReport)}/resolve`, { method: 'POST', body: {} });
        toast('Report resolved', 'success');
        render();
      } catch (error) { toast(error.message, 'error'); }
    }));
    document.getElementById('create-org-form').addEventListener('submit', async (event) => {
      event.preventDefault();
      try {
        const body = { name: document.getElementById('org-name').value.trim() };
        const display = document.getElementById('org-display').value.trim();
        if (display) body.display_name = display;
        await api('/orgs', { method: 'POST', body });
        toast('Organization created', 'success');
        render();
      } catch (error) { toast(error.message, 'error'); }
    });

    const orgContainer = document.getElementById('account-org-list');
    const orgNames = user.organizations || [];
    if (!orgNames.length) {
      orgContainer.innerHTML = '<p class="muted">You are not a member of an organization yet.</p>';
    } else {
      try {
        const orgs = await Promise.all(orgNames.map((name) => api(`/orgs/${encodeURIComponent(name)}`, { token: '' }).catch(() => null)));
        if (!isCurrent()) return;
        orgContainer.innerHTML = orgs.filter(Boolean).map((payload) => {
          const org = payload.organization;
          const isCreator = org.created_by === user.username;
          return `<div class="panel" style="margin-bottom:0.8rem">
            <div class="row between"><div><strong>${esc(org.display_name || org.name)}</strong> <code>${esc(org.name)}</code><div class="muted small">Created by ${esc(org.created_by)} · ${esc(formatDate(org.created_at))}</div></div><a class="btn small" href="#/publisher/${encodeURIComponent(org.name)}">View</a></div>
            <div class="badge-row" style="margin-top:0.6rem">${org.members.map((member) => `<span class="badge">${esc(member)}${isCreator && member !== org.created_by ? ` <button class="btn small danger" type="button" data-org-remove="${esc(org.name)}" data-org-user="${esc(member)}" style="padding:0 0.35rem">x</button>` : ''}</span>`).join(' ')}</div>
            ${isCreator ? `<form class="row org-add-form" data-org="${esc(org.name)}" style="margin-top:0.7rem"><input placeholder="Add member username" aria-label="Add member username" required><button class="btn small" type="submit">Add member</button></form>` : ''}
          </div>`;
        }).join('') || '<p class="muted">Could not load organization details.</p>';
        $$('.org-add-form', orgContainer).forEach((form) => form.addEventListener('submit', async (event) => {
          event.preventDefault();
          const input = form.querySelector('input');
          try {
            await api(`/orgs/${encodeURIComponent(form.dataset.org)}/members`, { method: 'POST', body: { action: 'add', user: input.value.trim() } });
            toast(`Added ${input.value.trim()} to ${form.dataset.org}`, 'success');
            render();
          } catch (error) { toast(error.message, 'error'); }
        }));
        $$('[data-org-remove]', orgContainer).forEach((button) => button.addEventListener('click', async () => {
          try {
            await api(`/orgs/${encodeURIComponent(button.dataset.orgRemove)}/members`, { method: 'POST', body: { action: 'remove', user: button.dataset.orgUser } });
            toast('Member removed', 'success');
            render();
          } catch (error) { toast(error.message, 'error'); }
        }));
      } catch {
        orgContainer.innerHTML = '<p class="muted">Could not load organization details.</p>';
      }
    }
  }

  /* ---------- community ---------- */

  function publisherCard(name, count) {
    return `<a class="card card-link" href="#/publisher/${encodeURIComponent(name)}">
      <div class="publisher-card"><span class="avatar">${esc(initials(name))}</span>
      <div><strong>${esc(name)}</strong><div class="muted small">${count} package${count === 1 ? '' : 's'}</div></div></div>
    </a>`;
  }

  async function viewCommunity(isCurrent) {
    main.innerHTML = `
      <p class="eyebrow">Community</p>
      <h1>Build, publish, contribute</h1>
      <p class="lead">Publishers and organizations own packages on the registry. Find a publisher, browse what the community published, or contribute to the language and its tools.</p>
      <div class="panel" style="margin-top:1rem">
        <form id="publisher-lookup" class="toolbar" style="margin-bottom:0">
          <div class="field grow"><label for="publisher-input">Find a publisher or organization</label><input id="publisher-input" placeholder="username or organization name" required></div>
          <button class="btn primary" type="submit">Open profile</button>
        </form>
      </div>
      <div id="community-body">${loadingHtml('Reading the registry')}</div>`;

    document.getElementById('publisher-lookup').addEventListener('submit', (event) => {
      event.preventDefault();
      const value = document.getElementById('publisher-input').value.trim();
      if (value) location.hash = `#/publisher/${encodeURIComponent(value)}`;
    });

    const body = document.getElementById('community-body');
    try {
      const data = await api('/packages?limit=100', { token: '' });
      if (!isCurrent()) return;
      const packages = data.packages || [];
      const owners = new Map();
      for (const pkg of packages) {
        for (const owner of pkg.owners || []) owners.set(owner, (owners.get(owner) || 0) + 1);
      }
      const featured = [...packages].sort((left, right) => (right.downloads - left.downloads) || left.name.localeCompare(right.name)).slice(0, 6);
      const newest = [...packages].sort((left, right) => (right.latest_version_time || 0) - (left.latest_version_time || 0)).slice(0, 6);
      body.innerHTML = `
        <section class="section">
          <div class="section-head"><div><p class="eyebrow">Publishers</p><h2>People and organizations</h2></div><span class="muted small">${owners.size} publisher${owners.size === 1 ? '' : 's'}</span></div>
          ${owners.size ? `<div class="grid cols-4">${[...owners.entries()].sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0])).map(([name, count]) => publisherCard(name, count)).join('')}</div>` : '<div class="empty">No publishers yet. Publish a package to appear here.</div>'}
        </section>
        <section class="section">
          <div class="section-head"><div><p class="eyebrow">Community packages</p><h2>Most downloaded</h2></div><a href="#/packages">All packages</a></div>
          ${packageGrid(featured, 'No packages published yet.')}
        </section>
        <section class="section">
          <div class="section-head"><div><p class="eyebrow">Newest</p><h2>Recently updated</h2></div></div>
          ${packageGrid(newest, 'No packages published yet.')}
        </section>`;
    } catch (error) {
      if (!isCurrent()) return;
      body.innerHTML = errorPanel('The registry is not answering', error.message, 'retry');
      document.getElementById('retry-button')?.addEventListener('click', () => render());
    }

    body.insertAdjacentHTML('afterend', `
      <section class="section">
        <div class="section-head"><div><p class="eyebrow">Contribute</p><h2>Help build Morrow</h2></div></div>
        <div class="grid cols-3">
          <div class="card"><h3>Language and compiler</h3><p>The specification, compiler crates, VM, native backend and CLI live in one GitHub repository. Read <a href="#/docs/docs/contributing">how to contribute</a> and the <a href="#/docs/status">implementation status</a> before you start.</p><a href="${REPO_URL}" target="_blank" rel="noopener">Open GitHub</a></div>
          <div class="card"><h3>Editor support</h3><p>The language server, VS Code extension and Zed extension are part of the repository. See the <a href="#/docs/docs/editors">editor guide</a> to build them locally.</p></div>
          <div class="card"><h3>Publish packages</h3><p>Share libraries, C libraries and toolchains. Start with the <a href="#/docs/docs/packages">package guide</a>, sign your release with <code>morrow pkg sign</code>, and publish to the registry.</p></div>
        </div>
      </section>`);
  }

  async function viewPublisher(name, isCurrent) {
    main.innerHTML = loadingHtml(`Loading ${name}`);
    try {
      let profile;
      try {
        profile = await api(`/users/${encodeURIComponent(name)}`, { token: state.token });
      } catch (error) {
        if (error.status !== 404) throw error;
        profile = null;
      }
      if (!isCurrent()) return;
      if (profile) {
        document.title = `${profile.username} — Morrow publisher`;
        main.innerHTML = `
          <div class="crumbs"><a href="#/community">Community</a> / <span>${esc(profile.username)}</span></div>
          <div class="row" style="align-items:center;margin-bottom:0.8rem">
            <span class="avatar" style="width:64px;height:64px;font-size:1.4rem">${esc(initials(profile.display_name || profile.username))}</span>
            <div><p class="eyebrow" style="margin-bottom:0.1rem">Publisher</p><h1 style="margin:0">${esc(profile.display_name || profile.username)}</h1>
            <p class="muted small" style="margin:0"><code>@${esc(profile.username)}</code> · joined ${esc(formatDate(profile.created_at))}${profile.email ? ` · ${esc(profile.email)}` : ''}</p></div>
          </div>
          ${profile.bio ? `<p class="lead">${esc(profile.bio)}</p>` : ''}
          ${(profile.organization_details || []).length ? `<div class="badge-row" style="margin-bottom:1rem">${profile.organization_details.map((org) => `<a class="badge blue" href="#/publisher/${encodeURIComponent(org.name)}">${esc(org.display_name || org.name)}</a>`).join(' ')}</div>` : ''}
          <h2>Packages</h2>
          ${packageGrid(profile.packages || [], `${profile.username} has no public packages yet.`)}`;
        return;
      }
      const payload = await api(`/orgs/${encodeURIComponent(name)}`);
      if (!isCurrent()) return;
      const org = payload.organization;
      const isCreator = Boolean(state.user && state.user.username === org.created_by);
      document.title = `${org.name} — Morrow publisher`;
      main.innerHTML = `
        <div class="crumbs"><a href="#/community">Community</a> / <span>${esc(org.name)}</span></div>
        <div class="row" style="align-items:center;margin-bottom:0.8rem">
          <span class="avatar" style="width:64px;height:64px;font-size:1.4rem">${esc(initials(org.display_name || org.name))}</span>
          <div><p class="eyebrow" style="margin-bottom:0.1rem">Organization</p><h1 style="margin:0">${esc(org.display_name || org.name)}</h1>
          <p class="muted small" style="margin:0"><code>${esc(org.name)}</code> · created by ${esc(org.created_by)} · ${esc(formatDate(org.created_at))}</p></div>
        </div>
        <div class="panel" style="margin-bottom:1.2rem">
          <h3 style="margin-top:0">Members</h3>
          <div class="badge-row">${org.members.map((member) => `<a class="badge blue" href="#/publisher/${encodeURIComponent(member)}">${esc(member)}</a>`).join(' ')}</div>
          ${isCreator ? `<form id="org-members-form" class="row" style="margin-top:0.8rem"><input id="org-member-name" placeholder="Add member username" aria-label="Add member username" required><button class="btn small" type="submit">Add member</button></form>` : ''}
        </div>
        <h2>Packages</h2>
        ${packageGrid(payload.packages || [], `${org.name} has no public packages yet.`)}`;
      const form = document.getElementById('org-members-form');
      if (form) {
        form.addEventListener('submit', async (event) => {
          event.preventDefault();
          const member = document.getElementById('org-member-name').value.trim();
          try {
            await api(`/orgs/${encodeURIComponent(org.name)}/members`, { method: 'POST', body: { action: 'add', user: member } });
            toast(`Added ${member} to ${org.name}`, 'success');
            render();
          } catch (error) { toast(error.message, 'error'); }
        });
      }
    } catch (error) {
      if (!isCurrent()) return;
      const message = error.status === 404 ? `No user or organization named \`${name}\` exists on this registry.` : error.message;
      main.innerHTML = `<div class="crumbs"><a href="#/community">Community</a> / <span>${esc(name)}</span></div>${errorPanel('Publisher not found', message)}
        <div class="btn-row" style="margin-top:1rem"><a class="btn" href="#/community">Back to community</a></div>`;
    }
  }

  /* ---------- start ---------- */

  const navToggle = document.getElementById('nav-toggle');
  if (navToggle) {
    navToggle.addEventListener('click', () => {
      const nav = document.getElementById('site-nav');
      const open = nav.classList.toggle('open');
      navToggle.setAttribute('aria-expanded', String(open));
    });
  }
  updateNavAccount();
  refreshRegistryStatus();
  if (!location.hash) history.replaceState(null, '', '#/');
  window.addEventListener('hashchange', render);
  render();
})();
