"""SQLite storage: entries, FTS5 index, embedding vectors and version metadata."""
from __future__ import annotations

import json
import os
import re
import sqlite3
from pathlib import Path

import numpy as np

from .model import Entry

SCHEMA = """
CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE entries (id INTEGER PRIMARY KEY, path TEXT NOT NULL, kind TEXT NOT NULL,
                      signature TEXT NOT NULL, doc TEXT NOT NULL, params TEXT NOT NULL);
CREATE VIRTUAL TABLE fts USING fts5(words, doc, tokenize='unicode61');
CREATE TABLE vectors (id INTEGER PRIMARY KEY, vec BLOB NOT NULL);
"""

_CAMEL = re.compile(r"[A-Z]+(?![a-z])|[A-Z]?[a-z]+|\d+")


def tea_home() -> Path:
    """Root of everything tea keeps for itself: `~/.local/tea` (override: TEA_HOME)."""
    override = os.environ.get("TEA_HOME")
    return Path(override) if override else Path.home() / ".local" / "tea"


def home() -> Path:
    """Index directory: `<tea home>/find` (override: PYFIND_HOME)."""
    override = os.environ.get("PYFIND_HOME")
    return Path(override) if override else tea_home() / "find"


def envs_dir() -> Path:
    """Private environments for packages installed on request: `<tea home>/envs`."""
    return tea_home() / "envs"


def db_path(base: Path, package: str, version: str) -> Path:
    safe = re.sub(r"[^A-Za-z0-9._+-]", "_", version)
    return Path(base) / f"{package}-{safe}.db"


def split_words(path: str) -> list[str]:
    """`pkg.ContainerCollection.list_all` -> pkg, container, collection, list, all."""
    return [w.lower() for w in _CAMEL.findall(path)]


def query_terms(text: str) -> list[str]:
    """Lowercase alphanumeric terms; every FTS5 operator character is dropped."""
    return [t.lower() for t in re.findall(r"[A-Za-z0-9]+", text or "")]


class Store:
    def __init__(self, path: Path):
        self.path = Path(path)
        self._db = sqlite3.connect(self.path, check_same_thread=False)
        self.meta = dict(self._db.execute("SELECT key, value FROM meta"))

    # -- writing ------------------------------------------------------------------------------
    @classmethod
    def build(cls, path: Path, package: str, version: str, entries: list[Entry],
              vectors: np.ndarray | None = None, model: str | None = None) -> Path:
        """Writes a complete index next to `path` and moves it into place (no partial index)."""
        path = Path(path)
        path.parent.mkdir(parents=True, exist_ok=True)
        temp = path.with_name(path.name + ".tmp")
        for leftover in (temp, Path(str(temp) + "-journal")):
            leftover.unlink(missing_ok=True)
        try:
            if vectors is not None and len(vectors) != len(entries):
                raise ValueError(f"{len(vectors)} vectors for {len(entries)} entries")
            db = sqlite3.connect(temp)
            try:
                db.executescript(SCHEMA)
                db.executemany("INSERT INTO meta VALUES (?, ?)",
                               [("package", package), ("version", version), ("count", str(len(entries)))]
                               + ([("model", model)] if model else []))
                for i, entry in enumerate(entries, start=1):
                    db.execute("INSERT INTO entries VALUES (?, ?, ?, ?, ?, ?)",
                               (i, entry.path, entry.kind, entry.signature, entry.doc,
                                json.dumps([p.to_dict() for p in entry.params])))
                    db.execute("INSERT INTO fts(rowid, words, doc) VALUES (?, ?, ?)",
                               (i, " ".join(split_words(entry.path)), entry.doc))
                if vectors is not None:
                    db.executemany("INSERT INTO vectors VALUES (?, ?)",
                                   [(i, np.asarray(v, dtype="float32").tobytes())
                                    for i, v in enumerate(vectors, start=1)])
                db.commit()
            finally:
                db.close()
            os.replace(temp, path)
        except BaseException:
            for leftover in (temp, Path(str(temp) + "-journal")):
                leftover.unlink(missing_ok=True)
            raise
        return path

    def set_vectors(self, vectors: np.ndarray, model: str) -> None:
        count = int(self.meta.get("count", 0))
        if len(vectors) != count:
            raise ValueError(f"{len(vectors)} vectors for {count} entries")
        with self._db:
            self._db.execute("DELETE FROM vectors")
            self._db.executemany("INSERT INTO vectors VALUES (?, ?)",
                                 [(i, np.asarray(v, dtype="float32").tobytes())
                                  for i, v in enumerate(vectors, start=1)])
            self._db.execute("INSERT OR REPLACE INTO meta VALUES ('model', ?)", (model,))
        self.meta["model"] = model

    # -- reading ------------------------------------------------------------------------------
    @staticmethod
    def _entry(row) -> Entry:
        return Entry.from_dict({"path": row[1], "kind": row[2], "signature": row[3], "doc": row[4],
                                "params": json.loads(row[5])})

    def entry(self, entry_id: int) -> Entry:
        row = self._db.execute("SELECT * FROM entries WHERE id = ?", (entry_id,)).fetchone()
        if row is None:
            raise KeyError(entry_id)
        return self._entry(row)

    def all_entries(self) -> list[Entry]:
        return [self._entry(r) for r in self._db.execute("SELECT * FROM entries ORDER BY id")]

    def lexical(self, terms: list[str], limit: int = 50) -> list[tuple[int, float]]:
        """(entry id, score) best first; terms are quoted, so operators never reach FTS5."""
        terms = [t for t in terms if t]
        if not terms:
            return []
        match = " OR ".join(f'"{t}"*' for t in terms)
        rows = self._db.execute(
            "SELECT rowid, bm25(fts, 5.0, 1.0) FROM fts WHERE fts MATCH ? ORDER BY bm25(fts, 5.0, 1.0) LIMIT ?",
            (match, limit)).fetchall()
        return [(r[0], -r[1]) for r in rows]

    def vectors(self) -> tuple[list[int], np.ndarray] | None:
        rows = self._db.execute("SELECT id, vec FROM vectors ORDER BY id").fetchall()
        if not rows:
            return None
        return [r[0] for r in rows], np.vstack([np.frombuffer(r[1], dtype="float32") for r in rows])

    def close(self) -> None:
        self._db.close()
