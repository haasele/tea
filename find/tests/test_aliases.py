from tea_find.aliases import ALIASES, expand_terms


def test_cli_terms_expand_to_api_words():
    assert "list" in expand_terms(["ps"])
    assert {"remove", "delete"} <= set(expand_terms(["rm"]))


def test_original_terms_come_first_and_stay():
    assert expand_terms(["ps", "containers"])[:2] == ["ps", "containers"]


def test_unknown_terms_are_unchanged_and_duplicates_removed():
    assert expand_terms(["foo", "foo"]) == ["foo"]
    assert expand_terms([]) == []


def test_natural_verbs_map_to_synonyms():
    assert "delete" in expand_terms(["remove"])
    assert "create" in expand_terms(["make"])


def test_table_values_are_lowercase_words():
    for key, values in ALIASES.items():
        assert key == key.lower() and all(v == v.lower() and v.isalnum() for v in values)
