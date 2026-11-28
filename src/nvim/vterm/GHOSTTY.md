# Experimental libghostty-vt backend

The `ghostty-vt` Cargo feature selects an experimental terminal backend backed
by the real, externally installed **libghostty-vt** library. The default build
continues to use Nero's in-tree Rust port of libvterm. This feature is an
integration experiment, not a claim of complete Neovim terminal compatibility.

The integration targets the libghostty-vt 1.0 C ABI and has been compiled and
tested against the system-installed **1.0.1** library on Linux. The binding
checks for version `>= 1.0.1, < 2.0.0`.

## Build and run

Install the shared libghostty-vt development package separately, then build with
`cargo xtask`. Native builds discover its library directory through `pkg-config`:

```sh
cargo xtask build --release --ghostty-vt
./target/nvim-build/bin/nero
```

Omit `--release` for a debug build. The command also stages the runtime and test
programs. Switching back to the default backend requires only
`cargo xtask build --release`; no clean is needed.

Build and install the Ghostty backend with:

```sh
cargo xtask install --ghostty-vt
```

Installation uses a release build by default; add `--debug` for a debug build.
Use `--prefix /path/to/install` to choose the installation directory. Omit
`--ghostty-vt` to build and install the default backend. The installer copies the actually loaded shared library into the installation
(`lib/nero` on Unix, `bin` on Windows), checks that this copy is selected, and
includes it in the rollback snapshot. See [INSTALL.md](../../../INSTALL.md).

For an installation outside the `pkg-config` search path, configure
`PKG_CONFIG_PATH` or explicitly supply its library directory:

```sh
GHOSTTY_VT_LIB_DIR=/absolute/path/to/libghostty-vt/lib \
  cargo xtask build --release --ghostty-vt
```

Cross-compilation requires `GHOSTTY_VT_LIB_DIR` pointing to the target's
library. On Unix, the build records the selected directory in the executable's
runtime library search path. On Windows, the matching DLL must be discoverable
by the Windows loader, for example alongside the executable.

The editor and bindings remain Rust. This configuration introduces an external
native engine implemented in Zig; it is not a pure Rust implementation of
Ghostty. No Ghostty C headers, Zig source, or Zig build files need to be added to
this repository. Build the pinned external dependency with `cargo xtask ghostty-deps`, or reuse
a system installation. `:checkhealth nero` reports the actual loaded library
and each compatibility capability; `:lua vim.print(require("nero").info())`
returns the same information as a structured table.

`vim.fn.has('ghostty-vt')` returns `1` in a build with this feature and `0` in a
default build. This identifies the compiled backend; it is not a runtime
backend-selection option.

## Optional compatibility patch

The separately maintained [Nero compatibility patch](patches/README.md) for
libghostty-vt `1.0.3-dev+10473f6` supplies five private, namespaced C ABI
functions. Nero detects them in the same shared library as its linked terminal
constructor, probes their capabilities, and enables the supported policies.
The system 1.0.1 library remains supported without these fixes.

The patch retains the foreground and background of erased cells without turning
them into printed spaces, clears text attributes, and keeps colors attached to
cells during edits, scrolling and reflow. It also allows an inactive primary
screen to discard trailing blank rows when the alternate screen is active and
the height shrinks without a width change. Read-only primary-screen APIs let
Nero synchronize primary history while displaying the alternate screen.
For same-width growth, history restored into the primary screen is limited to
rows still retained by Nero's exact `'scrollback'` setting, including while
the alternate screen is active.

The latest patch also preserves U+FEFF as its original UTF-8 while reserving
the six columns used by the editor's `<feff>` display. A private getter reports
the actual span, including after reflow. IL and DL preserve the cursor column,
matching libvterm; this fixes leading whitespace after echoed legacy mouse
reports, including the suspended-process tests. Emoji grapheme clusters use
the public mode-2027 default setting, which also works with the stock library
and survives a terminal reset.

Build and install Nero against an isolated patched library with the usual
commands (see the patch instructions for building the external dependency):

```sh
GHOSTTY_VT_LIB_DIR=/absolute/path/to/patched-prefix/lib \
  cargo xtask build --release --ghostty-vt
GHOSTTY_VT_LIB_DIR=/absolute/path/to/patched-prefix/lib \
  cargo xtask install --ghostty-vt
```

Inside Nero, `:echo has('ghostty-vt-compat')` returns `1` only when the loaded
library supplies the working base extension. Older patched libraries still
return `1` and retain their color/resize fixes; rebuild the external library
with the latest patch for FEFF and IL/DL compatibility. `has('ghostty-vt')`
continues to identify the compiled backend. The patch does not change official option
numbers or require a second terminal engine. Width-changing alternate-screen
reflow and other terminal differences remain separate compatibility work.

The default Rust backend also fixes an upstream defect found during this work:
shrinking the inactive primary screen previously copied alternate-screen text
into primary history. History export now explicitly reads primary cells,
including wide characters, colors and hyperlinks. This maintainer-approved
behavior difference is recorded in [MAINTAIN.md](../../../MAINTAIN.md).

The Unicode follow-up also fixes a maintainer-approved upstream bug: the
default backend used to report a six-column FEFF as only two columns, inserting
two unrequested spaces before following text. Cell queries now report the
complete span and history restoration preserves its continuation columns and
attributes. The six-column display policy and original Unicode bytes remain.

## Dirty-row updates

Render-state damage accumulates across parser snapshots until the editor
accepts it. A flush sends the smallest interval containing the dirty rows,
then acknowledges it; an unchanged screen need not send damage. Cursor state
still updates independently. Initialization, reset, resize, screen switching
and palette changes retain full-screen invalidation. Synchronized output
continues to defer display through the editor's existing mechanism.

The shared terminal stores a single invalid interval, so separated dirty rows
also refresh the intervening rows. Ghostty can conservatively include the old
cursor row. This change uses APIs available in stock libghostty-vt 1.0.1; it
does not require the compatibility patch. Per-cell conversion and the existing
10 ms refresh scheduling policy are unchanged.

## Unicode and dirty-row validation

The latest Linux release build with the updated external patch completed all
588 cases in `test/functional/terminal`: **585 passed, 1 failed, 2 skipped**.
All four previously remaining buffer cases now pass, as do the new Unicode,
line-edit and partial-update regressions. The full run includes mouse and TUI
coverage beyond the earlier focused suites.

The single failure is `TUI redraws on SIGWINCH even if terminal size is
unchanged #23411`. The preserved pre-change binary fails the same assertion:
the message remains visible. The child TUI ignores SIGWINCH after enabling
Ghostty's DEC 2048 size reports, and an unchanged size produces no such report.
This is an existing protocol interaction, not evidence of lost dirty rows.
The investigation and decision to retain this upstream policy are recorded
below.
The two skips are the Windows-only CON test on Linux and the pre-existing
pending `TERM=interix` test; neither is passing coverage.

The default backend passed 248 release cases across the eight affected suites
and all 339 Rust library tests. Both the stock and patched Ghostty libraries
passed all 356 Rust tests, including six damage accumulation/invalidation
regressions. Default and Ghostty Clippy and Rust/Lua formatting passed.
The stock library also passed 24 release cases covering the dedicated adapter,
history, storage, shared partial updates and palette invalidation.

The updated external patch passed 136 targeted debug tests and all 709
PageList tests in fast mode. Its broader affected debug run passed 2,302 of
2,304 cases with two gated exhaustive LZ4 cases skipped; no case failed.
The release library build and ABI check completed all 61 build steps. The
patch applied with zero fuzz and zero offsets to the retained source archive,
and all 16 changed files matched the tested source. Windows remains untested.

FEFF handling is still a specific editor policy, not general Unicode-width
equivalence. Partial overwrite clears an entire FEFF span in Ghostty, whereas
the default backend can retain a partial glyph. The native persistent snapshot
format does not preserve these span markers; Nero does not use that API.
See [patch details](patches/README.md) for these limits and
[terminal benchmarks](../../../test/benchmark/terminal.md) for the measured
scope and results.

## Retained upstream SIGWINCH policy

On 2026-11-25, the maintainer chose to retain Neovim's behavior after reviewing
the protocol, upstream discussion and a reproduction under the same Ghostty
parent terminal. Both the preserved Nero release and upstream Neovim
`v0.13.0-dev-2177+g526ea7cf7f` leave an echoed message visible after an artificial
SIGWINCH at unchanged dimensions. The original regression passes with Nero's
default terminal backend, which does not negotiate DEC 2048. These results
confirm that the remaining failure is shared upstream behavior, not a porting
error or a dirty-row regression.

Neovim [#23415](https://github.com/neovim/neovim/pull/23415) introduced
same-size SIGWINCH redraws for tools such as abduco and `dtach -r winch`.
DEC 2048 support in [#29791](https://github.com/neovim/neovim/pull/29791)
subsequently disabled that signal path after negotiation; the current early
return preserves that policy. [#39803](https://github.com/neovim/neovim/pull/39803)
proposed restoring the redraw but was closed without merging. Its
[concluding discussion](https://github.com/neovim/neovim/pull/39803#issuecomment-5105850368)
explicitly accepts the regression until a simple solution is found.
[#23411](https://github.com/neovim/neovim/issues/23411) already tracks the
remaining upstream problem.

The [DEC 2048 specification](https://gist.github.com/rockorager/e695fb2924d36b2bcf1fff4a3704bd83)
defines size notifications ordered with terminal input; it does not require
either ignoring SIGWINCH or using it to redraw. Ignoring it is the client's
policy. Reading the PTY size in the signal callback could apply a new size
before its ordered input report. Reusing the last reported size avoids that
query, but can still cause two redraws when a real resize produces both a
signal and an in-band report. The maintainer chose not to introduce that
tradeoff or additional deduplication state in this change.

The original test assertion remains intact and the failure remains reported;
it is neither skipped nor counted as passing. No terminal capability is
disabled to satisfy it. Normal DEC 2048 resizing and the legacy SIGWINCH size
fallback retain their existing behavior. This is a retained upstream policy,
so it adds no intentional-difference entry to `MAINTAIN.md`.

## Blank-cell and resize validation (earlier run)

With the external patch enabled, the first affected release run completed
343 cases in 15 files: **339 passed, 4 failed, no skips**. All 11 initial
blank-color/resize regressions and all nine alternate-screen cases passed,
including the two previous resize failures. The same 14 existing suites with
unpatched libghostty-vt `1.0.3-dev+10473f6` completed 332 cases: 322 passed and
the same ten previously known cases failed. Six of those ten failures now pass.
The four remaining cases cover suspended-process leading whitespace, emoji
cluster width and U+FEFF rendering, all in `buffer_spec.lua`.

The default backend passed 149 release cases across alternate screen,
blank-color compatibility, scrollback, window and highlight suites, plus all
93 terminal buffer cases. The subsequently extended compatibility suite also
passed all 12 cases on that default baseline. The ordinary system 1.0.1 library
passed the 20 dedicated history/storage/Ghostty cases with the new adapter's
fallback path. These runs do not establish full terminal compatibility.

The external patch passed 2,937 affected native tests with runtime safety;
a final row-traversal optimization then passed 99 focused cases. Native C ABI,
header and tracked-reference checks passed, as did the release ABI comparison.
All 350 Rust library tests passed with both the system and patched libraries.
The final adapter then passed 29 release cases covering all 12 shared
compatibility cases, history, storage and alternate screens, plus the dedicated
`ghostty_patch_spec.lua` regression for primary-history page eviction during
alternate-screen width reflow. That dedicated case requires
`has('ghostty-vt-compat')`; a default-library skip is not coverage. All 18 selected
TUI paste cases passed, now reaching their bodies beyond initial screen setup.
Default and Ghostty Clippy checks and formatting passed. Windows remains
untested. See [terminal.md](../../../test/benchmark/terminal.md) for measured
performance costs. Across seven alternating pairs, colored display erase and
region scrolling added about 1.03 and 0.88 milliseconds of parsing per 1,000
frames; total refresh medians increased about 1%. This is a compatibility fix,
not a general performance claim.

## History synchronization validation (earlier run)

Use the test runner's backend flag to build a release editor with the feature
and stage all required test programs:

```sh
cargo xtask functionaltest --release --ghostty-vt \
  test/functional/terminal/ghostty_spec.lua
```

The dedicated suite checks text and fragmented Unicode, alternate screens,
truecolor attributes, initial cursor visibility, application cursor keys,
Ctrl-[, terminal replies with callback reentry, resize, and fragmented
recognized OSC `TermRequest` events. It is gated on `has('ghostty-vt')`: a
default-build skip provides no evidence about the external engine.

Focused validation after the history synchronization changes, on Linux with
system libghostty-vt 1.0.1:

| Check | Result |
| --- | --- |
| Affected release suites: 14 files, including scrollback, window, alternate screen, buffer, API, parser, cursor, channel, clipboard and synchronized output | 331 cases completed: 321 passed, 10 failed; no skips |
| Dedicated `ghostty_spec.lua` within that run | 12 passed |
| New `ghostty_history_spec.lua`, run against both the default baseline and changed Ghostty backend | 6 passed on each backend |
| Native binding unit tests, including three new history/resize cases | 8 passed |
| `cargo test --lib --features ghostty-vt` | 350 passed |
| Clippy with default and Ghostty features; Rust/Lua formatting | Passed |

The pre-existing affected cases had 22 failures before these changes; 12 now
pass, covering scrollback and window resizing. The new history cases exercise
repeated native page eviction, an exact 100,000-row editor limit, ED 3 followed
by output in the same write or fragmented writes, growth beyond retained
history, and short lines/extmarks across width changes. They run on both
backends without feature-based skips. These focused results do not establish
complete terminal compatibility; Windows remains untested.

For historical context, the earlier broad `test/functional/terminal` release
run, before the history changes, reached its six-minute deadline during
`tui_spec.lua` (exit 124). It completed **450 cases: 356 passed, 93 failed,
1 skipped**. The skip was the existing Windows-only child-writing-to-CON test.
Those partial counts are not the current failure total and must not be added
to the focused results. Cases not reached in that run remain unvalidated.

The ten failures before the compatibility follow-up were:

| Area | Examples from the existing tests |
| --- | --- |
| Blank-cell attributes and child-editor screens | `highlight_spec.lua:170`, `api_spec.lua:35`, and `buffer_spec.lua:688` and `:1631` have foreground/background differences on blank cells. |
| Alternate-screen resize | Shrinking and restoring the alternate screen at `altscreen_spec.lua:174` and `:190`. |
| Unicode rendering | `buffer_spec.lua:992` has a different cursor column after an emoji grapheme; `:1135` loses U+FEFF instead of displaying the editor's unprintable representation. |
| Resume output | The two cases at `buffer_spec.lua:614` show different leading whitespace after resuming a suspended PTY process. |

The earlier broad run also exposed echoed-mouse differences at
`mouse_spec.lua:129` and `:187`, plus many TUI initial-screen attribute failures.
Those suites were outside the focused rerun. An initial-screen assertion
failure does not establish that the behavior named by its test is broken;
many TUI test bodies were never reached. No failing case was converted into a
skip or given weaker assertions.

The test environment must permit Unix socket creation. Rust library tests
also need a real terminal for `/dev/stderr` expectations; redirecting stderr
changes those expectations. Sandbox listener failures and redirected-stderr
failures were treated as environment failures and rerun under the required
conditions, not counted as passing coverage.

Also run the existing terminal suites with the feature enabled:

```sh
cargo xtask functionaltest --release --ghostty-vt \
  test/functional/terminal
```

For an independently built editor, `--nvim-bin /absolute/path/to/nero` is an
advanced alternative. It cannot be combined with `--ghostty-vt` and requires
the test programs and other build resources to have been staged separately.

Record compatibility failures, platform limitations, and gated skips
separately. Passing the dedicated suite does not establish complete terminal
compatibility or a performance improvement.

## History synchronization

The adapter tracks the last native history row already copied into Nero. Its
position distinguishes native page pruning from rows restored to the screen
during resize, even when both operations decrease the native history count.
Clearing history invalidates the tracked row, so ED 3 followed immediately by
output also clears Nero's history before new rows are copied. This fixes the
previous loss of editor history when output crosses the native 100,000-row
limit; the editor continues to enforce its own exact `'scrollback'` value.

Before a width change, the adapter finds the first retained history row that
can split or join and tracks its first cell through native reflow. It replaces
that history suffix with the new physical rows, including lines that cross
into the active screen, rather than appending them to the old wrapping. Short,
unwrapped rows before the suffix retain their buffer positions and extmarks.
The scan includes wide-character tails at the new right edge. If native page
pruning discards the tracked start, the mirror is rebuilt using the existing
primary-history clear path. With the compatibility extension, this also works
while the alternate screen is displayed.

For same-width growth with the cursor on the bottom row, the adapter restores
only rows still retained by Nero, then adds blank space. Native rows already
evicted by the editor cannot reappear through that path. Any intermediate
resize hides its mode 2048 size report; only the requested final size is reported.

`ghostty_reflow_spec.lua` covers repeated narrowing/widening, hard line breaks,
history crossing the active boundary, wide and combining characters, colors,
retained history limits, pending output, simultaneous width/height changes,
and primary history during alternate-screen use. The last case requires the
compatibility extension's primary-history APIs. These checks validate the
Ghostty mirror, not complete libvterm resize equivalence.

Linux validation on 2026-11-28 passed all 145 release cases across the dedicated
Ghostty, history, compatibility-patch, reflow, window, scrollback and alternate
screen suites. Seven of the eight new functional cases fail against the
preserved pre-change release. With the system's unpatched libghostty-vt 1.0.2,
25 release cases passed and the alternate-screen reflow case was skipped for
missing primary-history APIs. All 19 Ghostty Rust tests passed with both
libraries; Ghostty Clippy and Rust/Lua formatting passed. Windows was not tested.

Re-exporting reflowed history adds work to width changes. In a local release
probe with 10,000 retained rows, height 24, and widths 80 -> 79 -> 40 -> 120 -> 80,
three-run median resize calls took 2.7–12.3 ms for short lines and 28.3–56.8 ms
for wrapped 100-column lines. The preserved binary took 2.5–3.0 ms and 1.2–2.5 ms
respectively, while leaving its wrapped history incorrect. These timings cover
the synchronous resize and history callbacks, excluding the later buffer/UI
refresh, and establish a correctness cost rather than a speed improvement.

## Compatibility work still required

- **Scrollback and resize:** Nero owns an exact number of historical lines and
  adjusts buffer marks and `TermRequest` coordinates when lines disappear.
  Ghostty owns its history and prunes at page granularity; its line limit is
  approximate. Native pruning and the tested ED 3/resize paths are now
  synchronized with editor history. General libvterm reflow equivalence,
  cursor-dependent growth, and alternate-screen resizing still need comparison;
  the optional external patch fixes the tested alternate-screen height shrink;
  primary-history width reflow during alternate-screen use requires that patch.
- **Control sequences:** Ghostty recognizes protocols that the existing
  backend forwards to `TermRequest`. Its unknown-sequence callback does not
  report recognized OSC or arbitrary DCS. Sequence boundaries, cancellation,
  BEL/ST terminators, native effects, and reply ordering need compatibility
  coverage. `ghostty_terminal_vt_write_until()` observes a boundary after
  processing its final byte; it does not veto the sequence's effects.
- **Rendering and input:** Verify grapheme widths, palette/default-color
  handling, hyperlinks, cursor modes, paste, mouse, clipboard, and synchronized
  output with the existing suites. A native engine's protocol support does not
  automatically make the editor expose it correctly. Without the optional external patch, erased blank cells lose foreground
  attributes. This causes several child-editor/TUI tests to fail at their
  initial screen assertion, before exercising the behavior named by the test.
- **Ownership and platforms:** Copy borrowed native data before the next
  terminal mutation. Editor callbacks must run after backend borrows are
  released. Validate actual native-library behavior on Linux and Windows;
  compilation or isolated binding tests cannot establish these properties.

The in-tree Rust backend remains the compatibility baseline while these
differences are investigated.
