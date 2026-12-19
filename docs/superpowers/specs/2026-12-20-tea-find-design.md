# tea find – Design (working title)

Local, offline lookup of a Python package's public API from a plain-language query: matching functions with
parameter table and a copyable snippet. Two-stage search (SQLite FTS5 + alias table first, embeddings re-rank
afterwards, reciprocal rank fusion), Textual TUI with debounced non-blocking search, per-package-and-version
SQLite index built by a subprocess `inspect` extraction. Non-goals v1: PyPI discovery, docs scraping, cloud AI.
See the implementation plan for the binding constraints (English only, bge-small-en-v1.5, 80 ms debounce).
