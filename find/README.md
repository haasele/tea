# tea find

Local, offline search over the public API of an installed Python package: type what you want to do
("list containers", "ps", "delete an image") and get the matching functions with a parameter table and
a copyable snippet.

```
tea find index docker                       # optional: build the index (done automatically on first use)
tea find docker                             # interactive UI
tea find docker "list containers"           # UI with a prefilled query
tea find docker "list containers" --print   # top results on stdout, no UI (--limit N, --snippet)
```

- **Fully local.** After a one-time download of the embedding model (`BAAI/bge-small-en-v1.5`, via
  `fastembed`/ONNX, no PyTorch) nothing leaves the machine. Without the model the lexical search
  still works and the UI says that semantic search is unavailable.
- **Two stages.** SQLite FTS5 plus an alias table (`ps`→list, `rm`→remove, ...) answers in milliseconds;
  embeddings re-rank afterwards and both rankings are merged by reciprocal rank fusion.
- **Per package and version.** Indexes live in `~/.local/tea/find/` (`<tea home>/find`, `PYFIND_HOME`), one file per
  package version, rebuilt automatically when the installed version changes. Extraction imports the
  package in a subprocess with a timeout (`--timeout`) and reads the public API with `inspect`.
- **Which Python?** The package must be importable by the interpreter that runs the extraction:
  `--python PATH` or `PYFIND_PYTHON` select it. Default: an activated virtualenv, else the nearest
  `.venv` above the current directory, else the interpreter running `tea-find`.
- Environment: `PYFIND_HOME`, `PYFIND_MODEL`, `PYFIND_PYTHON`, `TEA_FIND_SOURCE` (where `tea find` gets
  the tool from when `tea-find` is not installed: `uv tool run --from <source> tea-find`).

## Development

```
cd find && uv run --with-editable . --with pytest --with pytest-asyncio python -m pytest
```
