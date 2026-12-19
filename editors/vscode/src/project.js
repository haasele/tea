'use strict';
const fs = require('fs');
const path = require('path');
const { parseHydroToml, summarize } = require('./hydroToml');

/**
 * Walk up from `start` (file or directory) to the directory holding hydro.toml.
 * @param {string} start
 * @param {(p:string)=>boolean} [exists]
 * @returns {string|null}
 */
function findProjectRoot(start, exists = fs.existsSync) {
  let dir = start;
  try {
    if (fs.statSync(dir).isFile()) dir = path.dirname(dir);
  } catch (_error) {
    dir = path.dirname(dir);
  }
  for (;;) {
    if (exists(path.join(dir, 'hydro.toml'))) return dir;
    const parent = path.dirname(dir);
    if (parent === dir) return null;
    dir = parent;
  }
}

/** Read and summarise the hydro.toml of `root`. */
function loadProject(root) {
  const file = path.join(root, 'hydro.toml');
  let text;
  try {
    text = fs.readFileSync(file, 'utf8');
  } catch (_error) {
    return null;
  }
  const { doc, errors } = parseHydroToml(text);
  return { root, file, errors, ...summarize(doc) };
}

const LAYERS = ['composables', 'models', 'executors', 'connectors', 'api'];

/**
 * Which Hydro layer a file belongs to ("composables", ...), or null.
 * @param {string} root
 * @param {string} file
 */
function layerOf(root, file) {
  const relative = path.relative(root, file).split(path.sep);
  return LAYERS.includes(relative[0]) ? relative[0] : null;
}

/** Hydro source files: `.hy` replaces `.py` inside Hydro semantics projects. */
function isHydroSource(file) {
  return /\.hy$/.test(file);
}

module.exports = { findProjectRoot, loadProject, layerOf, isHydroSource, LAYERS };
