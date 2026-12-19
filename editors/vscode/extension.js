'use strict';
const vscode = require('vscode');
const path = require('path');
const fs = require('fs');
const cp = require('child_process');
const { findProjectRoot, loadProject, layerOf, LAYERS } = require('./src/project');
const { parseDiagnostics, diagnosticRange, codeHref } = require('./src/diagnostics');
const { teaArgs, commandLine, defaultOutput } = require('./src/commands');
const { entryToPath } = require('./src/hydroToml');
const { composableItems, tomlItems } = require('./src/completion');

const SELECTOR = [{ language: 'hydro' }, { language: 'python' }];
let output;
let diagnostics;
let status;
let teaVersion = null;
const timers = new Map();
const projects = new Map(); // root -> {mtimeMs, project}

function cfg() {
  return vscode.workspace.getConfiguration('tea');
}

function teaPath() {
  return cfg().get('path') || 'tea';
}

/** Project of a file: the nearest hydro.toml, cached by mtime. */
function projectFor(file) {
  const root = findProjectRoot(file);
  if (!root) return null;
  const toml = path.join(root, 'hydro.toml');
  let mtimeMs = 0;
  try {
    mtimeMs = fs.statSync(toml).mtimeMs;
  } catch (_error) {
    return null;
  }
  const cached = projects.get(root);
  if (cached && cached.mtimeMs === mtimeMs) return cached.project;
  const project = loadProject(root);
  projects.set(root, { mtimeMs, project });
  return project;
}

function semanticsEnabled(project) {
  const mode = cfg().get('hydroSemantics');
  if (mode === 'on') return true;
  if (mode === 'off') return false;
  return Boolean(project && project.hydroSemantics);
}

function effectiveProject(file) {
  const project = projectFor(file);
  if (!project) return cfg().get('hydroSemantics') === 'on' ? { hydroSemantics: true } : null;
  return { ...project, hydroSemantics: semanticsEnabled(project) };
}

function runTea(args, cwd) {
  return new Promise((resolve) => {
    cp.execFile(teaPath(), args, { cwd, maxBuffer: 16 * 1024 * 1024, timeout: 60000 }, (error, stdout, stderr) => {
      resolve({ error, stdout, stderr });
    });
  });
}

async function detectTea() {
  const result = await runTea(['--version'], undefined);
  if (result.error) {
    teaVersion = null;
    return false;
  }
  teaVersion = result.stdout.trim().split(/\s+/).pop();
  return true;
}

// ---------------------------------------------------------------- status bar

function updateStatus() {
  const editor = vscode.window.activeTextEditor;
  const file = editor && editor.document.uri.scheme === 'file' ? editor.document.uri.fsPath : null;
  const project = file ? effectiveProject(file) : null;
  if (!teaVersion) {
    status.text = '$(warning) tea not found';
    status.tooltip = 'Install tea (https://github.com/haasele/tea) or set "tea.path".';
    status.command = 'tea.installHelp';
  } else if (project && project.hydroSemantics) {
    const layer = file && project.root ? layerOf(project.root, file) : null;
    status.text = `$(beaker) Hydro${layer ? ' · ' + layer : ''}`;
    status.tooltip = `tea ${teaVersion} · Hydro Semantics${project.name ? ' · ' + project.name : ''}\nClick for tea commands`;
    status.command = 'tea.menu';
  } else {
    status.text = `$(coffee) tea ${teaVersion}`;
    status.tooltip = 'tea toolchain · click for commands';
    status.command = 'tea.menu';
  }
  const relevant = editor && (editor.document.languageId === 'hydro' || editor.document.languageId === 'python');
  if (relevant || (project && project.hydroSemantics)) status.show();
  else status.hide();
}

// --------------------------------------------------------------- diagnostics

async function checkDocument(document) {
  if (!cfg().get('check.enabled')) return;
  if (document.uri.scheme !== 'file') return;
  if (document.languageId !== 'hydro' && document.languageId !== 'python') return;
  if (!teaVersion) return;
  const file = document.uri.fsPath;
  const project = effectiveProject(file);
  const cwd = project && project.root ? project.root : path.dirname(file);
  const args = ['check', '--json', '--no-color'];
  if (project && project.hydroSemantics) args.push('--use-hydro-semantics');
  args.push(file);
  const result = await runTea(args, cwd);
  const list = parseDiagnostics(result.stderr || '');
  const items = [];
  for (const d of list) {
    const target = d.file ? path.resolve(cwd, d.file) : file;
    if (path.resolve(target) !== path.resolve(file)) continue;
    const r = diagnosticRange(d, (n) => (n < document.lineCount ? document.lineAt(n).text : ''));
    const range = new vscode.Range(r.line, r.start, r.line, r.end);
    const item = new vscode.Diagnostic(range, d.help ? `${d.message}\nhelp: ${d.help}` : d.message, vscode.DiagnosticSeverity.Error);
    item.source = 'tea';
    if (d.code) item.code = { value: d.code, target: vscode.Uri.parse(codeHref(d.code)) };
    items.push(item);
  }
  diagnostics.set(document.uri, items);
}

function scheduleCheck(document, delay) {
  const key = document.uri.toString();
  clearTimeout(timers.get(key));
  timers.set(key, setTimeout(() => {
    timers.delete(key);
    checkDocument(document);
  }, delay));
}

// ------------------------------------------------------------------ terminals

let terminal;
function sendToTerminal(args, cwd, name) {
  if (!terminal || terminal.exitStatus !== undefined) {
    terminal = vscode.window.createTerminal({ name: name || 'tea', cwd });
  }
  terminal.show(true);
  terminal.sendText(commandLine(teaPath(), args), true);
}

function activeFile() {
  const editor = vscode.window.activeTextEditor;
  if (!editor || editor.document.uri.scheme !== 'file') return null;
  return editor.document.uri.fsPath;
}

async function saveActive() {
  const editor = vscode.window.activeTextEditor;
  if (editor && editor.document.isDirty) await editor.document.save();
}

function extraArgs() {
  const raw = cfg().get('extraArgs');
  return Array.isArray(raw) ? raw : [];
}

function runVerb(verb, extra = []) {
  return async (uri) => {
    const file = uri && uri.fsPath ? uri.fsPath : activeFile();
    if (!file) {
      vscode.window.showWarningMessage(`tea ${verb}: open a file first.`);
      return;
    }
    await saveActive();
    const project = effectiveProject(file);
    const cwd = project && project.root ? project.root : path.dirname(file);
    const args = teaArgs(verb, project, { file, extra: [...extra, ...extraArgs()] });
    sendToTerminal(args, cwd, `tea ${verb}`);
  };
}

function projectCommand(verb, extra = []) {
  return () => {
    const file = activeFile();
    const folder = vscode.workspace.workspaceFolders && vscode.workspace.workspaceFolders[0];
    const root = (file && findProjectRoot(file)) || (folder && folder.uri.fsPath);
    if (!root) {
      vscode.window.showWarningMessage(`tea ${verb}: open a folder first.`);
      return;
    }
    sendToTerminal([verb, ...extra], root, `tea ${verb}`);
  };
}

async function pickTarget() {
  const file = activeFile();
  const folder = vscode.workspace.workspaceFolders && vscode.workspace.workspaceFolders[0];
  const root = (file && findProjectRoot(file)) || (folder && findProjectRoot(folder.uri.fsPath));
  const project = root && loadProject(root);
  if (!project) {
    vscode.window.showInformationMessage('No hydro.toml found.');
    return;
  }
  const items = project.targets.map((t) => ({
    label: t.name,
    description: `${t.mode} · ${t.entry}`,
    detail: t.args.length ? t.args.join(' ') : undefined,
    target: t,
  }));
  if (!items.length) items.push({ label: '(app entry)', description: project.entry, target: null });
  const choice = await vscode.window.showQuickPick(items, { placeHolder: 'Run a hydro.toml target' });
  if (!choice) return;
  const verb = choice.target && choice.target.mode === 'brew' ? 'brew' : 'infuse';
  const args = [verb];
  if (project.hydroSemantics) args.push('--use-hydro-semantics');
  if (choice.target) args.push(choice.target.name);
  sendToTerminal(args, project.root, `tea ${choice.label}`);
}

async function showMenu() {
  const items = [
    ['Run file (infuse)', 'tea.infuse'],
    ['Run hydro.toml target…', 'tea.runTarget'],
    ['Build native executable (brew)', 'tea.brew'],
    ['Profile (steep)', 'tea.steep'],
    ['Check file', 'tea.check'],
    ['Run tests', 'tea.test'],
    ['Run pytest-style tests', 'tea.pytest'],
    ['Format project', 'tea.fmt'],
    ['Lint project', 'tea.lint'],
    ['Open REPL', 'tea.repl'],
    ['Sync dependencies', 'tea.sync'],
    ['Doctor', 'tea.doctor'],
    ['Show dependency graph', 'tea.showGraph'],
    ['New Hydro Semantics project…', 'tea.initProject'],
  ].map(([label, command]) => ({ label, command }));
  const choice = await vscode.window.showQuickPick(items, { placeHolder: 'tea' });
  if (choice) vscode.commands.executeCommand(choice.command);
}

async function showGraph() {
  const file = activeFile();
  const folder = vscode.workspace.workspaceFolders && vscode.workspace.workspaceFolders[0];
  const root = (file && findProjectRoot(file)) || (folder && findProjectRoot(folder.uri.fsPath));
  if (!root) {
    vscode.window.showInformationMessage('No hydro.toml found.');
    return;
  }
  const graph = path.join(root, '.hydro', 'graphs', 'dependencies.mmd');
  if (!fs.existsSync(graph)) {
    const project = loadProject(root);
    const args = ['check'];
    if (project && project.hydroSemantics) args.push('--use-hydro-semantics');
    const entry = project && entryToPath(project.entry).map((p) => path.join(root, p)).find((p) => fs.existsSync(p));
    if (entry) args.push(entry);
    await runTea(args, root);
  }
  if (fs.existsSync(graph)) {
    const doc = await vscode.workspace.openTextDocument(graph);
    vscode.window.showTextDocument(doc, { preview: true });
  } else {
    vscode.window.showInformationMessage('The dependency graph is written by tea check in Hydro Semantics projects.');
  }
}

async function initProject() {
  const folders = await vscode.window.showOpenDialog({ canSelectFolders: true, canSelectFiles: false, openLabel: 'Create project here' });
  if (!folders || !folders.length) return;
  const name = await vscode.window.showInputBox({ prompt: 'Project name', value: 'app' });
  if (!name) return;
  const parent = folders[0].fsPath;
  const result = await runTea(['init', '--use-hydro-semantics', name], parent);
  if (result.error) {
    vscode.window.showErrorMessage(`tea init failed: ${result.stderr || result.error.message}`);
    return;
  }
  vscode.commands.executeCommand('vscode.openFolder', vscode.Uri.file(path.join(parent, name)));
}

// ------------------------------------------------------------ language features

class TeaCodeLens {
  provideCodeLenses(document) {
    const lenses = [];
    const file = document.uri.fsPath;
    const project = effectiveProject(file);
    for (let i = 0; i < document.lineCount; i += 1) {
      const text = document.lineAt(i).text;
      if (/^if\s+__name__\s*==\s*['"]__main__['"]\s*:/.test(text)) {
        const range = new vscode.Range(i, 0, i, 0);
        lenses.push(new vscode.CodeLens(range, { title: '$(play) Run with tea', command: 'tea.infuse', arguments: [document.uri] }));
        lenses.push(new vscode.CodeLens(range, { title: 'Build native', command: 'tea.brew', arguments: [document.uri] }));
      } else if (project && project.hydroSemantics && /^run\s+[A-Za-z_]\w*\s*\(.*\)\s*:\s*(#.*)?$/.test(text)) {
        const range = new vscode.Range(i, 0, i, 0);
        lenses.push(new vscode.CodeLens(range, { title: '$(play) Run application', command: 'tea.runTarget' }));
      }
    }
    return lenses;
  }
}

/** Formatting mirrors `tea fmt`: strip trailing whitespace, one final newline. */
class TeaFormatter {
  provideDocumentFormattingEdits(document) {
    const edits = [];
    for (let i = 0; i < document.lineCount; i += 1) {
      const line = document.lineAt(i);
      const trimmed = line.text.replace(/[ \t]+$/, '');
      if (trimmed.length !== line.text.length) {
        edits.push(vscode.TextEdit.delete(new vscode.Range(i, trimmed.length, i, line.text.length)));
      }
    }
    const lastIndex = document.lineCount - 1;
    let end = lastIndex;
    while (end > 0 && document.lineAt(end).text.trim() === '') end -= 1;
    if (end < lastIndex) {
      edits.push(vscode.TextEdit.delete(new vscode.Range(end, document.lineAt(end).text.replace(/[ \t]+$/, '').length, lastIndex, document.lineAt(lastIndex).text.length)));
    }
    const lastText = document.lineAt(end).text;
    if (lastText.trim() !== '' && end === lastIndex) {
      edits.push(vscode.TextEdit.insert(new vscode.Position(lastIndex, lastText.length), '\n'));
    } else if (end < lastIndex) {
      edits.push(vscode.TextEdit.insert(new vscode.Position(end, document.lineAt(end).text.replace(/[ \t]+$/, '').length), '\n'));
    }
    return edits;
  }
}

class LayerTree {
  constructor() {
    this._emitter = new vscode.EventEmitter();
    this.onDidChangeTreeData = this._emitter.event;
  }
  refresh() {
    this._emitter.fire();
  }
  roots() {
    return (vscode.workspace.workspaceFolders || [])
      .map((folder) => folder.uri.fsPath)
      .filter((dir) => fs.existsSync(path.join(dir, 'hydro.toml')));
  }
  getTreeItem(node) {
    const item = new vscode.TreeItem(node.label, node.dir ? vscode.TreeItemCollapsibleState.Collapsed : vscode.TreeItemCollapsibleState.None);
    if (node.file) {
      item.resourceUri = vscode.Uri.file(node.file);
      item.command = { command: 'vscode.open', title: 'Open', arguments: [vscode.Uri.file(node.file)] };
      item.description = node.address;
    } else {
      item.iconPath = new vscode.ThemeIcon(node.root ? 'beaker' : 'folder');
      item.description = node.description;
    }
    return item;
  }
  getChildren(node) {
    if (!node) {
      const roots = this.roots();
      if (!roots.length) return [];
      if (roots.length === 1) return this.layerNodes(roots[0]);
      return roots.map((dir) => ({ label: path.basename(dir), dir, root: true }));
    }
    if (node.root) return this.layerNodes(node.dir);
    if (node.dir) return this.dirNodes(node);
    return [];
  }
  layerNodes(root) {
    const notes = {
      composables: 'functions',
      models: 'types',
      executors: 'application code',
      connectors: 'orchestration',
      api: 'interfaces',
    };
    return LAYERS.filter((layer) => fs.existsSync(path.join(root, layer))).map((layer) => ({
      label: layer,
      dir: path.join(root, layer),
      layer,
      base: root,
      description: notes[layer],
    }));
  }
  dirNodes(node) {
    let entries = [];
    try {
      entries = fs.readdirSync(node.dir, { withFileTypes: true });
    } catch (_error) {
      return [];
    }
    return entries
      .filter((e) => !e.name.startsWith('.') && e.name !== '__pycache__')
      .sort((a, b) => (a.isDirectory() === b.isDirectory() ? a.name.localeCompare(b.name) : a.isDirectory() ? -1 : 1))
      .map((e) => {
        const full = path.join(node.dir, e.name);
        if (e.isDirectory()) return { label: e.name, dir: full, layer: node.layer, base: node.base };
        if (!/\.(hy|py)$/.test(e.name)) return null;
        let address;
        if (node.layer === 'composables') {
          address = path.relative(path.join(node.base, 'composables'), full).replace(/\.(hy|py)$/, '').split(path.sep).join('.');
        }
        return { label: e.name, file: full, address };
      })
      .filter(Boolean);
  }
}

// ------------------------------------------------------------------- tasks

class TeaTasks {
  provideTasks() {
    const tasks = [];
    for (const folder of vscode.workspace.workspaceFolders || []) {
      const root = folder.uri.fsPath;
      const project = fs.existsSync(path.join(root, 'hydro.toml')) ? loadProject(root) : null;
      const base = project && project.hydroSemantics ? ['--use-hydro-semantics'] : [];
      const push = (command, extra, label) => tasks.push(this.make(folder, { type: 'tea', command, args: extra }, [command, ...extra], label));
      push('test', base, 'tea: test');
      push('lint', [], 'tea: lint');
      push('fmt', [], 'tea: fmt');
      if (project) {
        for (const t of project.targets) {
          push(t.mode === 'brew' ? 'brew' : 'infuse', [...base, t.name], `tea: ${t.mode === 'brew' ? 'brew' : 'infuse'} ${t.name}`);
        }
        if (!project.targets.length) push('infuse', base, 'tea: infuse (app entry)');
      }
    }
    return tasks;
  }
  resolveTask(task) {
    const def = task.definition;
    if (!def || def.type !== 'tea' || !def.command) return undefined;
    return this.make(task.scope || vscode.TaskScope.Workspace, def, [def.command, ...(def.args || [])], task.name);
  }
  make(scope, definition, args, label) {
    const exec = new vscode.ShellExecution(teaPath(), args);
    const task = new vscode.Task(definition, scope, label, 'tea', exec, '$tea');
    if (definition.command === 'test') task.group = vscode.TaskGroup.Test;
    if (definition.command === 'brew' || definition.command === 'build') task.group = vscode.TaskGroup.Build;
    return task;
  }
}

// -------------------------------------------------------------------- activate

async function activate(context) {
  output = vscode.window.createOutputChannel('tea');
  diagnostics = vscode.languages.createDiagnosticCollection('tea');
  status = vscode.window.createStatusBarItem(vscode.StatusBarAlignment.Left, 50);
  const tree = new LayerTree();
  context.subscriptions.push(output, diagnostics, status);

  const found = await detectTea();
  if (!found) {
    const pick = await vscode.window.showWarningMessage('tea was not found on PATH. Install it or set "tea.path".', 'Install help');
    if (pick) vscode.commands.executeCommand('tea.installHelp');
  } else {
    output.appendLine(`tea ${teaVersion}`);
  }

  const reg = (id, fn) => context.subscriptions.push(vscode.commands.registerCommand(id, fn));
  reg('tea.menu', showMenu);
  reg('tea.infuse', runVerb('infuse'));
  reg('tea.run', runVerb('run'));
  reg('tea.brew', runVerb('brew'));
  reg('tea.build', runVerb('build'));
  reg('tea.steep', runVerb('steep'));
  reg('tea.check', async (uri) => {
    const document = uri && uri.fsPath ? await vscode.workspace.openTextDocument(uri) : vscode.window.activeTextEditor && vscode.window.activeTextEditor.document;
    if (document) {
      await saveActive();
      await checkDocument(document);
      const count = (diagnostics.get(document.uri) || []).length;
      vscode.window.setStatusBarMessage(count ? `tea check: ${count} diagnostic(s)` : 'tea check: no diagnostics', 4000);
    }
  });
  reg('tea.test', projectCommand('test', []));
  reg('tea.pytest', projectCommand('pytest', []));
  reg('tea.fmt', projectCommand('fmt', []));
  reg('tea.lint', projectCommand('lint', ['.']));
  reg('tea.repl', projectCommand('repl', []));
  reg('tea.sync', projectCommand('sync', []));
  reg('tea.doctor', projectCommand('doctor', []));
  reg('tea.runTarget', pickTarget);
  reg('tea.showGraph', showGraph);
  reg('tea.initProject', initProject);
  reg('tea.installHelp', () => vscode.env.openExternal(vscode.Uri.parse('https://github.com/haasele/tea#install')));

  for (const selector of SELECTOR) {
    context.subscriptions.push(vscode.languages.registerCodeLensProvider(selector, new TeaCodeLens()));
  }
  context.subscriptions.push(vscode.languages.registerDocumentFormattingEditProvider({ language: 'hydro' }, new TeaFormatter()));
  context.subscriptions.push(vscode.window.registerTreeDataProvider('tea.layers', tree));
  const kinds = { struct: vscode.CompletionItemKind.Struct, value: vscode.CompletionItemKind.Value, property: vscode.CompletionItemKind.Property, module: vscode.CompletionItemKind.Module };
  context.subscriptions.push(vscode.languages.registerCompletionItemProvider([{ language: 'hydro' }, { language: 'python' }], {
    provideCompletionItems(document, position) {
      const root = findProjectRoot(document.uri.fsPath);
      if (!root) return undefined;
      const prefix = document.lineAt(position.line).text.slice(0, position.character);
      return composableItems(root, prefix).map((i) => {
        const item = new vscode.CompletionItem(i.label, vscode.CompletionItemKind.Function);
        item.detail = i.detail;
        item.documentation = new vscode.MarkdownString(i.documentation);
        item.sortText = i.sortText;
        return item;
      });
    },
  }, '.', ' '));
  context.subscriptions.push(vscode.languages.registerCompletionItemProvider([{ pattern: '**/hydro.toml' }], {
    provideCompletionItems(document, position) {
      return tomlItems(document.getText(), position.line, position.character).map((i) => {
        const item = new vscode.CompletionItem(i.label, kinds[i.kind] || vscode.CompletionItemKind.Text);
        item.detail = i.detail;
        item.insertText = i.insertText;
        return item;
      });
    },
  }, '[', '=', ' '));
  context.subscriptions.push(vscode.tasks.registerTaskProvider('tea', new TeaTasks()));

  context.subscriptions.push(
    vscode.workspace.onDidOpenTextDocument((d) => scheduleCheck(d, 0)),
    vscode.workspace.onDidSaveTextDocument((d) => {
      if (/hydro\.toml$/.test(d.fileName)) {
        projects.clear();
        tree.refresh();
        updateStatus();
        for (const doc of vscode.workspace.textDocuments) scheduleCheck(doc, 0);
      } else if (cfg().get('check.on') !== 'type') scheduleCheck(d, 0);
    }),
    vscode.workspace.onDidChangeTextDocument((e) => {
      if (cfg().get('check.on') === 'type') scheduleCheck(e.document, cfg().get('check.delay'));
    }),
    vscode.workspace.onDidCloseTextDocument((d) => diagnostics.delete(d.uri)),
    vscode.window.onDidChangeActiveTextEditor(updateStatus),
    vscode.workspace.onDidChangeConfiguration((e) => {
      if (e.affectsConfiguration('tea')) {
        detectTea().then(updateStatus);
        for (const doc of vscode.workspace.textDocuments) scheduleCheck(doc, 0);
      }
    }),
  );
  const watcher = vscode.workspace.createFileSystemWatcher('**/{composables,models,executors,connectors,api}/**');
  watcher.onDidCreate(() => tree.refresh());
  watcher.onDidDelete(() => tree.refresh());
  context.subscriptions.push(watcher);

  vscode.commands.executeCommand('setContext', 'tea.hydroProject', (vscode.workspace.workspaceFolders || []).some((f) => fs.existsSync(path.join(f.uri.fsPath, 'hydro.toml'))));
  updateStatus();
  for (const doc of vscode.workspace.textDocuments) scheduleCheck(doc, 0);
}

function deactivate() {
  for (const timer of timers.values()) clearTimeout(timer);
}

module.exports = { activate, deactivate, _internal: { defaultOutput } };
