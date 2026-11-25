# Experimental libghostty-vt compatibility patch

`libghostty-vt-nero-compat.patch` adds opt-in cell-color, resize, unprintable
character, and line-edit behavior needed by Nero's experimental Ghostty backend.
Apply it to an external libghostty-vt source tree; Nero continues to link an
external shared library.

The automated route uses [ghostty.lock.json](ghostty.lock.json), an immutable
Git commit archive, SHA256-pinned dependencies, this patch's hash and Zig 0.17.0:

```sh
cargo xtask ghostty-deps --zig /absolute/path/to/zig
GHOSTTY_VT_LIB_DIR="$PWD/target/ghostty-vt/patched/lib" \
  cargo xtask install --ghostty-vt
```

Use `--stock` to build the same pinned source without the compatibility patch.
The prefix must be empty; choose `--prefix /new/location` for another build.
The builder keeps verified downloads in `target/ghostty-downloads`, always
unpacks clean source/dependencies, uses ReleaseFast with native CPU tuning,
explicit SIMD and stripped debug info, and writes
`ghostty-build.json` with source/toolchain/options and output hashes. It invokes
the external library's own build system; no Zig build files are added to Nero.
See [INSTALL.md](../../../../INSTALL.md#reproducible-ghostty-build) for the full
procedure. The immutable archive has all 1,405 common files byte-identical to
the retained release archive below; the builder supplies its `LIB_VERSION`.
Use `--cpu baseline` for portable builds or a named Zig CPU model for a fixed
target. Native builds depend on the build host's CPU features; the pinned
macOS build instead applies upstream's generic-target workaround. Stripping
removes debug information without changing the code optimization level. No LTO
option is exposed by this source version. The manifest records the same option list passed to Zig.
Its `host_target_zon` field also retains Zig's detected host CPU model and
features so the native build's machine requirements can be inspected.

The following manual procedure documents the originally tested release archive.

The patch base is the official source tarball with
`LIB_VERSION` **`1.0.3-dev+10473f6`**, requiring **Zig 0.17.x** (tested with
0.17.0). The source was downloaded from:

<https://github.com/ghostty-org/ghostty/releases/download/tip/libghostty-vt-source.tar.gz>

The `tip` URL changes. Use a retained copy of this exact archive and verify its
SHA256 before applying the patch; a different archive needs a fresh review:

```sh
printf '%s  %s\n' \
  0d3822907a20edef8d8b85726268b449ab5d3bca0145468d360f3fe01a611a9d \
  libghostty-vt-source.tar.gz | sha256sum -c -
```

From a directory outside the Nero checkout, unpack and patch the source:

```sh
tar -xzf libghostty-vt-source.tar.gz
cd libghostty-vt-1.0.3-dev
patch --dry-run --fuzz=0 -p1 \
  -i /absolute/nero/src/nvim/vterm/patches/libghostty-vt-nero-compat.patch
patch --fuzz=0 -p1 \
  -i /absolute/nero/src/nvim/vterm/patches/libghostty-vt-nero-compat.patch
```

The following commands build the **external library**, using its own build
system. Put Zig 0.17.x on `PATH`. Fetch its listed dependencies once, then build
using a separate, initially empty build cache:

```sh
ZIG_GLOBAL_CACHE_DIR=/absolute/ghostty-dependency-cache \
  ./nix/build-support/fetch-zig-cache.sh deps/libghostty-vt.txt

ZIG_GLOBAL_CACHE_DIR=/absolute/ghostty-build-cache \
  zig build --system /absolute/ghostty-dependency-cache/p \
  -Demit-lib-vt=true -Doptimize=fast --prefix /absolute/ghostty-prefix
```

Dependency fetching needs network access. An existing unpacked dependency tree
matching `deps/libghostty-vt.txt` can be passed directly to `--system` instead.
The build itself uses that tree without downloading packages. This source's
optimization option is `fast`; its older packaging text calls it `ReleaseFast`.

From the Nero checkout, select that shared library when building or installing:

```sh
GHOSTTY_VT_LIB_DIR=/absolute/ghostty-prefix/lib \
  cargo xtask build --release --ghostty-vt
GHOSTTY_VT_LIB_DIR=/absolute/ghostty-prefix/lib \
  cargo xtask install --ghostty-vt
```

No `cargo xtask clean` is required. Standalone build binaries use the selected
library directory. `cargo xtask install` bundles the loaded library, verifies
its runtime selection, and preserves it with the previous installation.

The patch adds five **private Nero symbols**, not upstream APIs. Detect these
symbols at runtime; the ordinary library version does not identify the patch.
The first four symbols also exist in the earlier patch. Nero retains their
color/resize behavior when the new FEFF getter is unavailable or flags `15` are
rejected; the fallback enables only flags `3`.

| Symbol | Purpose |
| --- | --- |
| `ghostty_nero_terminal_set_compat` | Replace a terminal's compatibility flags. |
| `ghostty_nero_terminal_primary_history_rows` | Read primary history length while either screen is active. |
| `ghostty_nero_terminal_primary_grid_ref` | Borrow a primary-screen cell reference without switching screens. |
| `ghostty_nero_terminal_primary_grid_ref_track` | Track primary content without switching screens. |
| `ghostty_nero_grid_ref_feff_width` | Read the actual FEFF display span from a borrowed grid reference. |

| Flag | Value | Behavior |
| --- | --- | --- |
| `GHOSTTY_NERO_COMPAT_RETAIN_ERASE_COLORS` | `1` | Erased cells retain the pen's foreground and background, with text attributes cleared. |
| `GHOSTTY_NERO_COMPAT_INACTIVE_PRIMARY_SHRINK` | `2` | While alternate is active, a height-only shrink may remove trailing blank primary rows and clamp primary live/saved cursors. |
| `GHOSTTY_NERO_COMPAT_PRESERVE_FEFF` | `4` | Keep the original U+FEFF and reserve its six editor display columns. |
| `GHOSTTY_NERO_COMPAT_PRESERVE_LINE_EDIT_CURSOR_COL` | `8` | IL and DL preserve the cursor column, matching libvterm. |

Flags default to zero, persist through RIS/DECSTR/reset, and do not rewrite
existing cells when changed. Unknown bits are rejected without changing the
configuration. Primary references have the upstream borrow/ownership rules;
release tracked references with `ghostty_tracked_grid_ref_free()`.

Color retention covers erase, insert/delete, scrolling, history, and both
screens. Raw foreground/background are retained: reverse does not swap them,
and bold, underline, hyperlinks, and protection are not copied to erased cells.
Blank-cell layout and width-reflow rules stay intact. If allocating retained
styles fails, erasing falls back to ordinary background retention and logs the
failure. Other tracked references still protect rows from trimming. The resize
flag does not alter width reflow or introduce general libvterm reflow behavior.

FEFF uses private markers in otherwise reserved internal cell bits, without
changing the 64-bit cell ABI or the upstream width enum. The new getter returns
1 for ordinary cells and 1–6 for a retained FEFF span. Nero reads the original
UTF-8 once and skips only the marked display columns. Writes and erases that
touch any part of a span clear the entire glyph; character and line edits
preserve complete spans and clear spans cut by a boundary. Reflow keeps a span
together, removes temporary wrap padding, and clips it when the new terminal is
narrower than six columns. Styles, hyperlinks, protection, history and native
page compression retain the markers.

This is specifically an editor FEFF policy, not a general width callback.
Overwriting a middle column deliberately clears the whole FEFF glyph; the
default backend's partial-glyph behavior remains different. The external
library's persistent snapshot wire format has no FEFF-span field and does not
preserve these markers. Nero does not use that persistence API; its render
snapshots and history queries keep the native markers. No snapshot wire format
or official option-number changes are made.

Emoji cluster handling uses the ordinary mode-2027 default API in Nero and does
not require this patch. Stock libghostty-vt remains usable through Nero's
existing fallback, with its documented compatibility limitations. The patch
does not establish full libvterm equivalence. See
[GHOSTTY.md](../GHOSTTY.md) for backend status and validation results.

Patch reproducibility was checked against the archive above: all 1,406 original
files matched the baseline; dry-run and application used zero fuzz and no
offsets; SHA256 matched the tested source for all changed/new files.
