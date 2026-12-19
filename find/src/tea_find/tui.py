"""Textual UI: search-as-you-type with an 80 ms debounce; searches run in background workers."""
from __future__ import annotations

from rich.text import Text
from textual.app import App, ComposeResult
from textual.binding import Binding
from textual.containers import Horizontal, Vertical, VerticalScroll
from textual.timer import Timer
from textual.widgets import DataTable, Footer, Input, OptionList, Static
from textual.widgets.option_list import Option

from .search import Hit, Searcher
from .snippet import make_snippet

DEBOUNCE = 0.08
# A cup that fills while the semantic stage re-ranks the first (lexical) results.
STEEP = ["   ", "~  ", "~~ ", "~~~", " ~~", "  ~"]
CSS = """
#query { margin: 0 1; }
#body { height: 1fr; }
#results { width: 42%; border: round $primary-darken-2; }
#right { width: 58%; padding: 0 1; }
#detail { padding: 0 1; }
#params { height: auto; max-height: 40%; margin: 1 0; }
#snippet { border: round $accent-darken-2; padding: 0 1; height: auto; }
#status { height: 1; margin: 0 1; color: $text-muted; }
"""


class FindApp(App):
    CSS = CSS
    TITLE = "tea find"
    BINDINGS = [
        Binding("down", "move(1)", "Next", show=False),
        Binding("up", "move(-1)", "Previous", show=False),
        Binding("escape", "quit", "Quit"),
        Binding("ctrl+c", "quit", "Quit", show=False),
        Binding("enter", "copy", "Copy snippet"),
    ]

    def __init__(self, searcher: Searcher, package: str, query: str = "", semantic_note: str | None = None):
        super().__init__()
        self.searcher = searcher
        self.package = package
        self.initial_query = query
        self.semantic_note = semantic_note
        self._hits: list[Hit] = []
        self._timer: Timer | None = None
        self._generation = 0
        self._refining = False
        self._frame = 0

    def compose(self) -> ComposeResult:
        yield Input(value=self.initial_query, placeholder=f"search {self.package} ...", id="query")
        with Horizontal(id="body"):
            yield OptionList(id="results")
            with VerticalScroll(id="right"):
                yield Static("", id="detail")
                yield DataTable(id="params", show_cursor=False)
                yield Static("", id="snippet")
        yield Static("", id="status")
        yield Footer()

    def on_mount(self) -> None:
        table = self.query_one("#params", DataTable)
        table.add_columns("parameter", "kind", "type", "default", "")
        self.query_one("#query", Input).focus()
        self.set_interval(DEBOUNCE, self._tick)
        self._set_status()
        if self.initial_query.strip():
            self._schedule(self.initial_query)

    # -- search flow --------------------------------------------------------------------------
    def on_input_changed(self, event: Input.Changed) -> None:
        self._schedule(event.value)

    def _schedule(self, text: str) -> None:
        if self._timer is not None:
            self._timer.stop()
        self._timer = self.set_timer(DEBOUNCE, lambda: self._start(text))

    def _start(self, text: str) -> None:
        self._generation += 1
        generation = self._generation
        if not text.strip():
            self._show(generation, [], refining=False)
            return
        self.run_worker(lambda: self._search(generation, text), thread=True, group="search", exclusive=True)

    def _search(self, generation: int, text: str) -> None:
        """Worker thread: lexical results first, then the fused (semantic) ranking."""
        lexical = self.searcher.lexical(text)
        semantic_ahead = self.searcher.semantic_available
        first = self.searcher.fuse(lexical, limit=20)
        self.call_from_thread(self._show, generation, first, semantic_ahead)
        if semantic_ahead:
            fused = self.searcher.fuse(lexical, self.searcher.semantic(text), limit=20)
            self.call_from_thread(self._show, generation, fused, False)

    def _show(self, generation: int, hits: list[Hit], refining: bool) -> None:
        if generation != self._generation:
            return  # a newer query superseded this one
        self._refining = refining
        self._hits = hits
        results = self.query_one("#results", OptionList)
        results.clear_options()
        for hit in hits:
            results.add_option(Option(Text.assemble((hit.entry.path, "bold"), f"  [{hit.entry.kind}]")))
        if hits:
            results.highlighted = 0
        self._detail(hits[0] if hits else None)
        self._set_status()

    def on_input_submitted(self, event: Input.Submitted) -> None:
        self.action_copy()

    # -- details ------------------------------------------------------------------------------
    def on_option_list_option_highlighted(self, event: OptionList.OptionHighlighted) -> None:
        index = event.option_index
        if 0 <= index < len(self._hits):
            self._detail(self._hits[index])

    def _detail(self, hit: Hit | None) -> None:
        table = self.query_one("#params", DataTable)
        table.clear()
        if hit is None:
            self.query_one("#detail", Static).update("")
            self.query_one("#snippet", Static).update("")
            return
        entry = hit.entry
        first_lines = "\n".join(entry.doc.splitlines()[:12])
        self.query_one("#detail", Static).update(
            Text.assemble((f"{entry.path}{entry.signature}\n", "bold"), (f"{entry.kind}\n\n", "dim"), first_lines))
        for p in entry.params:
            table.add_row(p.name, p.kind.replace("_", " "), p.annotation or "", p.default or "",
                          "required" if p.required else "optional")
        self.query_one("#snippet", Static).update(make_snippet(entry))

    def _current(self) -> Hit | None:
        results = self.query_one("#results", OptionList)
        index = results.highlighted
        if index is not None and 0 <= index < len(self._hits):
            return self._hits[index]
        return None

    # -- actions ------------------------------------------------------------------------------
    def action_move(self, delta: int) -> None:
        results = self.query_one("#results", OptionList)
        if delta > 0:
            results.action_cursor_down()
        else:
            results.action_cursor_up()

    def action_copy(self) -> None:
        hit = self._current()
        if hit is None:
            return
        self.copy_to_clipboard(make_snippet(hit.entry))
        self.notify("Snippet copied")

    # -- status line --------------------------------------------------------------------------
    def _tick(self) -> None:
        if self._refining:
            self._frame = (self._frame + 1) % len(STEEP)
            self._set_status()

    def _set_status(self) -> None:
        parts = []
        if self._refining:
            parts.append(f"[{STEEP[self._frame]}] steeping better matches ...")
        elif self._hits:
            parts.append(f"{len(self._hits)} results")
        if self.semantic_note:
            parts.append(self.semantic_note)
        self.query_one("#status", Static).update("  ·  ".join(parts))


def run(searcher: Searcher, package: str, query: str = "", semantic_note: str | None = None) -> int:
    FindApp(searcher, package, query=query, semantic_note=semantic_note).run()
    return 0
