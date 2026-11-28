# File loading measurements

The subsequent undo-hash optimization and SHA acceleration are measured
separately in [fileio_undo.md](fileio_undo.md). The current benchmark distinguishes
`undo absent` from `undo present`; the historical `undo hash` row below used an
enabled option with no existing undo file.

Measured on 2026-11-28 on native Linux 7.3.6, AMD Ryzen 7 7840H (8 cores,
16 threads), using rustc 1.99.0 and the repository's release profile. The
baseline was built from commit `3873d2243a53795e4f8442fedf4862e7e2abe11d`
before changing file loading. Existing, unrelated changes to the optional
Ghostty backend were present in both builds; that feature was disabled.

`fileio_spec.lua` measures seven loads per case and reports their median.
The files are written immediately before loading, so these are warm-cache
measurements. Fixture creation, startup and buffer destruction are outside
the timed region. Swap files are disabled; only the undo-hash case enables
`undofile`. Each round runs the baseline followed by the changed binary.
The results below are medians of three such rounds.

| Workload | Baseline (ms) | Changed (ms) | Change in elapsed time |
| --- | ---: | ---: | ---: |
| 100 short lines, 1.3 KB | 0.104 | 0.106 | +1.9% |
| 500,000 short lines, 7 MB | 11.536 | 7.105 | -38.4% |
| 8,192 long lines, 64 MiB | 73.500 | 75.057 | +2.1% |
| 100,000 UTF-8 lines, 9.7 MB | 15.883 | 8.805 | -44.6% |
| 500,000 CRLF lines, 7.5 MB | 12.004 | 7.345 | -38.8% |
| 500,000 lines with undo hashing | 34.677 | 28.517 | -17.8% |

The existing `memline_spec.lua` measures loading and subsequent edits separately:

| Workload | Baseline (ms) | Changed (ms) |
| --- | ---: | ---: |
| First load of 500,000 numbered lines | 18.61 | 14.40 |
| First 625 inserts into different loaded chunks | 4.98 | 4.81 |

First-load RSS growth for the short-line case was 27.12 MiB versus 26.88 MiB;
the long-line case used 65.75 MiB in both versions. These results do not establish
a speedup for cold storage, interactive plugin startup, small files or long-line
files. Windows has not been measured.

The wider Memline benchmark exposed a regression in `:global` deletion of empty
lines: 354.1 ms versus 376.7 ms for 1,250,000 lines (+6.4%). Additional alternating
and reverse-order runs also showed a slowdown. This workload builds its buffer
through the API and does not use the new file-read batch path. Its cause remains
unresolved; the loading results must not be presented as an improvement to all
buffer operations. Other large Memline operations and first edits were within
roughly 3% in these runs.

The implementation batches line storage and metadata updates, retains the line
descriptor allocation between reads, and skips UTF-8 prefixes already validated
by Rust. It retains the existing read sizes, callbacks and interruption points.
A separate experiment reusing the byte-read allocation increased the later
shared-block construction time and was removed. No loading threads were added.

Reproduce with preserved baseline and changed release binaries:

```sh
cargo xtask benchmark --nvim-bin /path/to/baseline test/benchmark/fileio_spec.lua test/benchmark/memline_spec.lua
cargo xtask benchmark --release test/benchmark/fileio_spec.lua test/benchmark/memline_spec.lua
```

Validation: all 357 Rust unit tests passed on the delivered code, including
15 Memline tests. `cargo xtask lint` and `cargo xtask lintrust` passed.
The delivered release binary passed 164 functional cases, with one existing
Windows-only device-path case skipped. `test_fileformat.vim` and `test_edit.vim`
passed 84 cases; 11 existing cases were skipped for terminal/screendump, unsupported
feature or platform conditions, or because they moved to functional tests.
All 14 added file-read cases also passed on the baseline binary. They cover
encoding/format retries, cross-read characters and lines, invalid and incomplete
UTF-8, binary NULs, undo, global marks, autocommands and deterministic interruption.

Full logs and preserved binaries for this session are in
`/tmp/nero-file-load.lMDYHX/`, including `delivered-{baseline,optimized}-{1,2,3}.log`,
`functional-delivered.log`, `oldtest-delivered.log`, `unit-tests.log`, and `lint.log`.
These temporary artifacts may be removed by the host.
