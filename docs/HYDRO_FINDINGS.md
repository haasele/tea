# Hydro findings from the Tea end-to-end suite

Tea links the Hydro runtime/compiler from the sibling `../hydro` checkout. Tea
may not edit that checkout, so every genuine Hydro bug found while fixing the
Tea end-to-end suite is recorded here. The affected Tea tests keep the CPython
3.14.9 expectation (the oracle) and carry:

```rust
#[ignore = "hydro bug: HB-N, see docs/HYDRO_FINDINGS.md"]
```

unless the divergence is a stale Tea expectation, which is fixed in the test
instead (see [Stale Tea expectations](#stale-tea-expectations)). HB-8 is the
exception: the reported pool hang was caused by a Hydro defect already fixed in
this checkout, so `run_pool`/`run_pool_spawn` stay active; HB-11 is a latent
fork bug with no test of its own. Oracles were run with
`uv run --python 3.14.9 python <program>`; Hydro output comes from
`target/debug/tea infuse <program>` built at Tea `c9d49fe` against Hydro
`a80ffaf`.

## HB-1: `multiprocessing.Process` lacks `start`/`join`/`is_alive`

**Affected tests:** `e2e::run_spawn`, `e2e::run_spawn_gc_stress`,
`e2e::run_multiprocessing`.

Minimal repro:

```python
import multiprocessing

def child():
    print("child ran")

if __name__ == "__main__":
    p = multiprocessing.Process(target=child)
    print(type(p).__name__)
    p.start()
    p.join()
    print(p.exitcode)
```

CPython 3.14.9:

```
Process
child ran
0
```

Hydro:

```
Process
Traceback (most recent call last):
  File "hb1.py", line 9, in <module>
AttributeError: 'Process' object has no attribute 'start'
```

**Cause.** `multiprocessing_call("Process")` returns
`value::process_new(...)` (`crates/hydro-runtime/src/modules/multiprocessing/mod.rs:344`),
and the resulting native object exposes only `name`, `pid`, `exitcode` and
`daemon` through `process_attr`
(`crates/hydro-runtime/src/core/methods.rs:8066`). The vendored Python class
that defines `start`/`join`/`is_alive`
(`stdlib/py/multiprocessing/process.py:110`) is never bound.

**Fix belongs in Hydro:** expose the `Process` methods on the native object or
bind the vendored `context.Process` class.

## HB-3: `chr()` maps lone surrogates to a printable private-use character

**Affected tests:** `e2e::run_builtins`, `e2e::run_builtins_gc`.

Minimal repro:

```python
c = chr(0xD800)
print(ord(c))
print(c)
```

CPython 3.14.9:

```
55296
Traceback (most recent call last):
  ...
UnicodeEncodeError: 'utf-8' codec can't encode character '\ud800' in position 0: surrogates not allowed
```

(exit 1; `chr(0xD800)` itself succeeds and `ord` round-trips, only printing
fails.)

Hydro:

```
55296
󰀀
```

(exit 0; the bytes are `f3 b0 80 80`, U+F0000.)

**Cause.** `builtins::chr_value`
(`crates/hydro-runtime/src/core/builtins.rs:518`) stores surrogates through the
runtime's surrogate mirror: `value::str_from_codes` /
`str_push_code` (`crates/hydro-runtime/src/core/value.rs:5846`) remaps
`U+D800..=U+DFFF` into a reserved private-use block instead of preserving the
lone surrogate for an encoding error. Hydro's internal mirror is deliberate,
but the stdio/UTF-8 encoder must translate it back to a surrogate and raise
`UnicodeEncodeError` like CPython, not emit U+F0000.

The golden text in `tests/e2e.rs` (`chr() arg cannot be a surrogate code
point`) is also not CPython 3.14 behavior: `chr()` accepts surrogates and
printing is what fails. `../hydro/examples/builtins.py` wraps the call in
`except ValueError`, so the example itself cannot be CPython-accurate until
Hydro fixes the encoder.

## HB-4: `threading.Thread.__init__` rejects the `daemon` keyword

**Affected test:** the `thread_subclass_helpers_run` half of
`e2e::thread_subclass_and_stdlib_helpers_run`.

Minimal repro:

```python
import threading
class T(threading.Thread):
    def __init__(self):
        super().__init__(daemon=False)
t = T()
print(t.daemon)
```

CPython 3.14.9: `False` (exit 0).

Hydro:

```
Traceback (most recent call last):
  File "hb4.py", line 4, in T.__init__
TypeError: __init__() got an unexpected keyword argument 'daemon'
```

**Cause.** `threading_thread_base()`
(`crates/hydro-runtime/src/modules/_thread/mod.rs:420`) registers
`_threadbase_init` as a four-argument native function without parameter names;
keyword binding rejects `daemon` before `super_init`'s
`_threadbase_init` special case
(`crates/hydro-runtime/src/core/methods.rs:672`) can accept it. The direct
factory `threading.Thread(daemon=True)` works, so only the subclass
`super().__init__(daemon=...)` path is broken.

## HB-5: subscripted `typing.Tuple.__name__` is missing

**Affected test:** `e2e::typing_alias_subscripts_are_runtime_values`.

Minimal repro:

```python
from typing import Tuple
print(Tuple[int, int].__name__)
```

CPython 3.14.9: `Tuple`.

Hydro:

```
Traceback (most recent call last):
  File "hb5.py", line 2, in <module>
AttributeError: '_GenericAlias' object has no attribute '__name__'
```

`Optional[int].__name__` works (`Union`), so the gap is specific to the
`Tuple`/`List`/... aliases whose name is synthesized by
`_BaseGenericAlias.__getattr__`
(`stdlib/py/typing.py:1280`). The generic getter does not reach the
`'_name'`/`__origin__.__name__` fallback for that alias form.

## HB-6: `asyncio.TaskGroup` is not usable as an async context manager

**Affected tests:** `e2e::task_group_overlaps_tasks_in_creation_order`,
`e2e::task_group_cancels_siblings_and_propagates_the_error`,
`fibers::async_examples_match_cpython_expected_output`,
`fibers::async_examples_run_under_aot`.

Minimal repro:

```python
import asyncio
async def main():
    async with asyncio.TaskGroup() as tg:
        tg.create_task(asyncio.sleep(0))
print(asyncio.run(main()))
```

CPython 3.14.9: `None` (exit 0).

Hydro:

```
Traceback (most recent call last):
  File "hb6.py", line 3, in main
TypeError: 'TaskGroup' object does not support the asynchronous context manager protocol (missed __aexit__ method)
```

**Cause.** The native `TaskGroup` implements `__aenter__`/`__aexit__` in
`task_group_method` (`crates/hydro-runtime/src/modules/asyncio/mod.rs:840`),
and direct method dispatch reaches it through `instance_method`
(`crates/hydro-runtime/src/core/methods.rs:1107`). The `async with` lowering
resolves the protocol through generic attribute lookup, and `getattr_named`
has no TaskGroup branch, so `__aenter__`/`__aexit__` are invisible. The
`Pool` branch (`core/methods.rs:6140`) shows the missing pattern.

`task_group_cancels...` was also updated to `except* ValueError:` because
CPython closes a failing TaskGroup with an `ExceptionGroup`; the test remains
ignored until HB-6 is fixed.

## HB-7: `asyncio.gather()` returns a plain list instead of an awaitable

**Affected test:** `e2e::gather_runs_coroutines_concurrently_in_input_order`.

Minimal repro:

```python
import asyncio
async def one():
    await asyncio.sleep(0)
    return 1
async def main():
    return await asyncio.gather(one(), one())
print(asyncio.run(main()))
```

CPython 3.14.9: `[1, 1]` (exit 0).

Hydro:

```
Traceback (most recent call last):
  File "hb7.py", line 4, in main
TypeError: 'list' object can't be awaited
```

**Cause.** `gather` (`crates/hydro-runtime/src/modules/asyncio/mod.rs:949`)
runs the coroutines and returns a Hydro list immediately; CPython returns a
future that is awaitable (and that the loop settles). Code that awaits
`gather()` therefore fails in Hydro.

## HB-9: `map`/`filter` non-callable error text differs from CPython

**Affected tests:** `e2e::check_map_noncallable`,
`e2e::check_filter_noncallable` (their static check was relaxed to match
CPython, which compiles these programs and raises at runtime).

Minimal repro:

```python
try:
    list(map(5, [1]))
except TypeError as e:
    print("map:", e)
try:
    list(filter(5, [1]))
except TypeError as e:
    print("filter:", e)
```

CPython 3.14.9:

```
map: 'int' object is not callable
filter: 'int' object is not callable
```

Hydro:

```
map: map() argument 1 must be callable
filter: filter() argument 1 must be callable or None
```

**Cause.** The callable pre-check in
`crates/hydro-runtime/src/core/iter.rs:1422`/`:1446` (mirrored in
`crates/hydro-runtime/src/abi.rs:4078`) raises its own wording instead of
CPython's call-site `TypeError: 'int' object is not callable`.

## HB-10: `Ellipsis` is lowered to `None`

**Affected test:** `e2e::ellipsis_matches_cpython` (the active
`e2e::run_del_and_console_probes` no longer probes `...`).

Minimal repro:

```python
print(...)
print(repr(...))
print(... is Ellipsis)
print(type(...).__name__)
```

CPython 3.14.9:

```
Ellipsis
Ellipsis
True
ellipsis
```

Hydro:

```
None
None
False
NoneType
```

**Cause.** The `...` literal is lowered to the runtime's `NONE` singleton
(`crates/hydro-codegen` / `crates/hydro-interp` constant folding) instead of
the distinct `Ellipsis` singleton, so identity, `repr` and `type` all report
`None`.

## HB-8: `multiprocessing.Pool` hang (fixed in Hydro `dee50ee`)

**Affected tests:** `e2e::run_pool`, `e2e::run_pool_spawn` (kept active; **no**
`#[ignore]`). The reported "never finishes" hang is a pre-`dee50ee` failure and
was proven against a recovered pre-fix binary; it does not reproduce at
`a80ffaf`.

Pre-fix failure chain:

1. `pool.map(...)` has a dynamically typed receiver, so the frontend lowers it
   to `GetAttr` (`crates/hydro-frontend/src/lower/mod.rs:25469-25474`,
   `:25891-25894`).
2. Pre-fix `getattr_named` exposed only `__enter__`/`__exit__` for a `Pool`
   (`core/methods.rs`, parent of `dee50ee`), so `pool.py:13` and
   `pool_spawn.py:14` abort with `AttributeError: 'Pool' object has no attribute
   'map'` *before* `Pool.close()`.
3. `new_pool` has already forked the workers (`concurrency/pool.rs:60-115`);
   each is blocked in `run_worker`'s blocking
   `process::queue_get(state, true, None)` (`pool.rs:728-736`). The shutdown
   sentinel is only written by `Pool.close()` (`pool.rs:217-252`).
4. `PoolState::drop` only runs during a GC sweep, and an uncaught exception
   exits without another collection, so the workers survive their parent.
5. Forked/`exec`ed workers inherit the test's stdout/stderr pipes, so
   `Command::output()` in `tests/e2e.rs:47-54` never reaches EOF. The test
   wedges instead of failing. Four such orphans from the pre-fix binary were
   still alive in a deleted lane with `wchan=unix_stream_read_generic` and the
   exact pipe fds.

Fix: `dee50ee` (`orch(S1): ... pool hang`) exposes
`map | apply | close | join | terminate | __enter__ | __exit__` through the
Pool attribute getter (`core/methods.rs:6136-6150`). Verified:

- Pre-fix recovered binary: deterministic `AttributeError` + 2 orphan workers;
  a Rust `Command::output()` replica hangs (kill after 8 s).
- Current binary: `[1, 4, 9, 16]\n42\n`, exit 0, no children left. 128/128
  stress runs (16-way, half with `HYDRO_GC_THRESHOLD=1`) and 6/6 with
  `HYDRO_GC_STRESS=1` pass; four full `cargo nextest run --workspace` runs and
  50 filtered repeats also pass.

The tests therefore stay active as the regression guard for the getattr fix.
The residual "test can wedge on pipe EOF if `tea` exits with a live worker"
hazard is in the Tea test helper, not the pool: `Command::output()` waits for
EOF. It is out of scope here because the pool examples always reach
`close()`/`join()` and no longer fail.

## HB-11: forking a `Pool` from a multithreaded program can deadlock the child

**Not exercised by the Tea suite** (the e2e programs are single-threaded), but
found while investigating HB-8; recorded so it is not conflated with the fixed
regression.

Repro: two Python threads doing small list allocations while the main thread
creates a two-worker `Pool` and calls `map`. Under build load this timed out in
6/8 runs (`wchan=__futex_wait` in one worker); on a quiet machine 0/13.

**Cause (partly inferred).** `fork()` copies locked `std::sync::Mutex`es. If
another thread is inside `heap::allocate`'s `GLOBAL` lock
(`gc/heap.rs:579`, `:3375-3380`) or the collector/registry locks
(`gc/heap.rs:2707`, `:2775-2780`, `:4142`) at the instant
`start_worker` forks (`concurrency/pool.rs:132-145`), the child inherits the
lock held. `process::child_after_fork` → `heap::after_fork_child` then takes
`lock_thread_registry` (`gc/heap.rs:4518-4543`) and `reset_colors` takes
`lock_global` (`:4574-4595`), and blocks forever in `__futex_wait`. The parent
then waits forever in `read_result` because the worker is alive, so the
liveness poll never fires.

A worse variant (threads calling `gc.collect()` while the main thread creates a
Pool) failed 8/8 with 5× `RuntimeError: Pool.map(): iterable changed while
collecting tasks`, 2× SIGSEGV and 1× SIGABRT. This needs its own Hydro
investigation before `multiprocessing.Pool` is used from threaded programs.

## HB-12: invalid regex raises a bare `Exception` with non-CPython text

**Affected test:** `stdlib_core::re_invalid_pattern_raises_pattern_error`.

Minimal repro:

```python
import re
re.compile("(")
```

CPython 3.14.9 (exit 1):

```
re.PatternError: missing ), unterminated subpattern at position 0
```

Hydro (exit 1):

```
Traceback (most recent call last):
  File "re_inv.py", line 2, in <module>
Exception: unclosed group
```

**Cause.** The regex compiler surfaces its internal error as a plain
`Exception` with the engine's wording instead of CPython's `re.PatternError`
(a direct `Exception` subclass) and the position-qualified message. Tea cannot
map it without faking; the test keeps the CPython golden and is ignored.

## Stale Tea expectations

These were not Hydro bugs; the test encoded an older Python/Hydro format and
was updated to the CPython 3.14.9 oracle (details in the commit that changed
`tests/`):

| Test | Old expectation | CPython 3.14.9 / Hydro |
|---|---|---|
| `e2e::run_uncaught` | `ZeroDivisionError: integer division or modulo by zero` | `division by zero` |
| `e2e::run_exceptions_caught` | same old message | `caught: division by zero` |
| `e2e::run_sets(_gc)` | `hash unhashable type: 'list'` | `cannot use 'list' as a set element (unhashable type: 'list')` |
| `e2e::run_tuples(_gc)` | `hash unhashable type: 'list'` | `cannot use 'tuple' as a dict key (unhashable type: 'list')` |
| `e2e::method_value_raises_attribute_error` | method read raises `AttributeError` | bound method value is callable |
| `e2e::test_command_reports_pass_and_fail` | frontend `HYD0101` | runtime `NameError` |
| `e2e::unknown_name_help` | static `HYD0101` | runtime `NameError` |
| `e2e::lint_checks_all_files` | `HYD0101` | syntax error `HYD0001` |
| `e2e::check_comp_noniterable` | static rejection | runtime `'int' object is not iterable` |
| `e2e::check_in_noniterable` | static rejection | runtime `argument of type 'int' is not a container or iterable` |
| `e2e::check_sum_arg_type` | static rejection | runtime `sum() can't sum strings [use ''.join(seq) instead]` |
| `e2e::check_json_member_unknown` | static rejection | runtime `module 'json' has no attribute 'nope'` |
| `e2e::check_module_member_unknown` | static rejection | runtime `module 'math' has no attribute 'nope'` |
| `e2e::check_os_member_unknown` | static rejection | runtime `module 'os' has no attribute 'nope'` |
| `e2e::check_lambda_star` | static rejection | runs, prints `(1, 2)` |
| `e2e::run_del_and_console_probes` | `del x; return x` returns `None` | `UnboundLocalError` |
| `exceptions::user_classes_inherit_builtin_exception_classes` | `<class 'E'>` | `<class '__main__.E'>` |
| `fibers::throw_rejects_non_exception_values` | `throw() argument must be an exception instance` | `exceptions must be classes or instances deriving from BaseException, not int` |
| `fibers::delegating_to_the_running_generator_*` | caught `RuntimeError` | `ValueError` |
| `stdlib_core::math_functions_and_constants_behave` | `math domain error` | `expected a nonnegative input, got -1.0` |
| `stdlib_core::random_seeded_streams_and_bounds` | non-CPython stream | CPython Mersenne Twister stream |
| `stdlib_core::re_search_groups_sub_split_and_compile` | `flags == 0` | `flags == 32` |
| `stdlib_core::os_path_and_pathlib_filesystem_operations` | `OSError: remove:` | `FileNotFoundError: [Errno 2] No such file or directory:` |
| `stdlib_core::io_and_csv_roundtrip_text_files` | `csv.reader("not a file")` fails | `csv.reader(5)` raises `'int' object is not iterable` |
| `user_modules::function_local_*_import_call_*` | runtime `ModuleNotFoundError` | function-local imports work |
