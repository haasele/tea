# Tea & Hydro for VS Code

First-class editor support for the [tea](https://github.com/haasele/tea) toolchain and for
**Hydro Semantics** projects of the Hydro Python runtime.

## What it does

- **Hydro Semantics detection.** A project is a Hydro Semantics project when its `hydro.toml`
  has `semantics = "hydro"`. The extension finds the nearest `hydro.toml` for every file, shows
  it in the status bar (`Hydro · composables`) and passes `--use-hydro-semantics` to every tea
  command for you (`tea.hydroSemantics`: `auto`, `on`, `off`).
- **`.hy` files.** Inside Hydro Semantics projects source files use `.hy` instead of `.py`. The
  `hydro` language gives them syntax highlighting (Python plus the contextual `run` keyword:
  `run network.reuse_tcp(host="x")` and `run name():`), snippets and editing rules.
- **Diagnostics.** `tea check --json` runs on open/save (or while typing) and shows Hydro
  diagnostics, including the `HYD04xx` layer/composable/dependency rules, with links to the docs.
- **Commands** (Command Palette, `Tea:`): run/infuse, run a `hydro.toml` target, brew/build native
  executables, steep, check, test, pytest, fmt, lint, REPL, sync, doctor, show the dependency graph and create
  a new Hydro Semantics project.
- **Tasks** (`Terminal > Run Task > tea`): test, lint, fmt, build/run for each `[targets.*]`
  entry; a `$tea` problem matcher parses tea's compiler output.
- **Hydro Layers view** (activity bar): `composables/`, `models/`, `executors/`, `connectors/`,
  `api/` with the composable address of each file.
- **CodeLens** *Run with tea* on `if __name__ == "__main__":`, formatting for `.hy` (what `tea fmt` does).

## Requirements

`tea` on `PATH` (or set `tea.path`). Python files keep using the Python extension; this extension only adds
tea commands and diagnostics to them.

## Develop

```
npm test                # unit tests (node:test, no dependencies)
npm run package         # builds tea-hydro-<version>.vsix with vsce
```
