'use strict';
const path = require('path');

/**
 * Build the argv for a tea subcommand.
 * @param {string} verb tea subcommand (infuse, run, brew, ...)
 * @param {{hydroSemantics:boolean}|null} project
 * @param {{file?:string,target?:string,extra?:string[],mode?:string}} options
 */
function teaArgs(verb, project, options = {}) {
  const args = [verb];
  const semantic = project && project.hydroSemantics;
  const takesFlag = ['infuse', 'run', 'brew', 'build', 'steep', 'check', 'test', 'pytest', 'repl'];
  if (semantic && takesFlag.includes(verb) && verb !== 'repl') args.push('--use-hydro-semantics');
  if (options.extra) args.push(...options.extra);
  if (options.target) args.push(options.target);
  else if (options.file) args.push(options.file);
  return args;
}

/** Shell-quote one argument for a terminal command line. */
function quote(arg) {
  if (/^[A-Za-z0-9_@%+=:,./-]+$/.test(arg)) return arg;
  return `'${arg.replace(/'/g, `'\\''`)}'`;
}

function commandLine(tea, args) {
  return [quote(tea), ...args.map(quote)].join(' ');
}

/** Output path for `tea brew` of a file, next to `dist/`. */
function defaultOutput(root, file) {
  return path.join(root, 'dist', path.basename(file).replace(/\.(py|hy)$/, ''));
}

module.exports = { teaArgs, quote, commandLine, defaultOutput };
