"""Embedding backends. The default is fastembed (ONNX, no PyTorch)."""
from __future__ import annotations

import os
from typing import Protocol

import numpy as np

from .model import Entry
from pathlib import Path

from .store import split_words, tea_home

DEFAULT_MODEL = "BAAI/bge-small-en-v1.5"
QUERY_PREFIX = "Represent this sentence for searching relevant passages: "


class Embedder(Protocol):
    name: str

    def embed(self, texts: list[str]) -> np.ndarray: ...

    def embed_query(self, text: str) -> np.ndarray: ...


def embeds_dir() -> Path:
    """Where the embedding model lives: `<tea home>/embeds` (override: PYFIND_EMBEDS)."""
    override = os.environ.get("PYFIND_EMBEDS")
    return Path(override) if override else tea_home() / "embeds"


def model_name() -> str:
    return os.environ.get("PYFIND_MODEL") or DEFAULT_MODEL


def entry_text(entry: Entry) -> str:
    """Text that represents an entry for embedding: readable path words, signature, docstring head."""
    return f"{' '.join(split_words(entry.path))} {entry.signature} {entry.doc[:300]}".strip()


def _normalize(matrix: np.ndarray) -> np.ndarray:
    matrix = np.asarray(matrix, dtype="float32")
    norms = np.linalg.norm(matrix, axis=-1, keepdims=True)
    return matrix / np.where(norms == 0, 1, norms)


class FastEmbedder:
    def __init__(self, model: str, backend):
        self.name = model
        self._backend = backend

    @classmethod
    def try_load(cls, model: str | None = None) -> "FastEmbedder | None":
        """The embedder, or None when fastembed or the model files are unavailable (offline)."""
        model = model or model_name()
        try:
            from fastembed import TextEmbedding

            return cls(model, TextEmbedding(model_name=model, cache_dir=str(embeds_dir())))
        except Exception:
            return None

    def embed(self, texts: list[str]) -> np.ndarray:
        return _normalize(np.vstack(list(self._backend.embed(texts))))

    def embed_query(self, text: str) -> np.ndarray:
        return _normalize(np.asarray(next(iter(self._backend.embed([QUERY_PREFIX + text])))))
