# Virtual Terminal Emulator (`src/nvim/vterm/`)

Pure-Rust port of [`libvterm`](https://www.leonerd.org.uk/code/libvterm/), used by Neovim's embedded terminal emulator (`:terminal`).

An optional [libghostty-vt experiment](GHOSTTY.md) uses an externally installed
library. Enable it with `--features ghostty-vt`; the default backend remains
the Rust implementation in this directory.

