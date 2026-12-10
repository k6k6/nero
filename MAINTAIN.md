Maintaining Nero
================

Notes on maintaining this repository.

The project remote (`origin`) is `git@github.com:k6k6/nero.git`, a fork of
[`freddiehaddad/nero`](https://github.com/freddiehaddad/nero). Project issues,
releases and update checks use the fork. The behavioral upstream remains
`neovim/neovim`; its sync baseline is recorded below.

General guidelines
------------------

* Decide by cost-benefit
* Write down what was decided
* Constraints are good
* Use automation (`cargo xtask` and GitHub Actions) to solve problems
* Never break the RPC/plugin API

Syncing the Nero fork (`fff/master`)
------------------------------------

Fetch `fff/master` and review the commits since its last merge into the current
branch. Group consecutive commits by the behavior they change, keeping dependent
fixes together. Merge each group's final upstream commit with
`git merge --no-ff --no-commit <sha>` to preserve the upstream history.

For each batch, review the merged code against local behavior, resolve conflicts
and logic errors, and run Rust tests, the full release functional suite and the
legacy Vim suite. Use `NVIM_TEST_INTEG=1` for release integration coverage. Keep a
release binary for each batch and compare the same benchmark corpus with the
previous batch. Include all eight `test/benchmark/fileio_spec.lua` scenarios and
the first edits after loading in `test/benchmark/memline_spec.lua`, even when the
batch changes another subsystem. Alternate the two binaries on the same CPU and
record file sizes, cache conditions, timing samples and memory growth. Record
first opens and repeated opens separately when memory reclamation affects them.

Keep binaries, source revisions and logs under `target/` so a cleared temporary
directory does not erase the evidence. Report baseline failures, test fixture
adjustments, skips and untested platforms explicitly. Record the upstream range,
changes, fixes and validation in each merge commit and report the result before
starting the next batch.

Syncing with Upstream (`neovim/neovim`)
---------------------------------------

This repository tracks upstream [`neovim/neovim`](https://github.com/neovim/neovim) to stay 100% feature-, runtime-, and bugfix-compatible. Compatibility means upstream's intended behavior: the upstream bugs Nero fixes are listed in [Intentional differences from upstream](#4-intentional-differences-from-upstream).

* **Last synced upstream commit**: `cb48904c49` (`master`)

### 1. Inspecting new upstream commits

Ensure the `upstream` remote points to `https://github.com/neovim/neovim.git`:

```bash
git remote add upstream https://github.com/neovim/neovim.git 2>/dev/null || true
git fetch upstream master
git log --oneline f2f87f5fc5..upstream/master
```

### 2. Mapping upstream files to this repository

Module responsibilities generally follow upstream. Internal ownership and layouts intentionally differ; port behavior, not C pointer lifetimes or struct layouts:

| Upstream path (`neovim/neovim`) | Path in this repository | How to port |
|---|---|---|
| `src/nvim/<path>.c`, `src/nvim/<path>.h`, `src/nvim/<path>_defs.h` | `src/nvim/<path>.rs` | Locate the matching function/struct by name in `src/nvim/<path>.rs` and port the logic to idiomatic Rust. |
| `src/nvim/memline.c`, `src/nvim/memline_defs.h` | `src/nvim/memline.rs` | In-memory buffer lines live in `Memline::ml_chunks` (`Chunks`: `LineChunk`s of `Send + Sync` `LineEntry`s with `totalsize` and cached `swap_blocks`, found through a Fenwick tree of chunk line and byte counts instead of stored line numbers). Appends and sequential inserts before the final line pack at 400 entries; other insertions split at 800. Keep the file reader's trailing placeholder: `Chunks::insert_after` moves the complete final entry into the next chunk rather than growing completed chunks. `ml_sync_swap_blocks` plans the complete pointer tree and immutable shared line snapshots; file-backed data pages are expanded only into the current write batch (or by `mf_get`). Preserve the native 4KB page layout, marks and oversized-line packing for `ml_recover`. |
| `src/nvim/memfile.c` (swap writes) | `src/nvim/memfile.rs` | Coalesce adjacent dirty blocks in traversal order into a reusable 1 MiB batch; oversized blocks stand alone. A short write retries the complete batch at its original offset. Clear dirty flags and discard deferred snapshots only after full success. Retain block IDs when releasing payloads. `mf_sync` takes a buffer handle, releases cache borrows before input polling/error output, and checks cache identity/revision before resuming. Benchmarks and limits are recorded in `test/benchmark/swap.md`. |
| `src/nvim/fileio.c` (file reads) | `src/nvim/fileio.rs`, `src/nvim/memline.rs` | Complete lines from each read share an `Arc<[u8]>` and are inserted through `ml_append_buf_shared`. `Chunks::insert_many_after` packs tail batches while preserving the original final entry, marks, byte counts and swap invalidation; buffer metadata is updated once per batch, before any event polling or callbacks. Rust UTF-8 validation skips valid prefixes; retain Vim's decoder for rejected or incomplete sequences, encoding retries and bad-byte options. Keep read sizes and interrupt polling boundaries unchanged. Measure with `test/benchmark/fileio_spec.lua` and `test/benchmark/memline_spec.lua`, including the first edits after loading. |
| `src/nvim/fileio.c`, `src/nvim/undo.c` (automatic undo hash) | `src/nvim/fileio.rs`, `src/nvim/undo.rs` | `ReadUndoHash` streams the normalized input hash when an undo file exists; otherwise it retains shared read blocks and ranges, including line NULs but excluding discarded DOS line-ending bytes. Reset on encoding/format retries. `u_read_undo_with_hash` keeps the original final file lookup, ownership checks and diagnostics, and requests the hash only after reading a valid undo header. A file created during input polling therefore still loads, using the original input snapshot rather than potentially changed buffer text. Measure absent and existing undo files separately. |
| `src/nvim/sha256.c`, `src/nvim/sha256.h` | `src/nvim/sha256.rs` | Preserve the context, streaming counters, padding and digest bytes; compress complete blocks through RustCrypto `sha2::block_api::compress256` with runtime CPU detection and a portable software fallback. Nero's adapter remains safe Rust. Verify independent multi-block vectors and old/new undo-file interoperability, including a forced software backend. |
| `src/nvim/regexp.c`, `src/nvim/regexp_nfa.c`, `src/nvim/regexp_bt.c` | `src/nvim/regexp.rs`, `src/nvim/regexp_nfa.rs`, `src/nvim/regexp_bt.rs` | Compiled `NfaRegprog` and `BtRegprog` are immutable (`Send + Sync`); each match runs on its own `Regexec` context (upstream's global `rex`), which borrows the matched string or holds handles to the buffer lines it reads, and per-run NFA execution lists (`lastlist_buf`, `rec_listbuf`) are reused from thread-local `RegexpNfaState`, so pure single-line searches (`ml_try_mark_global_lines`, `ml_try_vimgrep_lines`) can run across worker threads via `std::thread::scope`. `vim_regsub()` and `vim_regsub_multi()` build a substitute in one pass from the finished match, appending it to the caller's buffer; upstream's measuring call and `REGSUB_COPY` call are one call. The cases of `nfa_regmatch()` for the character class states `NFA_IDENT` to `NFA_NUPPER_IC` and for collections are in `class_matches()` and `collection_matches()`; `class_matches()` and `check_char_class()` are kept out of line. Its test of a pattern character is `char_matches()`. Nero-only: `regexp_dfa.rs` runs NFA programs that only read characters and test `^`, `$`, `\<` and `\>` as a lazy DFA over ASCII text, finding the match the NFA engine finds, with the same character tests; a program uses it once it did some work, and debug builds use it at once and check each of its matches against the NFA engine. A vim-patch that changes how `nfa_regmatch()` or `addstate()` run those states must change `regexp_dfa.rs` the same way. |
| `src/nvim/globals.h` | `src/nvim/globals.rs` (domain subsystems) or module `thread_local!` | Single-module globals live in their owning module's `thread_local!` state; cross-module globals live in one of the 9 decentralized domain subsystems (see table below). |
| `src/nvim/event/**`, process/channel code | `src/nvim/event/`, `src/nvim/channel.rs`, `src/nvim/msgpack_rpc/channel.rs` | Use shared `Proc`/`Stream` handles, `Rc<Channel>` lookup, and shared main-thread loop access. Preserve logical reference counts and event timing separately from Rust allocation lifetimes. Native callback registrations retain storage until their close callbacks finish. |
| `src/nvim/os/fs.c` (directory scanning) | `src/nvim/os/scandir.rs` | Open an owned `Directory` and borrow names through `next_entry()`. Keep libuv enumeration semantics; native request storage and cleanup are private to the owner. |
| `src/nvim/eval/typval.c`, `src/nvim/eval/typval_defs.h` | `src/nvim/eval/typval.rs`, `src/nvim/eval/value.rs` | Represent kind and payload with one `TvValue` variant. Keep lock metadata, coercion/error policy, logical reference counts, and garbage collection separate from Rust storage. |
| Expression parsing in `src/nvim/eval.c` and `src/nvim/eval/userfunc.c` (`char **arg`) | `src/nvim/eval.rs`, `src/nvim/eval/userfunc.rs` | The text is `&mut &[u8]` and ends at the end of the slice or at a NUL. Where upstream tests the next character, test the NUL the same way; do not cut the text at its NUL with `bytes_until_nul()` in code that runs for each value, which scans the rest of the text every time. Find a position within the text with `memory::offset_in()` rather than by subtracting slice lengths, which assumes both slices end in the same place. |
| `do_cmdline()` and `do_one_cmd()` in `src/nvim/ex_docmd.c`, `get_func_line()` in `src/nvim/eval/userfunc.c`, `ex_let()`, `ex_if()`, `ex_else()`, `ex_endif()`, `ex_while()`, `ex_endwhile()`, `ex_continue()`, `ex_break()`, `ex_return()`, and `eval1()` to `eval7()` | `src/nvim/ex_docmd.rs`, `src/nvim/ex_docmd/parsed_lines.rs`, `src/nvim/eval/expr_tree.rs` | Nero-only: the lines of a `:while` or `:for` loop as it repeats, and the lines of a function, run from statements parsed once (`parsed_lines.rs`) instead of going through `do_one_cmd()` and `eval0()` each time. A statement is one of `:let`, `:if`, `:elseif`, `:else`, `:endif`, `:while`, `:for`, `:endwhile`, `:endfor`, `:continue`, `:break` and `:return`, with an expression made of literals, variables and operators (`expr_tree.rs`). A run takes the steps those functions take for the line when nothing unusual is going on, and leaves any other line, and a line that ends with an error, to them. A vim-patch that changes those steps, one of those commands, or how `eval1()` to `eval7()` read or evaluate that syntax must change `parsed_lines.rs` or `expr_tree.rs` the same way. A command whose flags change is left to `do_one_cmd()` and fails `test_compiles_each_statement`. Setting `NERO_NO_PARSED_LINES` turns runs off; `test/functional/vimscript/parsed_lines_spec.lua` runs its cases both ways and compares them. |
| `qsort()` with a comparator that need not be a total order, such as a compare function from Vimscript in `sort()` | `memory::qsort_by()` (`src/nvim/memory.rs`) | `slice::sort_by()` may panic on such a comparator. `qsort_by()` sorts as glibc's `qsort()` does, so the comparator gets the calls it gets upstream on Linux and the items end in the same order. |
| `src/nvim/version.c` (`patches_*` arrays) | `src/nvim/version.rs` (`PATCHES_*` slices & `NUM_PATCHES`) | Add newly merged Vim patch numbers to the matching `PATCHES_*` slice and increment `NUM_PATCHES`. |
| `cmake.deps/deps.txt` | `deps.txt` | Update the corresponding `*_URL` and `*_SHA256` entries in `deps.txt`. |
| `runtime/**` | `runtime/**` | Apply changes directly (`git show <sha> -- runtime/`). |
| `test/functional/**`, `test/old/testdir/**` | `test/functional/**`, `test/old/testdir/**` | Apply test additions/updates directly. |
| `test/unit/**` (LuaJIT FFI C unit tests) | `#[cfg(test)] mod tests` in `src/nvim/<module>.rs` | Port unit test assertions to the module's Rust `#[cfg(test)]` block. |
| `CMakeLists.txt`, `cmake/**`, `build.zig*` | `Cargo.toml`, `build.rs`, `src/xtask/main.rs` | Skip CMake/Zig-only changes unless they alter build definitions, version metadata, or generated runtime steps. |

#### `src/nvim/globals.h` -> Domain Subsystem Mapping

Cross-module state from upstream `src/nvim/globals.h` is partitioned into 9 decentralized domain subsystem structs, each defined with its own `thread_local!` in its owning module and re-exported from `src/nvim/globals.rs`:

| Subsystem accessor | Struct & owning module | Upstream `globals.h` domain |
|---|---|---|
| `workspace_state()` | `WorkspaceState` (`src/nvim/globals.rs`) | Window/buffer/tabpage/frame graph (`firstwin`, `lastwin`, `prevwin`, `topframe`, `first_tabpage`, `curtab`, `lastused_tabpage`, `firstbuf`, `lastbuf`, `curbuf`), handle registries (`find_buffer`, `find_window`, `find_tabpage`), diff/scrollbind flags, working directory (`globaldir`, `last_chdir_reason`), swapfile prompts (`swap_exists_*`), and RAII guards (`disallow_tabpage_move`, `pause_fold_update`, `pause_check_timestamps`). |
| `msg_state()` | `MessageGlobalState` (`src/nvim/message.rs`) | Message grid/scrolling (`msg_col`, `msg_row`, `msg_scrolled*`, `msg_grid*`, `keep_msg*`), error/warning suppression (`emsg_off`, `emsg_skip`, `emsg_silent`, `msg_silent`, `did_emsg`, `called_emsg`, `suppress_emsg`, `skip_emsg`), hit-enter state (`need_wait_return`, `no_wait_return`, `suppress_wait_return`), and `:redir` state (`redir_*`, `capture_ga`). |
| `exc_state()` | `ExceptionGlobalState` (`src/nvim/ex_eval.rs`) | Exception and `:try` stack (`current_exception`, `did_throw`, `need_rethrow`, `trylevel`, `force_abort`, `msg_list`, `push_caught`/`pop_caught`/`peek_caught`), debugger/profiler (`debug_*`, `do_profiling`, `ex_nesting_level`), script/GC context (`current_sctx`, `may_garbage_collect`, `want_garbage_collect`), and process lifecycle (`exiting`, `v_dying`, `readonlymode`, `recoverymode`, `headless_mode`, `embedded_mode`, `g_stats`). |
| `screen_state()` | `ScreenGlobalState` (`src/nvim/drawscreen.rs`) | Screen dimensions (`rows_global`, `columns_global`), redraw flags (`must_redraw`, `skip_redraw`, `do_redraw`, `updating_screen`, `redrawing_disabled`, `disable_redrawing`, `override_redrawing_disabled`), grids and line buffers (`default_grid*`, `with_linebuf*`, `pum_grid`, `pum_want`), highlight tables (`highlight_attr*`, `normal_fg`/`bg`/`sp`, `ns_hl_*`), decorations (`with_decor_state*`, `push_win_extmark`, `with_tab_page_click_defs*`), and UI state (`current_ui`, `ui_client_*`, `resize_events`). |
| `input_state()` | `InputGlobalState` (`src/nvim/input.rs`) | Typeahead buffer (`typebuf`, `vgetc_*`, `mod_mask`, `key_typed`, `key_stuffed`, `maptick`), macro recording/execution (`reg_recording`, `reg_executing`, `exec_from_reg`), mapping/interrupt controls (`no_mapping`, `allow_keys`, `state_waiting`, `got_int`), `-W` script output (`with_scriptout_mut`, `set_scriptout`, `close_scriptout`), mouse coordinates (`mouse_grid`, `mouse_row`, `mouse_col`, `mouse_dragging`), and security locks (`sandbox`, `textlock`, `allbuf_lock`, `secure`, `expr_map_lock`, `lock_text`, `override_textlock`, `lock_allbuf`, `enter_sandbox`). |
| `cmdline_state()` | `CmdlineGlobalState` (`src/nvim/ex_getln.rs`) | Command-line UI (`cmdline_row`, `redraw_cmdline`, `redraw_mode`, `clear_cmdline`, `mode_displayed`, `cmdline_star`), Ex/command modifiers (`cmod_flags`, `cmod_split`, `cmod_tab`, `take_cmdmod`/`set_cmdmod`, `exmode_active`, `silent_mode`, `cmdpreview`, `global_busy`, `listcmd_busy`), command history (`last_cmdline`, `repeat_cmdline`, `new_last_cmdline`), wildmenu (`wild_menu_showing`, `wim_flags`), and command-line window (`cmdwin_type`, `cmdwin_buf`, `cmdline_win`). |
| `autocmd_state()` | `AutocmdGlobalState` (`src/nvim/autocmd.rs`) | Autocommand execution state (`autocmd_busy`, `autocmd_no_enter`, `autocmd_no_leave`, `block_enter`, `block_leave`, `au_new_curbuf`, `autocmd_fname*`, `autocmd_bufnr`, `autocmd_match`), deferred buf/win free queues (`defer_free_buf`, `defer_free_win`, `clear_pending_frees`), and `CursorMoved`/`CursorHold` tracking (`last_cursormoved*`, `did_cursorhold`). |
| `search_state()` | `SearchGlobalState` (`src/nvim/search.rs`) | Search engine state (`search_global`, `with_screen_search_hl*`, `search_hl_has_cursor_lnum`), `:substitute` counters (`sub_nsubs`, `sub_nlines`), and tag preview flags (`g_do_tagpreview`, `g_tag_at_cursor`). |
| `edit_state()` | `EditGlobalState` (`src/nvim/normal.rs`) | Editor mode (`state_global`, `last_mode`, `edit_submode*`), Visual/Select state (`visual_global`, `km_stopsel`, `km_startsel`, `virtual_op`), Insert/Replace state (`ins_global`, `where_paste_started`, `saved_cursor`, `old_indent`, `replace_offset`, `append_last_insert`/`with_last_insert`), Normal/Operator state (`opcount`, `motion_force`, `finish_op`, `dollar_vcol`), and undo sync (`no_u_sync`, `u_sync_once`, `disable_u_sync`). |

### 3. Validation & recording the sync

After porting upstream commits:

1. Check the ported commits against [Intentional differences from upstream](#4-intentional-differences-from-upstream). Keep Nero's behavior and its regression test unless a commit fixes the same bug; then take the upstream fix and delete the row.
2. Run `cargo xtask lintrust` (`cargo clippy --workspace --all-targets -- -D warnings`).
3. Run `cargo xtask unittest` to verify the Rust library unit tests pass.
4. Run the affected functional and legacy tests:
   ```bash
   cargo xtask functionaltest --release <path/to/spec.lua>
   cargo xtask oldtest --release test_<name>.vim
   ```
5. If `:help` documentation was modified, run `cargo xtask lintdoc`.
6. Update the **Last synced upstream commit** SHA in this section of `MAINTAIN.md` and commit.

### 4. Intentional differences from upstream

Nero fixes an upstream bug only with the maintainer's approval (see [AGENTS.md](./AGENTS.md#upstream-bugs)). Each row names its regression test. Link the upstream report once one is filed.

| Nero | Upstream | Code | Regression test | Upstream report |
|---|---|---|---|---|
| A langmap mapping waits for all mapped characters, even when input and mapping byte lengths differ. | With `set langmap=фa,дl` and `nnoremap al dd`, typing only `ф` executes `dd`. Neovim `a6bfc2d950` corrects the outer partial-match check but still compares mapping bytes with input bytes inside it; official `cb48904c49` reproduces the premature deletion. The inverse byte-length case can keep waiting after the full mapping was entered. | `input.rs`: `handle_mapping()` | `editor/langmap_spec.lua`: `waits for a complete mapping with ...`, shorter-mapping and nowait cases | Residual bug not reported; original [#43003](https://github.com/neovim/neovim/issues/43003), patch [#43005](https://github.com/neovim/neovim/pull/43005) |
| In Normal mode, synchronized terminal history redraws restore the saved buffer line number (or the new last line), regardless of the replayed text. Hidden buffer positions are included; tail following and ordinary ED 3 are unchanged. | pi regular mode sends mode 2026 begin, ED 2, cursor home, ED 3, then replays history. Reading row 100 of 201 jumps to row 1 even if its text remains at row 100. ED 3 support `e254688016` combines with scrollback mark adjustment `520568f40f` to discard the position. A queued sync flush can also expose an incomplete subsequent frame. | `terminal.rs`: `clear_primary_scrollback()`, `refresh_terminal()`, `on_sync_flush()`; `terminal/view.rs` | `terminal/synchronized_scrollback_spec.lua` | Not reported; related mechanisms: neovim/neovim#21412, #36294, #38284; pi-mono#2155 |
| Shrinking a terminal while its alternate screen is active moves the primary screen's own rows and attributes into history. | Reads rows from the active alternate screen instead, permanently replacing primary text with unrelated alternate text. Introduced by libvterm `16b857457575c3fd6ffdb0866d7a190b69c28312`; Neovim `b76e33b5989dcdbc48cdb6f099c9c0c917efa610` adopted the polluted history expectation. | `vterm/screen.rs`: `sb_pushline_from_row()`, `screen_get_cell_from_buffer()` | `preserves primary history and its attributes when shrinking the alternate screen` | Not reported |
| Terminal buffer text retains an unprintable Unicode character followed by text without inserting extra spaces; history restoration preserves its complete display span. | Sending U+FEFF followed by `A` produces U+FEFF, two unrequested spaces, then `A`, although DSR places `A` in column 7. Grapheme support `e3bfcf2fd4a4ebf00b104b082cfe83c8144a842d` introduced six-column glyphs while cell queries still reported only one or two columns; `f8c8a245aa5bdfc2092f7e910a2d4ce798cd188e` fixed the related crash but left extra continuation cells exposed as spaces. | `vterm/screen.rs`: `screen_get_cell_from_buffer()`, `resize_buffer()` | `does not insert spaces after an unprintable character`; `terminal unprintable Unicode spans` | Related crash: [#31897](https://github.com/neovim/neovim/issues/31897), fixed by #31898; residual spaces not reported |
| `:help cmdcomplete_info()` says it returns `{}` when the last completion attempt found no matches, and that `matches` is empty once the candidates are released, for example after the only candidate was fully completed or after CTRL-A, CTRL-E or CTRL-Y. | The help says it returns `{}` when the only candidate was fully completed, although it returns a dictionary with empty `matches` then, as upstream's tests expect, and does not mention the other cases. | `src/nvim/eval.lua` | `Test_cmdcomplete_info`, `Test_search_complete`, `has no matches after CTRL-A inserted them`, `is empty when the last completion found no matches`, `has no matches after CTRL-E or CTRL-Y ended completion` | Not reported |
| `:help CompleteChanged` says the event also fires when the typed text leaves no match and hides the menu, and that `v:event` then has only an empty `completed_item`. | The help says the event is not fired when the menu is hidden and lists seven `v:event` keys without saying that six can be absent. | `runtime/doc/autocmd.txt` | `Test_CompleteChanged` | Not reported |
| `nvim_input()` consumes a mouse key without a `<col,row>` position and runs the keys that follow. | Reads an uninitialized length when the position is missing; on Windows it can skip the keys that follow and return more than the input length. | `os/input.rs`: `parse_mouse_coords()`, `handle_mouse_event()` | `keeps the keys after a mouse key with no position` | Not reported |
| `vim.treesitter.query.lint()` reports an error on a later line of a top-level pattern at its column in that line. | Adds the pattern's start column to the column of an error on any of its lines, so an error on a later line of an indented pattern is reported to the right of its text. | `runtime/lua/vim/treesitter/_query_linter.lua`: `get_error_entry()` | `lints a query error on a later line of an indented pattern` | Not reported |
| `vim.treesitter.query.parse()` reports a query error at the end of a line, including the end of the query, on that line, after its last character. Only an error after a final newline reports `Unexpected EOF`. | Reports such an error at column 0 of the following line, showing that line, or `Unexpected EOF` when there is none, so `vim.treesitter.query.lint()` puts its diagnostic at column -1 of the line after the error. | `lua/treesitter.rs`: `query_err_position()` | `fails to load queries`, `lints a query error at the end of a line on that line` | Not reported |
| Growing a line does not add to the deleted byte counts that `on_lines` and `on_bytes` report. | When an edited line no longer fits in its memline block, moving it counts its old copy as deleted, inflating the next `on_lines` byte count and a following line deletion's `on_bytes` count. | `memline.rs`: `ml_flush_line_impl()` | `reports the old byte count at every edit of a growing line`, `does not count moving a grown line as deleted bytes` | Not reported |
| With 'ignorecase', searches find "Ã" like any other letter. The scan for a pattern's first character still skips illegal bytes, and decodes the overlong sequences whose code point equals their first byte, such as E0 83 A0 for "à", like other overlong sequences. | The scan treats a character whose code point equals its first byte as an illegal byte, so it skips "Ã" (C3 83): with 'ignorecase', `/ão` misses "NÃO" and the backtracking engine's `[Ã]` misses "ã". | `regexp.rs`: `cstrchr_ic()`; `mbyte.rs`: `utf_slice2legal_char()` | `Test_match_casefold_a_tilde` | Not reported |
| The backtracking engine's `[:upper:]` and `[:lower:]` match multibyte letters, also when the automatic engine falls back to it. With 'ignorecase' each matches letters of either case, as `:help [:upper:]` documents. | Matches only Latin-1 letters there, as `:help [:upper:]` documents, so a search with the automatic engine misses others on a long line. With 'ignorecase' `[:upper:]` also misses "ß", "µ" and "ÿ", whose uppercase forms are not Latin-1. | `regexp_bt.rs`: `CaseClasses`, `Collection` | `Test_match_char_class_upper` | Not reported |
| After Insert mode adds, removes, moves, joins or splits rows, Visual-block `c`, `I` and `A` repeat only the text typed in the first row, in each remaining row of the block, wherever it moved. Rows joined to each other get the text once; a row joined to the first row or to the row after the block gets none. They repeat nothing when the first row was split or joined to a non-empty row above, and `I` and `A` repeat nothing when the first row moved, as when the cursor leaves it. | Repeats the first row's new text, including text joined to it, in the block's original row numbers. Reports E315, E322 and E320 when those rows no longer exist. Changes rows added inside the block and rows below it, and undo does not restore the rows below it. | `ops.rs`: `op_change()`, `op_insert()`, `BlockTracker`; `extmark.rs`: `SpliceTracker`; `marktree.rs`: `RowStarts` | `repeat only typed text, only in rows left in the block`, `repeat nothing after the first row is split or joined to the row above`, `repeat text only in rows of the block after a change in Insert mode` | Not reported |
| `c`, `I` and `A` do not change a buffer that an `InsertLeave` autocommand makes current. | Repeats a Visual-block insert using that buffer's lines, reporting E315, E322 and E320 when it is shorter, and formats its paragraph when its `'formatoptions'` contains "a". | `ops.rs`: `op_change()`, `op_insert()`, `do_pending_operator()` | `leave a buffer that InsertLeave makes current unchanged`, `report no error when InsertLeave hides the edited buffer` | Not reported |
| The Windows 8.3 filename tests leave volume settings alone and are skipped outside CI when the test volume does not create 8.3 filenames. CI enables them and checks that it worked before the functional tests. | The tests run `fsutil 8dot3name set` on the test drive themselves, changing a volume-wide setting, and fail when that does not produce 8.3 filenames. | `.github/workflows/test.yml`: `Enable 8.3 filenames` | `finds files via an 8.3 filename path #25019`, `avoids DOS 8.3 filenames for "cache" and "run" #25019` | Not reported |
| At a substitute confirmation prompt, scrolling or an unrecognized key keeps the cursor on the pending match. | Reapplies the length change from earlier replacements each time the prompt redraws, drifting away from the match. | `ex_cmds.rs`: `do_sub()` | `keeps the substitute confirmation cursor on the pending match` | Not reported |
| Fuzzy `:vimgrep` results use byte columns and `g` resumes after the whole match. | Treats character positions as bytes and can list the same match twice. | `fuzzy.rs`: `FuzzyEnv::vimgrep_span()`; `quickfix.rs`: `vgr_match_buflines()` | `:vimgrep /f reports byte columns and resumes after each match` | Not reported |
| Python-backed `msgpack#strptime()` converts local epoch times on Windows. | Treats them as UTC when `datetime.timestamp()` rejects a pre-1970 local date. | `runtime/autoload/msgpack.vim` | `round-trips MessagePack timestamps near the epoch in a western timezone` | Not reported |
| Streaming MessagePack restores token state when the parser grows. | Rewinds the input without restoring token state, corrupting nested strings and extensions. | `mpack/object.rs`: `mpack_parse()` | `preserves streamed tokens when the unpacker grows` | Not reported |
| Windows child queries and tree termination distinguish process generations and retain termination handles. | Matches parent PIDs without checking whether the parent still exists or its PID was reused; can report or target unrelated processes. | `os/proc.rs`, `os/proc_tree.rs`, `os/proc_windows.rs` | `api/proc_spec.lua`: `does not report children of an exited parent`, `stops an owned tree without stopping a sibling`; `event-lifetimes/tests/processes.rs` | Not reported |
| The NFA engine always tries a `\@>` atom. | Skips it when an equal state is already queued, so it misses matches. | `regexp_nfa.rs`: `NFA_START_PATTERN` | `finds matches after \@> in both engines` | Not reported |
| The NFA engine continues after a `\@>` atom whose match spans lines. | Continues at the atom's end column on the wrong line, so a buffer search misses the match. | `regexp_nfa.rs`: `NFA_START_PATTERN`, `NFA_SKIP`, `skip_len()` | `finds matches after a \@> that spans lines in both engines` | vim/vim#3651 |
| NFA alternatives keep their priority order. | A state queued by a later alternative blocks the same state from an earlier one. | `regexp_nfa.rs`: `addstate_here()` | `prefers the first matching alternative in both engines` | Not reported |
| NFA submatches come only from the path that matched. | Look-arounds and `\@>` share one submatch buffer, so groups leak or are lost. | `regexp_nfa.rs`: callers of `recursive_regmatch()` | `reports submatches only from the path that matched in both engines` | Not reported |
| The NFA engine honors `\zs` and `\ze` inside look-arounds and `\@>`. | Ignores them. | `regexp_nfa.rs`: `nfa_postprocess()`, `recursive_regmatch()` | `applies \zs and \ze inside look-arounds and \@> in both engines` | Not reported |
| `:s` and `substitute()` accept a match that `\zs` or `\ze` in a look-behind puts before the search position. | Copies with a negative length (heap corruption) or loops forever. | `ex_cmds.rs`: `do_sub()`; `eval.rs`: `do_string_sub()` | `substitutes matches that \zs or \ze puts before the search column` | Not reported |
| `'hlsearch'` and `matchadd()` highlighting moves past such matches. | Each redraw spins until `'redrawtime'`. | `match.rs`: `next_search_hl()` | `highlights matches that \zs or \ze in a look-behind puts before the search` | Not reported |
| Match highlighting reads lines from the window being drawn. | With `'cpoptions'` lacking `c`, a `matchaddpos()` call from a decoration provider during a redraw makes the redraw read the line through a NULL buffer and crash. | `match.rs`: `next_search_hl()` | `works from a decoration provider without "c" in cpoptions` | Not reported |
| A look-behind limit (`\@123<=`, `\@123<!`) counts characters. Design change, documented in `:help /\@<=` and `news.txt`. | Counts bytes, and the engines disagree about a character that crosses the limit. | `regexp_bt.rs`: `behind_step_back()`; `regexp_nfa.rs`: `recursive_regmatch()` | `limits a look-behind to its character count in both engines` | Not reported |
| `submatch()` in a `\=` expression reads the buffer being substituted. | Reads the buffer of the last pattern compiled or matched, such as after a search in another window. | `regexp.rs`: `Regsubmatch` | `reads submatch() from the substituted buffer after a search elsewhere` | Not reported |
| The backtracking engine undoes the groups, `\zs`, `\ze` and `\z(\)` captures set since a look-around or `\@>` started when it fails or matching backs out past it. | Keeps those that `\@=`, `\@!`, `\@>` and `\&` set, and those set after a `\@<=` that fails, so groups leak and `\zs` or `\ze` move the match. | `regexp_bt.rs`: `BtRegStack::trail`, `RS_NOMATCH`, `RS_RESTORE`, `RS_BEHIND2` | `reports submatches only from the path that matched in both engines`, `resolves \z( \) captures in syntax regions in both engines` | Not reported (Vim's `todo.txt` lists the `\@>` case) |
| A backtracking-engine collection matches a whole character, including its composing characters. | Matches only the base character and leaves its composing characters, since Vim 9.1.0011. | `regexp_bt.rs`: `ANYOF`, `ANYBUT` in `regmatch()` | `matches a decomposed character as one character in both engines` | Not reported |
| A backtracking-engine match does not end before a composing character, as in the NFA engine. | Can end after the base of a character, so a repeated or optional letter leaves its composing characters: `e*` matches the "e" of "é" written as "e" and a combining accent. | `regexp_bt.rs`: `END` in `regmatch()` | `matches a decomposed character as one character in both engines` | Not reported |
| With `'virtualedit'`, an exclusive motion moved back to the end of a line ends on the last screen column of its last character, as `$` does. | Ends on the first screen column of that character, so with the cursor further inside a last tab, `y}` or `d}` yanks a negative length and Nvim exits with "Data too large to fit into virtual memory space" (Vim: E341). | `ops.rs`: `do_pending_operator()`, `charwise_block_prep()` | `ends a motion moved back to the end of a line like $` | Not reported |
| `:sort f` and `sort()` with "f" put NaN before every number, keeping NaNs in their order. | Compares NaN as smaller than everything, from either side, which is not a total order, so the numbers around a NaN are left unsorted: glibc sorts `5 nan 2 8 nan 1 9 3` to `2 5 nan 8 nan 1 3 9`. | `math.rs`: `float_sort_order()`, used by `ex_cmds.rs`: `sort_compare()` and `eval/typval.rs`: `item_compare()` | `of :sort f and sort() with "f" puts NaN before every number` | Not reported |
| A composing character without a base character in a backtracking-engine pattern matches a character that has it, and matching goes on. Several in a row must all be on that character, in any order. | When it matches, ends the whole match and skips the rest of the pattern, so `\%u0301x` matches "é" without an "x". Since Vim 7.0. | `regexp_bt.rs`: `regatom()`, `MULTIBYTECODE` in `regmatch()`, `composing_match_len()` | `matches a decomposed character as one character in both engines` | Not reported |
| A repeated letter in the backtracking engine matches what the letter alone matches. | The repeat compares bytes, so `\cs\+` does not match "ſſ" though `\cs` matches "ſ", and a repeated composing character without a base character never matches. | `regexp_bt.rs`: `EXACTLY`, `MULTIBYTECODE` in `regrepeat()`, `multibytecode_len()` | `matches case-folded letters in and after repeats in both engines`, `matches a decomposed character as one character in both engines` | Not reported |
| A repeated character class in the backtracking engine decides by the base character, as the class alone does. | Treats a character with composing characters as outside the class, so `\w` matches "é" written as "e" and a combining accent but `\w\+` does not, and `\W\+` does. | `regexp_bt.rs`: character classes in `regrepeat()` | `matches a decomposed character as one character in both engines` | Not reported |
| The backtracking engine's checks that skip match attempts compare letters as a match does. | The check for the letter after a repeat compares first bytes, and the check for text the pattern needs compares it for the pattern's byte length, so `\ca*s` does not match "aſ" and `\cx*Ω` does not match "xω"; with `\Z` the second check can loop forever. | `regexp_bt.rs`: `RS_STAR_LONG`, `RS_STAR_SHORT`, `bt_regexec_both()`; `regexp.rs`: `cstrncmp()` | `matches case-folded letters in and after repeats in both engines`, `matches a decomposed character as one character in both engines` | Not reported |
| A multi after a character with composing characters in a backtracking-engine pattern applies to the whole character. | Applies to the last composing character alone, so with "é" written as "e" and a combining accent, `é\+` matches nothing. The parser also reads the `]` of `\%[ab]` as part of the "b" when a composing character follows, so that pattern fails with E69. Since Vim 7.0. | `regexp_bt.rs`: `regatom()`, `multi_follows_char()` | `matches a decomposed character as one character in both engines` | Not reported |
| A backtracking-engine `\{n,m}` loop that repeats a sub-pattern keeps its pass count when matching backs up. | Leaves the count wrong: the check after the last pass counts a pass that never ran, and entering a nested loop again resets the count an earlier entry still uses. A loop can stop short of n: `\(a\|ab\|bx\)\{2}x` matches "abx", one pass. | `regexp_bt.rs`: `LoopState`, `BRACE_LIMITS` and `BRACE_COMPLEX` in `regmatch()` | `counts the passes of a repeated group after backing up in both engines` | Not reported |
| A backtracking-engine `\{n,m}` loop takes a pass that matches nothing when it needs the pass to reach n, as the NFA engine does. | Refuses a second pass in a row that matches nothing even then, so `\(a\|\)\{2}` does not match an empty string. | `regexp_bt.rs`: `brace_pass_needed()` | `repeats a group that matches nothing as often as \{n,m} needs in both engines` | Not reported |
| A backslash before a multibyte character in the substitute string of `:s` or `substitute()` gives that character, as it gives an ASCII character. | Takes the first byte of the character as a character of its own, so `\é` gives "Ã". Since Vim 7.0. | `regexp.rs`: `vim_regsub_both()` | `keeps a multibyte character after a backslash in a substitute string` | Not reported |
| Both engines end a collection at the same `]` when a `-` comes before a character class: `[[:lower:]-[:upper:]]` is lowercase letters, `-` and uppercase letters, and `[a-[:upper:]]` fails with E944. | The NFA engine ends the collection at the `]` of `[:upper:]`, so it matches nothing unless a `]` follows, and takes a class as the end of a range. | `regexp.rs`: `skip_anyof_slice()`; `regexp_nfa.rs`: `nfa_regatom_collection()` | `reads a "-" after a class in a collection in both engines` | Not reported |
| The NFA engine marks a collection that can match a line break, such as `\_[a-z]` or `[\n]`, as able to match one, as the backtracking engine does, so `:s///g` and `'hlsearch'` find its matches at the end of a line. | Treats the pattern as matching within one line, so `:%s/\_[a-z]//gn` skips a line break right after a letter it matched. | `regexp_nfa.rs`: `nfa_regatom_collection()` | `matches a line break with a collection at the end of a line in both engines` | vim/vim#3373, vim/vim#2551 |
| A backtracking-engine `\&` branch can match a line break when any part of it can, as in the NFA engine. | Only when every part can, so a search skips a line where the text the pattern needs is on the next line: `x*\&\_s*foo` finds "foo" on the next line instead of the match from the end of the line. `:s///g` also skips a line break such a branch matches at the end of a line. | `regexp_bt.rs`: `regbranch()` | `matches a line break with a \& branch in both engines` | Not reported |
| `printf()` reports an error once, also under `:silent!`. | Formats twice, first to measure the text. `:silent!` keeps the first pass from setting `did_emsg`, so the second pass reports the error again, and `execute('silent! call printf("%d")')` and `:redir` capture E766 twice. Since Vim 7.0. | `eval/funcs.rs`: `f_printf()` | `reports an error once under :silent!` | Not reported |
| `vim.diagnostic.jump()` skips whole cycles of a wrapping jump, and rejects a count that is NaN, fractional, or infinite while wrapping. | Steps once per count, so `count = math.huge` or `0/0` hangs, `1.5` can step back and forth forever, and `99999999]d` runs for over 30 seconds. | `runtime/lua/vim/diagnostic/_jump.lua`: `M.jump()` | `skips whole cycles when wrapping`, `rejects counts that never reach zero` | Not reported |
| On Windows, as on Linux, messages are untranslated when the locale is `C.UTF-8` or cannot be set, and a `C.UTF-8` entry in `$LANGUAGE` ends the list as `C` does. | On Windows, gettext treats only `C` and `POSIX` as untranslated and ignores whether the locale was set, so `LC_ALL=C.UTF-8 LANGUAGE=de`, or an invalid `$LC_ALL` with `LANGUAGE=de`, gives German messages while `v:lang` is "C". It also skips a `C.UTF-8` entry in `$LANGUAGE`, so `LANGUAGE=C.UTF-8:de` gives German. | `os/lang.rs`: `message_locale_candidates()`, `locale_candidates()` | `does not translate when the locale is C.UTF-8 or cannot be set`, `stops at a C entry in LANGUAGE` | Not reported |
| Messages follow a change to `$LANGUAGE` at once. | gettext keeps each translation it has found until `setlocale()` runs, so after `:let $LANGUAGE = 'fr'`, messages already shown in German stay German while the rest are French. On Windows, `:let $LANGUAGE = ''` also leaves the old value in the C runtime's environment, which gettext reads. | `os/lang.rs`: `ensure_catalogs_loaded()` | `follows changes to LANGUAGE` | Not reported |
| Messages follow a change to `$LC_ALL`, `$LC_MESSAGES` or `$LANG` at once, and on Windows, as on Linux, are untranslated when the messages locale does not exist. | On Linux, ignores changes until `:language` sets the locale. On Windows, follows them only for messages not yet shown, ignores clearing one, and translates for a messages locale that does not exist, so `LC_MESSAGES=xx_YY LANGUAGE=de` gives German. | `os/lang.rs`: `message_locale()`, `ensure_catalogs_loaded()` | `follows changes to the locale variables` | Not reported |
| On Windows, when `$LC_ALL`, `$LC_MESSAGES` and `$LANG` are unset, messages use the display languages, up to the first English one. | Uses the regional format, so with an English display language and a German regional format, messages are German. gettext uses the display languages only when `$GETTEXT_MUI` is set. | `os/lang.rs`: `message_locale()`; `os/libintl_setlocale.rs`: `display_language_list()` | `display_language_list_ends_at_english` | Not reported |
| On Windows, as on Linux, `:language {name}` also sets the messages locale that `v:lang` and `:language messages` report. | gettext's `setlocale(LC_ALL, name)` leaves its own messages category unchanged, so after `:language de_DE`, `v:lang` and `:language messages` still name the old locale while messages are German, and after `:language C` they still name it while messages are untranslated. | `os/lang.rs`: `ex_language()` | `updates v:lang after :language changes the locale` | Not reported |

### Event-boundary changes

Do not translate upstream raw pointers into long-lived Rust mutable references when callbacks can access the same object. The process, stream, channel, and loop interfaces deliberately use shared owners and interior mutability. Parser and reader state must be released before dispatch; queued work owns its payload and the storage it needs.

`CallbackHandle` registrations have distinct initialization, active, closing, and closed states. Never free native storage at the `uv_close` call: release its retained owner in the close callback. Failure and cancellation paths need the same treatment. The cross-thread inbox accepts only owned, thread-safe messages and serializes notification with shutdown.

Timer adapters use `TimerHandle`, the timer-sized alias of `SharedCallbackHandle`, not movable native structs with self-pointers. Queued ticks retain their watcher; deferred `TimerCloseEvent` cleanup runs even when its queue is cancelled. `WaitTimer` and the unique `UvRawTimer` owner request closure on drop. Native timer storage is initialized once, and timer registry cleanup follows native loop closure but precedes Vimscript/Lua destruction.

Do not merge scheduling policies when porting timer changes: the Vimscript/wait/terminal watcher refreshes loop time before starting, while the TUI's `UvRawTimer` uses the existing cached loop time. Preserve repeat counts, zero-timeout restart behavior, pause/stop semantics, and callback/close ordering independently of Rust ownership.

RPC listeners have a unique `SocketWatcher` close guard and shared `SocketHandle` callback storage. The registry stores the owners by value, and native callbacks/events retain shared storage rather than pointers into those owners. Native close unregisters and releases the retained allocation; a queued connection cannot accept after logical close. Accepted client streams remain independent of listener shutdown.

Preserve stale Unix-socket recovery's close-before-retry ordering, but allocate fresh native storage for the retry. Keep endpoint parsing, duplicate-address results, address-family ordering, live-socket protection, and server-name updates unchanged. Resolver lists use an owned `AddrInfo` guard that takes and clears the native result pointer; do not reintroduce borrowed static references or manual cleanup on only selected branches. Opaque native handle aliases such as `uv_stream_t = c_void` must remain raw pointers, never Rust references.

Signal watchers also use retained shared native storage, with unique close guards and immutable editor/TUI routing metadata. There is no Rust `signum` mirror: callbacks use the delivered number. Preserve restart after stop, errors for unsupported starts, and early stop before initialization. OS teardown still stops watchers, installs the existing ignore policy, then requests native close; release registry borrows before native operations.

Queued signal events already contain copied values and remain independent of watcher storage. Do not retain source handles unnecessarily or suppress already queued signals merely because a watcher closed. Keep global deadly-signal/autowrite policy in `os/signal.rs`; libuv callbacks execute on the loop thread and must not be confused with raw POSIX signal handlers.

On Windows, identify a TTY by its initialized native handle type, not a process stream's `fd` label, and stop reading before resetting its mode during close. A mode change can otherwise hand a new buffer to a console worker while Rust is dispatching an owned read batch. ConPTY output must still drain after logical close, so read resumption is gated by the native handle's active phase and requested read state.

Final cleanup cancels queued requests before dropping channel registry owners or the Lua/Vimscript runtimes. This includes shared oneshot payloads in resize queues: dropping only one queue entry can leave a request holding its channel alive. Keep channel owners alive, without registry borrows, until cancellation completes.

For these changes, supplement the normal suites with:

```bash
cargo test -p event-lifetimes-tests
cargo +nightly-2026-11-16 miri test -p event-lifetimes-tests
cargo xtask functionaltest --release test/functional/core/job_spec.lua test/functional/core/channels_spec.lua
cargo xtask functionaltest --release test/functional/vimscript/timer_spec.lua test/functional/vimscript/wait_spec.lua
cargo xtask functionaltest --release test/functional/core/server_spec.lua test/functional/api/server_requests_spec.lua test/functional/api/server_notifications_spec.lua
cargo xtask functionaltest --release test/functional/autocmd/signal_spec.lua test/functional/core/startup_spec.lua test/functional/terminal/tui_spec.lua
cargo xtask oldtest --release test_timers.vim
cargo xtask benchmark --release test/benchmark/event_spec.lua
cargo xtask benchmark --release test/benchmark/timer_spec.lua
cargo xtask benchmark --release test/benchmark/socket_spec.lua
cargo xtask benchmark --release test/benchmark/signal_spec.lua
```

Run affected functional cases and full CI-equivalent suites on Windows and Linux before publication. WSL tests need a native Linux checkout for POSIX permissions and Unix sockets. Compare the same tests and benchmarks against a preserved baseline binary using `--nvim-bin`; preserve the executable basename and record pre-existing failures and skips separately. Miri exercises production ownership primitives and the actual signal adapter with a controlled native driver, not the external C libraries; CI also runs with `MIRIFLAGS=-Zmiri-tree-borrows`.

### API value representation changes

Upstream's `Object.type` and union-member accesses map to a single Rust `Object` variant, not separate mutable fields. Construct and match the semantic variant; use the derived `obj_type()` only when metadata, diagnostics, or dynamic schemas need `ObjectType`. `Nil` and `Unset` are different states. Buffer/window/tabpage values have distinct variants despite sharing integer storage upstream, and their payloads remain `i64` until existing API validation/narrowing.

Keep the Msgpack extension IDs, metadata type codes, binary-string handling, and empty array/dictionary distinctions unchanged. Preserve API-specific coercions and error messages rather than replacing them with globally defaulting getters or new panics. In particular, optional option-text snapshots, TUI scalar decoding, and namespace window lists have existing compatibility policies.

Lua reference ownership is separate from the enum representation: `Clone` copies IDs, `copy_object` duplicates owned references, and consuming conversions reset transferred references to `LUA_NOREF`. Preserve the explicit release helpers and borrowed-versus-consuming conversion paths. Do not make every cloned `Object` release its Lua references on drop.

Use the focused checks below, then affected/full compatibility suites on Windows and native Linux:

```bash
cargo test --release --lib msgpack_rpc::packer::tests
cargo xtask functionaltest --release test/functional/api/object_spec.lua test/functional/lua/option_and_var_spec.lua test/functional/autocmd/optionset_spec.lua
cargo xtask benchmark --release test/benchmark/object_spec.lua
```

The Object workload covers Lua API copying, Vimscript conversion, and nested RPC payloads. Compare identical scripts against preserved parent/current binaries; do not infer a runtime improvement from enum size alone.

### Directory scan ownership

`Directory::open` initializes a unique owner with an address-stable, libuv-sized request allocation. Dropping the owner cleans the request on success, early exit, and failed initialization. Iteration lends a `CStr` from `&mut self`; advancing or destroying the owner is forbidden while that borrow remains in use. Copy entries that need a longer lifetime rather than extending a native pointer's lifetime.

Do not restore the former manual open/close interface or an externally writable request buffer. Preserve filename bytes, libuv ordering, synthetic dot entries in wildcard expansion, reentrant filtering, and failed-open diagnostics. This is not a change to `std::fs` enumeration.

Run `cargo test -p event-lifetimes-tests --test directories` under both Miri models, `cargo test --lib os::fs::tests::directory_scan`, and the release `test/functional/vimscript/readdir_spec.lua` cases. The lifetime package imports the production adapter but substitutes a native driver; real Windows/Linux filesystem behavior and affected path-expansion cases still require native coverage.

Compare `test/benchmark/directory_spec.lua` against a preserved baseline with `cargo xtask benchmark --nvim-bin <baseline>` and the changed release binary. The workload includes sorting and value conversion as well as native scanning.

### Vimscript value representation

Upstream's `typval_T.v_type` and union-member accesses map to one `TvValue` variant plus independent `TypVal` lock metadata. `var_type()` derives the existing `VarType` codes. Keep `Unknown` distinct from script-visible `Null`, use a Rust `bool` for Boolean values, and preserve separate string/function variants and nullable container handles. The enum also encodes inline/owned text storage; derived kinds and text projections handle both modes. `InlineText` keeps its bytes/length private, and null strings remain distinct from empty strings.

Coercions remain at their existing evaluator/API boundaries. Do not turn accepted Boolean/numeric/string conversions into panics or change errors as a side effect of representation work. Upstream generic union-pointer comparisons require matching Rust handle variants: a dictionary is not a list, and a plain function reference has no partial handle. Preserve function/partial equality and identity rules at that boundary. Domain values must be initialized with their actual kind. Temporary `v:` values save and restore complete values and locks; they must not lose the `Unknown` sentinel or retain an unrelated payload.

Keep `tv_copy`, `tv_clear`, function-reference copying/consumption, and cyclic-container collection explicit. Derived Rust cloning does not perform every logical reference-count operation, and dropping every shallow clone must not release a function reference. Preserve null container kinds after clearing and consuming function-name behavior.

Start with `cargo test --lib eval::` and the release `typval_spec.lua`, `null_spec.lua`, `eval_spec.lua`, `luaeval_spec.lua`, and API Object suites, then run affected/full compatibility coverage on Windows and native Linux. `test/benchmark/typval_spec.lua` measures scalar evaluation and mixed nested deep copies; compare it and `test/benchmark/object_spec.lua` with preserved baseline/current release binaries before making performance claims.

Versioning and Releases
-----------------------

Version metadata lives in a single place at the top of `Cargo.toml`:

```toml
[package]
name = "nero"
version = "0.13.0-dev"
edition = "2024"

[package.metadata.nvim]
api_level = 15
```

`build.rs` automatically derives `NVIM_VERSION_{MAJOR,MINOR,PATCH,PRERELEASE}`, `NVIM_API_PRERELEASE`, and `NVIM_API_LEVEL_COMPAT` from `Cargo.toml`:

1. **Cutting a release (`vX.Y.Z`)**:
   - In `Cargo.toml`, change `version = "X.Y.Z-dev"` to `version = "X.Y.Z"`.
   - If releasing a new minor/major version (`Z == 0`), generate the frozen API metadata fixture:
     ```bash
     cargo xtask build --release
     ./target/nvim-build/bin/nero --api-info > test/functional/fixtures/api_level_<N>.mpack
     cargo xtask doc
     ```
   - Commit, tag `vX.Y.Z`, and push the tag (`release.yml` builds and publishes all platform archives, AppImages, and Windows MSI installers).
2. **Starting the next development cycle**:
   - Bump `version` in `Cargo.toml` to the next `-dev` version (and increment `api_level` if starting a new minor/major cycle).

Deprecating and removing features
---------------------------------

When a non-experimental feature is slated to be removed:

1. **Soft deprecate** in the next release (`@deprecated` annotation, note in `runtime/doc/deprecated.txt`, and `vim.deprecate()`).
2. **Hard deprecate** in the following release (issue a deprecation warning on use).
3. **Remove** in a subsequent release.

Dependencies
------------

### Bundled C dependencies (`deps.txt`)

Bundled third-party C libraries are defined in `deps.txt` and compiled by `src/deps_build.rs` into `.deps/usr`:

* [LuaJIT](https://github.com/LuaJIT/LuaJIT)
* [Lua 5.1](https://www.lua.org/download.html) (used when building with `--prefer-lua`)
* [libuv](https://github.com/libuv/libuv)
* [Luv](https://github.com/luvit/luv)
    * When bumping, also sync `runtime/lua/uv/_meta.lua` and `runtime/doc/luvref.txt`.
* [lua-compat-5.3](https://github.com/lunarmodules/lua-compat-5.3)
* [tree-sitter](https://github.com/tree-sitter/tree-sitter) and bundled parsers (`c`, `diff`, `lua`, `vim`, `vimdoc`, `query`, `markdown`, `markdown_inline`)
* [win32yank](https://github.com/equalsraf/win32yank) (Windows clipboard helper)

### In-tree Rust subsystems (ported from formerly vendored C libraries)

* `src/mpack/`: Rust port of `libmpack` and `libmpack-lua`
* `src/xdiff/`: Rust port of `git` `xdiff`
* `src/cjson/`: Rust port of `lua-cjson`
* `src/lpeg/`: Rust port of `LPeg`
* `src/nvim/tui/terminfo.rs`: Rust port of `unibilium` terminfo parser
* `src/nvim/vterm/`: Rust port of `libvterm`
* `src/nvim/tui/termkey/`: Rust port of `libtermkey`
* `src/bit.rs`: Rust port of `LuaBitOp` (enabled with `--features vendor-bit` / `--prefer-lua`)

### Generated Lua & Metadata files

* `runtime/lua/vim/lsp/_meta/protocol.lua`: LSP specification (`src/gen/gen_lsp.lua`)
* `runtime/doc/*.txt` & `runtime/lua/vim/_meta/*.gen.lua`: Regenerated via `cargo xtask doc`

Automation (CI)
---------------

* CI jobs are defined in `.github/workflows/`:
    * `test.yml`: Runs `cargo fmt --check`, `cargo xtask lintrust`, `cargo xtask unittest`, `cargo xtask lintlua`, `cargo xtask linterrcodes`, `cargo xtask lintcommit`, `cargo xtask doc`, `cargo xtask lintdoc`, and full functional/legacy/install test suites across Linux, macOS, and Windows.
    * `test.yml` also checks the FFI-free event lifetime package under a pinned Miri toolchain; the CI gate requires that job when Rust changes.
    * `release.yml`: Builds and publishes Linux `.tar.gz`/`.appimage`, macOS `.tar.gz`, and Windows `.zip`/`.msi` release assets via `cargo xtask dist`.
    * `zizmor.yml`: Static analysis of GitHub Actions workflows.
