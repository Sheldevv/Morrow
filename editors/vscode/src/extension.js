'use strict';

// Morrow for VS Code.
//
// Highlighting and snippets are local. Everything semantic — diagnostics,
// completion, hover, signature help, definition, symbols, inlay hints and
// semantic tokens — comes from `morrow lsp` over stdio. This file is a small
// LSP client, not a second Morrow compiler.

const cp = require('child_process');
const path = require('path');
const vscode = require('vscode');
const { MessageDecoder, encodeMessage } = require('./framing');

const LANGUAGE_ID = 'morrow';
const CLIENT_NAME = 'morrow-vscode';
const CLIENT_VERSION = '0.6.4';
const DIAGNOSTIC_SOURCE = 'morrow';
const REQUEST_TIMEOUT_MS = 30000;

/** @type {MorrowController | undefined} */
let controller;
let warnedMissingBinary = false;

function activate(context) {
  const output = vscode.window.createOutputChannel('Morrow');
  context.subscriptions.push(output);
  controller = new MorrowController(context, output);
  context.subscriptions.push(controller);
  controller.start();
}

function deactivate() {
  if (!controller) {
    return undefined;
  }
  const current = controller;
  controller = undefined;
  return current.dispose();
}

function executablePath() {
  const configured = vscode.workspace.getConfiguration('morrow').get('path');
  return typeof configured === 'string' && configured.trim() ? configured.trim() : 'morrow';
}

function serverEnabled() {
  return vscode.workspace.getConfiguration('morrow').get('server.enabled') !== false;
}

class MorrowController {
  /**
   * @param {vscode.ExtensionContext} context
   * @param {vscode.OutputChannel} output
   */
  constructor(context, output) {
    this.context = context;
    this.output = output;
    /** @type {LspClient | undefined} */
    this.client = undefined;
    /** @type {vscode.Disposable[]} */
    this.featureDisposables = [];
    this.diagnostics = vscode.languages.createDiagnosticCollection('morrow');
    this.subscriptions = [];
    this.restarting = false;
    // The language server does not advertise dynamic watched-file
    // registration, so the client watches `morrow.toml` and project source
    // files, then forwards changes. Project source changes refresh package and
    // project-wide declaration modules.
    this.manifestWatcher = vscode.workspace.createFileSystemWatcher('**/morrow.toml');
    this.sourceWatcher = vscode.workspace.createFileSystemWatcher('**/*.morrow');
    const notifyProjectChange = (type) => (uri) => {
      this.client?.notify('workspace/didChangeWatchedFiles', {
        changes: [{ uri: uri.toString(), type }]
      });
    };

    this.runItem = vscode.window.createStatusBarItem(vscode.StatusBarAlignment.Left, 100);
    this.runItem.text = '$(play) Run Morrow';
    this.runItem.tooltip = 'Run the current Morrow file (Ctrl+F5)';
    this.runItem.command = 'morrow.run';
    this.runItem.show();

    this.serverItem = vscode.window.createStatusBarItem(vscode.StatusBarAlignment.Left, 99);
    this.serverItem.command = 'morrow.restartServer';
    this.setServerState('stopped', 'The Morrow language server is not running.');

    this.subscriptions.push(
      this.diagnostics,
      this.runItem,
      this.serverItem,
      vscode.commands.registerCommand('morrow.run', () => this.runFile('run')),
      vscode.commands.registerCommand('morrow.build', () => this.runFile('build')),
      vscode.commands.registerCommand('morrow.buildFused', () => this.runFile('buildFused')),
      vscode.commands.registerCommand('morrow.test', () => this.runFile('test')),
      vscode.commands.registerCommand('morrow.check', () => this.runFile('check')),
      vscode.commands.registerCommand('morrow.restartServer', () => this.restart()),
      vscode.workspace.onDidOpenTextDocument((document) => {
        if (document.languageId === LANGUAGE_ID) {
          this.client?.didOpen(document);
        }
      }),
      vscode.workspace.onDidChangeTextDocument((event) => {
        if (event.document.languageId === LANGUAGE_ID) {
          this.client?.didChange(event.document);
        }
      }),
      vscode.workspace.onDidCloseTextDocument((document) => {
        if (document.languageId === LANGUAGE_ID) {
          this.client?.didClose(document);
          this.diagnostics.delete(document.uri);
        }
      }),
      vscode.workspace.onDidSaveTextDocument((document) => {
        if (document.languageId === LANGUAGE_ID) {
          this.client?.didSave(document);
        }
      }),
      this.manifestWatcher,
      this.manifestWatcher.onDidCreate(notifyProjectChange(1)),
      this.manifestWatcher.onDidChange(notifyProjectChange(2)),
      this.manifestWatcher.onDidDelete(notifyProjectChange(3)),
      this.sourceWatcher,
      this.sourceWatcher.onDidCreate(notifyProjectChange(1)),
      this.sourceWatcher.onDidChange(notifyProjectChange(2)),
      this.sourceWatcher.onDidDelete(notifyProjectChange(3)),
      vscode.workspace.onDidChangeConfiguration((event) => {
        if (!event.affectsConfiguration('morrow')) {
          return;
        }
        if (
          event.affectsConfiguration('morrow.path') ||
          event.affectsConfiguration('morrow.server.enabled')
        ) {
          this.restart();
        }
      }),
      vscode.tasks.registerTaskProvider('morrow', new MorrowTaskProvider())
    );

    context.subscriptions.push(...this.subscriptions);
  }

  setServerState(state, detail) {
    const icons = {
      starting: '$(sync~spin)',
      ready: '$(check)',
      stopped: '$(plug)',
      disabled: '$(circle-slash)',
      error: '$(error)'
    };
    this.serverItem.text = `${icons[state] || '$(question)'} Morrow`;
    this.serverItem.tooltip = detail || 'Morrow language server';
    this.serverItem.show();
  }

  async start() {
    if (!serverEnabled()) {
      this.setServerState('disabled', 'The Morrow language server is disabled in settings.');
      return;
    }
    await this.stopClient();
    const client = new LspClient(this.output, {
      onDiagnostics: (uri, diagnostics) => this.diagnostics.set(uri, diagnostics),
      onState: (state, detail) => this.setServerState(state, detail)
    });
    this.client = client;
    this.setServerState('starting', `Starting \`${executablePath()} lsp\`...`);
    try {
      await client.start();
    } catch (error) {
      if (this.client !== client) {
        client.dispose();
        return;
      }
      this.output.appendLine(`Morrow language server failed: ${error && error.message}`);
      this.setServerState('error', `Morrow language server failed: ${error && error.message}`);
      this.warnMissingBinary(error);
      client.dispose();
      this.client = undefined;
      return;
    }
    if (this.client !== client) {
      client.dispose();
      return;
    }
    warnedMissingBinary = false;
    this.setServerState('ready', `Morrow language server ready: ${executablePath()} lsp`);
    this.output.appendLine(`Morrow language server ready (${executablePath()} lsp).`);
    this.registerLanguageFeatures(client);
    for (const document of vscode.workspace.textDocuments) {
      if (document.languageId === LANGUAGE_ID) {
        client.didOpen(document);
      }
    }
  }

  async restart() {
    if (this.restarting) {
      return;
    }
    this.restarting = true;
    try {
      await this.stopClient();
      await this.start();
    } finally {
      this.restarting = false;
    }
  }

  async stopClient() {
    for (const disposable of this.featureDisposables) {
      disposable.dispose();
    }
    this.featureDisposables = [];
    this.diagnostics.clear();
    if (this.client) {
      this.client.dispose();
      this.client = undefined;
    }
  }

  registerLanguageFeatures(client) {
    const capabilities = client.capabilities;
    const selector = { language: LANGUAGE_ID };
    const add = (disposable) => this.featureDisposables.push(disposable);

    if (capabilities.completionProvider) {
      const triggers = capabilities.completionProvider.triggerCharacters || ['.'];
      add(
        vscode.languages.registerCompletionItemProvider(
          selector,
          new MorrowCompletionProvider(client),
          ...triggers
        )
      );
    }
    if (capabilities.hoverProvider) {
      add(vscode.languages.registerHoverProvider(selector, new MorrowHoverProvider(client)));
    }
    if (capabilities.signatureHelpProvider) {
      const triggers = capabilities.signatureHelpProvider.triggerCharacters || ['(', ','];
      add(
        vscode.languages.registerSignatureHelpProvider(
          selector,
          new MorrowSignatureHelpProvider(client),
          ...triggers
        )
      );
    }
    if (capabilities.definitionProvider) {
      add(vscode.languages.registerDefinitionProvider(selector, new MorrowDefinitionProvider(client)));
    }
    if (capabilities.documentSymbolProvider) {
      add(
        vscode.languages.registerDocumentSymbolProvider(
          selector,
          new MorrowDocumentSymbolProvider(client),
          { label: 'Morrow symbols' }
        )
      );
    }
    if (capabilities.inlayHintProvider) {
      add(vscode.languages.registerInlayHintsProvider(selector, new MorrowInlayHintProvider(client)));
    }
    if (capabilities.semanticTokensProvider) {
      const legend = client.legend;
      if (legend) {
        const semanticLegend = new vscode.SemanticTokensLegend(
          legend.tokenTypes || [],
          legend.tokenModifiers || []
        );
        add(
          vscode.languages.registerDocumentSemanticTokensProvider(
            selector,
            new MorrowSemanticTokensProvider(client, semanticLegend),
            semanticLegend
          )
        );
      }
    }
  }

  warnMissingBinary(error) {
    if (warnedMissingBinary) {
      return;
    }
    warnedMissingBinary = true;
    if (error && error.code === 'ENOENT') {
      vscode.window
        .showWarningMessage(
          `The Morrow executable was not found at "${executablePath()}". Install Morrow, or set "morrow.path" to its full path.`,
          'Open Settings'
        )
        .then((choice) => {
          if (choice === 'Open Settings') {
            vscode.commands.executeCommand('workbench.action.openSettings', 'morrow.path');
          }
        });
    } else {
      vscode.window.showWarningMessage(
        `Morrow language server did not start: ${(error && error.message) || error}`
      );
    }
  }

  /**
   * Run a Morrow CLI action in a terminal for the current file.
   * @param {'run' | 'build' | 'buildFused' | 'test' | 'check'} action
   */
  async runFile(action) {
    const editor = vscode.window.activeTextEditor;
    if (!editor || editor.document.languageId !== LANGUAGE_ID) {
      vscode.window.showWarningMessage('Open a Morrow (.morrow) file first.');
      return;
    }
    const document = editor.document;
    if (document.isDirty) {
      const saved = await document.save();
      if (!saved) {
        return;
      }
    }
    const file = document.uri.fsPath;
    const executable = executablePath();
    const extra =
      action === 'run'
        ? (vscode.workspace.getConfiguration('morrow').get('run.args') || []).map(String)
        : [];
    const args = actionArguments(action, file).concat(extra);
    const line = [executable, ...args].map(quoteShellArg).join(' ');
    const terminal = vscode.window.createTerminal({
      name: `Morrow ${action}`,
      cwd: path.dirname(file)
    });
    terminal.show(true);
    terminal.sendText(line);
  }

  dispose() {
    this.stopClient();
    for (const disposable of this.subscriptions) {
      disposable.dispose();
    }
    this.subscriptions = [];
    return undefined;
  }
}

function actionArguments(action, file) {
  switch (action) {
    case 'run':
      return ['run', file];
    case 'build':
      return ['build', file];
    case 'buildFused':
      return ['build', '--fused', file];
    case 'test':
      return ['test', file];
    case 'check':
      return ['check', file];
    default:
      return [];
  }
}

function quoteShellArg(value) {
  const text = String(value);
  if (/^[A-Za-z0-9_@%+=:,./\\-]+$/.test(text)) {
    return text;
  }
  return `"${text.replace(/(["\\$`])/g, '\\$1')}"`;
}

class MorrowTaskProvider {
  provideTasks() {
    const scope = vscode.workspace.workspaceFolders?.[0] ?? vscode.TaskScope.Workspace;
    return ['run', 'build', 'buildFused', 'test', 'check'].map((action) => {
      const definition = { type: 'morrow', action };
      const task = new vscode.Task(
        definition,
        scope,
        'Morrow',
        `morrow: ${action} current file`,
        new vscode.ProcessExecution(executablePath(), actionArguments(action, '${file}')),
        []
      );
      task.group = action === 'build' ? vscode.TaskGroup.Build : undefined;
      return task;
    });
  }

  resolveTask(task) {
    return task;
  }
}

// ---------------------------------------------------------------------------
// LSP client
// ---------------------------------------------------------------------------

class LspClient {
  /**
   * @param {vscode.OutputChannel} output
   * @param {{onDiagnostics: (uri: vscode.Uri, diagnostics: vscode.Diagnostic[]) => void, onState: (state: string, detail: string) => void}} handlers
   */
  constructor(output, handlers) {
    this.output = output;
    this.handlers = handlers;
    this.decoder = new MessageDecoder();
    this.nextId = 1;
    /** @type {Map<number, {resolve: Function, reject: Function, timer: NodeJS.Timeout}>} */
    this.pending = new Map();
    /** @type {import('child_process').ChildProcessWithoutNullStreams | undefined} */
    this.proc = undefined;
    this.capabilities = {};
    /** @type {{tokenTypes: string[], tokenModifiers: string[]} | undefined} */
    this.legend = undefined;
    this.disposed = false;
  }

  get running() {
    return Boolean(this.proc && this.proc.stdin.writable);
  }

  start() {
    const executable = executablePath();
    const cwd = vscode.workspace.workspaceFolders?.[0]?.uri.fsPath;
    return new Promise((resolve, reject) => {
      let proc;
      try {
        proc = cp.spawn(executable, ['lsp'], {
          cwd,
          env: process.env,
          stdio: ['pipe', 'pipe', 'pipe']
        });
      } catch (error) {
        reject(error);
        return;
      }
      this.proc = proc;
      let settled = false;
      const failStart = (error) => {
        if (!settled) {
          settled = true;
          reject(error);
        }
      };

      proc.on('error', (error) => {
        this.failAll(error);
        this.handlers.onState('error', `Morrow language server failed: ${error.message}`);
        failStart(error);
      });
      proc.on('exit', (code, signal) => {
        if (this.proc === proc) {
          this.proc = undefined;
        }
        this.failAll(new Error(`Morrow language server exited (${code ?? signal}).`));
        if (!this.disposed) {
          this.handlers.onState(
            'stopped',
            `Morrow language server exited (${code ?? signal}). Click to restart.`
          );
        }
        failStart(new Error(`Morrow language server exited (${code ?? signal}).`));
      });
      proc.stdout.on('data', (chunk) => {
        for (const message of this.decoder.push(chunk)) {
          this.handleMessage(message);
        }
      });
      proc.stderr.on('data', (chunk) => {
        this.output.append(chunk.toString());
      });

      this.initialize()
        .then((result) => {
          if (settled) {
            return;
          }
          settled = true;
          this.capabilities = (result && result.capabilities) || {};
          const semantic = this.capabilities.semanticTokensProvider;
          if (semantic && semantic.legend) {
            this.legend = {
              tokenTypes: semantic.legend.tokenTypes || [],
              tokenModifiers: semantic.legend.tokenModifiers || []
            };
          }
          resolve(result);
        })
        .catch((error) => {
          failStart(error);
        });
    });
  }

  initialize() {
    const folders = vscode.workspace.workspaceFolders || [];
    const params = {
      processId: process.pid,
      clientInfo: { name: CLIENT_NAME, version: CLIENT_VERSION },
      locale: vscode.env.language,
      rootUri: folders.length ? folders[0].uri.toString() : null,
      workspaceFolders: folders.length
        ? folders.map((folder) => ({ uri: folder.uri.toString(), name: folder.name }))
        : null,
      capabilities: {
        workspace: {
          workspaceFolders: true,
          configuration: true
        },
        textDocument: {
          synchronization: {
            dynamicRegistration: false,
            willSave: false,
            willSaveWaitUntil: false,
            didSave: true
          },
          completion: {
            dynamicRegistration: false,
            completionItem: {
              snippetSupport: true,
              commitCharactersSupport: true,
              documentationFormat: ['markdown', 'plaintext'],
              insertReplaceSupport: false
            },
            contextSupport: true
          },
          hover: {
            dynamicRegistration: false,
            contentFormat: ['markdown', 'plaintext']
          },
          signatureHelp: {
            dynamicRegistration: false,
            signatureInformation: {
              documentationFormat: ['markdown', 'plaintext'],
              parameterInformation: { labelOffsetSupport: true }
            }
          },
          definition: {
            dynamicRegistration: false,
            linkSupport: false
          },
          documentSymbol: {
            dynamicRegistration: false,
            hierarchicalDocumentSymbolSupport: true
          },
          inlayHint: {
            dynamicRegistration: false
          },
          semanticTokens: {
            dynamicRegistration: false,
            requests: { full: true, range: false },
            tokenTypes: [
              'namespace', 'type', 'class', 'enum', 'interface', 'struct',
              'typeParameter', 'parameter', 'variable', 'property', 'enumMember',
              'event', 'function', 'method', 'macro', 'keyword', 'modifier',
              'comment', 'string', 'number', 'regexp', 'operator', 'decorator'
            ],
            tokenModifiers: [
              'declaration', 'definition', 'readonly', 'static', 'deprecated',
              'abstract', 'async', 'modification', 'documentation', 'defaultLibrary'
            ],
            formats: ['relative']
          },
          publishDiagnostics: {
            relatedInformation: true,
            versionSupport: true,
            codeDescriptionSupport: false
          }
        }
      },
      initializationOptions: {}
    };
    return this.request('initialize', params).then((result) => {
      this.notify('initialized', {});
      return result;
    });
  }

  /**
   * @param {string} method
   * @param {any} params
   * @param {vscode.CancellationToken} [token]
   */
  request(method, params, token) {
    if (!this.running) {
      return Promise.reject(new Error('Morrow language server is not running.'));
    }
    const id = this.nextId++;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.pending.delete(id);
        reject(new Error(`Morrow language server did not answer ${method} in time.`));
      }, REQUEST_TIMEOUT_MS);
      this.pending.set(id, { resolve, reject, timer });
      if (token) {
        token.onCancellationRequested(() => {
          this.notify('$/cancelRequest', { id });
        });
      }
      this.write({ jsonrpc: '2.0', id, method, params: params ?? null });
    });
  }

  notify(method, params) {
    if (!this.running) {
      return;
    }
    this.write({ jsonrpc: '2.0', method, params: params ?? null });
  }

  write(message) {
    if (!this.proc || !this.proc.stdin.writable) {
      return;
    }
    try {
      this.proc.stdin.write(encodeMessage(message));
    } catch (error) {
      this.output.appendLine(`Cannot write to the Morrow language server: ${error.message}`);
    }
  }

  respond(id, result) {
    this.write({ jsonrpc: '2.0', id, result });
  }

  respondError(id, message) {
    this.write({ jsonrpc: '2.0', id, error: { code: -32601, message } });
  }

  handleMessage(message) {
    if (!message || typeof message !== 'object') {
      return;
    }
    if (message.id !== undefined && message.method === undefined) {
      const entry = this.pending.get(message.id);
      if (!entry) {
        return;
      }
      this.pending.delete(message.id);
      clearTimeout(entry.timer);
      if (message.error) {
        entry.reject(new Error(message.error.message || 'Language server error.'));
      } else {
        entry.resolve(message.result);
      }
      return;
    }
    if (message.id !== undefined && typeof message.method === 'string') {
      this.handleServerRequest(message);
      return;
    }
    if (typeof message.method === 'string') {
      this.handleNotification(message.method, message.params || {});
    }
  }

  handleServerRequest(message) {
    const { id, method, params } = message;
    switch (method) {
      case 'workspace/configuration': {
        const items = Array.isArray(params?.items) ? params.items : [];
        this.respond(
          id,
          items.map(() => null)
        );
        return;
      }
      case 'workspace/workspaceFolders': {
        const folders = vscode.workspace.workspaceFolders || [];
        this.respond(
          id,
          folders.map((folder) => ({ uri: folder.uri.toString(), name: folder.name }))
        );
        return;
      }
      case 'client/registerCapability':
      case 'client/unregisterCapability':
      case 'window/workDoneProgress/create':
        this.respond(id, null);
        return;
      case 'workspace/applyEdit':
        this.respond(id, { applied: false, failureReason: 'VS Code Morrow extension does not apply edits.' });
        return;
      default:
        this.respond(id, null);
    }
  }

  handleNotification(method, params) {
    switch (method) {
      case 'textDocument/publishDiagnostics':
        this.publishDiagnostics(params);
        return;
      case 'window/showMessage':
        showServerMessage(params);
        return;
      case 'window/logMessage':
        this.output.appendLine(`[server] ${params.message || ''}`);
        return;
      case '$/progress':
      case 'telemetry/event':
        return;
      default:
        this.output.appendLine(`[server] ${method}`);
    }
  }

  publishDiagnostics(params) {
    if (!params || typeof params.uri !== 'string') {
      return;
    }
    const uri = vscode.Uri.parse(params.uri);
    const diagnostics = (params.diagnostics || []).map((diagnostic) => {
      const severity =
        [vscode.DiagnosticSeverity.Error, vscode.DiagnosticSeverity.Warning,
          vscode.DiagnosticSeverity.Information, vscode.DiagnosticSeverity.Hint][
          (diagnostic.severity || 1) - 1
        ] || vscode.DiagnosticSeverity.Error;
      const result = new vscode.Diagnostic(
        toRange(diagnostic.range),
        diagnostic.message || 'Morrow diagnostic',
        severity
      );
      result.source = diagnostic.source || DIAGNOSTIC_SOURCE;
      if (diagnostic.code !== undefined && diagnostic.code !== null) {
        result.code = typeof diagnostic.code === 'object' ? diagnostic.code.value : diagnostic.code;
      }
      if (Array.isArray(diagnostic.relatedInformation)) {
        result.relatedInformation = diagnostic.relatedInformation
          .filter((related) => related && related.location && related.location.uri)
          .map(
            (related) =>
              new vscode.DiagnosticRelatedInformation(
                new vscode.Location(
                  vscode.Uri.parse(related.location.uri),
                  toRange(related.location.range)
                ),
                related.message || ''
              )
          );
      }
      return result;
    });
    this.handlers.onDiagnostics(uri, diagnostics);
  }

  didOpen(document) {
    this.notify('textDocument/didOpen', {
      textDocument: {
        uri: document.uri.toString(),
        languageId: document.languageId,
        version: document.version,
        text: document.getText()
      }
    });
  }

  didChange(document) {
    this.notify('textDocument/didChange', {
      textDocument: { uri: document.uri.toString(), version: document.version },
      contentChanges: [{ text: document.getText() }]
    });
  }

  didClose(document) {
    this.notify('textDocument/didClose', {
      textDocument: { uri: document.uri.toString() }
    });
  }

  didSave(document) {
    this.notify('textDocument/didSave', {
      textDocument: { uri: document.uri.toString() },
      text: document.getText()
    });
  }

  failAll(error) {
    for (const [id, entry] of this.pending) {
      clearTimeout(entry.timer);
      entry.reject(error);
      this.pending.delete(id);
    }
  }

  dispose() {
    this.disposed = true;
    this.failAll(new Error('Morrow language server stopped.'));
    const proc = this.proc;
    this.proc = undefined;
    if (!proc) {
      return;
    }
    try {
      proc.stdin.write(encodeMessage({ jsonrpc: '2.0', id: this.nextId++, method: 'shutdown', params: null }));
      proc.stdin.write(encodeMessage({ jsonrpc: '2.0', method: 'exit', params: null }));
    } catch {
      // The server already went away.
    }
    const timer = setTimeout(() => {
      try {
        proc.kill();
      } catch {
        // Ignore.
      }
    }, 500);
    if (timer.unref) {
      timer.unref();
    }
  }
}

function showServerMessage(params) {
  const message = (params && params.message) || '';
  switch (params && params.type) {
    case 1:
      vscode.window.showErrorMessage(message);
      break;
    case 2:
      vscode.window.showWarningMessage(message);
      break;
    default:
      vscode.window.showInformationMessage(message);
  }
}

// ---------------------------------------------------------------------------
// Language feature providers
// ---------------------------------------------------------------------------

async function safeRequest(client, method, params, token) {
  try {
    return await client.request(method, params, token);
  } catch (error) {
    if (client.running) {
      client.output.appendLine(`${method}: ${error.message}`);
    }
    return undefined;
  }
}

function documentPosition(document, position) {
  return {
    textDocument: { uri: document.uri.toString() },
    position: { line: position.line, character: position.character }
  };
}

class MorrowCompletionProvider {
  constructor(client) {
    this.client = client;
  }

  async provideCompletionItems(document, position, token, context) {
    const result = await safeRequest(
      this.client,
      'textDocument/completion',
      {
        ...documentPosition(document, position),
        context: context
          ? {
              triggerKind: context.triggerKind + 1,
              triggerCharacter: context.triggerCharacter
            }
          : undefined
      },
      token
    );
    if (!result) {
      return undefined;
    }
    const rawItems = Array.isArray(result) ? result : result.items || [];
    const items = rawItems.map(toCompletionItem);
    return new vscode.CompletionList(items, Boolean(result.isIncomplete));
  }
}

function toCompletionItem(item) {
  const label = typeof item.label === 'string' ? item.label : item.label?.label || '';
  // LSP completion kinds start at 1 (Text); VS Code's enum starts at 0.
  const kind = typeof item.kind === 'number' ? clampKind(item.kind - 1, 0, 24) : 0;
  const completion = new vscode.CompletionItem(label, kind);
  if (item.detail) {
    completion.detail = item.detail;
  }
  if (item.documentation) {
    completion.documentation = toMarkdown(item.documentation);
  }
  if (item.sortText) {
    completion.sortText = item.sortText;
  }
  if (item.filterText) {
    completion.filterText = item.filterText;
  }
  if (item.preselect) {
    completion.preselect = true;
  }
  if (Array.isArray(item.commitCharacters)) {
    completion.commitCharacters = item.commitCharacters;
  }
  if (Array.isArray(item.tags) && item.tags.includes(1)) {
    completion.tags = [vscode.CompletionItemTag.Deprecated];
  }
  const edit = item.textEdit;
  const snippet = item.insertTextFormat === 2;
  if (edit && (edit.range || edit.replace)) {
    const range = toRange(edit.range || edit.replace);
    completion.range = range;
    completion.insertText = snippet ? new vscode.SnippetString(edit.newText) : edit.newText;
  } else if (item.insertText) {
    completion.insertText = snippet ? new vscode.SnippetString(item.insertText) : item.insertText;
  }
  return completion;
}

class MorrowHoverProvider {
  constructor(client) {
    this.client = client;
  }

  async provideHover(document, position, token) {
    const hover = await safeRequest(
      this.client,
      'textDocument/hover',
      documentPosition(document, position),
      token
    );
    if (!hover || !hover.contents) {
      return undefined;
    }
    const markdown = new vscode.MarkdownString();
    markdown.isTrusted = false;
    const contents = Array.isArray(hover.contents) ? hover.contents : [hover.contents];
    for (const part of contents) {
      if (typeof part === 'string') {
        markdown.appendMarkdown(part);
      } else if (part && part.kind === 'markdown') {
        markdown.appendMarkdown(part.value);
      } else if (part && part.language) {
        markdown.appendCodeblock(part.value, part.language);
      } else if (part && part.value) {
        markdown.appendMarkdown(part.value);
      }
      markdown.appendMarkdown('\n\n');
    }
    return new vscode.Hover(markdown, hover.range ? toRange(hover.range) : undefined);
  }
}

class MorrowSignatureHelpProvider {
  constructor(client) {
    this.client = client;
  }

  async provideSignatureHelp(document, position, token, context) {
    const result = await safeRequest(
      this.client,
      'textDocument/signatureHelp',
      {
        ...documentPosition(document, position),
        context: context
          ? { triggerKind: context.triggerKind, triggerCharacter: context.triggerCharacter }
          : undefined
      },
      token
    );
    if (!result || !Array.isArray(result.signatures) || result.signatures.length === 0) {
      return undefined;
    }
    const signatures = result.signatures.map((signature) => {
      const info = new vscode.SignatureInformation(
        signature.label,
        signature.documentation ? toMarkdown(signature.documentation) : undefined
      );
      info.parameters = (signature.parameters || []).map(
        (parameter) =>
          new vscode.ParameterInformation(
            parameter.label,
            parameter.documentation ? toMarkdown(parameter.documentation) : undefined
          )
      );
      if (signature.activeParameter !== undefined && signature.activeParameter !== null) {
        info.activeParameter = signature.activeParameter;
      }
      return info;
    });
    const help = new vscode.SignatureHelp();
    help.signatures = signatures;
    help.activeSignature =
      typeof result.activeSignature === 'number' ? result.activeSignature : 0;
    if (typeof result.activeParameter === 'number') {
      help.activeParameter = result.activeParameter;
    }
    return help;
  }
}

class MorrowDefinitionProvider {
  constructor(client) {
    this.client = client;
  }

  async provideDefinition(document, position, token) {
    const result = await safeRequest(
      this.client,
      'textDocument/definition',
      documentPosition(document, position),
      token
    );
    if (!result) {
      return undefined;
    }
    const locations = (Array.isArray(result) ? result : [result])
      .map((location) => {
        if (location && location.targetUri) {
          return new vscode.Location(
            vscode.Uri.parse(location.targetUri),
            toRange(location.targetSelectionRange || location.targetRange)
          );
        }
        if (location && location.uri) {
          return new vscode.Location(vscode.Uri.parse(location.uri), toRange(location.range));
        }
        return undefined;
      })
      .filter(Boolean);
    return locations.length ? locations : undefined;
  }
}

class MorrowDocumentSymbolProvider {
  constructor(client) {
    this.client = client;
  }

  async provideDocumentSymbols(document, token) {
    const result = await safeRequest(
      this.client,
      'textDocument/documentSymbol',
      { textDocument: { uri: document.uri.toString() } },
      token
    );
    if (!Array.isArray(result)) {
      return undefined;
    }
    return result.map(toSymbol).filter(Boolean);
  }
}

function toSymbol(symbol) {
  if (!symbol) {
    return undefined;
  }
  if (symbol.location) {
    return new vscode.SymbolInformation(
      symbol.name,
      clampKind((symbol.kind || 13) - 1, 0, 25),
      symbol.containerName || '',
      new vscode.Location(vscode.Uri.parse(symbol.location.uri), toRange(symbol.location.range))
    );
  }
  const converted = new vscode.DocumentSymbol(
    symbol.name,
    symbol.detail || '',
    clampKind((symbol.kind || 13) - 1, 0, 25),
    toRange(symbol.range),
    toRange(symbol.selectionRange || symbol.range)
  );
  converted.children = (symbol.children || []).map(toSymbol).filter(Boolean);
  return converted;
}

class MorrowInlayHintProvider {
  constructor(client) {
    this.client = client;
  }

  async provideInlayHints(document, range, token) {
    const result = await safeRequest(
      this.client,
      'textDocument/inlayHint',
      {
        textDocument: { uri: document.uri.toString() },
        range: toRange(range)
      },
      token
    );
    if (!Array.isArray(result)) {
      return undefined;
    }
    return result.map((hint) => {
      const label = Array.isArray(hint.label)
        ? hint.label.map((part) => part.value ?? '').join('')
        : hint.label;
      const kind =
        hint.kind === 2 ? vscode.InlayHintKind.Parameter : vscode.InlayHintKind.Type;
      const converted = new vscode.InlayHint(toPosition(hint.position), label, kind);
      converted.paddingLeft = Boolean(hint.paddingLeft);
      converted.paddingRight = Boolean(hint.paddingRight);
      if (hint.tooltip) {
        converted.tooltip = toMarkdown(hint.tooltip);
      }
      return converted;
    });
  }
}

class MorrowSemanticTokensProvider {
  constructor(client, legend) {
    this.client = client;
    this.legend = legend;
  }

  async provideDocumentSemanticTokens(document, token) {
    const result = await safeRequest(
      this.client,
      'textDocument/semanticTokens/full',
      { textDocument: { uri: document.uri.toString() } },
      token
    );
    if (!result || !Array.isArray(result.data)) {
      return undefined;
    }
    return new vscode.SemanticTokens(Uint32Array.from(result.data));
  }
}

// ---------------------------------------------------------------------------
// Conversions
// ---------------------------------------------------------------------------

function clampKind(kind, minimum, maximum) {
  return Math.max(minimum, Math.min(maximum, kind));
}

function toPosition(position) {
  return new vscode.Position(position?.line || 0, position?.character || 0);
}

function toRange(range) {
  if (!range) {
    return new vscode.Range(0, 0, 0, 0);
  }
  return new vscode.Range(toPosition(range.start), toPosition(range.end));
}

function toMarkdown(value) {
  if (!value) {
    return new vscode.MarkdownString('');
  }
  if (typeof value === 'string') {
    return new vscode.MarkdownString(value);
  }
  if (typeof value.value === 'string') {
    return new vscode.MarkdownString(value.value);
  }
  return new vscode.MarkdownString(String(value));
}

module.exports = { activate, deactivate };
