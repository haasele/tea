'use strict';
// Completion data: global composable addresses and hydro.toml options.
// Mirrors `tea lsp` (src/cli/commands/lsp_complete.rs) so every editor offers the same items.
const fs = require('fs');
const path = require('path');

function walk(dir, files) {
  let entries;
  try { entries = fs.readdirSync(dir, { withFileTypes: true }); } catch { return; }
  for (const e of entries) {
    if (e.name.startsWith('.') || e.name === '__pycache__') continue;
    const p = path.join(dir, e.name);
    if (e.isDirectory()) walk(p, files);
    else if (/\.(hy|py)$/.test(e.name)) files.push(p);
  }
}

/** [name, "(params)"] of every column-0 def / async def. */
function topLevelDefs(text) {
  const defs = [];
  for (const line of text.split(/\r?\n/)) {
    const m = /^(?:async def|def) ([A-Za-z0-9_]+)\s*(\(.*?\)|\(.*)/.exec(line);
    if (m) defs.push([m[1], m[2].replace(/:\s*$/, '')]);
  }
  return defs;
}

function scanComposables(root) {
  const base = path.join(root, 'composables');
  const files = [];
  walk(base, files);
  files.sort();
  const out = [];
  for (const file of files) {
    const rel = path.relative(base, file).split(path.sep);
    const last = rel.pop().replace(/\.(hy|py)$/, '');
    if (last !== '__init__') rel.push(last);
    const namespace = rel.join('.');
    let text;
    try { text = fs.readFileSync(file, 'utf8'); } catch { continue; }
    for (const [name, signature] of topLevelDefs(text)) {
      if (name.startsWith('_')) continue;
      out.push({
        address: namespace ? `${namespace}.${name}` : name,
        short: rel[rel.length - 1] === name ? namespace : null,
        signature,
        file: 'composables/' + path.relative(base, file).split(path.sep).join('/'),
      });
    }
  }
  return out;
}

/** Composable completion entries for the text left of the cursor. */
function composableItems(root, linePrefix) {
  const afterRun = /(^|[^A-Za-z0-9_])run\s+[A-Za-z0-9_.]*$/.test(linePrefix);
  const items = [];
  for (const c of scanComposables(root)) {
    for (const label of [c.address, c.short].filter(Boolean)) {
      items.push({ label, detail: c.address + c.signature, documentation: `composable in \`${c.file}\``, sortText: (afterRun ? '0' : '5') + label });
    }
  }
  return items;
}

const SECTIONS = [
  ['project', 'Project name and the `semantics = "hydro"` switch'],
  ['types', 'Type mode (strict, implied, none)'],
  ['app', 'Application entry module'],
  ['conventions', 'Naming conventions'],
  ['build', 'Build options such as dead-code pruning'],
  ['targets.dev', 'Named way to run or build the project'],
];
const KEYS = {
  project: [['name', '"demo"'], ['semantics', '"hydro"']],
  types: [['mode', '"strict"']],
  app: [['entry', '"executors.main"']],
  build: [['prune', 'true']],
  target: [['entry', '"executors.main"'], ['mode', '"infuse"'], ['output', '"dist/app"'], ['args', '[]']],
};
function valuesOf(section, key) {
  if (section === 'project' && key === 'semantics') return ['"hydro"'];
  if (section === 'types' && key === 'mode') return ['"strict"', '"implied"', '"none"'];
  if (section === 'build' && key === 'prune') return ['true', 'false'];
  if (section.startsWith('targets.') && key === 'mode') return ['"infuse"', '"brew"'];
  return [];
}

/** hydro.toml completion at (line, character); returns {label, kind, detail?, insertText?}. */
function tomlItems(text, line, character) {
  const lines = text.split(/\r?\n/);
  let section = '';
  for (let i = 0; i < line && i < lines.length; i++) {
    const m = /^\s*\[\s*([^\]]+?)\s*\]\s*$/.exec(lines[i]);
    if (m) section = m[1];
  }
  const prefix = (lines[line] || '').slice(0, character).trimStart();
  if (prefix.startsWith('[')) {
    return SECTIONS.map(([name, doc]) => ({ label: name, kind: 'struct', detail: doc, insertText: name }));
  }
  const eq = prefix.indexOf('=');
  if (eq >= 0) return valuesOf(section, prefix.slice(0, eq).trim()).map((v) => ({ label: v, kind: 'value', insertText: v }));
  const group = section.startsWith('targets.') ? 'target' : section;
  const items = (KEYS[group] || []).map(([k, ex]) => ({ label: k, kind: 'property', detail: `${k} = ${ex}`, insertText: `${k} = ${ex}` }));
  if (prefix === '') for (const [name, doc] of SECTIONS) items.push({ label: `[${name}]`, kind: 'module', detail: doc, insertText: `[${name}]` });
  return items;
}

module.exports = { topLevelDefs, scanComposables, composableItems, tomlItems };
