from tea_find.model import Entry, Param
from tea_find.snippet import make_snippet


def P(name, kind="positional_or_keyword", default=None, required=None, annotation=None):
    return Param(name, kind, annotation, default, default is None if required is None else required)


def test_docstring_example_comes_first():
    doc = "List.\n\n>>> client.containers.list(all=True)\n[<Container 1>]\n>>> print('x')\nx\n\nMore text."
    entry = Entry("pkg.list", "function", "()", doc, [P("a")])
    assert make_snippet(entry) == "client.containers.list(all=True)\nprint('x')"


def test_continuation_lines_are_kept_and_output_is_dropped():
    doc = ">>> for i in range(2):\n...     print(i)\n0\n1\n"
    assert make_snippet(Entry("pkg.f", "function", "()", doc, [])) == "for i in range(2):\n    print(i)"


def test_generated_snippet_uses_placeholders_and_commented_defaults():
    entry = Entry("pkg.list_items", "function", "(...)", "No example.",
                  [P("name", "keyword_only"), P("all", default="False"), P("limit", "keyword_only", default="10")])
    assert make_snippet(entry) == (
        "result = pkg.list_items(\n"
        "    name=...,\n"
        "    # all=False,\n"
        "    # limit=10,\n"
        ")"
    )


def test_positional_only_required_param_is_positional_placeholder():
    entry = Entry("pkg.f", "function", "()", "", [P("key", "positional_only")])
    assert "    ...,  # key" in make_snippet(entry)


def test_var_args_are_left_out():
    entry = Entry("pkg.f", "function", "()", "", [P("args", "var_positional", required=False), P("kw", "var_keyword", required=False)])
    assert make_snippet(entry) == "result = pkg.f()"


def test_class_constructs_an_instance_and_method_uses_a_receiver():
    cls = Entry("pkg.Box", "class", "(size)", "", [P("size")])
    method = Entry("pkg.Box.open", "method", "(path)", "", [P("path")])
    assert make_snippet(cls).startswith("box = pkg.Box(")
    assert make_snippet(method) == "result = box.open(\n    path=...,\n)"


def test_no_params_gives_a_one_line_call():
    assert make_snippet(Entry("pkg.f", "function", "()", "", [])) == "result = pkg.f()"
