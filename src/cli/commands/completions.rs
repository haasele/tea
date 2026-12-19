//! `tea completions <shell>`: install a shell completion script (`--print`
//! writes it to stdout instead).
//!
//! The scripts are static: they are generated once here, so `tea completions`
//! stays deterministic and dependency-free. Every subcommand and option in the
//! help overview is covered.

use std::env;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use crate::cli::{CliError, CliResult};

const START_MARK: &str = "# >>> tea completions >>>";
const END_MARK: &str = "# <<< tea completions <<<";

fn usage_error(problem: Option<String>) -> CliError {
    let mut message = String::new();
    if let Some(problem) = problem {
        message.push_str(&problem);
        message.push('\n');
    }
    message.push_str(
        "please specify your shell (bash, zsh, fish)\n  usage:   tea completions <shell>\n  example: tea completions bash",
    );
    CliError::new(2, message)
}

/// `tea completions <shell>` installs the completion script for the shell;
/// `--print` writes the script to stdout instead (for packaging).
pub(crate) fn cmd_completions(args: &[OsString]) -> CliResult {
    let mut print = false;
    let mut shell: Option<String> = None;
    for argument in args {
        let argument = argument.to_string_lossy();
        if argument == "--print" {
            print = true;
        } else if shell.is_none() {
            shell = Some(argument.into_owned());
        } else {
            return Err(usage_error(Some(format!(
                "tea: completions: unexpected argument '{argument}'"
            ))));
        }
    }
    let Some(shell) = shell else {
        return Err(usage_error(None));
    };
    let script = match shell.as_str() {
        "bash" => BASH,
        "zsh" => ZSH,
        "fish" => FISH,
        other => {
            return Err(usage_error(Some(format!(
                "tea: completions: unsupported shell '{other}'"
            ))))
        }
    };
    if print {
        print!("{script}");
        return Ok(ExitCode::SUCCESS);
    }
    let home = env::var_os("HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| CliError::new(1, "tea: completions: HOME is not set"))?;
    let xdg_data = env::var_os("XDG_DATA_HOME")
        .filter(|value| Path::new(value).is_absolute())
        .map(PathBuf::from);
    let xdg_config = env::var_os("XDG_CONFIG_HOME")
        .filter(|value| Path::new(value).is_absolute())
        .map(PathBuf::from);
    let zdotdir = env::var_os("ZDOTDIR")
        .filter(|value| Path::new(value).is_absolute())
        .map(PathBuf::from);
    let report = install(
        &shell,
        script,
        &Locations {
            home,
            xdg_data,
            xdg_config,
            zdotdir,
        },
    )
    .map_err(|error| CliError::new(1, format!("tea: completions: {error}")))?;
    println!("{report}");
    Ok(ExitCode::SUCCESS)
}

struct Locations {
    home: PathBuf,
    xdg_data: Option<PathBuf>,
    xdg_config: Option<PathBuf>,
    zdotdir: Option<PathBuf>,
}

impl Locations {
    fn data_dir(&self) -> PathBuf {
        self.xdg_data
            .clone()
            .unwrap_or_else(|| self.home.join(".local").join("share"))
            .join("tea")
            .join("completions")
    }

    fn config_dir(&self) -> PathBuf {
        self.xdg_config
            .clone()
            .unwrap_or_else(|| self.home.join(".config"))
    }
}

fn install(shell: &str, script: &str, locations: &Locations) -> Result<String, String> {
    match shell {
        "fish" => {
            // fish loads `completions/<command>.fish` on demand: no rc edit.
            let target = locations.config_dir().join("fish/completions/tea.fish");
            write_file(&target, script)?;
            Ok(format!(
                "installed fish completions: {}\nopen a new fish session to use them",
                target.display()
            ))
        }
        "zsh" => {
            let target = locations.data_dir().join("_tea");
            write_file(&target, script)?;
            let rc = locations
                .zdotdir
                .clone()
                .unwrap_or_else(|| locations.home.clone())
                .join(".zshrc");
            let block = format!(
                "{START_MARK}\nif [ -f \"{path}\" ]; then\n  (( $+functions[compdef] )) || {{ autoload -Uz compinit && compinit; }}\n  source \"{path}\"\nfi\n{END_MARK}\n",
                path = target.display()
            );
            let changed = ensure_block(&rc, &block)?;
            Ok(format!(
                "installed zsh completions: {}\n{} {}\nrestart your shell or run: exec zsh",
                target.display(),
                if changed {
                    "updated"
                } else {
                    "already set up in"
                },
                rc.display()
            ))
        }
        _ => {
            let target = locations.data_dir().join("tea.bash");
            write_file(&target, script)?;
            let rc = locations.home.join(".bashrc");
            let block = format!(
                "{START_MARK}\n[ -f \"{path}\" ] && . \"{path}\"\n{END_MARK}\n",
                path = target.display()
            );
            let changed = ensure_block(&rc, &block)?;
            Ok(format!(
                "installed bash completions: {}\n{} {}\nrestart your shell or run: source {}",
                target.display(),
                if changed {
                    "updated"
                } else {
                    "already set up in"
                },
                rc.display(),
                rc.display()
            ))
        }
    }
}

fn write_file(path: &Path, content: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("cannot create '{}': {error}", parent.display()))?;
    }
    fs::write(path, content).map_err(|error| format!("cannot write '{}': {error}", path.display()))
}

/// Puts `block` into the rc file, replacing an earlier tea block. Returns
/// whether the file changed.
fn ensure_block(rc: &Path, block: &str) -> Result<bool, String> {
    let existing = match fs::read_to_string(rc) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(format!("cannot read '{}': {error}", rc.display())),
    };
    let updated = match (existing.find(START_MARK), existing.find(END_MARK)) {
        (Some(start), Some(end)) if end > start => {
            let end = end + END_MARK.len();
            let end = if existing[end..].starts_with('\n') {
                end + 1
            } else {
                end
            };
            format!("{}{}{}", &existing[..start], block, &existing[end..])
        }
        _ => {
            let mut text = existing.clone();
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(block);
            text
        }
    };
    if updated == existing {
        return Ok(false);
    }
    write_file(rc, &updated)?;
    Ok(true)
}

const BASH: &str = r#"# bash completion for tea (generated by `tea completions bash`).
#
# Install:  tea completions bash
#
# commands: new init check run infuse steep brew flavors build test pytest fmt
#           lint clean install doctor gc repl add remove sync lock update upgrade
#           completions help
# options:  --json --color --no-color --verbose --quiet -o --output
#           --runtime-lib --no-cache --flavor --merge --show --force --check
#           --dry-run --no-sync --beta --no-echo --no-banner --target --no-ui
#           --stats --use-hydro-semantics -c -i --help -h --version -V

_tea() {
    local cur prev commands options
    COMPREPLY=()
    cur="${COMP_WORDS[COMP_CWORD]}"
    prev="${COMP_WORDS[COMP_CWORD-1]}"
    commands="new init check run infuse steep brew flavors build test pytest fmt lint find clean install doctor gc repl add remove sync lock update upgrade completions help"
    options="--json --color --no-color --verbose --quiet --flavor --merge --show --no-echo --no-banner --no-ui --stats --use-hydro-semantics --dry-run --no-sync --beta --force --check --help -h --version -V"

    case "$prev" in
        --color)
            COMPREPLY=( $(compgen -W "auto always never" -- "$cur") )
            return 0
            ;;
        -o|--output|--runtime-lib|--target)
            COMPREPLY=( $(compgen -f -- "$cur") )
            return 0
            ;;
        --flavor|--merge|--flavor=*|--merge=*)
            COMPREPLY=( $(compgen -f -- "$cur") )
            return 0
            ;;
    esac

    if [ "$COMP_CWORD" -eq 1 ]; then
        COMPREPLY=( $(compgen -W "$commands -c -i --help -h --version -V" -- "$cur") )
        return 0
    fi

    case "${COMP_WORDS[1]}" in
        completions)
            COMPREPLY=( $(compgen -W "bash zsh fish" -- "$cur") )
            return 0
            ;;
        help)
            COMPREPLY=( $(compgen -W "$commands" -- "$cur") )
            return 0
            ;;
        new|init)
            COMPREPLY=( $(compgen -W "--force --plain" -- "$cur") )
            COMPREPLY+=( $(compgen -d -- "$cur") )
            return 0
            ;;
        build|brew)
            COMPREPLY=( $(compgen -W "$options -o --output --runtime-lib --no-cache --flavor --no-ui --use-hydro-semantics" -- "$cur") )
            return 0
            ;;
        infuse)
            COMPREPLY=( $(compgen -W "$options --no-ui --stats --use-hydro-semantics" -- "$cur") )
            COMPREPLY+=( $(compgen -f -- "$cur") )
            return 0
            ;;
        steep)
            COMPREPLY=( $(compgen -W "$options --flavor --merge --show --use-hydro-semantics" -- "$cur") )
            COMPREPLY+=( $(compgen -f -- "$cur") )
            return 0
            ;;
        flavors)
            COMPREPLY=( $(compgen -W "--verbose --quiet" -- "$cur") )
            return 0
            ;;
        run)
            COMPREPLY=( $(compgen -W "--use-hydro-semantics --help" -- "$cur") )
            COMPREPLY+=( $(compgen -f -- "$cur") )
            return 0
            ;;
        infuse)
            COMPREPLY=( $(compgen -f -- "$cur") )
            return 0
            ;;
        fmt)
            COMPREPLY=( $(compgen -W "$options --check" -- "$cur") )
            return 0
            ;;
        clean)
            COMPREPLY=( $(compgen -W "--dry-run" -- "$cur") )
            return 0
            ;;
        install)
            COMPREPLY=( $(compgen -W "--target --verbose --quiet" -- "$cur") )
            COMPREPLY+=( $(compgen -f -- "$cur") )
            return 0
            ;;
        repl)
            COMPREPLY=( $(compgen -W "$options --no-echo --no-banner" -- "$cur") )
            return 0
            ;;
        doctor)
            COMPREPLY=( $(compgen -W "--json --no-color" -- "$cur") )
            return 0
            ;;
        update)
            COMPREPLY=( $(compgen -W "--dry-run --no-sync --verbose --quiet" -- "$cur") )
            return 0
            ;;
        upgrade)
            COMPREPLY=( $(compgen -W "--beta --check --version --force --dry-run --verbose --quiet" -- "$cur") )
            return 0
            ;;
        add|remove|sync|lock)
            # all arguments are forwarded verbatim to uv
            return 0
            ;;
        pytest)
            COMPREPLY=( $(compgen -W "$options -q -x -k --maxfail" -- "$cur") )
            return 0
            ;;
    esac

    if [[ "$cur" == -* ]]; then
        COMPREPLY=( $(compgen -W "$options" -- "$cur") )
        return 0
    fi
    if [[ "$cur" != "" ]]; then
        COMPREPLY=( $(compgen -f -- "$cur") )
    fi
    return 0
}

complete -F _tea tea
"#;

const ZSH: &str = r#"#compdef tea
# zsh completion for tea (generated by `tea completions zsh`).
#
# Install: tea completions zsh
#
# commands: new init check run infuse steep brew flavors build test pytest fmt
#           lint clean install doctor gc repl add remove sync lock update upgrade
#           completions help
# options:  --json --color --no-color --verbose --quiet -o --output
#           --runtime-lib --no-cache --flavor --merge --show --force --check
#           --dry-run --no-sync --beta --no-echo --no-banner --target --no-ui
#           --stats --use-hydro-semantics -c -i --help -h --version -V

_tea() {
    local -a commands options
    commands=(
        'new:create a project directory with a minimal scaffold'
        'init:scaffold a project in an existing directory'
        'check:parse and type-check only'
        'run:run through uv (compatibility mode)'
        'infuse:compile with the Hydro JIT and run'
        'steep:profile a JIT run into .tea/flavors/NAME.json'
        'brew:AOT build with an optional flavor'
        'flavors:list stored flavors'
        'repl:run a persistent interpreter session'
        'gc:run and report GC statistics'
        'build:compile and link a native executable'
        'test:run test_*.py / *_test.py files'
        'pytest:run pytest-style tests, one process per file'
        'fmt:strip trailing whitespace and fix the final newline'
        'lint:type-check every .py file in the given paths'
        'clean:remove .tea/cache and target/tea-tmp'
        'install:validate and unpack a wheel into site-packages'
        'doctor:report toolchain and environment status'
        'add:add dependencies with uv'
        'remove:remove dependencies with uv'
        'sync:sync the environment with uv'
        'lock:update the lockfile with uv'
        'update:upgrade project dependencies and sync'
        'find:search the API of an installed Python package'
        'upgrade:upgrade the tea binary itself'
        'completions:install shell completions'
        'help:show help'
    )
    options=(--json --color --no-color --verbose --quiet --flavor --merge --show --no-echo --no-banner --target --no-ui --stats --use-hydro-semantics --dry-run --no-sync --beta --force --check --help -h --version -V)

    if (( CURRENT == 2 )); then
        _describe -t commands 'tea command' commands
        return
    fi

    case $words[2] in
        completions)
            _values 'shell' bash zsh fish
            return
            ;;
        help)
            _describe -t commands 'tea command' commands
            return
            ;;
        new|init)
            _arguments \
                '--force[overwrite existing non-empty files]' \
                '--plain[write the minimal Python scaffold instead of Hydro Semantics]' \
                '*:directory:_files -/'
            return
            ;;
        build|brew)
            _arguments \
                '--no-cache[do not read or write the build cache]' \
                '(-o --output)'{-o,--output}'[output path]:output path:_files' \
                '--runtime-lib[path to libhydro_runtime.a]:runtime library:_files' \
                '--flavor[use hot functions from .tea/flavors/NAME.json]:flavor name:_files' \
                '--json[print diagnostics as a JSON array]' \
                '--color[colorize diagnostics]:when:(auto always never)' \
                '--no-color[disable colors]' \
                '--no-ui[disable the live progress UI]' \
                '--use-hydro-semantics[compile with Hydro project semantics]' \
                '*:source file:_files'
            return
            ;;
        infuse)
            _arguments \
                '--stats[print run statistics after the program exits]' \
                '--no-ui[disable the live progress UI and JIT banner]' \
                '--interpret[run the IR interpreter instead of the JIT]' \
                '--use-hydro-semantics[compile with Hydro project semantics]' \
                '--json[print diagnostics as a JSON array]' \
                '--color[colorize diagnostics]:when:(auto always never)' \
                '--no-color[disable colors]' \
                '*:source file:_files'
            return
            ;;
        steep)
            _arguments \
                '--flavor[flavor to record]:flavor name:_files' \
                '--merge[merge an existing flavor into the target]:flavor name:_files' \
                '--show[print the hottest functions]' \
                '--use-hydro-semantics[compile with Hydro project semantics]' \
                '--json[print diagnostics as a JSON array]' \
                '--color[colorize diagnostics]:when:(auto always never)' \
                '--no-color[disable colors]' \
                '*:source file:_files'
            return
            ;;
        flavors)
            _arguments '--quiet[suppress non-error status output]' '--verbose[extra detail]'
            return
            ;;
        run)
            _arguments \
                '--use-hydro-semantics[run through the Hydro engine with Hydro semantics]' \
                '*:file:_files'
            return
            ;;
        fmt)
            _arguments \
                '--check[report files that need formatting, do not write]' \
                '--json[print diagnostics as a JSON array]' \
                '--color[colorize diagnostics]:when:(auto always never)' \
                '--no-color[disable colors]' \
                '*:path:_files -/'
            return
            ;;
        clean)
            _arguments '--dry-run[report what would be removed]'
            return
            ;;
        install)
            _arguments \
                '--target[install into this site-packages directory]:target directory:_files -/' \
                '--verbose[report the target and installed file count]' \
                '--quiet[suppress non-error status output]' \
                '*:wheel:_files -g "*.whl"'
            return
            ;;
        repl)
            _arguments \
                '--no-echo[do not echo expression values]' \
                '--no-banner[do not print the version banner]' \
                '--quiet[suppress the banner and prompts]' \
                '--use-hydro-semantics[compile with Hydro project semantics]' \
                '--json[print diagnostics as a JSON array]' \
                '--color[colorize diagnostics]:when:(auto always never)' \
                '--no-color[disable colors]'
            return
            ;;
        doctor)
            _arguments '--json[print the report as one JSON object]' '--no-color[disable colors]'
            return
            ;;
        update)
            _arguments \
                '--dry-run[report the version changes without writing the lockfile]' \
                '--no-sync[update the lockfile but do not sync the environment]' \
                '--verbose[print extra status]' \
                '--quiet[suppress non-error status output]' \
                '*:package:'
            return
            ;;
        upgrade)
            _arguments \
                '--beta[also consider prereleases]' \
                '--check[report whether an update exists]' \
                '--version[install a specific release tag]:tag:' \
                '--force[reinstall or allow a downgrade]' \
                '--dry-run[report the planned update without downloading]' \
                '--verbose[print extra status]' \
                '--quiet[suppress non-error status output]'
            return
            ;;
        add|remove|sync|lock)
            # all arguments are forwarded verbatim to uv
            _files
            return
            ;;
        pytest)
            _arguments \
                '-q[quiet: one character per test]' \
                '-x[stop after the first failure]' \
                '--maxfail=[stop after N failures]:count:' \
                '-k=[only run tests matching EXPR]:expression:' \
                '--json[print the aggregated result as JSON]' \
                '--use-hydro-semantics[compile tests with Hydro project semantics]' \
                '*:path:_files'
            return
            ;;
        check|infuse|gc|test)
            _arguments \
                '--use-hydro-semantics[compile with Hydro project semantics]' \
                '--json[print diagnostics as a JSON array]' \
                '--color[colorize diagnostics]:when:(auto always never)' \
                '--no-color[disable colors]' \
                '*:path:_files'
            return
            ;;
    esac

    _values 'option' $options
}

if [ "$funcstack[1]" = "_tea" ]; then
    _tea "$@"
else
    compdef _tea tea
fi
"#;

const FISH: &str = r#"# fish completion for tea (generated by `tea completions fish`).
#
# Install: tea completions fish
#
# commands: new init check run infuse steep brew flavors build test pytest fmt
#           lint clean install doctor gc repl add remove sync lock update upgrade
#           completions help
# options:  --json --color --no-color --verbose --quiet -o --output
#           --runtime-lib --no-cache --flavor --merge --show --force --check
#           --dry-run --no-sync --beta --no-echo --no-banner --target --no-ui
#           --stats --use-hydro-semantics -c -i --help -h --version -V

# Only the completions below are offered; tea takes explicit paths.
complete -c tea -f

set -l hydro_commands new init check run infuse steep brew flavors build test pytest fmt lint find clean install doctor gc repl add remove sync lock update upgrade completions help

complete -c tea -n "not __fish_seen_subcommand_from $hydro_commands" -a new -d 'create a project directory with a minimal scaffold'
complete -c tea -n "not __fish_seen_subcommand_from $hydro_commands" -a init -d 'scaffold a project in an existing directory'
complete -c tea -n "not __fish_seen_subcommand_from $hydro_commands" -a check -d 'parse and type-check only'
complete -c tea -n "not __fish_seen_subcommand_from $hydro_commands" -a run -d 'run through uv (compatibility mode)'
complete -c tea -n "not __fish_seen_subcommand_from $hydro_commands" -a infuse -d 'compile with the Hydro JIT and run'
complete -c tea -n "not __fish_seen_subcommand_from $hydro_commands" -a steep -d 'profile a JIT run into a flavor'
complete -c tea -n "not __fish_seen_subcommand_from $hydro_commands" -a brew -d 'AOT build with an optional flavor'
complete -c tea -n "not __fish_seen_subcommand_from $hydro_commands" -a flavors -d 'list stored flavors'
complete -c tea -n "not __fish_seen_subcommand_from $hydro_commands" -a repl -d 'run a persistent interpreter session'
complete -c tea -n "not __fish_seen_subcommand_from $hydro_commands" -a gc -d 'run and report GC statistics'
complete -c tea -n "not __fish_seen_subcommand_from $hydro_commands" -a build -d 'compile and link a native executable'
complete -c tea -n "not __fish_seen_subcommand_from $hydro_commands" -a test -d 'run test_*.py / *_test.py files'
complete -c tea -n "not __fish_seen_subcommand_from $hydro_commands" -a pytest -d 'run pytest-style tests, one process per file'
complete -c tea -n "not __fish_seen_subcommand_from $hydro_commands" -a fmt -d 'strip trailing whitespace and fix the final newline'
complete -c tea -n "not __fish_seen_subcommand_from $hydro_commands" -a lint -d 'type-check every .py file in the given paths'
complete -c tea -n "not __fish_seen_subcommand_from $hydro_commands" -a clean -d 'remove .tea/cache and target/tea-tmp'
complete -c tea -n "not __fish_seen_subcommand_from $hydro_commands" -a install -d 'validate and unpack a wheel into site-packages'
complete -c tea -n "not __fish_seen_subcommand_from $hydro_commands" -a doctor -d 'report toolchain and environment status'
complete -c tea -n "not __fish_seen_subcommand_from $hydro_commands" -a add -d 'add dependencies with uv'
complete -c tea -n "not __fish_seen_subcommand_from $hydro_commands" -a remove -d 'remove dependencies with uv'
complete -c tea -n "not __fish_seen_subcommand_from $hydro_commands" -a sync -d 'sync the environment with uv'
complete -c tea -n "not __fish_seen_subcommand_from $hydro_commands" -a lock -d 'update the lockfile with uv'
complete -c tea -n "not __fish_seen_subcommand_from $hydro_commands" -a update -d 'upgrade project dependencies and sync'
complete -c tea -n "not __fish_seen_subcommand_from $hydro_commands" -a find -d 'search the API of an installed Python package'
complete -c tea -n "not __fish_seen_subcommand_from $hydro_commands" -a upgrade -d 'upgrade the tea binary itself'
complete -c tea -n "not __fish_seen_subcommand_from $hydro_commands" -a completions -d 'install shell completions'
complete -c tea -n "not __fish_seen_subcommand_from $hydro_commands" -a help -d 'show help'

complete -c tea -s h -l help -d 'show help'
complete -c tea -s V -l version -d 'show the version'
complete -c tea -l verbose -d 'print phase timings, cache decisions and version details'
complete -c tea -l quiet -d 'suppress non-error status output'

complete -c tea -n "__fish_seen_subcommand_from completions" -a 'bash zsh fish' -d 'shell'
complete -c tea -n "__fish_seen_subcommand_from help" -a "$hydro_commands"

complete -c tea -n "__fish_seen_subcommand_from new init" -l force -d 'overwrite existing non-empty files'
complete -c tea -n "__fish_seen_subcommand_from new init" -l plain -d 'write the minimal Python scaffold instead of Hydro Semantics'
complete -c tea -n "__fish_seen_subcommand_from new init" -F

complete -c tea -n "__fish_seen_subcommand_from check infuse gc test lint fmt build brew" -l json -d 'print diagnostics as a JSON array'
complete -c tea -n "__fish_seen_subcommand_from check infuse gc test lint fmt build brew" -l color -r -a 'auto always never' -d 'colorize diagnostics'
complete -c tea -n "__fish_seen_subcommand_from check infuse gc test lint fmt build brew" -l no-color -d 'disable colors'
complete -c tea -n "__fish_seen_subcommand_from check infuse gc test" -l use-hydro-semantics -d 'compile with Hydro project semantics'
complete -c tea -n "__fish_seen_subcommand_from check infuse gc test lint fmt build brew" -F

complete -c tea -n "__fish_seen_subcommand_from fmt" -l check -d 'report files that need formatting, do not write'

complete -c tea -n "__fish_seen_subcommand_from install" -l target -r -F -d 'install into this site-packages directory'
complete -c tea -n "__fish_seen_subcommand_from install" -F

complete -c tea -n "__fish_seen_subcommand_from repl" -l no-echo -d 'do not echo expression values'
complete -c tea -n "__fish_seen_subcommand_from repl" -l no-banner -d 'do not print the version banner'
complete -c tea -n "__fish_seen_subcommand_from repl" -l quiet -d 'suppress the banner and prompts'

complete -c tea -n "__fish_seen_subcommand_from build brew" -s o -l output -r -F -d 'output path'
complete -c tea -n "__fish_seen_subcommand_from build brew" -l runtime-lib -r -F -d 'path to libhydro_runtime.a'
complete -c tea -n "__fish_seen_subcommand_from build brew" -l no-cache -d 'do not read or write the build cache'
complete -c tea -n "__fish_seen_subcommand_from build brew" -l flavor -r -F -d 'use hot functions from a flavor'
complete -c tea -n "__fish_seen_subcommand_from build brew" -l no-ui -d 'disable the live progress UI'
complete -c tea -n "__fish_seen_subcommand_from build brew" -l use-hydro-semantics -d 'compile with Hydro project semantics'
complete -c tea -n "__fish_seen_subcommand_from infuse" -l stats -d 'print run statistics after the program exits'
complete -c tea -n "__fish_seen_subcommand_from infuse" -l no-ui -d 'disable the live progress UI and JIT banner'
complete -c tea -n "__fish_seen_subcommand_from infuse" -l interpret -d 'run the IR interpreter instead of the JIT'
complete -c tea -n "__fish_seen_subcommand_from steep" -l flavor -r -F -d 'flavor to record'
complete -c tea -n "__fish_seen_subcommand_from steep" -l merge -r -F -d 'merge an existing flavor into the target'
complete -c tea -n "__fish_seen_subcommand_from steep" -l show -d 'print the hottest functions'
complete -c tea -n "__fish_seen_subcommand_from steep" -l use-hydro-semantics -d 'compile with Hydro project semantics'
complete -c tea -n "__fish_seen_subcommand_from run" -l use-hydro-semantics -d 'run through the Hydro engine with Hydro semantics'
complete -c tea -n "__fish_seen_subcommand_from repl" -l use-hydro-semantics -d 'compile with Hydro project semantics'
complete -c tea -n "__fish_seen_subcommand_from pytest" -l use-hydro-semantics -d 'compile tests with Hydro project semantics'
complete -c tea -n "__fish_seen_subcommand_from run infuse" -F

complete -c tea -n "__fish_seen_subcommand_from clean" -l dry-run -d 'report what would be removed'

complete -c tea -n "__fish_seen_subcommand_from doctor" -l json -d 'print the report as one JSON object'
complete -c tea -n "__fish_seen_subcommand_from doctor" -l no-color -d 'disable colors'

complete -c tea -n "__fish_seen_subcommand_from update" -l dry-run -d 'report the changes without writing the lockfile'
complete -c tea -n "__fish_seen_subcommand_from update" -l no-sync -d 'update the lockfile but do not sync the environment'
complete -c tea -n "__fish_seen_subcommand_from update" -l verbose -d 'print extra status'
complete -c tea -n "__fish_seen_subcommand_from update" -l quiet -d 'suppress non-error status output'

complete -c tea -n "__fish_seen_subcommand_from upgrade" -l beta -d 'also consider prereleases'
complete -c tea -n "__fish_seen_subcommand_from upgrade" -l check -d 'report whether an update exists'
complete -c tea -n "__fish_seen_subcommand_from upgrade" -l version -r -d 'install a specific release tag'
complete -c tea -n "__fish_seen_subcommand_from upgrade" -l force -d 'reinstall or allow a downgrade'
complete -c tea -n "__fish_seen_subcommand_from upgrade" -l dry-run -d 'report the planned update without downloading'
complete -c tea -n "__fish_seen_subcommand_from upgrade" -l verbose -d 'print extra status'
complete -c tea -n "__fish_seen_subcommand_from upgrade" -l quiet -d 'suppress non-error status output'

complete -c tea -n "__fish_seen_subcommand_from add remove sync lock" -F
"#;

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = env::temp_dir().join(format!("tea-completions-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn locations(home: &Path) -> Locations {
        Locations {
            home: home.to_path_buf(),
            xdg_data: None,
            xdg_config: None,
            zdotdir: None,
        }
    }

    #[test]
    fn zsh_install_is_idempotent_and_keeps_existing_rc_content() {
        let home = temp("zsh");
        fs::write(home.join(".zshrc"), "export A=1").unwrap();
        let first = install("zsh", "script", &locations(&home)).unwrap();
        assert!(first.contains("updated"), "{first}");
        let rc = fs::read_to_string(home.join(".zshrc")).unwrap();
        assert!(rc.starts_with("export A=1\n"), "{rc}");
        assert_eq!(rc.matches(START_MARK).count(), 1);
        let second = install("zsh", "script", &locations(&home)).unwrap();
        assert!(second.contains("already set up"), "{second}");
        assert_eq!(fs::read_to_string(home.join(".zshrc")).unwrap(), rc);
        assert!(home.join(".local/share/tea/completions/_tea").is_file());
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn fish_install_needs_no_rc_edit() {
        let home = temp("fish");
        install("fish", "script", &locations(&home)).unwrap();
        assert!(home.join(".config/fish/completions/tea.fish").is_file());
        assert!(!home.join(".bashrc").exists());
        let _ = fs::remove_dir_all(&home);
    }
}
