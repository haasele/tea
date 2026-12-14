# Tea

Tea is the toolchain for the [Hydro](https://github.com/haasele/hydro) Python
runtime. It owns project scaffolding, the command-line interface, pytest
integration, the interpreter/REPL entry points, AOT packaging, and the
profile-guided **flavor** store. Hydro owns the compiler/runtime monorepo.

> **Status: early development (0.1.0).** The compatibility subset is tracked
> in the Hydro repository. CPython 3.14.9 is the compatibility target.

## Install

The installer fetches the latest stable release, verifies its SHA-256 checksum
and installs `tea` into `${TEA_INSTALL_DIR:-$HOME/.local/bin}` without `sudo`:

```bash
curl -fsSL https://raw.githubusercontent.com/haasele/tea/main/install.sh | sh
```

Pass `--beta` to install prereleases, `--version TAG` to pin a release, or
`--uninstall` to remove the binary. Only Linux x86_64 is published today. To
upgrade an existing installation in place, run `tea upgrade` (see
[`docs/UPDATES.md`](docs/UPDATES.md)).

## Commands

| Command | Behavior |
|---|---|
| `tea run [args...]` | **Compatibility mode**: delegates to `uv run` with the same arguments. With `--use-hydro-semantics` before the source file it runs through the Hydro engine in Hydro project mode instead. |
| `tea infuse <file.py> [args...]` | **Hydro engine**: compile and run with the JIT; `--interpret` uses the IR interpreter. |
| `tea ... --use-hydro-semantics` | Select Hydro project semantics on `infuse`, `steep`, `brew`, `build`, `check`, `test`, `pytest`, `repl` and `run`. Without the flag, a nearest `hydro.toml` with `semantics = "hydro"` still activates the mode. |
| `tea steep [--flavor NAME] [--merge OTHER]... <file.py> [args...]` | Start a profiling session, run through Hydro, and accumulate call counts into `.tea/flavors/NAME.json`. Without `--flavor`, the flavor is `default`. |
| `tea brew <file.py> [-o OUT] [--flavor NAME]` | AOT build. `--flavor` uses a recorded profile for profile-guided code layout. `tea build` remains an alias. |
| `tea flavors` | List stored flavors, run counts and function counts. |
| `tea test` / `tea pytest` | Run test programs / the pytest-compatible runner (engine mode). |
| `tea new/init/check/fmt/lint/clean/gc/doctor/completions` | Project and developer commands. |
| `tea install <wheel.whl> [--target DIR]` | Validate a CPython 3.14 wheel and unpack it into site-packages (`VIRTUAL_ENV`, else `.tea/site-packages`, or `--target`). |
| `tea add/remove/sync/lock` | Unchanged `uv` passthrough; `TEA_UV` overrides the executable. |
| `tea update [packages...]` | Upgrade project dependencies with `uv lock --upgrade` (or `--upgrade-package` per name), print the lockfile diff and sync. |
| `tea upgrade` | Download a published release, verify its checksum and atomically replace the running binary; `--check`, `--beta`, `--version TAG`, `--force`. |


## Hydro semantics

Hydro semantics is an opt-in mode that fixes where code lives: free functions in
`composables/`, types in `models/`, runnable code in `executors/`, orchestration
in `connectors/` and interfaces in `api/`. The binding contract is
[`../hydro/docs/HYDRO_SEMANTICS.md`](../hydro/docs/HYDRO_SEMANTICS.md); Tea only
calls the Hydro APIs.

```bash
tea init --use-hydro-semantics demo   # composables/models/executors/... + hydro.toml
cd demo
tea check --use-hydro-semantics executors/main.py
tea infuse --use-hydro-semantics executors/main.py
tea build --use-hydro-semantics -o demo
tea run --use-hydro-semantics executors/main.py
```

The flag selects `SemanticsMode::HydroNative`; it is consumed by Tea and never
forwarded to the program. Without it every compile path resolves the nearest
`hydro.toml`, so `semantics = "hydro"` in the file activates the same mode.
`tea run` without the flag keeps delegating to CPython through `uv` unchanged.
`fmt`, `lint`, `add`, `remove`, `sync` and `lock` reject the flag with a usage
error because they do not perform an explicit semantics-aware check.

A build without a source file builds the whole application from `[app] entry`:

```bash
tea build --use-hydro-semantics [--flavor prod] -o app
```

AOT artifacts record the semantics mode (a mismatch is `HYD0407`), and PGO
flavors are stored per mode: `.tea/flavors/<name>.json` for the default mode and
`.tea/flavors/hydro/<name>.json` for Hydro-native projects.

## Flavors

A flavor is durable profile data, not a one-shot build setting:

```bash
tea steep --flavor prod app.py          # first run creates prod
tea steep --flavor prod app.py          # later runs add counts
tea steep --flavor prod --merge staging # merge staging into prod
tea brew app.py --flavor prod -o app    # AOT uses the recorded profile
```

The store is `.tea/flavors/<name>.json` with
`{"version":1,"flavor":...,"runs":N,"functions":{name:count}}`. Writes are
atomic; flavor names are restricted to `[A-Za-z0-9._-]+`. Multiple source runs
accumulate; merging sums counts and run counts. Hydro codegen consumes the
profile for hot-function ordering during AOT lowering; an unknown flavor is a
clear CLI error.

## Build

Tea expects the Hydro repository as a sibling checkout:

```bash
git clone https://github.com/haasele/hydro hydro
git clone https://github.com/haasele/tea tea
cd tea
cargo build --release
./target/release/tea --version
```

The build script compiles `libhydro_runtime.a` from the sibling Hydro checkout
and embeds a zstd-compressed copy in the `tea` binary. On the first AOT build it
is extracted to `$XDG_CACHE_HOME/tea/runtime/<hash>/libhydro_runtime.a`
(default `~/.cache`) and reused, so `tea build` works from any directory
without a separately installed static library. `--runtime-lib` and
`HYDRO_RUNTIME_LIB` still take precedence.

The nested runtime build uses its own target directory under `OUT_DIR`. Two
escape hatches keep local rebuilds fast: `TEA_RUNTIME_LIB_PREBUILT=<path>`
embeds an existing archive instead of building one, and `TEA_SKIP_EMBED=1`
builds `tea` without an embedded runtime (the disk lookup next to the
executable or under `target/{debug,release}` remains).

Build the Hydro runtime staticlib (and copy it beside the Tea test binaries for
AOT tests) with:

```bash
./scripts/verify.sh
```

`tea run` requires `uv` (or `TEA_UV`); `tea infuse` requires only the Hydro
runtime. `tea build` needs a C compiler to link the AOT object.

## Verification

`./scripts/verify.sh` runs fmt, Clippy, Hydro runtime build, the Tea unit/E2E/AOT
suite, pytest, interpreter/REPL tests, and the PGO flavor tests. The Hydro gate
is `../hydro/scripts/verify.sh`.

## License

Tea is **source-available** under the [Functional Source License 1.1, ALv2 future
license](LICENSE) (FSL-1.1-ALv2): free to use, copy, modify and redistribute for any
purpose except a *Competing Use* (offering it as a commercial product or service that
substitutes for it). Every version converts to the Apache License 2.0 two years after
its release ([`LICENSE-APACHE`](LICENSE-APACHE)). Programs you compile with the toolchain,
including the embedded runtime, can be distributed under any terms
([`LICENSE-EXCEPTIONS.md`](LICENSE-EXCEPTIONS.md)). Names and logos are covered by the
[trademark policy](TRADEMARKS.md); third-party and vendored licenses are listed in
[`THIRD_PARTY_LICENSES.md`](THIRD_PARTY_LICENSES.md). Commercial licenses and enterprise
support are available from the licensor. Contributions: see
[`CONTRIBUTING.md`](CONTRIBUTING.md). This is not legal advice.

