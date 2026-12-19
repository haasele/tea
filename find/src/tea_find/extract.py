"""Extraction of a package's public API in a subprocess (timeout, no partial results)."""
from __future__ import annotations

import json
import os
import subprocess
import sys
from dataclasses import dataclass, field
from pathlib import Path

from .model import Entry

DEFAULT_TIMEOUT = 120.0
_WORKER = Path(__file__).with_name("extract_worker.py")
_MARKER = "\x00TEA-FIND-RESULT\x00"


class ExtractError(Exception):
    """Raised with a user-facing message when a package cannot be extracted."""


@dataclass
class Extraction:
    package: str
    version: str
    entries: list[Entry] = field(default_factory=list)
    warnings: list[str] = field(default_factory=list)


def _run(package: str, extra: list[str], python: str | None, timeout: float) -> dict:
    if not package or any(not part.isidentifier() for part in package.split(".")):
        raise ExtractError(f"'{package}' is not a valid package name")
    python = python or os.environ.get("PYFIND_PYTHON") or sys.executable
    # `-c` + runpy keeps the worker's own directory off sys.path (no stdlib shadowing).
    command = [python, "-c", "import runpy, sys; sys.argv = sys.argv[1:]; "
               "sys.exit(runpy.run_path(sys.argv[0], run_name='__main__')) ",
               str(_WORKER), package, *extra]
    try:
        done = subprocess.run(command, capture_output=True, text=True, timeout=timeout)
    except subprocess.TimeoutExpired:
        raise ExtractError(f"importing '{package}' timed out after {timeout:g}s") from None
    except OSError as error:
        raise ExtractError(f"cannot start Python '{python}': {error}") from None
    if done.returncode != 0 or _MARKER not in done.stdout:
        detail = (done.stderr or "").strip().splitlines()
        message = detail[-1] if detail else f"extraction exited with status {done.returncode}"
        raise ExtractError(message)
    try:
        return json.loads(done.stdout.split(_MARKER, 1)[1])
    except json.JSONDecodeError as error:
        raise ExtractError(f"unreadable extraction output: {error}") from None


def installed_version(package: str, python: str | None = None, timeout: float = 30.0) -> str:
    return _run(package, ["--version"], python, timeout)["version"]


def extract_package(package: str, python: str | None = None, timeout: float = DEFAULT_TIMEOUT) -> Extraction:
    data = _run(package, [], python, timeout)
    return Extraction(package, data["version"], [Entry.from_dict(e) for e in data["entries"]],
                      data.get("warnings", []))
