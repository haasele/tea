"""Command line: `tea-find index <pkg>`, `tea-find <pkg> "<query>" [--print]`, `tea-find <pkg>` (TUI)."""
from __future__ import annotations

import argparse
import sys
from pathlib import Path
from typing import Callable

from .embed import FastEmbedder, entry_text
from .extract import DEFAULT_TIMEOUT, ExtractError, extract_package, installed_version
from .search import Searcher
from .snippet import make_snippet
from .store import Store, db_path, home

SEMANTIC_NOTE = ("tea find: semantic search unavailable (embedding model not downloaded or fastembed "
                 "missing); showing lexical results only")


def default_python(cwd: Path | None = None) -> str:
    """The interpreter whose environment holds the package: PYFIND_PYTHON, an activated venv,
    the nearest project `.venv`, else the interpreter running this tool."""
    import os

    explicit = os.environ.get("PYFIND_PYTHON")
    if explicit:
        return explicit
    candidates = []
    active = os.environ.get("VIRTUAL_ENV")
    if active:
        candidates.append(Path(active))
    here = (cwd or Path.cwd()).resolve()
    candidates += [d / ".venv" for d in (here, *here.parents)]
    for env in candidates:
        for rel in ("bin/python", "Scripts/python.exe"):
            if (env / rel).is_file():
                return str(env / rel)
    return sys.executable


def ensure_index(package: str, embedder, python: str | None, timeout: float, log=lambda m: None) -> Store:
    """Opens the index for the installed version, (re)building it when missing or stale."""
    base = home()
    version = installed_version(package, python=python, timeout=min(timeout, 60.0))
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
    p.add_argument("--print", dest="print_", action="store_true", help="print top results instead of opening the UI")
    p.add_argument("--snippet", action="store_true", help="with --print: also print a snippet for the top result")
    p.add_argument("words", nargs="*", help='`index <package>` or `<package> ["<query>"]`')
    return p


def main(argv: list[str] | None = None,
         embedder_loader: Callable = FastEmbedder.try_load,
         run_tui: Callable | None = None) -> int:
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
    args.python = args.python or default_python()
    try:
        store = ensure_index(package, embedder, args.python, args.timeout, log=err)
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
