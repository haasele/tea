import sys
import hashlib

import numpy as np
import pytest

from tea_find import cli
from tea_find.store import split_words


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


@pytest.fixture(autouse=True)
def home(tmp_path, monkeypatch):
    monkeypatch.setenv("PYFIND_HOME", str(tmp_path / "home"))
    return tmp_path / "home"


def run(args, capsys, embedder=None, tui=None):
    code = cli.main(args, embedder_loader=lambda: embedder, run_tui=tui or (lambda *a, **k: 0))
    out = capsys.readouterr()
    return code, out.out, out.err


def dbs(home):
    return sorted(p.name for p in home.glob("*.db")) if home.exists() else []


def test_index_builds_a_per_version_database(home, capsys):
    code, out, err = run(["index", "samplepkg"], capsys, HashEmbedder())
    assert code == 0 and "samplepkg" in out
    assert len(dbs(home)) == 1 and dbs(home)[0].startswith("samplepkg-")


def test_print_shows_ranked_results_without_the_tui(capsys):
    code, out, err = run(["samplepkg", "list items", "--print"], capsys, HashEmbedder())
    assert code == 0
    assert out.splitlines()[0].startswith("1. samplepkg.list_items")
    assert "List items." in out


def test_print_snippet_flag_adds_a_snippet_for_the_top_hit(capsys):
    code, out, _ = run(["samplepkg", "remove item", "--print", "--snippet"], capsys, None)
    assert code == 0 and "samplepkg.remove_item" in out and "result = samplepkg.remove_item(" in out


def test_limit_caps_the_result_count(capsys):
    code, out, _ = run(["samplepkg", "item", "--print", "--limit", "1"], capsys, None)
    assert len([l for l in out.splitlines() if l[:2] == "1."]) == 1 and "2. " not in out


def test_empty_query_prints_nothing_and_is_not_an_error(capsys):
    for q in ("", "   "):
        code, out, err = run(["samplepkg", q, "--print"], capsys, None)
        assert code == 0 and out == ""


def test_missing_package_fails_clearly_and_leaves_no_index(home, capsys):
    code, out, err = run(["index", "definitely_not_a_package_xyz"], capsys, None)
    assert code != 0 and "not installed" in err and dbs(home) == []
    code, out, err = run(["definitely_not_a_package_xyz", "x", "--print"], capsys, None)
    assert code != 0 and dbs(home) == []


def test_raising_import_fails_clearly_without_partial_index(home, capsys):
    code, out, err = run(["index", "badimport"], capsys, None)
    assert code != 0 and "boom at import" in err and dbs(home) == []


def test_hanging_import_times_out(home, capsys):
    code, out, err = run(["index", "hangpkg", "--timeout", "1.5"], capsys, None)
    assert code != 0 and "timed out" in err and dbs(home) == []


def test_lexical_search_works_without_the_model_and_says_so(capsys):
    code, out, err = run(["samplepkg", "list items", "--print"], capsys, None)
    assert code == 0 and "samplepkg.list_items" in out
    assert "semantic search unavailable" in err


def test_version_change_reindexes_and_drops_the_stale_index(home, capsys, monkeypatch):
    versions = iter(["1.0", "1.0", "2.0"])
    monkeypatch.setattr(cli, "installed_version", lambda *a, **k: next(versions))
    run(["samplepkg", "item", "--print"], capsys, None)
    first = dbs(home)
    run(["samplepkg", "item", "--print"], capsys, None)  # unchanged: reused
    assert dbs(home) == first
    run(["samplepkg", "item", "--print"], capsys, None)
    assert dbs(home) != first and len(dbs(home)) == 1 and "2.0" in dbs(home)[0]


def test_without_query_the_tui_is_launched(capsys):
    seen = {}
    code, _, _ = run(["samplepkg"], capsys, None, tui=lambda searcher, package, **k: seen.setdefault("pkg", package) and 0)
    assert seen["pkg"] == "samplepkg" and code == 0


def test_bad_arguments_exit_nonzero(capsys):
    code, _, err = run([], capsys, None)
    assert code != 0


def test_query_without_print_opens_the_tui_prefilled(capsys):
    seen = {}
    code, out, _ = run(["samplepkg", "list items"], capsys, None, tui=lambda s, p, **k: seen.update(k) or 0)
    assert code == 0 and seen["query"] == "list items" and out == ""


def test_default_python_prefers_env_then_project_venv(tmp_path, monkeypatch):
    monkeypatch.delenv("PYFIND_PYTHON", raising=False)
    monkeypatch.delenv("VIRTUAL_ENV", raising=False)
    project = tmp_path / "proj"
    (project / ".venv" / "bin").mkdir(parents=True)
    venv_python = project / ".venv" / "bin" / "python"
    venv_python.write_text("")
    sub = project / "src" / "pkg"
    sub.mkdir(parents=True)
    assert cli.default_python(sub) == str(venv_python)          # nearest .venv above the cwd
    assert cli.default_python(tmp_path) == sys.executable          # none found
    other = tmp_path / "other" / "bin"
    other.mkdir(parents=True)
    (other / "python").write_text("")
    monkeypatch.setenv("VIRTUAL_ENV", str(tmp_path / "other"))
    assert cli.default_python(sub) == str(other / "python")        # an activated venv wins
    monkeypatch.setenv("PYFIND_PYTHON", "/x/python")
    assert cli.default_python(sub) == "/x/python"


def test_short_p_flag_means_print(capsys):
    code, out, _ = run(["samplepkg", "remove item", "-p"], capsys, None)
    assert code == 0 and "samplepkg.remove_item" in out


def test_python_candidates_cover_env_project_private_env_and_self(tmp_path, monkeypatch):
    monkeypatch.delenv("PYFIND_PYTHON", raising=False)
    monkeypatch.delenv("VIRTUAL_ENV", raising=False)
    monkeypatch.setenv("TEA_HOME", str(tmp_path / "tea"))
    private = tmp_path / "tea" / "envs" / "docker" / "bin"
    private.mkdir(parents=True)
    (private / "python").write_text("")
    found = cli.python_candidates("docker", tmp_path)
    assert found == [str(private / "python"), sys.executable]
    assert cli.python_candidates("other", tmp_path) == [sys.executable]
    monkeypatch.setenv("PYFIND_PYTHON", "/x/python")
    assert cli.python_candidates("docker", tmp_path) == ["/x/python"]


def test_missing_package_can_be_installed_into_a_private_env(home, capsys, monkeypatch):
    calls = {"probe": [], "install": []}

    def fake_version(package, python=None, timeout=30.0):
        calls["probe"].append(python)
        if python == "/missing/python":
            raise cli.ExtractError(f"package '{package}' is not installed")
        return "1.0"

    monkeypatch.setattr(cli, "installed_version", fake_version)
    monkeypatch.setattr(cli, "python_candidates", lambda package, cwd=None: ["/missing/python"])
    monkeypatch.setattr(cli, "private_env_python", lambda package: sys.executable)
    code = cli.main(["index", "samplepkg", "--install"], embedder_loader=lambda: None,
                    installer=lambda package: calls["install"].append(package) or sys.executable)
    out = capsys.readouterr()
    assert code == 0 and calls["install"] == ["samplepkg"], out.err
    assert dbs(home)


def test_missing_package_without_consent_fails_with_a_hint(home, capsys, monkeypatch):
    monkeypatch.setattr(cli, "installed_version",
                        lambda package, python=None, timeout=30.0: (_ for _ in ()).throw(cli.ExtractError(f"package '{package}' is not installed")))
    monkeypatch.setattr(cli, "python_candidates", lambda package, cwd=None: ["/missing/python"])
    code = cli.main(["index", "samplepkg"], embedder_loader=lambda: None, installer=lambda p: pytest.fail("must not install"),
                    confirm=lambda question: False)
    err = capsys.readouterr().err
    assert code != 0 and "not installed" in err and "--install" in err and dbs(home) == []
