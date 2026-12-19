# Tea & Hydro for IntelliJ IDEA / PyCharm

First-class support for the [tea](https://github.com/haasele/tea) toolchain and **Hydro Semantics**
in JetBrains IDEs (2025.1+; works in IntelliJ IDEA Community/Ultimate and PyCharm).

- **Hydro Semantics detection** from the nearest `hydro.toml` (`semantics = "hydro"`); tea
  commands get `--use-hydro-semantics` automatically (Settings | Tools | Tea & Hydro: auto/on/off).
- **`.hy` files** (the source extension inside Hydro Semantics projects) are highlighted through a
  bundled TextMate grammar: Python plus the contextual `run` keyword.
- **Diagnostics**: `tea check --json` for `.hy` and (with the Python plugin) `.py` files, shown as
  editor annotations with `HYD0xxx` codes and documentation links. The saved file is checked.
- **Tools | Tea** menu (and *Run File with tea*, Ctrl+Alt+R): infuse, run a `hydro.toml` target,
  brew, steep, check, test, pytest, fmt, lint, sync, doctor and the dependency graph; output goes
  to the Run tool window.
- **Status-bar widget**: `Hydro · <layer>` for files of a Hydro Semantics project, otherwise the tea version.

## Build

```
gradle buildPlugin test        # build/distributions/tea-hydro-intellij-<version>.zip
```

Install with *Settings | Plugins | ⚙ | Install Plugin from Disk*. Needs `tea` on `PATH`.
