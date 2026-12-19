import sys
import types

import pytest

from tea_find import embed, store
from tea_find.extract import installed_version


def test_default_locations_live_under_tea_home(tmp_path, monkeypatch):
    monkeypatch.delenv("PYFIND_HOME", raising=False)
    monkeypatch.delenv("PYFIND_EMBEDS", raising=False)
    monkeypatch.setenv("TEA_HOME", str(tmp_path / "tea"))
    assert store.tea_home() == tmp_path / "tea"
    assert store.home() == tmp_path / "tea" / "find"
    assert embed.embeds_dir() == tmp_path / "tea" / "embeds"
    assert store.envs_dir() == tmp_path / "tea" / "envs"


def test_tea_home_defaults_to_dot_local_tea(monkeypatch):
    monkeypatch.delenv("TEA_HOME", raising=False)
    assert str(store.tea_home()).endswith("/.local/tea")


def test_specific_overrides_win(tmp_path, monkeypatch):
    monkeypatch.setenv("TEA_HOME", str(tmp_path / "tea"))
    monkeypatch.setenv("PYFIND_HOME", str(tmp_path / "idx"))
    monkeypatch.setenv("PYFIND_EMBEDS", str(tmp_path / "models"))
    assert store.home() == tmp_path / "idx" and embed.embeds_dir() == tmp_path / "models"


def test_the_model_is_cached_in_the_embeds_folder(tmp_path, monkeypatch):
    seen = {}

    class FakeTextEmbedding:
        def __init__(self, model_name, cache_dir=None, **kw):
            seen.update(model=model_name, cache_dir=cache_dir)

    monkeypatch.setitem(sys.modules, "fastembed", types.SimpleNamespace(TextEmbedding=FakeTextEmbedding))
    monkeypatch.setenv("TEA_HOME", str(tmp_path / "tea"))
    monkeypatch.delenv("PYFIND_EMBEDS", raising=False)
    assert embed.FastEmbedder.try_load("some/model") is not None
    assert seen == {"model": "some/model", "cache_dir": str(tmp_path / "tea" / "embeds")}


def test_installed_version_does_not_import_the_package():
    # hangpkg sleeps for a minute on import; its metadata answers instantly.
    assert installed_version("hangpkg", timeout=5) == "9.9"
    assert installed_version("samplepkg") == "1.2.3"
