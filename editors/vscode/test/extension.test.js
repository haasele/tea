'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('fs');
const os = require('os');
const path = require('path');
const { parseHydroToml, summarize, entryToPath } = require('../src/hydroToml');
const { parseDiagnostics, byteColToIndex, diagnosticRange, codeHref } = require('../src/diagnostics');
const { findProjectRoot, loadProject, layerOf } = require('../src/project');
const { teaArgs, quote, commandLine } = require('../src/commands');

const TOML = `
[project]
name = "demo"
semantics = "hydro"   # activates the mode

[types]
mode = "implied"

[app]
entry = "executors.main"

[targets.dev]
mode = "infuse"
args = ["--verbose", "a b"]

[targets.release]
entry = "executors.cli"
mode = "brew"
output = "dist/app"
`;

test('hydro.toml: semantics, types, entry and targets', () => {
  const { doc, errors } = parseHydroToml(TOML);
  assert.deepEqual(errors, []);
  const s = summarize(doc);
  assert.equal(s.hydroSemantics, true);
  assert.equal(s.typesMode, 'implied');
  assert.equal(s.entry, 'executors.main');
  assert.deepEqual(s.targets.map((t) => t.name), ['dev', 'release']);
  assert.deepEqual(s.targets[0].args, ['--verbose', 'a b']);
  assert.equal(s.targets[1].entry, 'executors.cli');
  assert.equal(s.targets[1].output, 'dist/app');
});

test('hydro.toml without the key does not activate semantics', () => {
  const s = summarize(parseHydroToml('[project]\nname = "x"\n').doc);
  assert.equal(s.hydroSemantics, false);
  assert.equal(summarize(parseHydroToml('semantics = "hydro"\n').doc).hydroSemantics, true);
});

test('hydro.toml reports malformed lines', () => {
  const { errors } = parseHydroToml('[project]\nthis is not toml\n');
  assert.equal(errors.length, 1);
  assert.equal(errors[0].line, 1);
});

test('entry module resolves to .hy then .py paths', () => {
  assert.deepEqual(entryToPath('executors.main'), ['executors/main.hy', 'executors/main.py']);
  assert.deepEqual(entryToPath('executors/main.hy'), ['executors/main.hy']);
});

test('diagnostics JSON on stderr', () => {
  const stderr = 'noise\n[{"file":"a.hy","line":2,"col":7,"end_col":12,"code":"HYD0403","message":"m","help":null}]\n';
  const list = parseDiagnostics(stderr);
  assert.equal(list.length, 1);
  assert.equal(list[0].code, 'HYD0403');
  assert.deepEqual(parseDiagnostics('no json'), []);
  assert.deepEqual(parseDiagnostics('[broken'), []);
});

test('byte columns map to UTF-16 indices', () => {
  assert.equal(byteColToIndex('abc', 3), 2);
  assert.equal(byteColToIndex('é=1', 4), 2); // é is two bytes
  assert.equal(byteColToIndex('😀x', 5), 2); // astral char: 4 bytes, 2 UTF-16 units
  const r = diagnosticRange({ line: 1, col: 3, end_col: 6 }, () => 'abcdef');
  assert.deepEqual(r, { line: 0, start: 2, end: 5 });
  const point = diagnosticRange({ line: 1, col: 1 }, () => 'abc');
  assert.equal(point.end, 1);
});

test('diagnostic codes link to the right document', () => {
  assert.match(codeHref('HYD0403'), /HYDRO_SEMANTICS\.md/);
  assert.match(codeHref('HYD0202'), /DIAGNOSTICS\.md/);
});

test('project root discovery and layers', () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'tea-vscode-'));
  fs.mkdirSync(path.join(root, 'composables', 'net'), { recursive: true });
  fs.writeFileSync(path.join(root, 'hydro.toml'), TOML);
  fs.writeFileSync(path.join(root, 'composables', 'net', 'tcp.hy'), 'def connect(): pass\n');
  const file = path.join(root, 'composables', 'net', 'tcp.hy');
  assert.equal(findProjectRoot(file), root);
  assert.equal(layerOf(root, file), 'composables');
  assert.equal(layerOf(root, path.join(root, 'scripts', 'x.py')), null);
  const project = loadProject(root);
  assert.equal(project.hydroSemantics, true);
  assert.equal(project.targets.length, 2);
  fs.rmSync(root, { recursive: true, force: true });
});

test('tea argv: semantics flag only where tea accepts it', () => {
  const hydro = { hydroSemantics: true };
  assert.deepEqual(teaArgs('infuse', hydro, { file: 'a.hy' }), ['infuse', '--use-hydro-semantics', 'a.hy']);
  assert.deepEqual(teaArgs('infuse', null, { file: 'a.py' }), ['infuse', 'a.py']);
  assert.deepEqual(teaArgs('brew', hydro, { target: 'release' }), ['brew', '--use-hydro-semantics', 'release']);
  assert.deepEqual(teaArgs('repl', hydro, {}), ['repl']);
  assert.deepEqual(teaArgs('fmt', hydro, {}), ['fmt']);
});

test('command line quoting', () => {
  assert.equal(quote('plain-1.hy'), 'plain-1.hy');
  assert.equal(quote('has space'), "'has space'");
  assert.equal(quote("it's"), "'it'\\''s'");
  assert.equal(commandLine('tea', ['infuse', 'my file.hy']), "tea infuse 'my file.hy'");
});
