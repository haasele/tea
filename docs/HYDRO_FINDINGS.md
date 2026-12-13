# Hydro findings (Tea T3c)

This file records defects found while repairing the Tea end-to-end tests. The
oracle for behaviour is **CPython 3.14.9** (`uv run --python 3.14.9 python`).
The affected Hydro checkout is the sibling `../hydro` repository
(`a80ffaf`, "Modules: keep the full report (cluster run wrote a partial one)").

Tea does not patch Hydro. Each finding below has a minimal reproducer, the
CPython output, the Hydro output, a root-cause pointer, and the Tea tests that
are quarantined with `#[ignore = "hydro bug: Hn, see docs/HYDRO_FINDINGS.md"]`
until Hydro is fixed.

---

## H1 — Unhashable container errors include internal wrapper text

CPython builds the `TypeError` from the failing element type. Hydro wraps it
in an extra phrase and includes the container being hashed.

Minimal reproducer:

```python
try:
    set([[1]])
except TypeError as exc:
    print(exc)

d = {}
try:
    d[(1, [2])] = 3
except TypeError as exc:
    print(exc)
```

CPython 3.14.9:

```
unhashable type: 'list'
unhashable type: 'list'
```

Hydro:

```
cannot use 'list' as a set element (unhashable type: 'list')
cannot use 'tuple' as a dict key (unhashable type: 'list')
```

Root cause: the set/dict insertion paths in `hydro-runtime` prepend
`cannot use '<container>' as a ...` around the canonical message. Hydro's own
`../hydro/examples/expected/sets.txt` and `tuples.txt` already expect the
CPython text, so the runtime and its expected files disagree.

Quarantined Tea tests: `e2e::run_sets`, `e2e::run_sets_gc`,
`e2e::run_tuples`, `e2e::run_tuples_gc` (the golden text keeps CPython's
message).

---

## H2 — `threading.Thread.__init__` rejects `daemon=`

`threading.Thread` supports the keyword-only `daemon` argument; Hydro's
subclass surface does not accept it, even though it has a daemon flag.

Minimal reproducer:

```python
import threading

class T(threading.Thread):
    def __init__(self, n, daemon=False):
        super().__init__(daemon=daemon)
        self.n = n

t = T(21)
t.start()
t.join()
print(t.n)
```

CPython 3.14.9: prints `21` and exits 0.

Hydro:

```
TypeError: __init__() got an unexpected keyword argument 'daemon'
```

Root cause: the native `threading.Thread.__init__` keyword binder in
`hydro-runtime` does not declare the keyword-only `daemon` slot (the runtime
stores a daemon flag, but the constructor binding rejects the name).

Quarantined Tea test: `e2e::thread_subclass_and_stdlib_helpers_run`.

---

## H3 — `typing._GenericAlias` has no `__name__`

CPython's `typing` aliases proxy the unsubscripted origin's `__name__`.

Minimal reproducer:

```python
from typing import Tuple, Optional

Span = Tuple[int, int]
MaybeSpan = Optional[Span]
print(Span.__name__, MaybeSpan.__name__)
```

CPython 3.14.9:

```
Tuple Union
```

Hydro:

```
AttributeError: '_GenericAlias' object has no attribute '__name__'
```

Root cause: Hydro's `typing` alias value does not expose the proxied
`__name__` attribute of its origin.

Quarantined Tea test: `e2e::typing_alias_subscripts_are_runtime_values`.

---

## H4 — `multiprocessing.Process` method attributes are missing

Data attributes (`name`, `pid`, `exitcode`, `daemon`) resolve, but the methods
`start`, `join`, `is_alive` and `terminate` are not visible through ordinary
attribute access. Consequently every `Process.start()` program fails before
the native method dispatch can run.

Minimal reproducer:

```python
import multiprocessing

def f():
    pass

p = multiprocessing.Process(target=f)
print(hasattr(p, "start"), hasattr(p, "join"),
      hasattr(p, "is_alive"), hasattr(p, "terminate"))
p.start()
p.join()
```

CPython 3.14.9: prints `True True True True`, starts the child and exits 0.

Hydro:

```
False False False False
Traceback (most recent call last):
  ...
AttributeError: 'Process' object has no attribute 'start'
```

Root cause: `process_attr` in `hydro-runtime/src/core/methods.rs` answers only
the data attributes (`name`, `pid`, `exitcode`, `daemon`) and returns
`AttributeError` for everything else. It has no arm that returns a bound method
for `start`/`join`/`is_alive`/`terminate`. The separate `process_method`
dispatcher does implement those names, but it is only reached after the
attribute lookup succeeds, so it is unreachable for `p.start()` from Python.
(`thread_attr` has the corresponding bound-method arm; `process_attr` is
missing it.)

Quarantined Tea tests: `e2e::run_spawn`, `e2e::run_spawn_gc_stress`,
`e2e::run_multiprocessing`.

---

## H5 — `multiprocessing.Pool` deadlocks (parent and worker both block in read)

`Pool.map`/`Pool.apply` can hang forever. The pool creates one private
task/result `socketpair` per worker and allows at most one task in flight per
worker: the parent writes a task to worker *i*, then must read that worker's
result before writing its next task. The worker loop blocks on
`read(task_socket)`; the parent blocks on `read(result_socket)`.

Observed state of a hung run (read-only inspection of leftover processes from
another checkout):

* every remaining process is in `unix_stream_read_generic` (a blocking
  `read(2)`), not in a wait on the child;
* each process holds 8–9 socket descriptors (the four queue socketpairs plus
  the queue state), i.e. both ends of the pairs are still open;
* no worker ever writes the missing result and no sentinel arrives.

Minimal reproducer: `../hydro/examples/pool.py` (fork) and
`../hydro/examples/pool_spawn.py` (spawn):

```python
import multiprocessing

def square(x):
    return x * x

pool = multiprocessing.Pool(2)
print(pool.map(square, [1, 2, 3, 4]))
pool.close()
pool.join()
```

Expected (CPython 3.14.9): `[1, 4, 9, 16]` and exit 0.

Why it cannot recover: `Pool.close()` only writes the `None` shutdown sentinel
after all outstanding results have been collected, so it cannot break a wait
for a result that will never arrive. `read_result` polls with a 200 ms timeout
but only gives up when `child_alive(pid)` reports the child gone; a lost
wakeup, a worker that exits between the task write and its result, or a frame
consumed through an inherited descriptor leaves the parent reading a socket
whose peer end is still open (held by the other side), so `read` never sees
EOF. The same shape applies to `fork` and `spawn` (spawn adds the
`__spawn` re-exec and payload file).

Status on this checkout (`a80ffaf`): the two pool examples pass repeatedly
(6/6 runs, ~0.05–0.13 s each), so the deadlock is not currently reproducible
from Tea. It is nevertheless quarantined as requested because the failure mode
is a hard hang rather than a test failure. Quarantined Tea tests:
`e2e::run_pool`, `e2e::run_pool_spawn`.

---

## H6 — `asyncio.gather` returns a list instead of an awaitable

CPython's `asyncio.gather(*awaitables)` returns a future; the caller awaits it.
Hydro runs the gathered coroutines synchronously and returns a plain list.

Minimal reproducer:

```python
import asyncio

async def sleeper(value):
    await asyncio.sleep(0.01)
    return value

async def main():
    return await asyncio.gather(sleeper(1), sleeper(2))

print(asyncio.run(main()))
```

CPython 3.14.9:

```
[1, 2]
```

Hydro:

```
Traceback (most recent call last):
  ...
TypeError: 'list' object can't be awaited
```

Root cause: the native `gather` in
`hydro-runtime/src/modules/asyncio/mod.rs` performs the join and returns
`collect_results(...)`, a Hydro list; it never produces an awaitable wrapper
for the `await` expression.

Quarantined Tea test: `fibers::gather_runs_coroutines_concurrently_in_input_order`.

---

## H7 — `asyncio.TaskGroup` fails the async-with protocol precheck

`task_group_method` implements `__aenter__`/`__aexit__` natively, but the class
object does not advertise them, so the frontend's protocol precheck rejects
`async with`.

Minimal reproducer:

```python
import asyncio

async def main():
    async with asyncio.TaskGroup() as group:
        group.create_task(asyncio.sleep(0))

asyncio.run(main())
```

CPython 3.14.9: exits 0.

Hydro:

```
TypeError: 'TaskGroup' object does not support the asynchronous context
manager protocol (missed __aexit__ method)
```

Root cause: `task_group_class` in
`hydro-runtime/src/modules/asyncio/mod.rs` builds the class with only the
`__asyncio_task_group__` marker attribute. The async-with lowering
(`with_protocol_precheck` in `hydro-frontend/src/lower/mod.rs`) checks the
class for `__aexit__`/`__aenter__` before emitting the calls, and the marker
does not satisfy it. The native method table is therefore bypassed. This also
breaks `../hydro/examples/async_generators.py` (line 62).

Quarantined Tea tests: `fibers::task_group_overlaps_tasks_in_creation_order`,
`fibers::task_group_cancels_siblings_and_propagates_the_error`,
`fibers::async_examples_match_cpython_expected_output`,
`fibers::async_examples_run_under_aot` (the latter covers the same example
under AOT).

---

## H8 — Invalid regular expressions raise a bare `Exception`

CPython 3.14 raises `re.PatternError` (the renamed `re.error`) with a
positional message. Hydro raises the generic built-in `Exception`.

Minimal reproducer:

```python
import re

re.compile("(")
```

CPython 3.14.9:

```
re.PatternError: missing ), unterminated subpattern at position 0
```

Hydro:

```
Exception: unclosed group
```

Root cause: the regex compiler in `hydro-runtime` reports its parse failure
through the generic exception class instead of constructing the `re.error` /
`re.PatternError` class (and it does not include the source position).

Quarantined Tea test: `stdlib_core::re_invalid_pattern_raises_pattern_error`.
The successful `re` behaviour (`re_search_groups_sub_split_and_compile`)
stays enabled.
