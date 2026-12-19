'use strict';
// Minimal reader for the `hydro.toml` subset documented in
// hydro/docs/HYDRO_SEMANTICS.md: [sections], `key = value` with strings,
// booleans, integers and one-line string arrays, `#` comments.

/** @param {string} text */
function parseHydroToml(text) {
  const doc = {};
  let table = doc;
  const errors = [];
  const lines = text.split(/\r?\n/);
  for (let index = 0; index < lines.length; index += 1) {
    const raw = stripComment(lines[index]).trim();
    if (!raw) continue;
    const header = /^\[\s*([A-Za-z0-9_-]+(?:\s*\.\s*[A-Za-z0-9_-]+)*)\s*\]$/.exec(raw);
    if (header) {
      table = doc;
      for (const part of header[1].split('.').map((p) => p.trim())) {
        if (typeof table[part] !== 'object' || table[part] === null) table[part] = {};
        table = table[part];
      }
      continue;
    }
    const pair = /^([A-Za-z0-9_-]+)\s*=\s*(.+)$/.exec(raw);
    if (!pair) {
      errors.push({ line: index, message: `unrecognised line: ${raw}` });
      continue;
    }
    const value = parseValue(pair[2].trim());
    if (value === undefined) {
      errors.push({ line: index, message: `unsupported value: ${pair[2].trim()}` });
      continue;
    }
    table[pair[1]] = value;
  }
  return { doc, errors };
}

function stripComment(line) {
  let quote = null;
  for (let i = 0; i < line.length; i += 1) {
    const ch = line[i];
    if (quote) {
      if (ch === '\\' && quote === '"') i += 1;
      else if (ch === quote) quote = null;
    } else if (ch === '"' || ch === "'") quote = ch;
    else if (ch === '#') return line.slice(0, i);
  }
  return line;
}

function parseValue(text) {
  if (text === 'true') return true;
  if (text === 'false') return false;
  if (/^-?\d+$/.test(text)) return Number(text);
  const str = /^"((?:[^"\\]|\\.)*)"$/.exec(text);
  if (str) return str[1].replace(/\\(["\\])/g, '$1');
  const lit = /^'([^']*)'$/.exec(text);
  if (lit) return lit[1];
  if (text.startsWith('[') && text.endsWith(']')) {
    const inner = text.slice(1, -1).trim();
    if (!inner) return [];
    const items = [];
    const re = /\s*("(?:[^"\\]|\\.)*"|'[^']*')\s*(?:,|$)/y;
    let pos = 0;
    while (pos < inner.length) {
      re.lastIndex = pos;
      const m = re.exec(inner);
      if (!m) return undefined;
      items.push(parseValue(m[1]));
      pos = re.lastIndex;
    }
    return items;
  }
  return undefined;
}

/**
 * Summary of a parsed `hydro.toml`.
 * @param {object} doc
 */
function summarize(doc) {
  const project = doc.project || {};
  const semantics = project.semantics !== undefined ? project.semantics : doc.semantics;
  const app = doc.app || {};
  const types = doc.types || {};
  const targets = [];
  for (const [name, table] of Object.entries(doc.targets || {})) {
    if (typeof table !== 'object' || table === null) continue;
    targets.push({
      name,
      entry: table.entry || app.entry || 'executors.main',
      mode: table.mode || 'infuse',
      output: table.output,
      args: Array.isArray(table.args) ? table.args : [],
    });
  }
  return {
    name: project.name || '',
    hydroSemantics: semantics === 'hydro',
    typesMode: types.mode || 'strict',
    entry: app.entry || 'executors.main',
    targets,
  };
}

/** Dotted module (`executors.main`) or project-relative path to a source path. */
function entryToPath(entry, extensions = ['.hy', '.py']) {
  if (/[\\/]/.test(entry) || /\.(py|hy)$/.test(entry)) return [entry];
  const base = entry.split('.').join('/');
  return extensions.map((ext) => base + ext);
}

module.exports = { parseHydroToml, summarize, entryToPath };
