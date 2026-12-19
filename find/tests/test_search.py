import hashlib

import numpy as np
import pytest

from tea_find.embed import FastEmbedder, entry_text
from tea_find.model import Entry
from tea_find.search import Searcher, rrf
from tea_find.store import Store, db_path, split_words


class HashEmbedder:
    """Deterministic bag-of-words embedder (real vectors, no model download)."""

    name = "hash-test"
    dim = 64

    def _vec(self, text):
        v = np.zeros(self.dim, dtype="float32")
        for word in split_words(text):
            v[int(hashlib.md5(word.encode()).hexdigest(), 16) % self.dim] += 1
        n = np.linalg.norm(v)
        return v / n if n else v

    def embed(self, texts):
        return np.vstack([self._vec(t) for t in texts])

    def embed_query(self, text):
        return self._vec(text)


class BrokenEmbedder(HashEmbedder):
    def embed(self, texts):
        raise RuntimeError("model missing")

    def embed_query(self, text):
        raise RuntimeError("model missing")


def entries():
    return [
        Entry("docker.containers.list", "method", "(all=False)", "List containers. Like docker ps.", []),
        Entry("docker.images.remove", "method", "(name)", "Remove an image from disk.", []),
        Entry("docker.volumes.create", "method", "(name)", "Create a storage volume.", []),
        Entry("docker.containers.prune", "method", "()", "Delete stopped containers.", []),
    ]


@pytest.fixture
def store(tmp_path):
    path = db_path(tmp_path, "docker", "1")
    Store.build(path, "docker", "1", entries())
    return Store(path)


def top(searcher_hits):
    return [h.entry.path for h in searcher_hits]


def test_rrf_rewards_agreement_between_rankings():
    assert rrf([[1, 2, 3], [2, 3, 1]])[0] == 2
    assert rrf([[1], []]) == [1]
    assert rrf([]) == []


def test_empty_or_whitespace_query_returns_nothing(store):
    s = Searcher(store, HashEmbedder())
    for q in ("", "   ", "\t\n", '"', "-*:"):
        assert s.lexical(q) == [] and s.semantic(q) == [] and s.search(q) == []


def test_lexical_uses_aliases(store):
    s = Searcher(store, None)
    assert top(s.lexical("ps"))[0] == "docker.containers.list"
    assert top(s.lexical("rm image"))[0] == "docker.images.remove"


def test_semantic_finds_by_embedding_when_words_do_not_match(store):
    s = Searcher(store, HashEmbedder())
    assert s.semantic_available
    assert top(s.semantic("storage volume"))[0] == "docker.volumes.create"


def test_fused_search_merges_both_stages(store):
    s = Searcher(store, HashEmbedder())
    hits = s.search("list containers")
    assert top(hits)[0] == "docker.containers.list"
    assert all(h.score > 0 for h in hits)


def test_without_embedder_lexical_still_works_and_semantic_is_unavailable(store):
    s = Searcher(store, None)
    assert not s.semantic_available
    assert s.semantic("containers") == []
    assert top(s.search("containers"))


def test_broken_embedder_degrades_to_lexical(store):
    s = Searcher(store, BrokenEmbedder())
    assert top(s.search("containers"))
    assert not s.semantic_available


def test_vectors_are_computed_once_and_persisted(store, tmp_path):
    s = Searcher(store, HashEmbedder())
    s.semantic("volume")
    ids, matrix = Store(db_path(tmp_path, "docker", "1")).vectors()
    assert matrix.shape == (4, 64) and Store(db_path(tmp_path, "docker", "1")).meta["model"] == "hash-test"


def test_limit_is_respected(store):
    assert len(Searcher(store, None).search("containers", limit=1)) == 1


def test_entry_text_contains_path_words_signature_and_doc():
    text = entry_text(entries()[0])
    assert "containers list" in text and "(all=False)" in text and "docker ps" in text


def test_fastembed_load_returns_none_when_model_unavailable():
    assert FastEmbedder.try_load("no/such-model-xyz") is None


def test_concurrent_first_use_computes_vectors_once_and_stays_available(store):
    import threading
    import time

    class SlowEmbedder(HashEmbedder):
        calls = 0

        def embed(self, texts):
            type(self).calls += 1
            time.sleep(0.2)
            return super().embed(texts)

    s = Searcher(store, SlowEmbedder())
    threads = [threading.Thread(target=lambda: s.semantic("storage volume")) for _ in range(4)]
    for t in threads:
        t.start()
    for t in threads:
        t.join()
    assert SlowEmbedder.calls == 1 and s.semantic_available
    assert top(s.semantic("storage volume"))[0] == "docker.volumes.create"


def test_alias_terms_boost_but_do_not_drown_the_literal_query(tmp_path):
    entries = [
        Entry("docker.models.Container.top", "method", "(ps_args=None)", "ps ps ps.", []),
        Entry("docker.models.ContainerCollection.list", "method", "(all=False)", "List containers. Similar to the docker ps command, with many options for filters and limits.", []),
        Entry("docker.models.Container.diff", "method", "()", "Inspect changes.", []),
    ]
    path = db_path(tmp_path, "docker", "9")
    Store.build(path, "docker", "9", entries)
    hits = Searcher(Store(path), None).lexical("ps")
    assert hits[0].entry.path == "docker.models.ContainerCollection.list"
