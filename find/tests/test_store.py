import numpy as np
import pytest

from tea_find.model import Entry, Param
from tea_find.store import Store, db_path, query_terms, split_words


def entries():
    return [
        Entry("pkg.containers.list", "method", "(all=False)", "List containers. Like docker ps.",
              [Param("all", "positional_or_keyword", None, "False", False)]),
        Entry("pkg.images.remove", "method", "(name)", "Remove an image.", [Param("name", "positional_or_keyword", None, None, True)]),
        Entry("pkg.ContainerCollection.prune", "method", "()", "Delete stopped containers.", []),
    ]


@pytest.fixture
def store(tmp_path):
    path = db_path(tmp_path, "pkg", "1.0")
    Store.build(path, "pkg", "1.0", entries())
    return Store(path)


def paths(store, hits):
    return [store.entry(i).path for i, _ in hits]


def test_db_path_is_per_package_and_version(tmp_path):
    assert db_path(tmp_path, "pkg", "1.0") != db_path(tmp_path, "pkg", "2.0")
    assert db_path(tmp_path, "pkg", "1.0").parent == tmp_path


def test_entries_round_trip(store):
    first = store.all_entries()[0]
    assert first == entries()[0]
    assert store.meta["version"] == "1.0" and store.meta["package"] == "pkg"


def test_words_split_paths_and_camel_case():
    assert split_words("pkg.ContainerCollection.list_all") == ["pkg", "container", "collection", "list", "all"]


def test_lexical_search_finds_by_path_words_and_doc(store):
    assert paths(store, store.lexical(["containers"]))[0] == "pkg.containers.list"
    assert "pkg.images.remove" in paths(store, store.lexical(["image"]))  # prefix match
    assert "pkg.containers.list" in paths(store, store.lexical(["ps"]))  # from the docstring


def test_camel_case_words_are_searchable(store):
    assert paths(store, store.lexical(["collection"])) == ["pkg.ContainerCollection.prune"]


@pytest.mark.parametrize("query", ['"', 'a"b', "-", "foo-bar", "*", "a*", "x:y", "AND", "OR NOT", "NEAR(", "(", "'", ":"])
def test_fts_syntax_characters_search_instead_of_crashing(store, query):
    store.lexical(query_terms(query))  # must not raise


def test_query_terms_drops_punctuation_and_lowercases():
    assert query_terms('List "Containers" -all*') == ["list", "containers", "all"]
    assert query_terms("   ") == []


def test_empty_terms_give_no_hits(store):
    assert store.lexical([]) == []


def test_build_is_atomic_on_failure(tmp_path):
    path = db_path(tmp_path, "pkg", "1.0")
    with pytest.raises(ValueError):
        Store.build(path, "pkg", "1.0", entries(), vectors=np.zeros((2, 4), dtype="float32"), model="m")
    assert not path.exists()
    assert not list(tmp_path.glob("*.tmp*"))


def test_vectors_round_trip_and_late_addition(tmp_path):
    path = db_path(tmp_path, "pkg", "1.0")
    Store.build(path, "pkg", "1.0", entries())
    store = Store(path)
    assert store.vectors() is None
    vectors = np.eye(3, dtype="float32")
    store.set_vectors(vectors, "model-x")
    ids, matrix = Store(path).vectors()
    assert matrix.shape == (3, 3) and np.allclose(matrix, vectors)
    assert Store(path).meta["model"] == "model-x" and len(ids) == 3
