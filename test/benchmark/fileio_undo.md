# Deferred undo hashing and SHA acceleration

Measured on 2026-11-28 on native Linux, AMD Ryzen 7 7840H (8 cores, 16 threads,
SHA-NI available), rustc 1.99.0, release profile. The baseline includes the prior
batched file-loading changes documented in `fileio.md`.

The two changes were implemented and measured separately. Stage 1 keeps
`undofile` enabled while avoiding hashing when no undo file can be loaded.
Stage 2 replaces scalar SHA-256 block compression with RustCrypto's runtime
dispatched implementation. SHA-256 bytes, padding, counters and undo format are
unchanged. No editor state is sent to worker threads.

## Configured 2 GiB file: stage 1

Input: `/home/kong/Notes/test/large.json`, 2,147,484,445 bytes and 1,482,738 lines.
The file had been modified before this task began, so its size differs by one
byte from the preceding profiling report. All comparisons below use the same
current file. Its contents and modification time were not changed by the tests.

The harness sources the current user configuration, then registers the final
`BufReadPre` override for the test's `undofile` setting and isolated `undodir`.
This is necessary because the user's large-file callback now disables
`undofile`. All other plugins and large-file protections remain active.
An attached 120x40 RPC UI triggers UIEnter and deferred plugin events. Runtime
files come from the existing installation. Binaries use the default release
terminal backend; terminal-buffer rendering is not exercised.

Each result is the median of three sequential, alternating-order runs with warm
page cache. Swap is disabled throughout to isolate loading/hash costs. First
redraw measures from the early startup probe to completion of an explicit
redraw after loading; process creation adds approximately 4–5 ms. It excludes
the observation delay, undo verification and shutdown.

The undo directory is empty in this first comparison:

| Binary | `undofile` | BufReadPre → BufReadPost | First redraw |
|---|---|---:|---:|
| Baseline | on | 7,373.450 ms | 7,490.459 ms |
| Stage 1 | on | 1,071.858 ms | 1,185.182 ms |
| Stage 1 | off | 1,071.768 ms | 1,183.268 ms |
| Baseline | off | 1,101.371 ms | 1,218.987 ms |

Stage 1 reduces first-redraw time by **84.2%**. The on/off difference on the
same stage-1 binary is **1.9 ms (0.16%)**, much smaller than run-to-run variation.
Stage-1 first-redraw samples with `undofile` on range from 1,183.587 to
1,233.530 ms; with it off, 1,179.245 to 1,246.048 ms. These are measured ranges,
not confidence intervals.

## Configured 2 GiB file: stage 2

For this comparison, the baseline binary creates a valid 1,089-byte undo file
in a temporary directory. It makes two small changes in memory, restores the
original text and uses `:wundo`; it never writes the input file. Every timed run
loads this same history with `undofile` on. After timing, the harness performs
undo and redo and checks the restored line, ensuring the hash path and actual
undo loading were exercised.

| Binary | BufReadPre → BufReadPost | First redraw |
|---|---:|---:|
| Baseline, scalar SHA | 7,426.986 ms | 7,536.049 ms |
| Stage 1, scalar SHA | 7,488.152 ms | 7,603.882 ms |
| Stage 2, accelerated SHA | 2,004.291 ms | 2,110.958 ms |

SHA acceleration reduces first-redraw time **72.2% relative to stage 1** and
**72.0% relative to the baseline**. Stage-2 first-redraw samples range from
2,099.183 to 2,121.035 ms. Stage 1 alone does not speed up existing-undo loads;
its observed first-redraw overhead against the baseline here is about 0.9%.

A final empty-undo-directory check on stage 2 gives **1,198.943 ms with
`undofile` on versus 1,199.429 ms with it off**. The two optimizations address
different cases; their speedups must not be added together.

Swap synchronization is untouched. The earlier approximately 2.4-second idle
stall and swap-related memory spike are not removed by these changes. Cold
storage and Windows performance have not been measured. Software fallback
correctness was tested, but its whole-editor performance was not measured.

## Smaller release workloads

`fileio_spec.lua` now distinguishes absent and existing undo files. Existing
undo fixtures are created outside the timed region; each measured open must
restore a nonzero undo sequence. The table below is one baseline/final pair,
each reporting the median of seven loads, and is a regression check rather
than a three-round performance estimate.

| Workload | Baseline | Final |
|---|---:|---:|
| 100 short lines, 1.3 KB, no undo | 0.100 ms | 0.100 ms |
| 500,000 short lines, 7 MB, no undo | 7.646 ms | 6.929 ms |
| 64 MiB long lines, no undo | 74.065 ms | 74.335 ms |
| 9.7 MB UTF-8, no undo | 9.428 ms | 8.504 ms |
| 7.5 MB CRLF, no undo | 8.086 ms | 7.450 ms |
| 7 MB, `undofile` on, no undo file | 28.969 ms | 7.466 ms |
| 7 MB, existing undo file | 29.040 ms | 11.662 ms |
| 64 MiB long lines, existing undo file | 265.340 ms | 98.666 ms |

These results do not resolve the earlier `:global` deletion regression recorded
in `fileio.md`; that workload was not changed or remeasured in this task.

## Implementation and validation

`ReadUndoHash` looks for an undo file after BufReadPre. If one exists, it streams
the normalized bytes at the usual read/poll boundaries. Otherwise it retains
shared read blocks and normalized ranges, with no whole-file copy. The final
lookup and ownership/header checks occur at the original point in
`u_read_undo_with_hash`; only an eligible undo file requests the deferred hash.
This includes undo files created during reading. Input snapshots also preserve
hash semantics if buffer text changes before undo loading. Encoding/format
retries reset the accumulated state. Retained metadata grows with read blocks
and normalized ranges; snapshots may extend the lifetime of input allocations.

The SHA adapter retains Nero's existing context and uses
`sha2::block_api::compress256` for batches of complete 64-byte blocks. The
dependency performs runtime CPU detection and has a portable fallback. Nero's
module continues to forbid unsafe code; the dependency owns the target-specific
intrinsics. The Cargo lockfile adds eight registry packages. The stripped
release binary grows from 19,636,224 to 19,676,096 bytes, about **39 KiB (0.20%)**.

Validation:

- The 14 new undo-loading cases pass on the unchanged baseline and optimized
  release binaries. They cover UNIX/DOS/Mac text, NULs, missing final EOL,
  encoding retry, BufReadPre options, late undo-file creation with a deterministic
  native timer, stale history and malformed undo diagnostics.
- Stage 1 passes 31 affected release functional cases; the final build passes
  73 cases across file I/O, undo, `:wundo`, `:undojoin` and SHA suites.
- Rust unit coverage includes deferred ranges, skipping the hash callback for
  missing/invalid files, independent multi-block/unaligned SHA vectors and
  existing padding/streaming vectors. The full library suite has 360 tests.
- The production SHA module's six tests pass with runtime dispatch and again
  with `RUSTFLAGS='--cfg sha2_backend="soft"'` in an isolated Cargo harness.
- Legacy undo and SHA tests pass: 45 executed, with six existing unsupported
  feature/screendump skips recorded separately. `cargo xtask lint` passes.
- Initial sandbox socket failures were rerun with local-socket access; they
  are not counted as passed coverage. No Windows run was available.

## Reproduction

```sh
cargo xtask benchmark --nvim-bin /path/to/baseline test/benchmark/fileio_spec.lua
cargo xtask benchmark --release test/benchmark/fileio_spec.lua
cargo xtask functionaltest --release test/functional/core/fileio_undo_spec.lua
```

Session artifacts: `/tmp/nero-undo-sha.7jgnjrip/`. This directory contains the
three preserved release binaries, original source snapshots, `run.py`,
`probe.lua`, the temporary configuration wrapper, `compare.py`, undo fixture,
raw JSON measurements and test logs. It may be removed by the host.

```sh
python3 /tmp/nero-undo-sha.7jgnjrip/compare.py stage1
python3 /tmp/nero-undo-sha.7jgnjrip/compare.py stage2
python3 /tmp/nero-undo-sha.7jgnjrip/compare.py final-absent
```

The workspace release build contains both optimizations. The user's installed
`~/.local/bin/nero` was not replaced.
