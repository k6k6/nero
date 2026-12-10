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
baseline, selected runtime, terminal backend, actual loaded Ghostty library,
and each Nero compatibility extension. Library Kitty graphics support is
reported separately: Nero currently does not render images.

## Reproducible Ghostty build

You can continue reusing a system library:

```sh
cargo xtask install --ghostty-vt
# Or select a specific external library:
GHOSTTY_VT_LIB_DIR="$HOME/.local/opt/libghostty-vt-nero/lib" \
  cargo xtask install --ghostty-vt
```

To reproduce the patched library, use Zig **0.17.0**, `curl`, `tar`, and `patch`.
The [lock file](src/nvim/vterm/patches/ghostty.lock.json) records the source
commit and archive SHA256, every dependency archive, patch SHA256, and the
tested Linux x86_64 Zig distribution. Download that toolchain from the locked
URL and verify its SHA256, or supply an existing Zig 0.17.0 executable:

```sh
git clone git@github.com:k6k6/nero.git
cd nero
# Check out the desired Nero commit; Cargo.lock pins Rust dependencies.
cargo xtask ghostty-deps --zig /absolute/path/to/zig
GHOSTTY_VT_LIB_DIR="$PWD/target/ghostty-vt/patched/lib" \
  cargo xtask install --ghostty-vt
cargo xtask install-check
```

`ghostty-deps --stock` builds the same fixed source without Nero's patch, into
`target/ghostty-vt/stock`. Add `--prefix <empty directory>` for a custom native
library location, or `--source-archive <file>` to supply the exact immutable
commit archive in the lock file. The older retained `tip` release archive has
different packaging and is used only by the documented manual procedure.
Cached downloads are verified on every build. A mismatch stops the build.
An existing nonempty native prefix is never overwritten: choose a new prefix.
The build emits `ghostty-build.json`; managed installation copies this record
when present beside the library's `lib` directory.

Both patched and stock builds use `-Doptimize=fast`, `-Dcpu=native`,
`-Dsimd=true`, and `-Dstrip=true`: ReleaseFast optimization, the build machine's
CPU features, SIMD paths, and stripped debug information. The exact options
are recorded in `ghostty-build.json`. ReleaseFast was already enabled; stripping reduces file
size and does not establish a runtime speedup. This pinned Ghostty source does
not expose an LTO build option. The manifest's `host_target_zon` field records
the build host's CPU model and features as detected by Zig, alongside the
requested build options. Managed installation copies the manifest to `share/nero/`.
See the [build-option measurements](test/benchmark/terminal.md#ghostty-native-cpu-build-options)
for the tested performance and file-size changes.

Native CPU builds target this machine. For a library to distribute to other
CPUs, or a CPU target independent of the build host, use `--cpu baseline`.
You can also pass a Zig CPU model, for example `--cpu znver4` on x86_64. On
macOS the pinned upstream build applies its own generic target workaround and
does not honor this CPU selection. To rebuild without replacing an existing
library, select a new prefix:

```sh
cargo xtask ghostty-deps --zig /absolute/path/to/zig \
  --prefix "$HOME/.local/opt/libghostty-vt-nero-optimized"
GHOSTTY_VT_LIB_DIR="$HOME/.local/opt/libghostty-vt-nero-optimized/lib" \
  cargo xtask install --ghostty-vt
```

No clean is required when switching backends. Omitting `--ghostty-vt` selects
the Rust vterm backend. Rust compiler version, target and profile are recorded;
use the recorded compiler and identical source/native compiler inputs when
reproducing a build. A dirty checkout needs its local changes retained as well
as its Git commit. These manifests record inputs and output hashes; they do
not promise bit-identical binaries across different hosts or toolchains.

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

