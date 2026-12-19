"""Command line: `tea-find index <pkg>`, `tea-find <pkg> "<query>" [--print]`, `tea-find <pkg>` (TUI)."""
from __future__ import annotations

import argparse
import os
import sys
from pathlib import Path
from typing import Callable

from .embed import FastEmbedder, entry_text
from .extract import DEFAULT_TIMEOUT, ExtractError, extract_package, installed_version
from .search import Searcher
from .snippet import make_snippet
from .store import Store, db_path, envs_dir, home

SEMANTIC_NOTE = ("tea find: semantic search unavailable (embedding model not downloaded or fastembed "
                 "missing); showing lexical results only")


def private_env_python(package: str) -> str | None:
    """The interpreter of `~/.local/tea/envs/<package>` when that environment exists."""
    for rel in ("bin/python", "Scripts/python.exe"):
        candidate = envs_dir() / package / rel
        if candidate.is_file():
            return str(candidate)
    return None


def python_candidates(package: str, cwd: Path | None = None) -> list[str]:
    """Interpreters to try, best first: PYFIND_PYTHON alone; otherwise an activated virtualenv, the
    nearest project `.venv`, the private environment of the package, the running interpreter."""
    explicit = os.environ.get("PYFIND_PYTHON")
    if explicit:
        return [explicit]
    found: list[str] = []
    envs = []
    active = os.environ.get("VIRTUAL_ENV")
    if active:
        envs.append(Path(active))
    here = (cwd or Path.cwd()).resolve()
    envs += [d / ".venv" for d in (here, *here.parents)]
    for env in envs:
        for rel in ("bin/python", "Scripts/python.exe"):
            if (env / rel).is_file():
                found.append(str(env / rel))
                break
        if found:
            break
    private = private_env_python(package)
    if private:
        found.append(private)
    found.append(sys.executable)
    return list(dict.fromkeys(found))


def default_python(cwd: Path | None = None) -> str:
    return python_candidates("", cwd)[0]


def install_private(package: str) -> str:
    """Creates `~/.local/tea/envs/<package>` with uv and installs the package; returns its python."""
    import shutil
    import subprocess

    uv = shutil.which("uv")
    if uv is None:
        raise ExtractError("`uv` is needed to install packages (https://docs.astral.sh/uv/)")
    env = envs_dir() / package
    env.parent.mkdir(parents=True, exist_ok=True)
    for command in ([uv, "venv", "--quiet", str(env)],
                    [uv, "pip", "install", "--quiet", "--python", str(env / "bin" / "python"), package]):
        done = subprocess.run(command, capture_output=True, text=True)
        if done.returncode != 0:
            shutil.rmtree(env, ignore_errors=True)
            detail = (done.stderr or done.stdout).strip().splitlines()
            raise ExtractError(f"installing '{package}' failed: {detail[-1] if detail else done.returncode}")
    return str(env / "bin" / "python")


def resolve_python(package: str, args, installer, confirm, log) -> tuple[str, str]:
    """(interpreter, installed version) of the first environment that has `package`; offers a private
    install when none has."""
    candidates = python_candidates(package) if not args.python else [args.python]
    last: ExtractError | None = None
    for python in candidates:
        try:
            return python, installed_version(package, python=python, timeout=min(args.timeout, 60.0))
        except ExtractError as error:
            if "not installed" not in str(error):
                raise
            last = error
    question = f"'{package}' is not installed. Install it into a private environment (~/.local/tea/envs/{package})?"
    if args.install or confirm(question):
        log(f"installing {package} ...")
        python = installer(package)
        return python, installed_version(package, python=python, timeout=min(args.timeout, 60.0))
    raise ExtractError(f"{last}\nhint: run `tea find {package} --install` to install it into a private environment, "
                       f"or activate the project's virtualenv") from None


def ensure_index(package: str, embedder, python: str | None, timeout: float, log=lambda m: None,
                 version: str | None = None) -> Store:
    """Opens the index for the installed version, (re)building it when missing or stale."""
    base = home()
    version = version or installed_version(package, python=python, timeout=min(timeout, 60.0))
    path = db_path(base, package, version)
    if not path.exists():
        log(f"indexing {package} {version} ...")
        result = extract_package(package, python=python, timeout=timeout)
        vectors = None
        if embedder is not None:
            try:
                vectors = embedder.embed([entry_text(e) for e in result.entries]) if result.entries else None
            except Exception:
                vectors = None
        Store.build(path, package, result.version, result.entries, vectors,
                    embedder.name if vectors is not None else None)
        for stale in base.glob(f"{package}-*.db"):
            if stale != path:
                stale.unlink(missing_ok=True)
        for warning in result.warnings:
            log(f"warning: {warning}")
        log(f"indexed {len(result.entries)} public entries")
    return Store(path)


def _ask(question: str) -> bool:
    if not (sys.stdin.isatty() and sys.stderr.isatty()):
        return False
    print(f"{question} [y/N] ", end="", file=sys.stderr, flush=True)
    return sys.stdin.readline().strip().lower() in ("y", "yes")


def _format_hits(hits, with_snippet: bool) -> str:
    lines: list[str] = []
    for n, hit in enumerate(hits, start=1):
        first = next((l.strip() for l in hit.entry.doc.splitlines() if l.strip()), "")
        lines.append(f"{n}. {hit.entry.path}{hit.entry.signature}  [{hit.entry.kind}]")
        if first:
            lines.append(f"   {first}")
    if with_snippet and hits:
        lines.append("")
        lines.append(make_snippet(hits[0].entry))
    return "\n".join(lines)


def _parser() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser(prog="tea find", description="Search the public API of an installed Python package.")
    p.add_argument("--python", help="interpreter that has the package installed (default: PYFIND_PYTHON or this one)")
    p.add_argument("--timeout", type=float, default=DEFAULT_TIMEOUT, help="seconds allowed for importing the package")
    p.add_argument("--limit", type=int, default=10, help="results for --print")
    p.add_argument("-p", "--print", dest="print_", action="store_true", help="print top results instead of opening the UI")
    p.add_argument("--snippet", action="store_true", help="with --print: also print a snippet for the top result")
    p.add_argument("--install", action="store_true",
                   help="install a package that is not found into a private environment under ~/.local/tea/envs")
    p.add_argument("words", nargs="*", help='`index <package>` or `<package> ["<query>"]`')
    return p


def main(argv: list[str] | None = None,
         embedder_loader: Callable = FastEmbedder.try_load,
         run_tui: Callable | None = None,
         installer: Callable = install_private,
         confirm: Callable | None = None) -> int:
    args = _parser().parse_args(sys.argv[1:] if argv is None else argv)
    words = args.words

    def err(message: str) -> None:
        print(message, file=sys.stderr)

    if not words:
        err("usage: tea find index <package> | tea find <package> [\"<query>\"] [--print]")
        return 2
    indexing = words[0] == "index"
    if indexing and len(words) != 2:
        err("usage: tea find index <package>")
        return 2
    package = words[1] if indexing else words[0]
    query = " ".join(words[1:]) if not indexing else ""
    embedder = embedder_loader()
    try:
        args.python, version = resolve_python(package, args, installer, confirm or _ask, err)
        store = ensure_index(package, embedder, args.python, args.timeout, log=err, version=version)
    except ExtractError as error:
        err(f"tea find: {error}")
        return 1
    if indexing:
        print(f"{package} {store.meta['version']}: {store.meta['count']} entries ({store.path})")
        return 0
    searcher = Searcher(store, embedder)
    if args.print_:
        hits = searcher.search(query, limit=max(1, args.limit))
        if not searcher.semantic_available and query.strip():
            err(SEMANTIC_NOTE)
        if hits:
            print(_format_hits(hits, args.snippet))
        return 0
    if run_tui is None:
        from .tui import run as run_tui  # imported lazily: textual is only needed here
    return run_tui(searcher, package, query=query,
                   semantic_note=None if searcher.semantic_available else SEMANTIC_NOTE)


if __name__ == "__main__":
    sys.exit(main())
