//! Rendering for the `tea` overview, per-command help pages and the complete
//! reference.
//!
//! The output is plain text with optional ANSI SGR styling. Layout is
//! width-aware: the terminal width comes from `COLUMNS`, then `TIOCGWINSZ`,
//! then a fallback of 80 columns. Descriptions wrap on narrow terminals
//! without splitting words; command and option labels stay aligned as long as
//! there is room for at least a short description.

use std::env;
use std::fmt::Write as _;

/// The version printed by `tea --version`.
///
/// Release builds export `TEA_RELEASE_VERSION` from the release tag (without
/// the leading `v`) so a published binary reports its release rather than the
/// workspace manifest version. Development builds fall back to `Cargo.toml`.
pub(crate) const VERSION: &str = match option_env!("TEA_RELEASE_VERSION") {
    Some(version) => version,
    None => env!("CARGO_PKG_VERSION"),
};

/// Narrowest layout the renderer produces.
const MIN_WIDTH: usize = 20;

// Styles. Headings and labels use the uv-style green/cyan pair; secondary text
// is dim so the palette reads on both dark and light terminals. The live UI
// (`cli::ui`) reuses these constants and [`paint`].
pub(crate) const HEADING: &str = "1;32";
pub(crate) const NAME: &str = "1;36";
pub(crate) const ACCENT: &str = "36";
pub(crate) const DIM: &str = "2";
pub(crate) const DIM_ACCENT: &str = "2;36";

/// One option row of a command page or of the global option block.
#[derive(Clone, Copy)]
pub(crate) struct OptionRow {
    pub(crate) flags: &'static str,
    pub(crate) description: &'static str,
}

/// One command: its overview row and its complete help page.
pub(crate) struct Command {
    pub(crate) name: &'static str,
    /// One-line description for the overview (kept under ~60 characters).
    pub(crate) summary: &'static str,
    /// Complete usage line (without the `Usage:` label).
    pub(crate) usage: &'static str,
    /// Description printed above the usage line of a command page.
    pub(crate) about: &'static str,
    pub(crate) options: &'static [OptionRow],
    pub(crate) notes: &'static [&'static str],
}

pub(crate) struct Group {
    pub(crate) title: &'static str,
    pub(crate) commands: &'static [&'static Command],
    /// Optional dim line below the command rows (`-c`/`-i` entry points).
    pub(crate) note: Option<&'static str>,
}

const OPT_VERBOSE: OptionRow = OptionRow {
    flags: "--verbose",
    description: "print extra status and phase timings",
};
const OPT_QUIET: OptionRow = OptionRow {
    flags: "--quiet",
    description: "suppress non-error status output",
};
const OPT_HELP: OptionRow = OptionRow {
    flags: "-h, --help",
    description: "show this help",
};
const OPT_JSON: OptionRow = OptionRow {
    flags: "--json",
    description: "print diagnostics as a JSON array on stderr",
};
const OPT_COLOR: OptionRow = OptionRow {
    flags: "--color=<WHEN>",
    description: "colorize diagnostics: auto, always or never (default: auto)",
};
const OPT_NO_COLOR: OptionRow = OptionRow {
    flags: "--no-color",
    description: "disable colors (same as --color=never)",
};
const OPT_NO_UI: OptionRow = OptionRow {
    flags: "--no-ui",
    description: "disable the live progress UI and JIT banner",
};
const OPT_STATS: OptionRow = OptionRow {
    flags: "--stats",
    description: "print run statistics after the program exits",
};
const OPT_USE_HYDRO: OptionRow = OptionRow {
    flags: "--use-hydro-semantics",
    description: "compile with Hydro project semantics (layers, composables, `run`)",
};

const GLOBAL_OPTIONS: &[OptionRow] = &[
    OptionRow {
        flags: "--verbose",
        description: "print build/run phase timings and cache decisions",
    },
    OptionRow {
        flags: "--quiet",
        description: "suppress non-error status output",
    },
    OptionRow {
        flags: "--color=<WHEN>",
        description: "colorize output: auto, always or never (default: auto)",
    },
    OptionRow {
        flags: "--no-color",
        description: "disable colors (same as --color=never)",
    },
    OptionRow {
        flags: "--no-ui",
        description: "disable the live build/run UI",
    },
    OptionRow {
        flags: "-h, --help",
        description: "show this overview",
    },
    OptionRow {
        flags: "-V, --version",
        description: "show the version (--verbose adds details)",
    },
];

const ENVIRONMENT: &[OptionRow] = &[
    OptionRow {
        flags: "CC",
        description: "C compiler used to link AOT binaries (default: `cc`)",
    },
    OptionRow {
        flags: "HYDRO_RUNTIME_LIB",
        description: "path to `libhydro_runtime.a`; overridden by `--runtime-lib`",
    },
    OptionRow {
        flags: "HYDRO_SITE_PACKAGES",
        description: "site-packages directories searched for modules and extensions, before `VIRTUAL_ENV` and `CONDA_PREFIX`",
    },
    OptionRow {
        flags: "TEA_UV",
        description: "uv executable used by run/add/remove/sync/lock (default: `uv`)",
    },
    OptionRow {
        flags: "XDG_CACHE_HOME",
        description: "base directory for the extracted embedded runtime (default: `~/.cache`)",
    },
    OptionRow {
        flags: "TEA_NO_UI",
        description: "disable the live build/run UI even on a terminal",
    },
    OptionRow {
        flags: "TEA_STATS",
        description: "print JIT run statistics after the program exits (same as `--stats`)",
    },
    OptionRow {
        flags: "NO_COLOR",
        description: "disable colored output when set; `--color=always` still wins",
    },
    OptionRow {
        flags: "CLICOLOR",
        description: "when set to 0, disables colored output unless `--color=always`",
    },
];

const EXIT_CODES: &[OptionRow] = &[
    OptionRow {
        flags: "0",
        description: "success",
    },
    OptionRow {
        flags: "1",
        description: "user or program error (a diagnostic, a failed program or an I/O failure)",
    },
    OptionRow {
        flags: "2",
        description: "usage, setup or internal error",
    },
    OptionRow {
        flags: "5",
        description: "`pytest` collected no tests",
    },
];

// ---------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------

const CMD_INFUSE: Command = Command {
    name: "infuse",
    summary: "compile with the Hydro JIT and run",
    usage: "tea infuse `<file.py>` [options] [args...]",
    about: "Compile a Python source with the Hydro JIT and run it.",
    options: &[
        OptionRow {
            flags: "--interpret",
            description: "run the IR tree-walk interpreter instead of the JIT",
        },
        OPT_USE_HYDRO,
        OPT_STATS,
        OPT_NO_UI,
        OPT_JSON,
        OPT_COLOR,
        OPT_NO_COLOR,
        OPT_VERBOSE,
        OPT_QUIET,
        OPT_HELP,
    ],
    notes: &[
        "Options are only recognized before the source file; later arguments are passed to the program verbatim (`sys.argv[0]` is the source path).",
        "With `--interpret`, the frontend IR is executed by the tree-walk interpreter instead of the JIT.",
        "In a Hydro project, a name instead of a file selects a `[targets.NAME]` table from `hydro.toml`; without any argument `[app] entry` runs. A file or path always wins over a target of the same name.",
        "A failed compile prints diagnostics on stderr and exits with status 1; a failing program returns its own exit status.",
    ],
};

const CMD_RUN: Command = Command {
    name: "run",
    summary: "run through uv, or Hydro with --use-hydro-semantics",
    usage: "tea run [--use-hydro-semantics] [args...]",
    about: "Run a program through uv in compatibility mode, or through the Hydro engine with Hydro semantics.",
    options: &[OPT_USE_HYDRO, OPT_HELP],
    notes: &[
        "Without `--use-hydro-semantics`, every argument is forwarded verbatim to `uv run` in the current directory and uv's exit status is returned; no Hydro compilation happens.",
        "With `--use-hydro-semantics`, the source file is compiled and run by the Hydro engine in Hydro project mode; the flag is consumed by tea and never forwarded to the program. Arguments after the source file still reach the program.",
        "`TEA_UV` selects a different uv executable (default: `uv`).",
    ],
};

const CMD_REPL: Command = Command {
    name: "repl",
    summary: "start a persistent interpreter session",
    usage: "tea repl [options]",
    about: "Start one persistent tree-walk interpreter session that reads standard input until EOF.",
    options: &[
        OptionRow {
            flags: "--no-echo",
            description: "do not echo expression values (they are still stored in `_`)",
        },
        OptionRow {
            flags: "--no-banner",
            description: "do not print the version banner",
        },
        OptionRow {
            flags: "--quiet",
            description: "suppress the banner and the prompts",
        },
        OPT_USE_HYDRO,
        OPT_JSON,
        OPT_COLOR,
        OPT_NO_COLOR,
        OPT_VERBOSE,
        OPT_HELP,
    ],
    notes: &[
        "Every input is compiled and executed in the same namespace, so earlier bindings, functions and classes stay usable and imports are initialized once.",
        "The value of a trailing top-level expression is printed and stored in `_`; assignments and compound statements print nothing.",
        "Prompts and the banner go to stderr and only appear when stdin is a terminal; program output and echoed values go to stdout.",
        "`tea -c <code>` runs code once (`sys.argv[0]` is `-c`); `tea -i [<file> | -c <code>]` runs the prelude and then enters the same session without resetting it.",
    ],
};

const CMD_CHECK: Command = Command {
    name: "check",
    summary: "parse and type-check a Python file",
    usage: "tea check `<file.py>` [options]",
    about: "Parse and type-check one Python file without running it.",
    options: &[
        OPT_USE_HYDRO,
        OPT_JSON,
        OPT_COLOR,
        OPT_NO_COLOR,
        OPT_VERBOSE,
        OPT_QUIET,
        OPT_HELP,
    ],
    notes: &[
        "Diagnostics go to stderr; with `--json` one JSON array is printed there.",
        "Exits with status 1 when the file has diagnostics and 0 otherwise.",
    ],
};

const CMD_NEW: Command = Command {
    name: "new",
    summary: "create a project directory with a minimal scaffold",
    usage: "tea new `<path>` [--plain] [--force]",
    about: "Create a project directory with a minimal scaffold.",
    options: &[
        OptionRow {
            flags: "--force",
            description: "scaffold into an existing directory and overwrite non-empty files",
        },
        OptionRow {
            flags: "--plain",
            description: "write the minimal Python scaffold instead of Hydro Semantics",
        },
        OPT_VERBOSE,
        OPT_QUIET,
        OPT_HELP,
    ],
    notes: &[
        "By default the Hydro Semantics layout is written: `composables/`, `models/`, `executors/`, `connectors/`, `api/`, `hydro.toml` and `.hy` sources; existing files are never overwritten.",
        "With `--plain`, a minimal Python scaffold (`main.py`, `pyproject.toml`, `.gitignore`) is written instead; without `--force`, existing non-empty files are never overwritten.",
    ],
};

const CMD_INIT: Command = Command {
    name: "init",
    summary: "scaffold a project in a directory",
    usage: "tea init [`<path>`] [--plain] [--force]",
    about: "Scaffold a project in a directory.",
    options: &[
        OptionRow {
            flags: "--force",
            description: "overwrite existing non-empty files",
        },
        OptionRow {
            flags: "--plain",
            description: "write the minimal Python scaffold instead of Hydro Semantics",
        },
        OPT_VERBOSE,
        OPT_QUIET,
        OPT_HELP,
    ],
    notes: &[
        "`path` defaults to the current directory.",
        "By default the Hydro Semantics layout and `hydro.toml` are written via the frontend's `init_project` (`.hy` sources); existing files are refused, never overwritten.",
        "With `--plain`, a minimal Python scaffold (`main.py`, `pyproject.toml`, `.gitignore`) is written instead; without `--force`, existing non-empty files are never overwritten.",
    ],
};

const CMD_ADD: Command = Command {
    name: "add",
    summary: "add dependencies to the project with uv",
    usage: "tea add `<spec...>` [uv options]",
    about: "Add dependencies to the project with uv.",
    options: &[OPT_HELP],
    notes: &[
        "Every argument is forwarded verbatim to `uv add`; tea adds no options of its own and returns uv's exit status.",
        "`TEA_UV` selects a different uv executable (default: `uv`).",
    ],
};

const CMD_REMOVE: Command = Command {
    name: "remove",
    summary: "remove dependencies from the project with uv",
    usage: "tea remove `<spec...>` [uv options]",
    about: "Remove dependencies from the project with uv.",
    options: &[OPT_HELP],
    notes: &[
        "Every argument is forwarded verbatim to `uv remove`; tea adds no options of its own and returns uv's exit status.",
        "`TEA_UV` selects a different uv executable (default: `uv`).",
    ],
};

const CMD_SYNC: Command = Command {
    name: "sync",
    summary: "sync the project environment with uv",
    usage: "tea sync [uv options]",
    about: "Sync the project environment with uv.",
    options: &[OPT_HELP],
    notes: &[
        "Every argument is forwarded verbatim to `uv sync`; tea adds no options of its own and returns uv's exit status.",
        "`TEA_UV` selects a different uv executable (default: `uv`).",
    ],
};

const CMD_LOCK: Command = Command {
    name: "lock",
    summary: "update the project lockfile with uv",
    usage: "tea lock [uv options]",
    about: "Update the project lockfile with uv.",
    options: &[OPT_HELP],
    notes: &[
        "Every argument is forwarded verbatim to `uv lock`; tea adds no options of its own and returns uv's exit status.",
        "`TEA_UV` selects a different uv executable (default: `uv`).",
    ],
};

const CMD_UPDATE: Command = Command {
    name: "update",
    summary: "upgrade project dependencies and sync",
    usage: "tea update [`<package>`...] [options]",
    about: "Re-resolve the project lockfile to the newest allowed versions with uv.",
    options: &[
        OptionRow {
            flags: "--dry-run",
            description: "report the version changes without writing the lockfile",
        },
        OptionRow {
            flags: "--no-sync",
            description: "update the lockfile but do not sync the environment",
        },
        OPT_VERBOSE,
        OPT_QUIET,
        OPT_HELP,
    ],
    notes: &[
        "Without package names every dependency is upgraded (`uv lock --upgrade`); each named package becomes one `--upgrade-package` argument.",
        "The lockfile diff is printed as `Updated <name> <old> -> <new>`; the environment is then synced like `tea sync`.",
        "`--dry-run` restores the previous `uv.lock` before exiting, and a missing project is an error.",
    ],
};

const CMD_CLEAN: Command = Command {
    name: "clean",
    summary: "remove `.tea/cache` and `target/tea-tmp`",
    usage: "tea clean [--dry-run]",
    about: "Remove generated build caches and temporary AOT files.",
    options: &[
        OptionRow {
            flags: "--dry-run",
            description: "report what would be removed without deleting anything",
        },
        OPT_VERBOSE,
        OPT_QUIET,
        OPT_HELP,
    ],
    notes: &[
        "Only `.tea/cache` and `target/tea-tmp` are removed; the rest of `target/` is left alone.",
        "Missing paths are not an error, so running the command twice is safe.",
    ],
};

const CMD_BUILD: Command = Command {
    name: "build",
    summary: "compile and link a native executable",
    usage: "tea build [<file.py>] [options]",
    about: "Compile a program or a whole Hydro application and link it into a native executable.",
    options: &[
        OptionRow {
            flags: "-o, --output <OUT>",
            description: "output path (default: the source stem or project name)",
        },
        OptionRow {
            flags: "--runtime-lib <PATH>",
            description: "path to `libhydro_runtime.a`",
        },
        OptionRow {
            flags: "--flavor <NAME>",
            description: "use hot functions from `.tea/flavors/<NAME>.json`",
        },
        OptionRow {
            flags: "--no-cache",
            description: "do not read or write the build cache (`.tea/cache`)",
        },
        OPT_USE_HYDRO,
        OPT_NO_UI,
        OPT_JSON,
        OPT_COLOR,
        OPT_NO_COLOR,
        OPT_VERBOSE,
        OPT_QUIET,
        OPT_HELP,
    ],
    notes: &[
        "Without a source file, a Hydro project (selected by `--use-hydro-semantics` or by `hydro.toml` with `semantics = \"hydro\"`) is built as a whole application from its `[app] entry`.",
        "The runtime library is embedded in `tea`; it is extracted to `$XDG_CACHE_HOME/tea/runtime/<hash>/libhydro_runtime.a` and reused. `--runtime-lib` and `HYDRO_RUNTIME_LIB` win over it; a copy next to the executable or under `target/debug`/`target/release` is the fallback. The linker is `CC` (default: `cc`).",
        "The semantics mode is recorded in the AOT artifact and in the cache key; a mismatching artifact is rejected with `HYD0407`.",
        "Build results are cached in `.tea/cache`; a cache failure falls back to a plain build.",
        "`--flavor` uses the recorded hot-function profile as an optimization hint; a missing flavor is an error, and Hydro profiles are stored separately from Python-compatible ones.",
    ],
};

const CMD_BREW: Command = Command {
    name: "brew",
    summary: "AOT build with optional flavor hints",
    usage: "tea brew [<file.py>] [options]",
    about: "AOT-compile a program or Hydro application; brew is the flavor-oriented name for build.",
    options: &[
        OptionRow {
            flags: "-o, --output <OUT>",
            description: "output path (default: the source stem or project name)",
        },
        OptionRow {
            flags: "--runtime-lib <PATH>",
            description: "path to `libhydro_runtime.a`",
        },
        OptionRow {
            flags: "--flavor <NAME>",
            description: "use hot functions from `.tea/flavors/<NAME>.json`",
        },
        OptionRow {
            flags: "--no-cache",
            description: "do not read or write the build cache (`.tea/cache`)",
        },
        OPT_USE_HYDRO,
        OPT_NO_UI,
        OPT_JSON,
        OPT_COLOR,
        OPT_NO_COLOR,
        OPT_VERBOSE,
        OPT_QUIET,
        OPT_HELP,
    ],
    notes: &[
        "Accepts the same options as `tea build`; `--flavor` passes the hot functions of the mode's flavor store to the code generator.",
        "Without a source file, a Hydro project is built as a whole application from its `[app] entry`.",
        "The runtime library and linker are resolved like `tea build`: the embedded runtime is extracted and cached, `--runtime-lib` and `HYDRO_RUNTIME_LIB` override it, and `CC` selects the linker.",
        "Build results are cached in `.tea/cache` unless `--no-cache` is given; the semantics mode is part of both the cache key and the artifact metadata.",
    ],
};

const CMD_STEEP: Command = Command {
    name: "steep",
    summary: "profile a JIT run into a flavor",
    usage: "tea steep [options] `<file.py>` [args...]",
    about: "Profile a JIT run and accumulate the counts in a stored flavor.",
    options: &[
        OptionRow {
            flags: "--flavor <NAME>",
            description: "flavor to record (default: `default`)",
        },
        OptionRow {
            flags: "--merge <OTHER>",
            description: "merge an existing flavor into NAME (repeatable)",
        },
        OptionRow {
            flags: "--show",
            description: "print the ten hottest functions after the summary",
        },
        OPT_USE_HYDRO,
        OPT_JSON,
        OPT_COLOR,
        OPT_NO_COLOR,
        OPT_VERBOSE,
        OPT_QUIET,
        OPT_HELP,
    ],
    notes: &[
        "Steep runs the Hydro JIT with profile collection enabled, dumps the runtime counters and merges them into a mode-specific flavor store; repeated runs accumulate.",
        "Python-compatible flavors live in `.tea/flavors/<NAME>.json`; Hydro-native flavors live in `.tea/flavors/hydro/<NAME>.json`, so the two modes never mix.",
        "`--merge` folds an existing flavor into NAME; without a source file only the merge is performed.",
        "The summary is written to stderr, so the program's stdout stays clean.",
    ],
};

const CMD_FLAVORS: Command = Command {
    name: "flavors",
    summary: "list stored flavor profiles",
    usage: "tea flavors",
    about: "List the stored flavor profiles with their run and function counts.",
    options: &[OPT_VERBOSE, OPT_QUIET, OPT_HELP],
    notes: &[
        "Flavors live in `.tea/flavors`; each line reports one flavor's runs and function count.",
        "A flavor file is JSON: {\"version\":1,\"flavor\":\"name\",\"runs\":N,\"functions\":{\"name\":count}}.",
    ],
};

const CMD_GC: Command = Command {
    name: "gc",
    summary: "run a program and report GC statistics",
    usage: "tea gc [--json] `<file.py>` [options]",
    about: "Compile and run a program, then report cumulative garbage collector statistics.",
    options: &[
        OptionRow {
            flags: "--json",
            description: "print GC statistics as one JSON object on stdout and select JSON diagnostics",
        },
        OPT_COLOR,
        OPT_NO_COLOR,
        OPT_VERBOSE,
        OPT_QUIET,
        OPT_HELP,
    ],
    notes: &[
        "The program is compiled and run exactly like `tea infuse`; statistics are printed to stdout after program output.",
        "`--json` prints one JSON object on stdout after any program output, so the last stdout line is machine-readable.",
        "Exit codes: 0 success, 1 user or program error, 2 internal or setup error.",
    ],
};

const CMD_TEST: Command = Command {
    name: "test",
    summary: "run `test_*.py` and `*_test.py` files",
    usage: "tea test [paths...] [options]",
    about: "Run every test file under the given paths through tea infuse.",
    options: &[
        OptionRow {
            flags: "--json",
            description: "print a JSON array of results on stdout",
        },
        OPT_USE_HYDRO,
        OPT_COLOR,
        OPT_NO_COLOR,
        OPT_VERBOSE,
        OPT_QUIET,
        OPT_HELP,
    ],
    notes: &[
        "Paths default to the current directory and are searched recursively; hidden entries, `target`, `__pycache__` and `node_modules` are skipped, while explicit files are always used as given.",
        "A test passes when its program exits with status 0; there are no pytest-style assertions.",
        "Every file runs in a child `tea infuse` process, so program state never leaks between tests.",
        "`--use-hydro-semantics` is passed to each child compile; without it the nearest `hydro.toml` still decides the mode.",
    ],
};

const CMD_PYTEST: Command = Command {
    name: "pytest",
    summary: "run pytest-style tests, one process per file",
    usage: "tea pytest [paths...] [options]",
    about: "Run pytest-style tests in a fresh child process per file.",
    options: &[
        OptionRow {
            flags: "-q, --quiet",
            description: "print one status character per test",
        },
        OptionRow {
            flags: "-x, --exitfirst",
            description: "stop after the first failure",
        },
        OptionRow {
            flags: "--maxfail=N",
            description: "stop after N failures",
        },
        OptionRow {
            flags: "-k EXPR",
            description: "only run tests matching EXPR (substring, `not`, `and`, `or`)",
        },
        OptionRow {
            flags: "--json",
            description: "print the aggregated result as one JSON object on stdout",
        },
        OPT_USE_HYDRO,
        OPT_COLOR,
        OPT_NO_COLOR,
        OPT_HELP,
    ],
    notes: &[
        "Paths default to the current directory and are searched recursively for `test_*.py` and `*_test.py`; every file runs in a fresh child process.",
        "Supports `pytest.fixture`, `pytest.mark.parametrize`, `pytest.raises`, `pytest.approx`, skip/xfail markers and ancestor `conftest.py` files.",
        "`--use-hydro-semantics` compiles each test module in Hydro project mode; without it the nearest `hydro.toml` still decides the mode.",
        "Exit codes: 0 pass, 1 failure, 2 collection or internal error, 5 no tests.",
    ],
};

const CMD_FMT: Command = Command {
    name: "fmt",
    summary: "strip trailing whitespace and fix the final newline",
    usage: "tea fmt [paths...] [--check]",
    about: "Normalize trailing whitespace and the final newline in Python files.",
    options: &[
        OptionRow {
            flags: "--check",
            description: "report files that need formatting without writing them",
        },
        OPT_JSON,
        OPT_COLOR,
        OPT_NO_COLOR,
        OPT_VERBOSE,
        OPT_QUIET,
        OPT_HELP,
    ],
    notes: &[
        "Paths default to the current directory and are searched recursively; hidden entries, `target`, `__pycache__` and `node_modules` are skipped, while explicit files are always used as given.",
        "Only trailing whitespace is removed and the file is terminated by exactly one newline; indentation and line breaks are preserved.",
        "`--check` reports files that would change and exits with status 1 when any do.",
        "`--use-hydro-semantics` is rejected: formatting does not run a semantics-aware check.",
    ],
};

const CMD_LINT: Command = Command {
    name: "lint",
    summary: "type-check every Python file in the given paths",
    usage: "tea lint [paths...] [options]",
    about: "Type-check every Python file found under the given paths.",
    options: &[
        OPT_JSON,
        OPT_COLOR,
        OPT_NO_COLOR,
        OPT_VERBOSE,
        OPT_QUIET,
        OPT_HELP,
    ],
    notes: &[
        "Paths default to the current directory and are searched recursively; hidden entries, `target`, `__pycache__` and `node_modules` are skipped, while explicit files are always used as given.",
        "Every `.py` file is type-checked like `tea check`, resolving the nearest `hydro.toml`; the command exits with status 1 when any file has diagnostics.",
        "`--json` aggregates diagnostics into one JSON array on stderr.",
        "`--use-hydro-semantics` is rejected: use `tea check --use-hydro-semantics <file>` for an explicit-mode check.",
    ],
};

const CMD_INSTALL: Command = Command {
    name: "install",
    summary: "install a wheel into site-packages",
    usage: "tea install `<wheel.whl>` [--target <DIR>]",
    about: "Validate a compatible wheel and unpack it into site-packages.",
    options: &[
        OptionRow {
            flags: "--target <DIR>",
            description: "install into DIR (default: `VIRTUAL_ENV/lib/python3.14/site-packages`, else `.tea/site-packages`)",
        },
        OPT_VERBOSE,
        OPT_QUIET,
        OPT_HELP,
    ],
    notes: &[
        "The wheel must target CPython 3.14 (`py3-none-any`, `py3-none-<platform>`, `cp314-*` or an abi3 wheel) and a compatible platform; members are validated before anything is written.",
        "Files are unpacked through a temporary directory, so a rejected or truncated wheel never reports success or leaves a half-extracted package behind.",
        "`HYDRO_SITE_PACKAGES=<DIR>` makes an explicit target visible to `tea infuse`.",
    ],
};

const CMD_FIND: Command = Command {
    name: "find",
    summary: "search the API of an installed Python package",
    usage: "tea find `<package>` [`<query>`] [-p|--print] [options]",
    about: "Find functions of an installed Python package from a plain-language query, with a parameter table and a copyable snippet. Local and offline.",
    options: &[
        OptionRow {
            flags: "-p, --print",
            description: "print the top results instead of opening the interactive UI",
        },
        OptionRow {
            flags: "--limit <N>",
            description: "with --print: number of results (default 10)",
        },
        OptionRow {
            flags: "--snippet",
            description: "with --print: also print a snippet for the top result",
        },
        OptionRow {
            flags: "--install",
            description: "install a package that is not found into a private environment",
        },
        OptionRow {
            flags: "--python <PATH>",
            description: "interpreter that has the package (default: active or project .venv)",
        },
        OPT_HELP,
    ],
    notes: &[
        "`tea find index <package>` builds the index up front; otherwise it is built on first use and rebuilt when the installed version changes.",
        "tea manages the tool itself under `~/.local/tea` (`TEA_HOME`): the first use installs it with `uv`, `tea upgrade` refreshes it. Indexes live in `find/`, the embedding model in `embeds/`, private package environments in `envs/`.",
        "Without the embedding model (not downloaded yet, no network) the lexical search still works and the UI says so.",
    ],
};

const CMD_UPGRADE: Command = Command {
    name: "upgrade",
    summary: "upgrade the tea binary itself",
    usage: "tea upgrade [options]",
    about: "Download a published release and atomically replace the running tea binary.",
    options: &[
        OptionRow {
            flags: "--beta",
            description: "also consider prereleases (`v0.N.0-beta.K`)",
        },
        OptionRow {
            flags: "--check",
            description: "report whether an update exists; exits 10 when one does",
        },
        OptionRow {
            flags: "--version <TAG>",
            description: "install a specific release tag",
        },
        OptionRow {
            flags: "--force",
            description: "reinstall the same version or allow a downgrade",
        },
        OptionRow {
            flags: "--dry-run",
            description: "report the planned update without downloading anything",
        },
        OPT_VERBOSE,
        OPT_QUIET,
        OPT_HELP,
    ],
    notes: &[
        "Fetches the releases of `haasele/tea` from the GitHub API; `GITHUB_TOKEN` or `GH_TOKEN` raises the rate limit, and `HTTPS_PROXY` is respected.",
        "The platform tarball and its `.sha256` are verified, the extracted binary is smoke-tested, and the running executable is replaced through a temporary file and an atomic rename.",
        "Only x86_64 Linux is published today; an unwritable install directory prints the path and a `sudo` hint.",
    ],
};

const CMD_DOCTOR: Command = Command {
    name: "doctor",
    summary: "report toolchain and environment status",
    usage: "tea doctor [--json]",
    about: "Report the toolchain and environment the CLI will use.",
    options: &[
        OptionRow {
            flags: "--json",
            description: "print the report as one JSON object",
        },
        OPT_COLOR,
        OPT_NO_COLOR,
        OPT_VERBOSE,
        OPT_QUIET,
        OPT_HELP,
    ],
    notes: &[
        "Reports the tea version, target, embedded runtime (size, hash, cache path), resolved runtime library, C compiler and workspace.",
        "The C compiler is `CC` (default: `cc`); the runtime library is resolved like `tea build`, with `HYDRO_RUNTIME_LIB` winning over the embedded archive.",
        "Exits with status 1 when no C compiler is found.",
    ],
};

const CMD_COMPLETIONS: Command = Command {
    name: "completions",
    summary: "install shell completions",
    usage: "tea completions `<shell>` [--print]",
    about: "Install the completion script for bash, zsh or fish.",
    options: &[
        OptionRow {
            flags: "--print",
            description: "write the script to stdout instead of installing it",
        },
        OPT_HELP,
    ],
    notes: &[
        "Example: `tea completions bash`. Supported shells: `bash`, `zsh` and `fish`.",
        "bash and zsh get the script under `~/.local/share/tea/completions` and one marked block in `~/.bashrc` / `~/.zshrc` (replaced on re-run); fish needs no rc edit (`~/.config/fish/completions/tea.fish`).",
    ],
};

const CMD_HELP: Command = Command {
    name: "help",
    summary: "show help for a command, or the full reference",
    usage: "tea help [`<command>` | --all]",
    about: "Show the overview, one command page, or the complete reference.",
    options: &[
        OptionRow {
            flags: "--all",
            description: "print every command page, the environment and the exit codes",
        },
        OPT_HELP,
    ],
    notes: &[
        "`tea help` shows the overview and `tea help <command>` shows one command; `tea <command> --help` is equivalent.",
        "`tea help --all` prints the complete reference.",
    ],
};

const GROUPS: &[Group] = &[
    Group {
        title: "Run",
        commands: &[&CMD_INFUSE, &CMD_RUN, &CMD_REPL, &CMD_CHECK],
        note: Some(
            "Also: tea -c <code> runs code, and tea -i [<file>] runs an optional file and then starts the REPL.",
        ),
    },
    Group {
        title: "Project",
        commands: &[
            &CMD_NEW,
            &CMD_INIT,
            &CMD_ADD,
            &CMD_REMOVE,
            &CMD_SYNC,
            &CMD_LOCK,
            &CMD_UPDATE,
            &CMD_CLEAN,
        ],
        note: None,
    },
    Group {
        title: "Build & performance",
        commands: &[&CMD_BUILD, &CMD_BREW, &CMD_STEEP, &CMD_FLAVORS, &CMD_GC],
        note: None,
    },
    Group {
        title: "Test & quality",
        commands: &[&CMD_TEST, &CMD_PYTEST, &CMD_FMT, &CMD_LINT],
        note: None,
    },
    Group {
        title: "Explore",
        commands: &[&CMD_FIND],
        note: None,
    },
    Group {
        title: "Environment",
        commands: &[&CMD_DOCTOR, &CMD_INSTALL, &CMD_UPGRADE, &CMD_COMPLETIONS],
        note: None,
    },
    Group {
        title: "Help",
        commands: &[&CMD_HELP],
        note: None,
    },
];

/// Look up a command by its exact name.
pub(crate) fn find_command(name: &str) -> Option<&'static Command> {
    GROUPS
        .iter()
        .flat_map(|group| group.commands.iter().copied())
        .find(|command| command.name == name)
}

// ---------------------------------------------------------------------------
// Terminal geometry
// ---------------------------------------------------------------------------

/// Terminal width in columns: `COLUMNS`, then `TIOCGWINSZ`, then 80.
pub(crate) fn terminal_width() -> usize {
    if let Some(width) = env::var_os("COLUMNS")
        .and_then(|value| value.to_str().and_then(|text| text.trim().parse().ok()))
        .filter(|width| *width > 0)
    {
        return width;
    }
    terminal_columns().unwrap_or(80)
}

#[cfg(unix)]
fn terminal_columns() -> Option<usize> {
    use std::os::raw::{c_int, c_ulong};

    #[repr(C)]
    struct WinSize {
        rows: u16,
        cols: u16,
        xpixel: u16,
        ypixel: u16,
    }

    extern "C" {
        fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;
    }

    #[cfg(any(target_os = "linux", target_os = "android"))]
    const TIOCGWINSZ: c_ulong = 0x5413;
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    const TIOCGWINSZ: c_ulong = 0x40087468;

    // stdout first, then stderr: help printed into a pipe still uses the
    // terminal's width when one of the streams is attached to it.
    for fd in [1, 2] {
        let mut size = WinSize {
            rows: 0,
            cols: 0,
            xpixel: 0,
            ypixel: 0,
        };
        // SAFETY: TIOCGWINSZ writes exactly one `WinSize` through the pointer.
        let result = unsafe { ioctl(fd, TIOCGWINSZ, &mut size as *mut WinSize) };
        if result == 0 && size.cols > 0 {
            return Some(size.cols as usize);
        }
    }
    None
}

#[cfg(not(unix))]
fn terminal_columns() -> Option<usize> {
    None
}

// ---------------------------------------------------------------------------
// Rendering
// ---------------------------------------------------------------------------

/// The overview printed by `tea`, `tea help` and appended to usage errors.
pub(crate) fn render_overview(color: bool, width: usize) -> String {
    let width = width.max(MIN_WIDTH);
    let mut out = String::new();

    let _ = writeln!(
        out,
        "{} {}",
        paint(color, NAME, "tea"),
        paint(color, DIM, VERSION)
    );
    out.push_str("the Hydro Python toolchain\n\n");

    push_labeled(
        &mut out,
        color,
        "Usage:",
        "tea `<COMMAND>` [`OPTIONS`]",
        width,
    );
    out.push('\n');

    let name_width = GROUPS
        .iter()
        .flat_map(|group| group.commands.iter())
        .map(|command| command.name.chars().count())
        .max()
        .unwrap_or(0);

    for group in GROUPS {
        push_heading(&mut out, color, &format!("{}:", group.title));
        for command in group.commands {
            push_row(
                &mut out,
                color,
                command.name,
                command.summary,
                name_width,
                width,
            );
        }
        if let Some(note) = group.note {
            out.push('\n');
            push_paragraph(&mut out, note, color, DIM, DIM_ACCENT, 4, width);
        }
        out.push('\n');
    }

    push_heading(&mut out, color, "Global options:");
    let option_width = GLOBAL_OPTIONS
        .iter()
        .map(|option| option.flags.chars().count())
        .max()
        .unwrap_or(0);
    for option in GLOBAL_OPTIONS {
        push_row(
            &mut out,
            color,
            option.flags,
            option.description,
            option_width,
            width,
        );
    }
    push_paragraph(
        &mut out,
        "`--verbose` and `--quiet` cannot be combined.",
        color,
        DIM,
        DIM_ACCENT,
        2,
        width,
    );
    out.push('\n');

    push_paragraph(
        &mut out,
        "Use `tea help <command>` for details; see `docs/` for guides and reference.",
        color,
        DIM,
        DIM_ACCENT,
        0,
        width,
    );

    out
}

/// The complete page of one command.
pub(crate) fn render_command(command: &Command, color: bool, width: usize) -> String {
    let width = width.max(MIN_WIDTH);
    let mut out = String::new();

    let _ = writeln!(
        out,
        "{} {} {}",
        paint(color, NAME, "tea"),
        paint(color, NAME, command.name),
        paint(color, DIM, VERSION)
    );
    push_paragraph(&mut out, command.about, color, "", ACCENT, 0, width);
    out.push('\n');

    push_labeled(&mut out, color, "Usage:", command.usage, width);
    out.push('\n');

    push_heading(&mut out, color, "Options:");
    let option_width = command
        .options
        .iter()
        .map(|option| option.flags.chars().count())
        .max()
        .unwrap_or(0);
    for option in command.options {
        push_row(
            &mut out,
            color,
            option.flags,
            option.description,
            option_width,
            width,
        );
    }

    if !command.notes.is_empty() {
        out.push('\n');
        push_heading(&mut out, color, "Notes:");
        for (index, note) in command.notes.iter().enumerate() {
            if index > 0 {
                out.push('\n');
            }
            push_paragraph(&mut out, note, color, "", ACCENT, 2, width);
        }
    }

    out
}

/// The complete reference: overview, every command page, environment and exit
/// codes.
pub(crate) fn render_all(color: bool, width: usize) -> String {
    let width = width.max(MIN_WIDTH);
    let mut out = render_overview(color, width);
    out.push('\n');

    for group in GROUPS {
        for command in group.commands {
            out.push_str(&render_command(command, color, width));
            out.push('\n');
        }
    }

    push_heading(&mut out, color, "Environment:");
    let environment_width = ENVIRONMENT
        .iter()
        .map(|row| row.flags.chars().count())
        .max()
        .unwrap_or(0);
    for row in ENVIRONMENT {
        push_row(
            &mut out,
            color,
            row.flags,
            row.description,
            environment_width,
            width,
        );
    }
    out.push('\n');

    push_heading(&mut out, color, "Exit codes:");
    for row in EXIT_CODES {
        push_row(&mut out, color, row.flags, row.description, 1, width);
    }

    out
}

fn push_heading(out: &mut String, color: bool, title: &str) {
    let _ = writeln!(out, "{}", paint(color, HEADING, title));
}

fn push_labeled(out: &mut String, color: bool, label: &str, text: &str, width: usize) {
    let label_width = label.chars().count() + 1;
    let available = width.saturating_sub(label_width).max(1);
    let tokens = tokenize(text, color, ACCENT, NAME);
    let lines = wrap(&tokens, available);

    out.push_str(&paint(color, HEADING, label));
    out.push(' ');
    out.push_str(&lines[0]);
    out.push('\n');
    for line in &lines[1..] {
        out.push_str(&" ".repeat(label_width));
        out.push_str(line);
        out.push('\n');
    }
}

/// `label  description` with the description aligned to `label_width`.
///
/// On very narrow terminals the description moves below the label.
fn push_row(
    out: &mut String,
    color: bool,
    label: &str,
    description: &str,
    label_width: usize,
    width: usize,
) {
    let indent = 2;
    let description_column = indent + label_width + 2;
    if description_column + 12 > width {
        let _ = writeln!(out, "{}{}", " ".repeat(indent), paint(color, NAME, label));
        push_paragraph(out, description, color, "", ACCENT, indent + 2, width);
        return;
    }

    let available = width.saturating_sub(description_column).max(1);
    let tokens = tokenize(description, color, "", ACCENT);
    let lines = wrap(&tokens, available);
    let padding = label_width.saturating_sub(label.chars().count());

    out.push_str(&" ".repeat(indent));
    out.push_str(&paint(color, NAME, label));
    out.push_str(&" ".repeat(padding + 2));
    out.push_str(&lines[0]);
    out.push('\n');
    for line in &lines[1..] {
        out.push_str(&" ".repeat(description_column));
        out.push_str(line);
        out.push('\n');
    }
}

/// One wrapped paragraph with a fixed left indent.
fn push_paragraph(
    out: &mut String,
    text: &str,
    color: bool,
    base_style: &str,
    code_style: &str,
    indent: usize,
    width: usize,
) {
    let available = width.saturating_sub(indent).max(1);
    let tokens = tokenize(text, color, base_style, code_style);
    for line in wrap(&tokens, available) {
        out.push_str(&" ".repeat(indent));
        out.push_str(&line);
        out.push('\n');
    }
}

struct Token {
    visible: usize,
    rendered: String,
}

/// Split `text` into whitespace-free words, styling backtick spans as code.
fn tokenize(text: &str, color: bool, base_style: &str, code_style: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    for word in text.split_whitespace() {
        let mut visible = 0usize;
        let mut rendered = String::new();
        let mut plain = String::new();
        let mut code = String::new();
        let mut in_code = false;

        for character in word.chars() {
            if character == '`' {
                if in_code {
                    append_segment(&mut rendered, &code, color, code_style);
                    code.clear();
                } else {
                    append_segment(&mut rendered, &plain, color, base_style);
                    plain.clear();
                }
                in_code = !in_code;
                continue;
            }
            visible += 1;
            if in_code {
                code.push(character);
            } else {
                plain.push(character);
            }
        }
        if in_code {
            append_segment(&mut rendered, &code, color, code_style);
        } else {
            append_segment(&mut rendered, &plain, color, base_style);
        }

        tokens.push(Token { visible, rendered });
    }
    tokens
}

fn append_segment(out: &mut String, text: &str, color: bool, style: &str) {
    if text.is_empty() {
        return;
    }
    if color && !style.is_empty() {
        let _ = write!(out, "\x1b[{style}m{text}\x1b[0m");
    } else {
        out.push_str(text);
    }
}

/// Greedy word wrapping; a word longer than the line is kept intact.
fn wrap(tokens: &[Token], width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut current_width = 0usize;

    for token in tokens {
        if current_width == 0 {
            current.push_str(&token.rendered);
            current_width = token.visible;
        } else if current_width + 1 + token.visible <= width {
            current.push(' ');
            current.push_str(&token.rendered);
            current_width += 1 + token.visible;
        } else {
            lines.push(std::mem::take(&mut current));
            current.push_str(&token.rendered);
            current_width = token.visible;
        }
    }
    if current_width > 0 || lines.is_empty() {
        lines.push(current);
    }
    lines
}

pub(crate) fn paint(enabled: bool, style: &str, text: &str) -> String {
    if enabled {
        format!("\x1b[{style}m{text}\x1b[0m")
    } else {
        text.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn overview_commands(overview: &str) -> Vec<String> {
        let mut found = Vec::new();
        for group in GROUPS {
            for command in group.commands {
                let mut seen = 0usize;
                for line in overview.lines() {
                    if let Some(rest) = line.strip_prefix("  ") {
                        if let Some(rest) = rest.strip_prefix(command.name) {
                            if rest.starts_with(' ') {
                                seen += 1;
                            }
                        }
                    }
                }
                assert_eq!(seen, 1, "'{}' must be listed exactly once", command.name);
                found.push(command.name.to_string());
            }
        }
        found
    }

    #[test]
    fn plain_overview_has_no_escape_codes() {
        let overview = render_overview(false, 80);
        assert!(!overview.contains('\x1b'), "{overview}");
        assert!(overview.contains("Usage: tea <COMMAND> [OPTIONS]"));
        assert!(overview.contains("the Hydro Python toolchain"));
    }

    #[test]
    fn colored_overview_uses_sgr_styles() {
        let overview = render_overview(true, 80);
        assert!(overview.contains("\x1b[1;32m"));
        assert!(overview.contains("\x1b[1;36m"));
        assert!(overview.contains("\x1b[2m"));
    }

    #[test]
    fn every_command_is_listed_exactly_once() {
        let overview = render_overview(false, 80);
        let commands = overview_commands(&overview);
        assert_eq!(commands.len(), 26);
        assert!(!overview.contains("__pytest"));
        assert!(!overview.contains("__spawn"));
    }

    #[test]
    fn narrow_overview_wraps_without_splitting_words() {
        let overview = render_overview(false, 50);
        for line in overview.lines() {
            assert!(
                line.chars().count() <= 50,
                "line is too wide ({}): {line}",
                line.chars().count()
            );
        }
        assert!(overview.contains("the final newline"));
        assert!(!overview
            .lines()
            .any(|line| line.contains("strip trailing whitespace and fix the final newline")));
    }

    #[test]
    fn command_page_contains_usage_options_and_notes() {
        let page = render_command(&CMD_INFUSE, false, 80);
        assert!(page.contains("Usage: tea infuse <file.py> [options] [args...]"));
        assert!(page.contains("Options:"));
        assert!(page.contains("--interpret"));
        assert!(page.contains("Notes:"));
        assert!(page.contains("sys.argv[0]"));
    }
}
