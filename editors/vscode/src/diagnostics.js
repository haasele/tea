'use strict';
// `tea check --json` prints one JSON array on stderr (docs/DIAGNOSTICS.md):
// [{"file","line","col","end_col","code","message","help"}], 1-based lines,
// 1-based byte columns, `end_col` exclusive.

/** @param {string} stderr */
function parseDiagnostics(stderr) {
  const start = stderr.indexOf('[');
  const end = stderr.lastIndexOf(']');
  if (start < 0 || end < start) return [];
  let parsed;
  try {
    parsed = JSON.parse(stderr.slice(start, end + 1));
  } catch (_error) {
    return [];
  }
  if (!Array.isArray(parsed)) return [];
  return parsed.filter((d) => d && typeof d.line === 'number' && typeof d.col === 'number');
}

/**
 * Convert a 1-based byte column to a 0-based UTF-16 index for `lineText`.
 * @param {string} lineText
 * @param {number} byteCol
 */
function byteColToIndex(lineText, byteCol) {
  const target = Math.max(0, byteCol - 1);
  let bytes = 0;
  let index = 0;
  for (const ch of lineText) {
    if (bytes >= target) break;
    const cp = ch.codePointAt(0);
    bytes += cp < 0x80 ? 1 : cp < 0x800 ? 2 : cp < 0x10000 ? 3 : 4;
    index += ch.length;
  }
  return index;
}

/**
 * Range of a diagnostic as 0-based {line, start, end} UTF-16 columns.
 * @param {{line:number,col:number,end_col?:number}} diag
 * @param {(line:number)=>string} lineAt 0-based line accessor
 */
function diagnosticRange(diag, lineAt) {
  const line = Math.max(0, diag.line - 1);
  const text = lineAt(line) || '';
  const start = byteColToIndex(text, diag.col);
  let end = typeof diag.end_col === 'number' && diag.end_col > diag.col
    ? byteColToIndex(text, diag.end_col)
    : start;
  if (end <= start) end = Math.min(text.length, start + 1);
  return { line, start, end };
}

const DOCS = 'https://github.com/haasele/hydro/blob/main/docs/';

/** Documentation link for a diagnostic code. */
function codeHref(code) {
  if (/^HYD04\d\d$/.test(code) || /^HYD05\d\d$/.test(code)) return `${DOCS}HYDRO_SEMANTICS.md#diagnostics-hyd04xx`;
  return `${DOCS}DIAGNOSTICS.md`;
}

module.exports = { parseDiagnostics, byteColToIndex, diagnosticRange, codeHref };
