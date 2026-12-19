# Tea & Hydro for Zed

Language support for **Hydro Semantics** projects and diagnostics from the
[tea](https://github.com/haasele/tea) toolchain.

- **`.hy` files.** In Hydro Semantics projects (`hydro.toml` with `semantics = "hydro"`) source
  files use `.hy` instead of `.py`. The *Hydro* language highlights them (Python grammar plus
  the contextual `run` keyword), with outline, brackets, indentation and snippets
  (`runc`, `rundef`, `composable`, `model`, `entry`).
- **Diagnostics.** The `tea` language server (`tea lsp`) publishes the diagnostics of
  `tea check --json` on open and save, for `.hy` and `.py` files. In a Hydro Semantics project
  that includes the `HYD04xx` layer, composable and dependency rules; the project is detected
  from the nearest `hydro.toml`.
- **Tasks** for Hydro files (`task: spawn`): `tea infuse` (run), `tea brew` (native build),
  `tea check`, `tea test`, `tea lint`, `tea fmt` and *run application* (the `hydro.toml` entry).

For Python files add the same tasks to `.zed/tasks.json` of your project.

## Install

Requires `tea` on `PATH`. Until the extension is published, install it as a dev extension:
*Extensions → Install Dev Extension* and pick this directory (Zed compiles the small Rust
shim; the Rust toolchain must be installed via rustup).

## Notes

Zed has no extension API for status-bar items or tree views, so the Hydro layer view and
`hydro.toml` target picker of the VS Code extension have no Zed counterpart; targets are
run through `tea infuse <target>` in the terminal.

## Completion for packages

`.hy` files run two language servers: `tea` (diagnostics, composables after `run`, `hydro.toml`)
and *Pyright (Hydro)*, which completes the standard library and installed third-party packages
(`docker.`, `numpy.`, ...). Pyright comes from `basedpyright-langserver`/`pyright-langserver` on
`PATH` or is installed through npm on first use. Packages must be installed in an environment
Pyright can see (a `.venv` in the project root, or the interpreter on `PATH`).
