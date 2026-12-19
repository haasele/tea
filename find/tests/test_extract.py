import json
import pytest

from tea_find.extract import ExtractError, extract_package
from tea_find.model import Entry, Param


def by_path(result):
    return {e.path: e for e in result.entries}


def test_public_functions_classes_and_methods_are_extracted():
    entries = by_path(extract_package("samplepkg"))
    assert "samplepkg.list_items" in entries
    assert entries["samplepkg.Box"].kind == "class"
    assert entries["samplepkg.Box.open"].kind == "method"
    assert "samplepkg.sub.deep" in entries


def test_private_names_are_skipped():
    paths = set(by_path(extract_package("samplepkg")))
    assert not any(seg.startswith("_") for p in paths for seg in p.split("."))


def test_parameters_have_kind_default_and_required_flag():
    entry = by_path(extract_package("samplepkg"))["samplepkg.list_items"]
    params = {p.name: p for p in entry.params}
    assert params["all"] == Param("all", "positional_or_keyword", None, "False", False)
    assert params["limit"].annotation == "int" and params["limit"].default == "10"
    assert params["name"].required and params["name"].kind == "keyword_only"


def test_methods_do_not_list_self():
    entry = by_path(extract_package("samplepkg"))["samplepkg.Box.open"]
    assert [p.name for p in entry.params] == ["path", "mode"]


def test_class_params_come_from_init():
    entry = by_path(extract_package("samplepkg"))["samplepkg.Box"]
    assert [p.name for p in entry.params] == ["size"]


def test_unreadable_signature_is_still_indexed_with_empty_params():
    entries = by_path(extract_package("samplepkg"))
    assert entries["samplepkg.unreadable"].params == []


def test_broken_submodule_does_not_abort_the_run():
    result = extract_package("samplepkg")
    assert "samplepkg.list_items" in by_path(result)
    assert any("broken" in w for w in result.warnings)


def test_docstring_and_version_are_captured():
    result = extract_package("samplepkg")
    assert "List items." in by_path(result)["samplepkg.list_items"].doc
    assert isinstance(result.version, str) and result.version


def test_entry_round_trips_through_json():
    entry = by_path(extract_package("samplepkg"))["samplepkg.list_items"]
    assert Entry.from_dict(json.loads(json.dumps(entry.to_dict()))) == entry


def test_missing_package_gives_a_clear_error():
    with pytest.raises(ExtractError, match="not installed"):
        extract_package("definitely_not_a_package_xyz")


def test_import_error_gives_a_clear_error():
    with pytest.raises(ExtractError, match="boom at import"):
        extract_package("badimport")


def test_hanging_import_times_out():
    with pytest.raises(ExtractError, match="timed out"):
        extract_package("hangpkg", timeout=1.5)


def test_entries_use_the_home_module_not_a_sibling_re_export():
    paths = set(by_path(extract_package("samplepkg")))
    assert "samplepkg.zdeep.helper" in paths
    assert "samplepkg.api.helper" not in paths
    assert "samplepkg.api.Box" not in paths  # Box is public at the top level as samplepkg.Box
    assert "samplepkg.Box" in paths
