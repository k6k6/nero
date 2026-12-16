# Installing Nero

You can install **Nero** from [pre-built release archives](#pre-built-releases) or [build from source](#install-from-source) with a single Cargo command.

> [!NOTE]
> System package managers (`winget`, `brew`, `apt`, `pacman`, `dnf`, etc.) distribute upstream C Neovim (`neovim/neovim`). To run Nero, use the release binaries from [`k6k6/nero/releases`](https://github.com/k6k6/nero/releases) or `cargo xtask install`.

---

## Pre-Built Releases

Check this fork's [Releases](https://github.com/k6k6/nero/releases) page for available Windows, macOS, and Linux artifacts. Building from source also works before the fork publishes its first release:

- **Latest release**: [`github.com/k6k6/nero/releases/latest`](https://github.com/k6k6/nero/releases/latest)
- **Nightly prerelease**: [`github.com/k6k6/nero/releases/tag/nightly`](https://github.com/k6k6/nero/releases/tag/nightly)

### Windows (`x86_64` & `arm64`)

#### Portable `.zip`

1. Download `nero-win64.zip` (or `nero-win-arm64.zip`) from the [Releases](https://github.com/k6k6/nero/releases) page.
2. Extract it anywhere (no administrator privileges required). `$VIMRUNTIME` resolves automatically relative to `bin\nero.exe`.
3. Add the extracted `bin` directory to your `PATH` and run `nero`.

#### Windows `.msi` Installer

```pwsh
iwr -Uri "https://github.com/k6k6/nero/releases/latest/download/nero-win64.msi" -OutFile nero-win64.msi
msiexec /i nero-win64.msi /passive
Remove-Item nero-win64.msi
```

For ARM64, use `nero-win-arm64.msi` instead. Run `nero.exe` from the
installed `Nero\bin` directory under Program Files, or add that directory
to your `PATH`.

### macOS (`arm64` & `x86_64`)

```bash
# Apple Silicon (arm64)
curl -LO https://github.com/k6k6/nero/releases/latest/download/nero-macos-arm64.tar.gz
tar xzf nero-macos-arm64.tar.gz
./nero-macos-arm64/bin/nero

# Intel (x86_64)
curl -LO https://github.com/k6k6/nero/releases/latest/download/nero-macos-x86_64.tar.gz
tar xzf nero-macos-x86_64.tar.gz
./nero-macos-x86_64/bin/nero
```

### Linux (`x86_64` & `arm64`)

#### Tarball (`.tar.gz`)

```bash
curl -LO https://github.com/k6k6/nero/releases/latest/download/nero-linux-x86_64.tar.gz
sudo rm -rf /opt/nero-linux-x86_64
sudo tar -C /opt -xzf nero-linux-x86_64.tar.gz
export PATH="$PATH:/opt/nero-linux-x86_64/bin"
```

#### AppImage

```bash
curl -LO https://github.com/k6k6/nero/releases/latest/download/nero-linux-x86_64.appimage
chmod u+x nero-linux-x86_64.appimage
./nero-linux-x86_64.appimage
```

---

## Install from Source

If you have [Rust and a C compiler](./BUILD.md#platform-prerequisites) installed, building and installing from source is one command:

```bash
git clone https://github.com/k6k6/nero
cd nero
cargo xtask install
```

- On Linux, macOS, and BSD, this installs to `~/.local` (`~/.local/bin/nero`).
- On Windows, this installs to `%LOCALAPPDATA%\Programs\Nero` (`%LOCALAPPDATA%\Programs\Nero\bin\nero.exe`).
- To install to a custom directory:
  ```bash
  cargo xtask install --prefix "$HOME/nero"
  export PATH="$HOME/nero/bin:$PATH"
  ```

## Diagnostics

Run `:checkhealth nero` in the installed editor. For machine-readable details:

```vim
:lua vim.print(require('nero').info())
```

This reports the executable, build commit/profile/target/compiler, Neovim sync
baseline, selected runtime, terminal backend (`ghostty-vt`), and actual loaded
`libghostty-vt` library. Library Kitty graphics support is reported separately:
Nero currently does not render images.

## Reproducible Ghostty build

Nero links directly against official, unpatched `libghostty-vt` 1.1+ (`deps.txt`).
By default, `cargo xtask deps` (and normal `cargo` builds when Zig **0.17.x** is
installed) builds `libghostty-vt` into `.deps/usr` and statically links it into
the `nero` executable with zero extra runtime library dependencies. If Zig is
absent or `USE_BUNDLED=0` is set, Nero falls back to a system-installed shared
library discovered via `pkg-config`, or you can point `GHOSTTY_VT_LIB_DIR` at a
custom build:

```sh
cargo xtask install
# Or select a specific external library (set NERO_GHOSTTY_LINK_KIND=static|dynamic to override):
GHOSTTY_VT_LIB_DIR="$PWD/target/ghostty-vt/stock/lib" \
  cargo xtask install
```

To build a standalone copy of the pinned official `libghostty-vt` release from
`deps.txt`, use Zig **0.17.x**, `curl`, and `tar`:

```sh
git clone git@github.com:k6k6/nero.git
cd nero
# Check out the desired Nero commit; Cargo.lock pins Rust dependencies.
cargo xtask ghostty-deps --zig /absolute/path/to/zig
GHOSTTY_VT_LIB_DIR="$PWD/target/ghostty-vt/stock/lib" \
  cargo xtask install
cargo xtask install-check
```

`ghostty-deps` builds into `target/ghostty-vt/stock` using `-Doptimize=fast`,
`-Dcpu=baseline` (pass `--cpu native` or a specific Zig CPU model for local
tuning), `-Dsimd=true`, and `-Dstrip=true`, and emits `ghostty-build.json`.
Add `--prefix <empty directory>` for a custom native library location or
`--source-archive <file>` to supply the pinned release tarball offline.
Cached downloads are verified against `GHOSTTY_SHA256` in `deps.txt`.
An existing nonempty native prefix is never overwritten: choose a new prefix.
Managed installation copies `ghostty-build.json` and the library license when
present beside the library's `lib` directory.

## Checked installation and rollback

`cargo xtask install` stages a complete candidate, bundles the loaded Ghostty
library if applicable, and runs help/runtime/terminal self-checks before and
after copying. The private library is selected through a relative loader path
on Unix or beside the executable on Windows. Loader overrides such as
`LD_LIBRARY_PATH` that select another copy cause validation to fail.

```sh
cargo xtask install --prefix "$HOME/.local"
cargo xtask install-check --prefix "$HOME/.local"
cargo xtask rollback --prefix "$HOME/.local"
```

The prefix defaults are the same for all three commands. Installation stores
an SHA256 inventory in `<prefix>/.nero-install/current.json`, build and source
records in `<prefix>/share/nero/`, and one previous snapshot under
`<prefix>/.nero-install/previous/`. The snapshot includes binaries, runtime,
parsers, the private Ghostty library, and any existing files being replaced.
Unrelated prefix files are preserved. Removed files from the previous managed
version are removed on upgrade and restored by rollback.

A failed post-install self-check restores the previous files automatically.
After an interrupted transaction, run `cargo xtask rollback --prefix <dir>` to
recover from the journal. A normal rollback refuses locally modified managed
files; `--force` explicitly discards those modifications. Rollback consumes the
one previous snapshot. On a first installation it restores the pre-install
files, or removes newly installed files if the prefix was empty. Empty
directories may remain. File replacement is journaled, but readers can observe
an upgrade in progress; close Nero before upgrading, especially on Windows.

This managed workflow applies to `cargo xtask install`. Extracting a release
archive manually does not create a rollback snapshot. Allow disk space for
staging and one backup in addition to the installed files.

## Uninstall

Remove the installed binaries and runtime directory from your install prefix:

```bash
rm -f ~/.local/bin/nero ~/.local/bin/tee ~/.local/bin/xxd
rm -rf ~/.local/lib/nvim ~/.local/share/nvim ~/.local/share/man/man1/nero.1
rm -rf ~/.local/lib/nero ~/.local/share/nero ~/.local/.nero-install
rm -rf ~/.local/share/licenses/libghostty-vt
```

