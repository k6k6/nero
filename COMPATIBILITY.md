# Compatibility validation

Nero's behavioral upstream remains Neovim. The project fork and issue tracker
are [k6k6/nero](https://github.com/k6k6/nero); [MAINTAIN.md](MAINTAIN.md) records
the Neovim sync baseline and approved differences.

`.github/workflows/compatibility.yml` runs on pushes to master/main, pull
requests, manual dispatch and weekly. Its Linux x86_64 release matrix is:

| Backend | External library | Checks |
| --- | --- | --- |
| Default | None | Diagnostics, shared and compatibility terminal regressions, plugins, install/upgrade/rollback |
| Stock Ghostty | Pinned commit, no Nero patch | Diagnostics, shared adapter/history/damage regressions, plugins, install/upgrade/rollback |
| Patched Ghostty | Same commit plus locked patch | Stock checks plus erased colors, alternate resize, FEFF, line editing and patch regressions |

Stock is deliberately measured against its supported adapter behavior; it
does not claim Neovim parity for the compatibility extensions it lacks. Each
installed binary is checked for the expected backend and exact capability
flags (stock `0`, patched `15`). Original test assertions are unchanged. This
matrix uses the default native CPU tuning, ReleaseFast and SIMD; its native
library artifacts are tied to the runner CPU and are not portable releases. This
matrix supplements the existing broader Linux/macOS/Windows test workflow;
it does not establish Ghostty portability to those other platforms or complete
plugin compatibility. Logs, library provenance and install manifests are
uploaded even if a step fails. Do not treat an unexecuted step as a pass.

The complete terminal suite still contains the SIGWINCH/DEC 2048 case discussed
in [GHOSTTY.md](src/nvim/vterm/GHOSTTY.md). The maintainer chose to retain
upstream policy. No assertion or skip was added to conceal it; the new workflow
names its regression suites explicitly and does not claim a full-suite pass.

## Pinned plugin workflows

`test/compat/plugins.lock.json` fixes eight third-party repositories to full
Git commits. `cargo xtask plugin-fetch` fetches them into
`target/compat-plugins/`, verifies their HEADs and refuses dirty cache trees.
No user plugin configuration is loaded. `plugin-test` fetches missing revisions
and exercises five workflows under the normal functional test runner:

* nvim-lspconfig + nvim-cmp + cmp-nvim-lsp: initialize a stdio LSP peer, attach
  to a Lua buffer, receive diagnostics, request and accept completion. The peer
  is a deterministic Python fixture, not a production language server.
* nvim-treesitter: load the plugin's Lua highlight query with the bundled,
  pinned parser, parse and highlight real text, then parse an edit.
* Telescope + plenary: search real files, filter and open the selected result.
* ToggleTerm: start a PTY process, send input, read output, hide and reopen it.
* Persistence: save and reload two files, split layout and cursor positions.

```sh
cargo xtask plugin-test --release
GHOSTTY_VT_LIB_DIR="$PWD/target/ghostty-vt/stock/lib" \
  cargo xtask plugin-test --release --ghostty-vt
GHOSTTY_VT_LIB_DIR="$PWD/target/ghostty-vt/patched/lib" \
  cargo xtask plugin-test --release --ghostty-vt
```

Use `--nvim-bin /absolute/path/to/nero` to test a preserved binary with the
current checkout's runtime and previously staged test helpers. The test runner
has a parent-process deadline, so an editor hang is a failure even if its own
timers cannot run. Plugin revisions only change by editing the lock file and
rerunning all three backends; this is a representative compatibility check,
not an exhaustive test of each plugin or a performance benchmark.

## Local diagnosis and installation

`:checkhealth nero` and `require('nero').info()` report the active backend,
build identity, runtime and actual loaded library. The private `vim._nero_info`
bridge supplies native facts; the Lua module adds runtime/installation context.
The report is additive and does not change Neovim's public RPC/API metadata.
Schema version `1` identifies the structured diagnostic format.
`source_dirty` is the string `true`, `false`, or `unknown`, captured when Cargo
generates build metadata; an exported tree without Git history reports unknown.

See [INSTALL.md](INSTALL.md) for pinned native builds, manifest verification,
rollback and recovery. Build manifests identify dirty source trees and retain
per-file hashes. They are provenance records, not a claim of bit-for-bit
reproducibility or measured performance improvement.
