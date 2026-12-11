# Live build and run UI

`tea build`, `tea brew` and `tea infuse` report progress on **stderr**. The
program's stdout is never touched: a `tea infuse` program sees exactly the same
file descriptors it would without the UI.

The UI is opt-out, terminal-only and free when disabled:

| Condition | Behaviour |
|---|---|
| stderr is not a terminal (pipe, CI, benchmark) | no animation, no banner; `tea build` prints one plain line, `tea infuse` prints nothing |
| `--quiet` | no animation, no banner and no plain result line |
| `--no-ui` (before or after the command) | no animation, no banner; `tea build` keeps the one-line result |
| `TEA_NO_UI=1` | same as `--no-ui` |
| `TERM=dumb` | same as `--no-ui` |
| `--verbose` | verbose phase lines, no animation, but the rich summary stays |
| non-UTF-8 locale (`LANG`/`LC_CTYPE`/`LC_ALL` without UTF-8) | ASCII spinner (`\|/-\`) and ASCII separators |

Colour follows the existing rules: `--color=always` wins, `--color=never` and
`--no-color` disable it, `NO_COLOR` disables it in `auto` mode, `CLICOLOR=0`
disables it, and `CLICOLOR_FORCE` (non-zero) forces it. The renderer reuses the
overview's uv-style palette from `src/cli/help.rs`.

## AOT (`tea build`, `tea brew`)

Five phases are instrumented around the existing pipeline calls, weighted for a
typical build:

| Phase | Weight | What is measured |
|---|---:|---|
| `read` | 2 % | reading the entry source |
| `frontend` | 33 % | `hydro_frontend::check_file`: parse, lower and type-check, including imports |
| `codegen` | 45 % | `hydro_codegen::compile_object_with_options` |
| `runtime` | 5 % | resolving `libhydro_runtime.a` |
| `link` | 15 % | the `CC` link (cache publication attempt included when it runs) |

The current phase has a spinner and a bar. Hydro does not expose a
per-function lowering callback, so a phase reports a real percentage only while
it can measure it; during `frontend`, `codegen` and `link` the bar is an
activity pulse (`···`) and the overall bar advances by completed phase weights.
No numbers are invented. Real counts appear as soon as the IR is available:
functions, classes, modules, IR nodes, object size and binary size.

Live frame (ANSI styling omitted, `COLUMNS=100`; the first frame is drawn only
if the build is still running after a 25 ms delay):

```text
  ⠼ link     [█████░░░░░░░░░░░░░░░░░░░]  ···
    overall  [████████████████████░░░░]  85% · 5 fns · 1 cls · 4 mods · 246 IR · obj 67 KiB
```

Successful builds end with a summary; the spinner block is cleared first, so
diagnostics and failures keep their existing layout. Captured from a real run
under `script -qec "tea build app.py --runtime-lib libhydro_runtime.a" /dev/null`:

```text
  ✓ Built app → ./app in 6.57 s
  ────────────────────────────────────────────────────────────────
  sources   4 files · 21 lines · 414 B
  program   5 functions · 1 class · 4 modules · 246 IR nodes
  timings   frontend 8.9 ms · codegen 708.8 ms · link 5.75 s
            read 26 us · runtime 8 us · total 6.57 s
  output    object 67 KiB · binary 173 MiB
  runtime   libhydro_runtime.a · 376 MiB · id 11c396aa
  profile   opt-level speed · flavor none · pgo off · cache miss
  compiler  cc · 1 thread · peak RSS 44 MiB
```

On a cache hit the phases that did not run show `0 us` and the profile row
reports `cache hit`:

```text
  ✓ Built hello → ./hello in 68.3 ms
  ...
  profile   opt-level speed · flavor none · pgo off · cache hit
```

`runtime id` is a cheap size+mtime fingerprint of the archive (not a content
hash). `peak RSS` is the process high-water mark from `/proc/self/status` on
Linux; other platforms simply omit it. Cranelift lowering is sequential, so the
thread count is one compiler thread; the renderer thread is separate and never
touches compilation.

The `sources` row re-reads the entry plus imported user modules that resolve
next to it. Bundled stdlib and site-packages sources are included in the
function/module/IR counts (they are compiled into the same program) but are not
re-read for the line/byte totals, which keeps the row focused on project code.

Non-terminal builds print one line and no rich summary:

```text
built ./hello (5.44 s)
```

## JIT (`tea infuse`)

The frontend compiles first. If stderr is a terminal, a compact banner is
printed before the program starts:

```text
  tea 0.1.0 · Hydro 0.1.0 · Python 3.14.9
  engine JIT · target x86_64-unknown-linux-gnu · opt-level speed
  file app.py · compile 5.9 ms · 5 functions · 4 modules
  runtime gc mixed roots (adaptive) · threads 1 · JIT, precise roots, profile off
10
```

The `10` is the program's own stdout; the banner is stderr-only. The compile
figure is the frontend (parse/lower/type-check) time. `run_jit` compiles
machine code and executes the program in one public call, so the JIT backend
time cannot be separated and is included in the optional footer's `run`/`wall`
figures.

The spinner starts lazily: a renderer thread that would finish before its 50 ms
delay draws nothing, so hello-world JIT runs stay output-free and do not pay for
a frame. There are no sleeps in the compiler path.

`--stats` (or `TEA_STATS=1`) appends a footer:

```text
  stats wall 403.0 ms · run 394.2 ms · peak RSS 49 MiB · gc 0 collections · 772 live
```

GC counters come from `hydro_runtime::gc_stats()`; the live object count is the
heap snapshot after the program exits. In non-terminal mode the banner and
footer are suppressed, exactly like the AOT live view.

## Rendering and tests

- `src/cli/ui/caps.rs` does terminal/locale/colour detection and is unit-tested
  with fake environments.
- `src/cli/ui/progress.rs` is the lock-free handle: atomics plus a renderer
  thread parked on a 16 ms tick; `Progress::finish()` unparks and joins it.
- `src/cli/ui/render.rs` is pure: `frame_lines` takes a `FrameView`, the
  elapsed time and `Capabilities`; `Renderer<W: Write>` writes complete frames.
  Unit tests feed a `Vec<u8>` and fake elapsed times and assert exact bytes,
  including cursor hide/restore and in-place clearing.
- `src/cli/ui/stats.rs` derives the public-API counters (including an exhaustive
  IR walk for classes and node counts), source totals and formatting helpers.
- The spinner uses braille frames at 13.3 fps (75 ms per frame). Cursor hide is
  paired with a restore in `Drop`; a SIGINT/SIGTERM handler writes the restore
  sequence with `libc::write` and re-raises the signal, so an interrupted build
  leaves a usable terminal and exit status 130.
