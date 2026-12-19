'use strict';
// Smoke test: activate() against a recording stub of the VS Code API.
const test = require('node:test');
const assert = require('node:assert/strict');
const Module = require('module');

function stub() {
  const calls = { commands: [], providers: [], tasks: 0 };
  const noop = () => ({ dispose() {}, show() {}, hide() {}, event() {}, onDidCreate() {}, onDidDelete() {}, appendLine() {} });
  const vscode = {
    StatusBarAlignment: { Left: 1 }, DiagnosticSeverity: { Error: 0 },
    TreeItemCollapsibleState: { None: 0, Collapsed: 1 }, TaskScope: { Workspace: 2 }, TaskGroup: { Test: 'test', Build: 'build' },
    CompletionItemKind: { Struct: 22, Value: 12, Property: 10, Module: 9, Text: 0, Function: 3 }, CompletionItem: class {}, MarkdownString: class {},
    EventEmitter: class { constructor() { this.event = () => {}; } fire() {} },
    ThemeIcon: class {}, TreeItem: class {}, CodeLens: class {}, Range: class {}, Diagnostic: class {}, Position: class {},
    TextEdit: { delete() {}, insert() {} }, ShellExecution: class {}, Task: class {},
    Uri: { parse: (s) => s, file: (s) => s },
    window: {
      createOutputChannel: noop, createStatusBarItem: () => ({ ...noop(), text: '' }), showWarningMessage: async () => undefined,
      registerTreeDataProvider: noop, onDidChangeActiveTextEditor: noop, activeTextEditor: undefined,
    },
    languages: { createDiagnosticCollection: () => ({ ...noop(), set() {}, delete() {} }), registerCodeLensProvider: (s) => (calls.providers.push(['lens', s]), noop()), registerDocumentFormattingEditProvider: (s) => (calls.providers.push(['fmt', s]), noop()), registerCompletionItemProvider: (s) => (calls.providers.push(['complete', s]), noop()) },
    commands: { registerCommand: (id) => (calls.commands.push(id), noop()), executeCommand: async () => undefined },
    tasks: { registerTaskProvider: () => (calls.tasks++, noop()) },
    workspace: {
      getConfiguration: () => ({ get: (k) => ({ path: 'tea-does-not-exist', hydroSemantics: 'auto', 'check.enabled': true, 'check.on': 'save', 'check.delay': 10, extraArgs: [] })[k] }),
      onDidOpenTextDocument: noop, onDidSaveTextDocument: noop, onDidChangeTextDocument: noop, onDidCloseTextDocument: noop, onDidChangeConfiguration: noop,
      createFileSystemWatcher: noop, workspaceFolders: [], textDocuments: [],
    },
    env: { openExternal: async () => true },
  };
  return { vscode, calls };
}

test('activate registers every command, provider and task provider', async () => {
  const { vscode, calls } = stub();
  const load = Module._load;
  Module._load = function (request, ...rest) {
    return request === 'vscode' ? vscode : load.call(this, request, ...rest);
  };
  try {
    const ext = require('../extension');
    await ext.activate({ subscriptions: [] });
    const pkg = require('../package.json');
    const declared = pkg.contributes.commands.map((c) => c.command).sort();
    assert.deepEqual([...new Set(calls.commands)].sort(), declared);
    assert.equal(calls.tasks, 1);
    assert.ok(calls.providers.some(([kind, sel]) => kind === 'fmt' && sel.language === 'hydro'));
  } finally {
    Module._load = load;
  }
});
