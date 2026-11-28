# Batched swap writes and bounded data-page serialization

Measured on 2026-11-28 on native Linux, AMD Ryzen 7 7840H, rustc 1.99.0,
release profile. The unchanged baseline is commit `08b4d47b4b`, including the
file-loading and undo/SHA improvements in `fileio.md` and `fileio_undo.md`.
The two swap changes were implemented, built and measured separately.

## Configured 2 GiB file

Input: `/home/kong/Notes/test/large.json`, 2,147,484,444 bytes, 1,482,738 lines.
The harness sources the user configuration and attaches a 120x40 RPC UI.
The final `BufReadPre` override enables swap and `undofile`, with an empty
isolated undo directory. The swap directory is an owned directory under
`target/`, on the same Btrfs/NVMe filesystem as the normal user swap directory;
large-file swap writes do not use `/tmp` (which is tmpfs here).
Large-file plugin protections remain enabled. The file is never modified.
The default release terminal backend is used; terminal buffers are not exercised.

Each stage compares three sequential, alternating-order runs with warm page
cache and no concurrent build or benchmark. A scheduled 100 ms heartbeat measures
the longest gap during the first automatic idle sync. The gap includes the normal
100 ms interval and scheduling overhead: it is not an exact profiler duration
or an input-to-display latency measurement. First redraw is measured from the
early startup probe through an explicit redraw after loading. Runs stay open
for four seconds after this redraw; that observation delay is excluded from
first-redraw timing. `/proc/PID/status` provides VmHWM and `/proc/PID/io` provides
process-wide write syscall counts and bytes, sampled approximately every 250 ms.
These counters include small probe/plugin writes as well as swap writes.

### Stage 1: coalesce adjacent writes

| Metric (median of 3) | Unchanged baseline | Batch writes |
|---|---:|---:|
| First redraw | 1,212.805 ms | 1,224.580 ms |
| Longest heartbeat gap | 2,521.973 ms | 1,346.844 ms |
| Peak RSS | 4,694.777 MiB | 4,698.781 MiB |
| Process write calls | 523,901 | 2,683 |
| Process bytes written | 2.355 GiB | 2.355 GiB |

The heartbeat gap falls **46.6%**, and write calls fall **99.49%**. Peak memory
is unchanged. Heartbeat samples are 2,473.733–2,655.624 ms for baseline and
1,301.954–1,377.272 ms for stage 1. These ranges are observations, not confidence
intervals. No first-redraw improvement is established.

### Stage 2: expand data pages only for the current batch

Stage 1 was remeasured alongside stage 2, after its implementation was complete.

| Metric (median of 3) | Batch writes | Batch writes + deferred pages |
|---|---:|---:|
| First redraw | 1,174.782 ms | 1,186.676 ms |
| Longest heartbeat gap | 1,314.249 ms | 712.684 ms |
| Peak RSS | 4,694.355 MiB | 2,316.148 MiB |
| RSS after settling | 2,231.945 MiB | 2,303.766 MiB |
| Process write calls | 2,681 | 2,687 |
| Process bytes written | 2.355 GiB | 2.355 GiB |

Stage 2 reduces the heartbeat gap a further **45.8%** and peak RSS **50.7%**
relative to its stage-1 control. Its heartbeat samples are 669.251–714.833 ms;
the paired stage-1 samples are 1,274.158–1,326.956 ms. Against the original
baseline median, the final gap is **71.7% lower** and peak RSS falls from
**4.58 GiB to 2.26 GiB**. The gains must not be added as percentages.

Settled RSS increases **71.8 MiB (3.2%)** in this workload. Deferred page metadata
makes each cached block header larger, and freeing snapshots does not require
the allocator to return all pages to the OS. The change improves the peak;
it does not establish a reduction in steady-state memory. First-redraw timing
remains approximately 1.2 seconds, with differences smaller than these runs'
variation. The on-disk swap size/write volume is unchanged.

## Implementation and limits

`SwapSync` merges consecutive cache slots only when their dirty blocks are
physically adjacent. It preserves traversal order, zero-block-only syncing,
negative-block translation and hole filling. Ordinary write batches are capped
at 1 MiB. A larger individual block is written alone, so the bound also depends
on the largest line. One reusable byte vector supplies the existing portable
write implementation; no new FFI or platform-specific writev is introduced.

`ml_sync_swap_blocks` computes the complete native pointer tree before writing.
Data pages retain immutable snapshots of shared line handles and ranges into
those snapshots. Page bytes are expanded directly into the current write batch.
After full write success, the snapshot is dropped and the block is marked as
backed by the file. `mf_get` can expand an unwritten snapshot or reload an evicted
page. Pending snapshots survive interruption and write failure. Metadata still
scales with line/page count: total serialization memory is not a constant 1 MiB.

Short writes retry the complete batch at its starting offset. Block dirty flags
are cleared only after success; the file-level automatic-sync scheduling policy
after an I/O error is retained. Error messages and event polling occur outside the
cache's RefCell borrow. A cursor validates cache identity/revision after callbacks
and stops if the cache was replaced, mutated or closed. Interrupt polling occurs
between batches; an oversized block or slow write can delay that poll.

This is still synchronous swap I/O on the editor thread. It does not guarantee
smooth interaction during all syncs or eliminate the observed roughly 0.6-second
extra heartbeat delay. Cold disks, sustained storage pressure, Windows performance
and power-loss atomicity have not been measured. Swap format and fsync policy
remain unchanged; batching does not make a multi-page update transactional.

## Reproduction and validation

The small/medium regression workload is checked in as `swap_spec.lua`:

```sh
cargo xtask benchmark --release --nvim-bin /path/to/baseline test/benchmark/swap_spec.lua
cargo xtask benchmark --release test/benchmark/swap_spec.lua
cargo xtask functionaltest --release test/functional/ex_cmds/swapfile_preserve_recover_spec.lua test/functional/core/fileio_spec.lua
cargo xtask oldtest --release test_swap.vim test_recover.vim
cargo test --lib
cargo xtask lint
```

The benchmark separates initial preserve from preserve after one edit, uses
seven samples per workload, and excludes fixture creation and buffer destruction.
The table reports medians of three alternating baseline/final runs, each of which
reports a seven-sample median. Files use the repository's test directory on Btrfs.
`:preserve` always calls fsync, even when the `fsync` option is disabled; these
numbers include storage flush latency. In contrast, the configured large-file
automatic sync above does not force fsync for the unmodified buffer.

| Workload | Baseline initial | Final initial | Baseline after edit | Final after edit |
|---|---:|---:|---:|---:|
| 100 × 80-byte lines | 1.010 ms | 1.017 ms | 0.981 ms | 1.053 ms |
| 100,000 × 80-byte lines | 12.086 ms | 6.175 ms | 1.586 ms | 1.194 ms |
| 8,192 × 8,192-byte lines (~64 MiB) | 79.533 ms | 28.865 ms | 7.536 ms | 6.012 ms |

The small case does not establish a speedup or regression: its initial medians
range from 0.944–1.129 ms on baseline and 0.928–1.325 ms on final, and its after-edit
medians range from 0.878–1.112 ms and 0.900–1.142 ms respectively. Storage variance
is material at this scale. The two larger cases improve initial and incremental
preserve time in this measurement.

An additional baseline/final native swap comparison used 6,000 varied lines,
empty lines, an embedded NUL and a 1.26 MB line. All 27,750,400 bytes after block 0
were identical (SHA-256 `731943c06e027e13382e816b67929f1e8763b8fa9a11eb227aacc92271655e92`).
Block 0 was excluded because it contains process metadata. Functional recovery
coverage includes SIGKILL, swap toggling, incremental replacement/deletion across
chunk boundaries, oversized lines, embedded NULs and multiple pointer levels.

Validation results: 366 Rust unit tests passed; the release swap/recover and
file-I/O functional suites passed 35 tests with one Windows-only device-path
case skipped on Linux. Legacy swap/recover suites passed 26 tests, with three
existing skips (terminal-hosted Vim, unavailable `test_override`, and encryption).
`cargo xtask lint` passed Rust, Lua, error-code and help-document checks.
The first full unit run redirected stderr to a regular log file, which caused
an existing `/dev/stderr` node-type assertion to fail; rerunning with a PTY
passed all 366 tests. That harness-dependent failure was not a swap regression.

A final, unpaired sanity run after preserving the original error-path retry
policy recorded a 705.264 ms heartbeat gap and 2,316.602 MiB peak RSS. Its first
redraw was slower (1,793.760 ms, including 1,564.257 ms in file reading); without
a matched baseline this extra run is not used to estimate a loading regression
or speedup, and is not mixed into the three-run tables above.

Raw configured-run samples, probes and all three binaries are retained locally
in `/tmp/nero-swap.4au_cskq/`; `summary.json` contains per-run values and medians.
