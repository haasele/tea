# Hydro Semantics in Tea

Hydro semantics is an opt-in second semantics mode owned by the Hydro
frontend. The binding contract is [`../../hydro/docs/HYDRO_SEMANTICS.md`](../../hydro/docs/HYDRO_SEMANTICS.md);
Tea only maps CLI behaviour onto the Hydro APIs and never re-implements the
compiler or runtime rules.

## Selecting the mode

- `--use-hydro-semantics` maps to
  `CompileOptions::with_semantics(SemanticsMode::HydroNative)` on `infuse`,
  `steep`, `brew`, `build`, `check`, `test`, `pytest`, `repl` and `run`.
- Without the flag, every compile path calls
  `hydro_frontend::check_file_resolved(path)`: the nearest `hydro.toml`
  activates the mode only when it contains `semantics = "hydro"`.
- `fmt`, `lint`, `add`, `remove`, `sync` and `lock` reject the flag instead of
  silently ignoring or forwarding it.
- The flag is never forwarded to the program being run. On `infuse`, `steep`
  and `run` it is recognised only before the source file; later tokens are
  program arguments.

## Commands

```bash
tea init --use-hydro-semantics demo
tea check --use-hydro-semantics executors/main.py
tea infuse --use-hydro-semantics executors/main.py
tea test --use-hydro-semantics tests
tea pytest --use-hydro-semantics tests
tea build --use-hydro-semantics -o demo
tea brew --use-hydro-semantics --flavor prod -o demo
tea run --use-hydro-semantics executors/main.py
```

`tea new --use-hydro-semantics <path>` has the same scaffolding meaning as
`tea init --use-hydro-semantics <path>`. Both call
`hydro_frontend::project::init_project`, print every created file and refuse to
overwrite existing files.

Without a source file, `tea build` and `tea brew` build the whole application
from `[app] entry` via `hydro_frontend::compile_project(root)`. The project form
is selected by the flag or by `hydro.toml` with `semantics = "hydro"`.

## `tea run`

- Without the flag, `tea run` is unchanged: every argument is forwarded to
  `uv run` and uv's exit status is returned, so CPython compatibility mode
  keeps working.
- With the flag before the source file, the Hydro engine compiles and runs the
  file in Hydro project mode, exactly like `tea infuse` but with the semantics
  selected. Arguments after the source file still reach the program.

## Artifacts and flavors

The selected mode is part of the AOT artifact metadata and the build cache key.
Hydro exposes `hydro_codegen::compile_object_with_semantics`,
`aot_artifact_semantics` and `check_aot_semantics`; a mismatching artifact is
the `HYD0407` diagnostic with a clear message.

PGO flavors are keyed by mode so profiles never mix:

- Python-compatible: `.tea/flavors/<name>.json`
- Hydro-native: `.tea/flavors/hydro/<name>.json`

`tea steep` and `tea brew --flavor` resolve the store from the mode selected
for the invocation.

## Default compatibility

Without the flag and without `semantics = "hydro"`, compilation is exactly the
previous Hydro/Python behaviour: no layer checker, no project discovery
changes, `run` remains an ordinary identifier and existing build/AOT caches and
flavor files keep working.
