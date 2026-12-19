import hashlib

import numpy as np
import pytest
from textual.widgets import DataTable, Input, OptionList, Static

from tea_find.model import Entry, Param
from tea_find.search import Searcher
from tea_find.store import Store, db_path, split_words
from tea_find.tui import FindApp


class HashEmbedder:
    name = "hash-test"

    def _vec(self, text):
        v = np.zeros(64, dtype="float32")
        for w in split_words(text):
            v[int(hashlib.md5(w.encode()).hexdigest(), 16) % 64] += 1
        n = np.linalg.norm(v)
        return v / n if n else v

    def embed(self, texts):
        return np.vstack([self._vec(t) for t in texts])

    def embed_query(self, text):
        return self._vec(text)


class CountingSearcher(Searcher):
    lexical_calls = 0

    def lexical(self, query, limit=50):
        type(self).lexical_calls += 1
        return super().lexical(query, limit)


def make_searcher(tmp_path, embedder=None, cls=Searcher):
    entries = [
        Entry("docker.containers.list", "method", "(all=False)", "List containers. Like docker ps.",
              [Param("all", "positional_or_keyword", "bool", "False", False),
               Param("filters", "keyword_only", None, None, True)]),
        Entry("docker.images.remove", "method", "(name)", "Remove an image.", [Param("name", "positional_or_keyword", None, None, True)]),
    ]
    path = db_path(tmp_path, "docker", "1")
    Store.build(path, "docker", "1", entries)
    return cls(Store(path), embedder)


async def settle(pilot):
    await pilot.pause(0.5)
    await pilot.app.workers.wait_for_complete()
    await pilot.pause(0.1)


async def test_typing_shows_results_and_details(tmp_path):
    app = FindApp(make_searcher(tmp_path, HashEmbedder()), "docker")
    async with app.run_test() as pilot:
        await pilot.press(*"list containers")
        await settle(pilot)
        results = app.query_one("#results", OptionList)
        assert results.option_count >= 1
        assert "docker.containers.list" in str(results.get_option_at_index(0).prompt)
        table = app.query_one("#params", DataTable)
        assert table.row_count == 2
        assert "docker.containers.list" in str(app.query_one("#detail", Static).render())
        assert "result = containers.list(" in str(app.query_one("#snippet", Static).render())


async def test_enter_copies_the_snippet(tmp_path):
    app = FindApp(make_searcher(tmp_path), "docker", query="remove image")
    copied = []
    app.copy_to_clipboard = lambda text: copied.append(text)
    async with app.run_test() as pilot:
        await settle(pilot)
        await pilot.press("enter")
        assert copied and "images.remove(" in copied[0]


async def test_empty_input_shows_no_results_and_no_error(tmp_path):
    app = FindApp(make_searcher(tmp_path), "docker")
    async with app.run_test() as pilot:
        await pilot.press("a", "backspace")
        await settle(pilot)
        assert app.query_one("#results", OptionList).option_count == 0
        await pilot.press("space", "space")
        await settle(pilot)
        assert app.query_one("#results", OptionList).option_count == 0


async def test_burst_typing_is_debounced_to_one_search(tmp_path):
    CountingSearcher.lexical_calls = 0
    app = FindApp(make_searcher(tmp_path, None, CountingSearcher), "docker")
    async with app.run_test() as pilot:
        box = app.query_one("#query", Input)
        for text in ("c", "co", "con", "cont", "containers"):  # a burst well inside the 80 ms debounce
            box.value = text
        await settle(pilot)
        assert CountingSearcher.lexical_calls == 1


async def test_semantic_unavailable_is_announced(tmp_path):
    app = FindApp(make_searcher(tmp_path, None), "docker", semantic_note="semantic search unavailable")
    async with app.run_test() as pilot:
        await settle(pilot)
        assert "semantic search unavailable" in str(app.query_one("#status", Static).render())


async def test_arrow_keys_move_the_selection_and_update_details(tmp_path):
    app = FindApp(make_searcher(tmp_path), "docker", query="containers image")
    async with app.run_test() as pilot:
        await settle(pilot)
        results = app.query_one("#results", OptionList)
        assert results.option_count == 2
        first = str(app.query_one("#detail", Static).render())
        await pilot.press("down")
        await pilot.pause(0.1)
        assert str(app.query_one("#detail", Static).render()) != first
