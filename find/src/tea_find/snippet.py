"""Copyable snippets: docstring `>>>` examples first, otherwise generated from the signature."""
from __future__ import annotations

import re

from .model import Entry


def _doctest_example(doc: str) -> str | None:
    """The first `>>>` block of a docstring as plain code (expected output dropped)."""
    lines: list[str] = []
    in_block = False
    for raw in doc.splitlines():
        line = raw.strip("\r")
        stripped = line.lstrip()
        if stripped.startswith(">>> "):
            lines.append(stripped[4:])
            in_block = True
        elif stripped == ">>>":
            in_block = True
        elif in_block and stripped.startswith("... "):
            lines.append(stripped[4:])
        elif in_block and stripped == "...":
            lines.append("")
        elif in_block and not stripped:
            break
        # anything else inside a block is expected output: skipped
    code = "\n".join(lines).rstrip()
    return code or None


def _snake(name: str) -> str:
    return re.sub(r"(?<!^)(?=[A-Z])", "_", name).lower()


def make_snippet(entry: Entry) -> str:
    example = _doctest_example(entry.doc)
    if example:
        return example
    parts = entry.path.split(".")
    if entry.kind == "class":
        target, prefix = entry.path, f"{_snake(parts[-1])} = "
    elif entry.kind == "method":
        target, prefix = f"{_snake(parts[-2])}.{parts[-1]}", "result = "
    else:
        target, prefix = entry.path, "result = "
    lines: list[str] = []
    for p in entry.params:
        if p.kind in ("var_positional", "var_keyword"):
            continue
        if p.required and p.kind == "positional_only":
            lines.append(f"    ...,  # {p.name}")
        elif p.required:
            lines.append(f"    {p.name}=...,")
        else:
            lines.append(f"    # {p.name}={p.default},")
    if not lines:
        return f"{prefix}{target}()"
    return f"{prefix}{target}(\n" + "\n".join(lines) + "\n)"
