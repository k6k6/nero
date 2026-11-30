# Terminal scrollback benchmark

Changing the shared scrollback storage from `Vec` to `VecDeque` removes the
history-index shift on each inserted or restored row. Both terminal backends use
this storage. The measurements below compare each backend with its own unchanged
baseline; they do not establish general performance differences between engines.

Measured on 2026-11-25: Linux x86_64, AMD Ryzen 7 7840H, rustc 1.99.0, release
`opt-level=3`, fat LTO. The experimental backend linked the system
libghostty-vt 1.0.1. Each value is the median of seven runs, with baseline and
changed binaries run sequentially and their order reversed on alternating rounds.

[terminal_spec.lua](terminal_spec.lua) attaches a 32×8 terminal, fills the specified
history capacity, warms up eviction with another 256 rows, then sends 4,000
numbered lines through `nvim_open_term()` / `nvim_chan_send()`. Prefill, warmup and
payload construction are excluded from timing. Plain and ANSI cases contain the
same text; ANSI adds color and bold sequences. Assertions check the final line
count, oldest retained line and all retained measured lines.

`Parse` measures the synchronous channel call, including parsing and scrollback
callbacks. `Refreshed` measures from the same start through the final buffer
refresh and an editor redraw. It includes the existing 10 ms refresh scheduling
delay when it has not already elapsed, plus polling overhead; it is not an
additional duration to add to `Parse`. In particular, lower parsing time need not
reduce this total equally at small capacities. No PTY, RPC transport or UI-client
rendering throughput is measured.

All times are milliseconds for 4,000 lines; lower is better.

| Backend | History rows | Output | Parse before | Parse after | Refreshed before | Refreshed after |
| --- | ---: | --- | ---: | ---: | ---: | ---: |
| Default | 1,000 | Plain | 3.469 | 2.741 | 11.419 | 11.338 |
| Default | 1,000 | ANSI | 5.867 | 4.070 | 11.625 | 11.265 |
| Default | 10,000 | Plain | 10.850 | 2.631 | 12.772 | 12.727 |
| Default | 10,000 | ANSI | 11.693 | 3.436 | 13.663 | 12.391 |
| Default | 50,000 | Plain | 50.619 | 2.627 | 52.623 | 12.568 |
| Default | 50,000 | ANSI | 51.458 | 3.489 | 53.492 | 12.830 |
| Ghostty | 1,000 | Plain | 9.241 | 8.475 | 10.812 | 10.050 |
| Ghostty | 1,000 | ANSI | 15.339 | 14.255 | 15.929 | 14.800 |
| Ghostty | 10,000 | Plain | 17.326 | 8.874 | 19.211 | 11.939 |
| Ghostty | 10,000 | ANSI | 22.740 | 15.658 | 24.741 | 17.582 |
| Ghostty | 50,000 | Plain | 62.455 | 12.039 | 64.480 | 13.965 |
| Ghostty | 50,000 | ANSI | 67.735 | 18.230 | 69.721 | 20.167 |

At 50,000 history rows, median parsing time fell by 93–95% for the default
backend and 73–81% for Ghostty in these workloads. Small-capacity results have
more overlap between individual samples. These Linux measurements do not cover
interactive input latency, memory use, resize speed or other platforms.

The original benchmark stopped at 50,000 because the Ghostty adapter then
lost history around its native 100,000-row limit. A subsequent tracked-row
synchronization fix resolves that case; these capacities remain unchanged for
comparison. [ghostty_history_spec.lua](../functional/terminal/ghostty_history_spec.lua)
now exercises output beyond the native limit.
[scrollback_storage_spec.lua](../functional/terminal/scrollback_storage_spec.lua)
covers ordering, eviction, limit changes, clearing and resize behavior separately.

Release validation covered 243 cases across the scrollback storage, scrollback,
alternate screen, buffer, highlight, window, API and synchronized output suites.
The default backend passed all 243 before and after the change. Ghostty passed
221 and failed the same 22 named cases before and after; neither run skipped a
case. Both new storage tests passed on both backends. The changed Ghostty build
also passed its 12 dedicated cases. Both backend configurations passed Clippy,
and Rust/Lua formatting checks passed. These are the storage-change results;
current compatibility results after the history synchronization fixes are in
[GHOSTTY.md](../../src/nvim/vterm/GHOSTTY.md).

Run the current implementation with either backend:

```sh
cargo xtask benchmark --release test/benchmark/terminal_spec.lua
cargo xtask benchmark --release --ghostty-vt test/benchmark/terminal_spec.lua
```

For a before/after comparison, preserve each release binary before replacing it,
keeping its filename `nero`. For example, before making the storage change:

```sh
cargo xtask build --release --build-dir target/terminal-bench-fixtures
mkdir -p target/terminal-bench-before
cp target/release/nero target/terminal-bench-before/nero
```

After the change, build and preserve the second binary:

```sh
cargo xtask build --release --build-dir target/terminal-bench-fixtures
mkdir -p target/terminal-bench-after
cp target/release/nero target/terminal-bench-after/nero
cargo xtask benchmark --release --build-dir target/terminal-bench-fixtures --nvim-bin target/terminal-bench-before/nero test/benchmark/terminal_spec.lua
cargo xtask benchmark --release --build-dir target/terminal-bench-fixtures --nvim-bin target/terminal-bench-after/nero test/benchmark/terminal_spec.lua
```

Repeat the pair seven times, alternating order, and compare medians for matching
cases. Use identical compiler settings and dependencies for both builds. To
compare Ghostty builds, add `--ghostty-vt` to both **build** commands and keep
their artifacts in separate directories. With `--nvim-bin`, the preserved binary
selects the backend; do not also pass `--ghostty-vt`. Custom-binary benchmark runs
do not stage fixtures themselves, so retain the build directory populated by
`cargo xtask build`.

The original run's raw samples, summary and individual logs are available in
`/tmp/nero-scrollback-perf/benchmark-samples.json`, `benchmark-summary.json` and
`bench-*.log` in this workspace. Those temporary artifacts are not repository
fixtures; use the commands above to generate new measurements.

## Ghostty history synchronization follow-up

After the deque change, the tracked-row synchronization fix was compared with
the preserved Ghostty deque baseline under the same environment and workloads.
Seven alternating before/after pairs produced these medians in milliseconds:

| History rows | Output | Parse before | Parse after | Refreshed before | Refreshed after |
| ---: | --- | ---: | ---: | ---: | ---: |
| 1,000 | Plain | 9.297 | 8.690 | 10.309 | 10.292 |
| 1,000 | ANSI | 14.392 | 15.124 | 14.942 | 15.730 |
| 10,000 | Plain | 9.308 | 8.918 | 12.288 | 11.874 |
| 10,000 | ANSI | 15.163 | 15.545 | 17.177 | 17.456 |
| 50,000 | Plain | 13.056 | 12.673 | 14.972 | 14.623 |
| 50,000 | ANSI | 18.881 | 18.972 | 20.918 | 21.006 |

This is a correctness change, not an established throughput improvement.
The ANSI medians increased by 5.1%, 2.5% and 0.5%; individual sample ranges
overlapped in every case. The native row marker uses fresh grid snapshots to
avoid walking historical pages when the marker and active top share a page.
These below-limit workloads do not quantify throughput during native pruning;
the new functional suite checks correctness across that boundary instead.
Raw data and logs are in `/tmp/nero-ghostty-history/benchmark-samples.json`,
`benchmark-summary.json` and `benchmark-*.log` in this workspace.

## Ghostty blank-cell colors and alternate-screen compatibility

Measured on 2026-11-25 on the same Linux x86_64 / Ryzen 7 7840H host, with
rustc 1.99.0, release `opt-level=3` and fat LTO. This comparison uses external
libghostty-vt **1.0.3-dev+10473f6 on both sides**: the preserved Nero/Ghostty baseline links
the unpatched library, and the changed binary links the same version with the
Nero compatibility patch and the updated adapter. It includes the final
alternate-screen history synchronization and bounded resize-growth fixes.
It is separate from the earlier system-library measurements above.

Seven pairs ran sequentially, before/after on odd rounds and after/before on
even rounds, while other build and test work was paused. Each invocation ran
all six history workloads plus the two new workloads in
[terminal_compat_spec.lua](terminal_compat_spec.lua). All 112 workload runs
passed their text and line-count assertions. These timing assertions do not
validate erase colors; the functional compatibility suites do that separately.

The new workloads attach an 80×24 terminal and process 1,000 frames after an
identical warmup. Each frame changes the RGB foreground while retaining the
same RGB background, then either erases the display or scrolls a partial
region three rows up and two rows down, followed by a short text write.
Payload construction and warmup are excluded from timing. The `Parse` and
`Refreshed` boundaries are the same as above; the latter remains influenced
by the terminal refresh scheduling delay.

Values are milliseconds, shown as **median [min–max]** over seven runs.
Percent changes compare medians; a positive value means more time.
History cases time 4,000 lines, and erase/scroll cases time 1,000 frames.

| Workload | Parse before | Parse after | Change | Refreshed before | Refreshed after | Change |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Plain, 1,000 history rows | 8.789 [8.355–10.417] | 8.991 [8.452–9.199] | +2.3% | 10.984 [10.083–11.603] | 10.623 [10.054–10.903] | −3.3% |
| ANSI, 1,000 history rows | 14.754 [14.627–14.944] | 13.334 [13.158–13.809] | −9.6% | 15.356 [15.170–15.511] | 13.906 [13.691–14.428] | −9.4% |
| Plain, 10,000 history rows | 9.298 [9.153–9.354] | 8.719 [8.531–10.505] | −6.2% | 12.306 [11.227–13.094] | 11.790 [11.580–13.287] | −4.2% |
| ANSI, 10,000 history rows | 15.587 [15.377–17.792] | 13.895 [13.613–16.192] | −10.9% | 17.497 [17.265–19.730] | 15.770 [15.487–18.074] | −9.9% |
| Plain, 50,000 history rows | 12.367 [12.170–14.229] | 11.806 [11.561–12.374] | −4.5% | 14.293 [14.065–16.224] | 13.733 [13.448–14.250] | −3.9% |
| ANSI, 50,000 history rows | 18.871 [18.718–19.529] | 17.703 [17.227–18.990] | −6.2% | 20.842 [20.657–21.489] | 19.645 [19.162–20.999] | −5.7% |
| Colored display erase | 2.036 [1.791–2.534] | 3.069 [2.771–3.374] | +50.7% | 10.944 [9.860–11.780] | 11.077 [9.789–11.324] | +1.2% |
| Colored region scroll | 3.556 [3.529–3.738] | 4.432 [4.275–4.506] | +24.6% | 10.580 [10.493–11.458] | 10.720 [10.326–12.006] | +1.3% |

Preserving erased foreground colors adds measurable parsing work in these
repeated erase/scroll workloads: approximately 1.03 and 0.88 microseconds per
frame, respectively. Their parsing sample ranges do not overlap. Their total
refresh times change much less because the existing refresh delay dominates.
The ordinary history cases have lower medians in five of six workloads, but
most sample ranges overlap; this change does not establish a general terminal
throughput improvement. The experiment does not measure interactive latency,
memory usage, resize latency, PTY costs or other platforms.

The exact commands for each pair were:

```sh
LD_LIBRARY_PATH=/tmp/nero-ghostty-prefix/lib cargo xtask benchmark --release --nvim-bin /tmp/nero-ghostty-compat/baseline-ghostty/nero test/benchmark/terminal_spec.lua test/benchmark/terminal_compat_spec.lua
LD_LIBRARY_PATH=/tmp/nero-ghostty-compat/native-prefix/lib cargo xtask benchmark --release --nvim-bin /tmp/nero-ghostty-compat/changed-ghostty/nero test/benchmark/terminal_spec.lua test/benchmark/terminal_compat_spec.lua
```

Raw samples, binary SHA256 hashes, library paths and summaries are saved in
`/tmp/nero-ghostty-compat/benchmark-compat-samples.json` and
`benchmark-compat-summary.json`. The fourteen logs are
`benchmark-compat-01-1-before.log` through
`benchmark-compat-07-2-after.log` in that directory. As with the earlier
measurements, these are temporary workspace artifacts rather than repository
fixtures.

## Unicode compatibility and dirty-row refresh

Measured on 2026-11-25 on the same Linux x86_64 / Ryzen 7 7840H host, with
rustc 1.99.0, release `opt-level=3` and fat LTO. Seven alternating pairs compare
the preserved color/resize-compatible Ghostty build with the Unicode/IL/DL
compatibility and dirty-row update. Both external libraries are based on
**1.0.3-dev+10473f6**, with their corresponding before/after compatibility
patches. These are measurements of the complete integration change, not an
isolated attribution of every CPU difference to dirty rows.

All **154 workload runs passed**: fourteen invocations each ran the three new
refresh cases, six history cases and two colored erase/scroll cases. Build and
test work was paused while measuring.

[terminal_refresh_spec.lua](terminal_refresh_spec.lua) attaches a 120×40
terminal with one retained history row, initializes all rows, and warms up ten
frames. Each of 120 measured frames sends a unique update, waits for it to
reach the buffer and requests a redraw before sending the next frame. The cases
update one middle row, a progress bar on the bottom row, or scroll one full row.
Final assertions check every visible row, total line count and the retained
history row. Payload construction and warmup are excluded.

`CPU` is the editor process user+system time from `uv.getrusage()`, including
Lua polling and buffer callbacks. `Elapsed` includes the existing 10 ms refresh
scheduling delay, polling and redraw. Neither measures PTY transport or an
external UI client. `Updated rows` sums replaced/appended rows reported to
`on_lines`; it does not count deleted rows or unique pixels. Full scroll has
4,920 rows: 120 × (40 visible rows + one history append).

Times are milliseconds per 120 frames, shown as **median [min–max]**.

| Workload | CPU before | CPU after | Change | Elapsed before | Elapsed after | Updated rows before → after |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| single row | 191.667 [181.168–206.962] | 20.965 [15.853–23.712] | -89.1% | 1390.793 [1380.009–1421.751] | 1219.010 [1215.567–1223.987] | 4800 → 120 |
| progress bar | 189.224 [185.343–205.888] | 23.185 [19.038–29.055] | -87.7% | 1391.315 [1354.710–1413.878] | 1221.508 [1212.616–1225.507] | 4800 → 120 |
| full scroll | 169.357 [156.206–174.917] | 171.702 [169.772–183.392] | +1.4% | 1366.526 [1357.776–1374.089] | 1383.991 [1374.013–1386.497] | 4920 → 4920 |

Local-update CPU medians fell by 88–89%, with non-overlapping sample ranges;
buffer row work fell by 97.5%. Elapsed time fell by about 12% because the
existing scheduling delay remains. Full-scroll CPU increased by 1.4% with
overlapping samples; its elapsed median increased by 1.3%. This demonstrates
a benefit for these local updates, not a general terminal throughput gain.

The established history and color workloads remain unchanged. Times below are
milliseconds per 4,000 history lines or 1,000 colored frames.

| Workload | Parse before | Parse after | Change | Refreshed before | Refreshed after |
| --- | ---: | ---: | ---: | ---: | ---: |
| plain history=1000 | 8.880 [7.914–9.828] | 9.093 [8.522–9.499] | +2.4% | 10.798 [10.369–11.741] | 10.302 [10.063–10.872] |
| ANSI history=1000 | 13.367 [12.952–14.876] | 13.841 [13.575–16.518] | +3.5% | 13.902 [13.483–15.529] | 14.439 [14.107–17.079] |
| plain history=10000 | 8.598 [8.486–10.467] | 9.020 [8.899–10.513] | +4.9% | 12.393 [11.409–13.429] | 12.018 [11.865–12.949] |
| ANSI history=10000 | 14.785 [13.687–16.486] | 15.127 [14.372–15.955] | +2.3% | 16.829 [15.572–18.531] | 17.099 [16.325–18.602] |
| plain history=50000 | 11.955 [11.729–12.637] | 12.157 [11.845–17.480] | +1.7% | 13.975 [13.613–14.569] | 14.077 [13.768–19.412] |
| ANSI history=50000 | 17.671 [17.192–18.384] | 17.945 [17.579–18.803] | +1.6% | 19.600 [19.086–20.327] | 19.982 [19.491–20.739] |
| colored erase | 2.980 [2.826–4.230] | 2.884 [2.783–3.147] | -3.2% | 10.824 [9.998–11.133] | 10.916 [10.076–12.211] |
| colored region scroll | 4.393 [4.239–4.967] | 4.427 [4.379–4.498] | +0.8% | 11.217 [10.379–11.761] | 10.414 [10.237–11.399] |

History parsing medians increased by 1.6–4.9%, but every sample range overlaps.
Colored erase/scroll parsing ranges overlap too. These results do not establish
a throughput improvement or a consistent large regression for those workloads.

The default backend received only the approved unprintable-span correctness
fix in this follow-up. Seven separate alternating pairs of the six history
workloads passed all **84 runs**. All parsing and refreshed sample ranges
overlap; parsing medians changed by −2.0% to +9.1%, with the largest change in
ANSI/1,000 rows (3.452 → 3.767 ms). No default-backend speedup is claimed.

Reproduce the Ghostty pair after preserving both binaries and their libraries:

```sh
LD_LIBRARY_PATH=/path/to/before/lib cargo xtask benchmark --release \
  --nvim-bin /path/to/before/nero test/benchmark/terminal_refresh_spec.lua \
  test/benchmark/terminal_spec.lua test/benchmark/terminal_compat_spec.lua
LD_LIBRARY_PATH=/path/to/after/lib cargo xtask benchmark --release \
  --nvim-bin /path/to/after/nero test/benchmark/terminal_refresh_spec.lua \
  test/benchmark/terminal_spec.lua test/benchmark/terminal_compat_spec.lua
```

Alternate the order across seven rounds. The workspace artifacts are
`/tmp/nero-ghostty-next/benchmark-samples.json`, `benchmark-summary.json`, and
`benchmark-01-1-before.log` through `benchmark-07-2-after.log`; the summary
includes executable and loaded-library SHA256 hashes. Default-backend results
use the same names with `benchmark-default-`. These temporary files are not
repository fixtures. Memory use, real interactive input latency and Windows
performance were not measured.

## Ghostty native CPU build options

Measured on 2026-11-26 on Linux x86_64 / AMD Ryzen 7 7840H (Zig detects
`znver4`). Both libraries use Zig 0.17.0, Ghostty commit
`10473f62e2e5fc60e3098da9f28057e67b696135` and compatibility patch SHA256
`e7dfd25916bf8be71a8d29ed4b8dee9c2d24c624d6db98689eabb25856971c75`.
The same preserved release Nero executable was used for both runs. The old
library used `-Doptimize=fast -Dcpu=baseline`; the new `ghostty-deps` defaults
use `-Doptimize=fast -Dcpu=native -Dsimd=true -Dstrip=true`. Both already
enabled ReleaseFast and SIMD, confirmed through the library's build-info API.
This comparison measures the combined build-option change, not a new SIMD
implementation or changes to the editor.

Seven alternating pairs passed all **154 workload runs**. Build and test work
was paused during measurement. Timings retain the definitions above, with
milliseconds shown as **median [min–max]** for parsing or CPU time. Refreshed
and elapsed columns show medians.

| Workload | Parse baseline | Parse native | Change | Refreshed baseline | Refreshed native |
| --- | ---: | ---: | ---: | ---: | ---: |
| plain history=1000 | 9.059 [8.424–10.414] | 8.577 [8.142–9.542] | -5.3% | 10.764 | 11.143 |
| ANSI history=1000 | 15.141 [14.877–17.260] | 13.534 [13.449–15.256] | -10.6% | 15.710 | 14.089 |
| plain history=10000 | 8.962 [8.754–10.532] | 8.890 [8.616–10.691] | -0.8% | 12.051 | 11.904 |
| ANSI history=10000 | 15.611 [15.060–15.909] | 14.069 [13.770–14.258] | -9.9% | 17.573 | 16.046 |
| plain history=50000 | 12.338 [12.018–14.043] | 12.031 [11.932–13.709] | -2.5% | 14.335 | 14.095 |
| ANSI history=50000 | 20.258 [18.991–22.529] | 17.810 [17.493–19.073] | -12.1% | 22.244 | 19.812 |
| colored erase | 3.607 [3.142–4.575] | 3.079 [2.795–4.146] | -14.6% | 10.550 | 10.957 |
| colored region scroll | 5.042 [4.925–5.724] | 4.391 [4.326–4.539] | -12.9% | 10.965 | 11.290 |

| Workload | CPU baseline | CPU native | Change | Elapsed baseline | Elapsed native |
| --- | ---: | ---: | ---: | ---: | ---: |
| single row | 19.794 [17.094–24.589] | 19.360 [16.853–28.890] | -2.2% | 1219.982 | 1217.623 |
| progress bar | 21.912 [19.703–26.460] | 20.887 [19.449–26.483] | -4.7% | 1221.767 | 1220.170 |
| full scroll | 164.986 [161.025–171.843] | 162.626 [159.034–182.287] | -1.4% | 1363.323 | 1363.160 |

ANSI parsing medians fell by about 10–12%; the 10,000-row case and colored
region scrolling have non-overlapping parsing sample ranges. Plain text and
per-frame refresh samples overlap. Refreshed times for plain/1,000 rows,
colored erase and colored region scroll increased by 3.0–3.9%, also with
overlapping ranges. These measurements support a parsing improvement for
specific workloads on this CPU, not a general interactive-latency improvement.

The shared library shrank from 12,533,960 to 2,395,688 bytes (80.9%), primarily
from removing debug information. Its 214 exported symbol names are unchanged.
File-size reduction is separate from runtime speed. Native CPU code is intended
for the build machine; use `--cpu baseline` for a portable CPU target. macOS
retains the pinned upstream generic-target workaround. Other CPUs, operating
systems, memory use, PTY transport and UI-client rendering were not measured.

Reproduce with preserved libraries, using the same release executable:

```sh
LD_LIBRARY_PATH=/path/to/baseline/lib cargo xtask benchmark --release \
  --nvim-bin /path/to/preserved/nero test/benchmark/terminal_spec.lua \
  test/benchmark/terminal_compat_spec.lua test/benchmark/terminal_refresh_spec.lua
LD_LIBRARY_PATH=/path/to/native/lib cargo xtask benchmark --release \
  --nvim-bin /path/to/preserved/nero test/benchmark/terminal_spec.lua \
  test/benchmark/terminal_compat_spec.lua test/benchmark/terminal_refresh_spec.lua
```

Alternate the order across seven rounds. Local artifacts are in
`target/ghostty-optimization-benchmark/`: `samples.json`, `summary.json`, and
`1-baseline.log` through `7-optimized.log`. The summary records executable and
library SHA256 hashes. The libraries are in `target/ghostty-vt/patched-verified`
and `target/ghostty-vt/patched-optimized`, each with `ghostty-build.json`.
These are workspace artifacts, not repository fixtures. Build and installation
commands are documented in [INSTALL.md](../../INSTALL.md#reproducible-ghostty-build).

## Reading position across synchronized history redraws

These historical results measure the original text-matching implementation,
not the subsequent line-number restoration policy.

Measured on 2026-11-26 on Linux x86_64 / AMD Ryzen 7 7840H, with rustc 1.99.0
and release fat LTO. Three alternating pairs per backend compare commit
`ffd1a4363bd1843810469fb33c987a2453dd939b` with the reading-position fix. The
rust-vterm baseline was built from an archive of that commit with the same
native dependencies. Both Ghostty binaries loaded the same patched, optimized
library described above. No other builds or tests ran during measurement.

[terminal_view_spec.lua](terminal_view_spec.lua) clears and replays 1,000 or
10,000 history rows inside synchronized output (mode 2026), using pi regular
mode's ED 2, cursor home, ED 3 sequence. An 80×24 UI is attached. Each frame
waits for the buffer update and requests a redraw; the cursor is reset to the
middle of history before the next frame so both versions measure browsing.
Three warmup frames precede 20 measured frames. Payload construction is
excluded. Times include parsing, buffer updates, polling and redraw, but not
PTY transport or external UI rendering.

Elapsed milliseconds per 20 frames, shown as **median [min–max]**:

| Backend | History rows | Before | After | Change |
| --- | ---: | ---: | ---: | ---: |
| rust-vterm | 1,000 | 38.618 [38.584–38.681] | 40.219 [38.814–45.062] | +4.1% |
| rust-vterm | 10,000 | 407.669 [403.028–432.475] | 412.358 [408.858–448.415] | +1.2% |
| Ghostty | 1,000 | 108.736 [106.746–108.911] | 107.452 [105.928–111.272] | -1.2% |
| Ghostty | 10,000 | 1187.062 [1160.675–1191.556] | 1200.052 [1179.948–1200.978] | +1.1% |

At 10,000 rows the medians increased by 0.23 ms per frame for rust-vterm and
0.65 ms for Ghostty. This is a correctness change; these samples do not
establish a performance improvement. Ordinary output does not search for
reading anchors. The existing six history parsing cases changed by -3.3% to
+3.4% for rust-vterm and -1.4% to +1.9% for Ghostty, with overlapping ranges.
The three ordinary refresh CPU medians changed by +0.6%, +21.3%, and +5.0%
for rust-vterm (single row, progress bar, full scroll); Ghostty changed by
-2.9%, -0.1%, and -0.5%. All those ranges overlap. The largest median increase
was rust-vterm progress updates, 23.507 to 28.518 ms per 120 frames; three
pairs are insufficient to establish its cause. Memory use, Windows and
interactive input latency were not measured.

All **132 workload runs passed**. Reproduce with preserved before/after
binaries, alternating order across three rounds for each backend:

```sh
cargo xtask benchmark --release --nvim-bin /path/to/preserved/nero \
  test/benchmark/terminal_view_spec.lua test/benchmark/terminal_refresh_spec.lua \
  test/benchmark/terminal_spec.lua
```

Temporary workspace artifacts are in `/tmp/nero-pi-scrollback/`:
`benchmark-samples.json`, `benchmark-summary.json`, `benchmark-binaries.json`
(executable and library hashes), and `bench-{default,ghostty}-{1,2,3}-{baseline,changed}.log`.
They are not repository fixtures.

On the same Linux host, three alternating Ghostty release pairs compared the
three-line matcher (`6af9cf28c6`) with restoring the saved line number. Both
used the same native libraries and release flags. Median time for 20 redraws
was 107.20 → 105.91 ms at 1,000 rows and 1174.94 → 1186.86 ms at 10,000
rows. Removing the text search did not yield a consistent end-to-end speedup.
