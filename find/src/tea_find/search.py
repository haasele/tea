"""Two-stage search: lexical (FTS5 + aliases) answers instantly, embeddings re-rank, RRF merges."""
from __future__ import annotations

import threading
from dataclasses import dataclass

import numpy as np

from .aliases import expand_terms
from .embed import Embedder, entry_text
from .model import Entry
from .store import Store, query_terms

RRF_K = 60


@dataclass(frozen=True)
class Hit:
    id: int
    entry: Entry
    score: float


def rrf(rankings: list[list[int]], k: int = RRF_K) -> list[int]:
    """Reciprocal rank fusion of best-first id lists; ids ordered by fused score (ties: first seen)."""
    scores: dict[int, float] = {}
    for ranking in rankings:
        for rank, item in enumerate(ranking, start=1):
            scores[item] = scores.get(item, 0.0) + 1.0 / (k + rank)
    return sorted(scores, key=lambda item: -scores[item])


class Searcher:
    def __init__(self, store: Store, embedder: Embedder | None):
        self.store = store
        self.embedder = embedder
        self._matrix: tuple[list[int], np.ndarray] | None = None
        self._failed = False
        self._lock = threading.Lock()  # workers may start semantic stages concurrently

    # -- availability -------------------------------------------------------------------------
    @property
    def semantic_available(self) -> bool:
        return self.embedder is not None and not self._failed

    def _vectors(self) -> tuple[list[int], np.ndarray] | None:
        """Loads stored vectors, computing and persisting them on first use (once, thread-safe)."""
        with self._lock:
            return self._load_vectors()

    def _load_vectors(self) -> tuple[list[int], np.ndarray] | None:
        if self._matrix is not None:
            return self._matrix
        if not self.semantic_available:
            return None
        found = self.store.vectors()
        if found is None or self.store.meta.get("model") != self.embedder.name:
            try:
                entries = self.store.all_entries()
                self.store.set_vectors(self.embedder.embed([entry_text(e) for e in entries]), self.embedder.name)
            except Exception:
                self._failed = True
                return None
            found = self.store.vectors()
        self._matrix = found
        return found

    # -- stages -------------------------------------------------------------------------------
    def lexical(self, query: str, limit: int = 50) -> list[Hit]:
        terms = expand_terms(query_terms(query))
        return [Hit(i, self.store.entry(i), score) for i, score in self.store.lexical(terms, limit)]

    def semantic(self, query: str, limit: int = 50) -> list[Hit]:
        if not query_terms(query) or not self.semantic_available:
            return []
        vectors = self._vectors()
        if vectors is None:
            return []
        try:
            q = self.embedder.embed_query(query)
        except Exception:
            self._failed = True
            return []
        ids, matrix = vectors
        sims = matrix @ q
        order = np.argsort(-sims)[:limit]
        return [Hit(ids[i], self.store.entry(ids[i]), float(sims[i])) for i in order if sims[i] > 0]

    def fuse(self, *stages: list[Hit], limit: int = 20) -> list[Hit]:
        by_id = {h.id: h for stage in stages for h in stage}
        merged = rrf([[h.id for h in stage] for stage in stages])
        scores: dict[int, float] = {}
        for stage in stages:
            for rank, h in enumerate(stage, start=1):
                scores[h.id] = scores.get(h.id, 0.0) + 1.0 / (RRF_K + rank)
        return [Hit(i, by_id[i].entry, scores[i]) for i in merged[:limit]]

    def search(self, query: str, limit: int = 20) -> list[Hit]:
        if not query_terms(query):
            return []
        return self.fuse(self.lexical(query), self.semantic(query), limit=limit)
