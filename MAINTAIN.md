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

* **Last synced upstream commit**: `8a7d6a827f` (`master`)

### 1. Inspecting new upstream commits

Ensure the `upstream` remote points to `https://github.com/neovim/neovim.git`:

```bash
git remote add upstream https://github.com/neovim/neovim.git 2>/dev/null || true
git fetch upstream master
git log --oneline 8a7d6a827f..upstream/master
```

### 2. Mapping upstream files to this repository

Module responsibilities generally follow upstream. Internal ownership and layouts intentionally differ; port behavior, not C pointer lifetimes or struct layouts:

| Upstream path (`neovim/neovim`) | Path in this repository | How to port |
|---|---|---|
| `src/nvim/<path>.c`, `src/nvim/<path>.h`, `src/nvim/<path>_defs.h` | `src/nvim/<path>.rs` | Locate the matching function/struct by name in `src/nvim/<path>.rs` and port the logic to idiomatic Rust. |
| `src/nvim/memline.c`, `src/nvim/memline_defs.h` | `src/nvim/memline.rs` | In-memory buffer lines live in `Memline::ml_chunks` (`Chunks`: `Send + Sync` `LineChunk`s with `totalsize` and cached `swap_blocks`, found through a Fenwick tree of chunk line and byte counts instead of stored line numbers). Lines read from a file are packed into immutable NUL-terminated pages (an end offset and mark bit per line, at most 400 lines and 64 KiB) inserted before the reader's unchanged final line; line snapshots retain the page and a byte range, and sequential reads reuse one page handle (`HeldLine`). Edits to a packed chunk index original and changed rows separately. Other appends and sequential inserts before the final line pack at 400 `LineEntry`s; other insertions split at 800. Keep the native 4KB pointer/data-page format. `ml_sync_swap_blocks` keeps immutable line snapshots until batched writes succeed; fitting replacements refresh the same page at its block ID and structural changes rebuild the layout. |
| `src/nvim/memfile.c` (swap writes) | `src/nvim/memfile.rs` | Coalesce adjacent dirty blocks in traversal order into a reusable 1 MiB batch; oversized blocks stand alone. A short write retries the complete batch at its original offset. Clear dirty flags and discard deferred snapshots only after full success. Retain block IDs when releasing payloads. `mf_sync` takes a buffer handle, releases cache borrows before input polling/error output, and checks cache identity/revision before resuming. Benchmarks and limits are recorded in `test/benchmark/swap.md`. |
| `src/nvim/fileio.c` (file reads) | `src/nvim/fileio.rs`, `src/nvim/memline.rs` | Complete lines from each read are committed through `ml_append_file_lines` for packed file loads, or `ml_append_buf_shared` when the undo hash needs the shared input block or the read inserts into an existing buffer. `Chunks::insert_many_after` packs tail batches while preserving the original final entry, marks, byte counts and swap invalidation; buffer metadata is updated once per batch, before any event polling or callbacks. Rust UTF-8 validation skips valid prefixes; retain Vim's decoder for rejected or incomplete sequences, encoding retries and bad-byte options. Keep read sizes and interrupt polling boundaries unchanged. Measure with `test/benchmark/fileio_spec.lua` and `test/benchmark/memline_spec.lua`, including the first edits after loading. |
| `src/nvim/fileio.c`, `src/nvim/undo.c` (automatic undo hash) | `src/nvim/fileio.rs`, `src/nvim/undo.rs` | `ReadUndoHash` streams the normalized input hash when an undo file exists; otherwise it retains shared read blocks and ranges, including line NULs but excluding discarded DOS line-ending bytes. Reset on encoding/format retries. `u_read_undo_with_hash` keeps the original final file lookup, ownership checks and diagnostics, and requests the hash only after reading a valid undo header. A file created during input polling therefore still loads, using the original input snapshot rather than potentially changed buffer text. Measure absent and existing undo files separately. |
| `src/nvim/sha256.c`, `src/nvim/sha256.h` | `src/nvim/sha256.rs` | Preserve the context, streaming counters, padding and digest bytes; compress complete blocks through RustCrypto `sha2::block_api::compress256` with runtime CPU detection and a portable software fallback. Nero's adapter remains safe Rust. Verify independent multi-block vectors and old/new undo-file interoperability, including a forced software backend. |
| `src/nvim/regexp.c`, `src/nvim/regexp_nfa.c`, `src/nvim/regexp_bt.c` | `src/nvim/regexp.rs`, `src/nvim/regexp_nfa.rs`, `src/nvim/regexp_bt.rs` | Compiled `NfaRegprog` and `BtRegprog` are immutable (`Send + Sync`); each match runs on its own `Regexec` context (upstream's global `rex`), which borrows the matched string or holds handles to the buffer lines it reads, and per-run NFA execution lists (`lastlist_buf`, `rec_listbuf`) are reused from thread-local `RegexpNfaState`, so pure single-line searches (`ml_try_mark_global_lines`, `ml_try_vimgrep_lines`) can run across worker threads via `std::thread::scope`. `vim_regsub()` and `vim_regsub_multi()` build a substitute in one pass from the finished match, appending it to the caller's buffer; upstream's measuring call and `REGSUB_COPY` call are one call. The cases of `nfa_regmatch()` for the character class states `NFA_IDENT` to `NFA_NUPPER_IC` and for collections are in `class_matches()` and `collection_matches()`; `class_matches()` and `check_char_class()` are kept out of line. Its test of a pattern character is `char_matches()`. Nero-only: `regexp_dfa.rs` runs NFA programs that only read characters and test `^`, `$`, `\<` and `\>` as a lazy DFA over ASCII text, finding the match the NFA engine finds, with the same character tests; a program uses it once it did some work, and debug builds use it at once and check each of its matches against the NFA engine. A vim-patch that changes how `nfa_regmatch()` or `addstate()` run those states must change `regexp_dfa.rs` the same way. |
| `src/nvim/globals.h` | `src/nvim/globals.rs` (domain subsystems) or module `thread_local!` | Single-module globals live in their owning module's `thread_local!` state; cross-module globals live in one of the 9 decentralized domain subsystems (see table below). |
| `src/nvim/event/**`, process/channel code | `src/nvim/event/`, `src/nvim/channel.rs`, `src/nvim/msgpack_rpc/channel.rs` | Use shared `Proc`/`Stream` handles, `Rc<Channel>` lookup, and shared main-thread loop access. Preserve logical reference counts and event timing separately from Rust allocation lifetimes. Native callback registrations retain storage until their close callbacks finish. |
| `src/nvim/os/fs.c` (directory scanning) | `src/nvim/os/scandir.rs` | Open an owned `Directory` and borrow names through `next_entry()`. Keep libuv enumeration semantics; native request storage and cleanup are private to the owner. |
| `src/nvim/eval/typval.c`, `src/nvim/eval/typval_defs.h` | `src/nvim/eval/typval.rs`, `src/nvim/eval/value.rs` | Represent kind and payload with one `TvValue` variant. Keep lock metadata, coercion/error policy, logical reference counts, and garbage collection separate from Rust storage. |
| Expression parsing in `src/nvim/eval.c` and `src/nvim/eval/userfunc.c` (`char **arg`) | `src/nvim/eval.rs`, `src/nvim/eval/userfunc.rs` | The text is `&mut &[u8]` and ends at the end of the slice or at a NUL. Where upstream tests the next character, test the NUL the same way; do not cut the text at its NUL with `bytes_until_nul()` in code that runs for each value, which scans the rest of the text every time. Find a position within the text with `memory::offset_in()` rather than by subtracting slice lengths, which assumes both slices end in the same place. |
| `do_cmdline()` and `do_one_cmd()` in `src/nvim/ex_docmd.c`, `get_func_line()` in `src/nvim/eval/userfunc.c`, `ex_let()`, `ex_if()`, `ex_else()`, `ex_endif()`, `ex_while()`, `ex_endwhile()`, `ex_continue()`, `ex_break()`, `ex_return()`, and `eval1()` to `eval7()` | `src/nvim/ex_docmd.rs`, `src/nvim/ex_docmd/parsed_lines.rs`, `src/nvim/eval/expr_tree.rs` | Nero-only: the lines of a `:while` or `:for` loop as it repeats, and the lines of a function, run from statements parsed once (`parsed_lines.rs`) instead of going through `do_one_cmd()` and `eval0()` each time. A statement is one of `:let`, `:if`, `:elseif`, `:else`, `:endif`, `:while`, `:for`, `:endwhile`, `:endfor`, `:continue`, `:break` and `:return`, with an expression made of literals, variables and operators (`expr_tree.rs`), or a blank line or comment, in which `do_one_cmd()` finds no command. A run takes the steps those functions take for the line when nothing unusual is going on, and leaves any other line, and a line that ends with an error, to them. A vim-patch that changes those steps, one of those commands, or how `eval1()` to `eval7()` read or evaluate that syntax must change `parsed_lines.rs` or `expr_tree.rs` the same way. A command whose flags change is left to `do_one_cmd()` and fails `test_compiles_each_statement`. Setting `NERO_NO_PARSED_LINES` turns runs off; `test/functional/vimscript/parsed_lines_spec.lua` runs its cases both ways and compares them. |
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
| In Normal mode, a terminal window resize preserves the previous numeric buffer line, clamping to the new last line and placing it at the window bottom only when the old line is out of range. This numeric position survives the entire associated replay, including ED 3 outside mode 2026 and completed empty intermediate frames. Plain unheld output after pure reflow keeps ordinary tail following; user movement, a buffer switch, or entering Terminal mode relinquishes the window's resize state. Synchronized history redraws without a window resize follow uniquely identifiable logical text and its character position. Uniquely matched neighboring logical lines can also identify a single-line replacement or deletion, preserving the logical byte column; otherwise missing or ambiguous content keeps the saved buffer line number (clamped to the new last line). Unclamped resize positions use ordinary window visibility rules; Terminal-mode cursor following is unchanged. Hidden buffer positions are included; tail following and ordinary ED 3 are unchanged. | pi regular mode sends mode 2026 begin, ED 2, cursor home, ED 3, then replays history. Reading row 100 of 201 jumps to row 1 even if its text remains at row 100. ED 3 support `e254688016` combines with scrollback mark adjustment `520568f40f` to discard the position. A queued sync flush can also expose an incomplete subsequent frame. | `terminal.rs`: `refresh_terminal()`, `on_sync_flush()`; `terminal/view.rs`; `window.rs`: `win_set_inner_size()` | `terminal/synchronized_scrollback_spec.lua`, `terminal/reading_anchor_spec.lua`, `terminal/reading_range_spec.lua`, `terminal/reading_resize_spec.lua` | Not reported; related mechanisms: neovim/neovim#21412, #36294, #38284; pi-mono#2155 |
| `:terminal` answers `XTVERSION` (`CSI > q`) with `Neovim <version>` via `GHOSTTY_TERMINAL_OPT_XTVERSION` rather than `libghostty-vt`'s default `libghostty`. | Leaving `GHOSTTY_TERMINAL_OPT_XTVERSION` unset reports `libghostty`, so TUI programs such as Yazi match `"ghostty"` by brand name and force Kitty Graphics Protocol (`Kgp`) even though Kitty graphics are disabled (`kgp: false`), leaving image previews blank instead of falling back to text/Chafa. | `os/ghostty_vt.rs`: `xtversion_callback()` | `terminal/ghostty_spec.lua`: `reports editor XTVERSION instead of libghostty default` | Not reported |
| In Insert and Replace mode, `<C-r><C-o>.` and `<C-r><C-p>.` insert the last inserted text as typed, as `<C-r>.` does. | Runs `i`, the text and `<Esc>` as a nested Normal-mode command, so the session goes on in Normal state: Insert-mode mappings stop matching, Replace mode inserts, the text typed next can land one column left, and the nested `<Esc>` replaces the redo record and the `.` register. When nothing has been inserted yet, E29 is followed by a move one column right. At multicursors, the nested session is replayed as an insert of its own. | `insert.rs`: `ins_reg()` | `inserts the . register as typed after CTRL-O and CTRL-P`, `replays keep the last inserted text` | Not reported |
| When nothing has been inserted yet, a put of the `.` register reports E29 once and changes nothing else. In Visual mode it ends Visual mode, with ModeChanged, in terminal buffers too; linewise Visual mode first deletes the selected lines, as `V"zp` does with an empty register `z`. `:lockmarks` keeps the `'[` and `']` marks. TextPutPre and TextPutPost still fire, with an empty `regcontents`. | Reports E29 and then runs part of the keys that would insert the text. `:silent! put .`, `:silent! iput .` and a caught E29 add a line `g'[` and leave an Insert session running inside the command; after `<Cmd>put .` in Insert mode, the session goes on in Normal state; `:put .`, `".gp` and `".gP` move the cursor; `".p` adds an empty undo step, with W10 and FileChangedRO in a read-only buffer or a second E21 in a nomodifiable one. Visual mode stays active, `:lockmarks` lets `'[` and `']` move to the cursor, and `V2".p` reports E29 twice, with the keys that join the copies, `"\n \<C-U>"`, as `regcontents`. | `register.rs`: `do_put()`; `insert.rs`: `stuff_insert_text()` | `put of the . register when nothing has been inserted` | Not reported |
| A put refused by `'modifiable'`, the sandbox, the text lock or a special register with no value ends Visual mode, with ModeChanged, as other puts do, and `:lockmarks` keeps `'[` and `']`. It still fires no TextPut events. | Returns before the cleanup that ends every other put. Visual mode stays active, and when a special register has no value, it stays on the character after the deleted selection, so the next command acts on that character. Under `:lockmarks`, `'[` and `']` move to the cursor. | `register.rs`: `do_put()` | `put refused before TextPutPre` | Not reported |
| In a terminal buffer, a put of any register but `.` is refused in the sandbox with E48, as `:put` and `chansend()` are, and fires no TextPut events. | Sends the register to the job without an error. Other buffers refuse the put in the undo save, which a terminal buffer skips, so a sandboxed command, including one that sets the register first, can make the job, usually a shell, run the text it chooses. | `register.rs`: `do_put()` | `refuses to send data to the terminal` | Not reported |
| Outside terminal buffers, a put of the `.` register from Insert, Replace, Command-line, Visual, Select or Operator-pending mode, or after `i_CTRL-O`, ends as a put of another register with the same text does, and `:put .` starts the insert with `i` in every mode. After the keys that insert the text, the caller's mode, pending operator, `i_CTRL-O` return to Insert mode and message scrolling are restored, as `:normal` restores them, and ModeChanged reports the restored mode. | Runs the keys inside the command and restores none of that state. Insert, Replace and Command-line mode go on in Normal state: later keys bypass their mappings, `mode()` and `nvim_get_mode()` report `n`, Replace mode inserts and the mode message is lost. A pending operator stays pending, and `mode(1)` reports `no` after `dv`. In charwise or blockwise Visual or Select mode, `:put .` runs `c` with the text as its motion, which can delete text and drop the rest of the mapping. After `i_CTRL-O`, Insert mode resumes inside `:put`, before the rest of the command line, and `vl".p` ends in Normal mode. Messages before and after the put overwrite each other and are cleared, without a hit-enter prompt. | `register.rs`: `do_put()`; `normal.rs`: `exec_stuffed_nested()` | `:put of the . register outside Normal mode` | Not reported |
| Mode changes made while autocommands are blocked are reported by the next ModeChanged after the block, from the last reported mode, and changes undone inside the block are not reported. Multicursor Insert-mode edits report entering Insert mode once, `zq` reports leaving Operator-pending mode, and leaving the command line is reported after a command preview that runs `:normal`. | Records the mode while autocommands are blocked as if ModeChanged had reported it, so the change is lost and listeners that pair entering a mode with leaving it get out of step. With secondary cursors, `ia<Esc>` reports `n:i n:i i:n`, because the replay at the cursors records Normal mode without reporting it; `zq` reports `n:no` and never `no:n`; and when the 'inccommand' preview of a user command runs `:normal`, leaving the command line reports nothing. | `state.rs`: `may_trigger_modechanged()` | `ModeChanged after autocommands were blocked` | Not reported |
| After `:emenu` runs keys from a script or Lua, and after keys replayed at multicursors, the mouse is enabled or disabled for the restored mode, as after `:normal`. | Restores the mode but not the mouse, which stays as the keys left it. After a script runs `:emenu` in Insert mode, and from the start of a multicursor Insert-mode session, `'mouse'` set to `i` leaves the mouse disabled and `n` leaves it enabled until the mode changes again. | `ex_docmd.rs`: `restore_current_state()`, `ex_normal()` | `from a script updates the mouse for the restored mode, like :normal`, `follows 'mouse' through an Insert-mode session` | Not reported |
| ModeChanged reports `old_mode` as the `new_mode` of the last event that ran, as `:help ModeChanged` says. A `++nested` listener's event reports from the mode of the event that called it. A mode change made where the event does not run, under `:noautocmd`, with ModeChanged in 'eventignore', in an autocommand without `++nested` or at the nesting limit, is reported by the next event that runs, and a change undone before then is not reported. | Records each new mode after the event's autocommands return, whether or not they ran. A `++nested` listener that changes the mode reports the change from the mode before the event that called it, which then records its own mode over the listener's: an `i:*` listener that runs `:normal! zz` reports `i:n` again until E218. A change made where the event does not run is lost: Visual mode started under `:noautocmd` reports `v:n` without `n:v`, and after ui2 positions its message window or pager with `noautocmd norm!` in Insert mode, the next key reports `n:i`. | `state.rs`: `may_trigger_modechanged()`; `autocmd.rs`: `apply_autocmds_on_dispatch()` | `in the events of nested listeners`, `after a mode change where the event did not run`, `without a mode change undone where the event did not run`, `msg window and pager positioned in Insert mode do not report ModeChanged later` | Not reported |
| When `:normal`, or `:emenu` running keys from a script or Lua, returns to Insert, Replace, Command-line or Operator-pending mode, or to Insert mode after `i_CTRL-O`, ModeChanged reports the return before the caller continues, so its last `new_mode` is the mode `mode(1)` returns. | Reports the modes the keys pass through but not the return. Insert and Replace mode report it at the next key, and after `i_CTRL-O` when the `CTRL-O` command ends, so listeners show Normal mode until then. Command-line and Operator-pending mode never report it: a Command-line mapping that runs `:normal! axy<Esc>` reports `c:i i:n` and nothing when the command line resumes or ends, and after `d` an Operator-pending mapping that runs `:normal! w` reports `no:n` and nothing when the operator ends. | `ex_docmd.rs`: `ex_normal()`; `menu.rs`: `execute_menu()` | `when the command returns`, `before the next key when a callback runs it in Insert mode` | neovim/neovim#39567 (Insert mode; closed as not planned) |
| `vim.on_key()` passes in `{typed}` only the typed keys that produced `{key}`, as `:help vim.on_key()` says. The command after a typed `<Cmd>`, the rest of a typed paste and the id after a typed Lua mapping key, which are read without being returned as keys, are not passed. | Passes them in `{typed}` with the next key, which can be a key of a `:normal` command that the payload runs: after a typed `<Cmd>let g:x = 1<CR>j`, `{typed}` for `j` is `let g:x = 1<CR>j`. ui2 then hides a pager opened by a typed `<Cmd>` command while it positions the pager, before it is drawn, and LSP on-type formatting misses a trigger character typed right after a `<Cmd>` command. Since Neovim 0.10. | `input.rs`: `gotchars()`, `getcmdkeycmd()`, `map_execute_lua()`, `paste_repeat()` | `does not pass a typed <Cmd> command, paste or Lua mapping id as typed`, `pager opened by a typed <Cmd> command stays until the next typed key`, `formats a trigger character typed after a <Cmd> command` | Not reported |
| Replays at multicursors leave the last inserted text as the primary cursor left it, so Insert-mode `<C-a>`, `<C-@>` and `<C-r>.`, the `.` register and the CmdAtom `text` field read the primary's whole session, as without cursors. | Each replay stores its own keys as the last inserted text. An Insert-mode session first replays its entry keys at each cursor, so `<C-a>`, `<C-@>` and `<C-r>.` insert nothing; once `<BS>` or `<C-w>` replays the keys typed so far, they insert those keys, and after the session the `.` register and `text` hold only the keys typed after the last such key. | `mcursor.rs`: `McSandbox`, `mc_sandbox_enter()`, `mc_sandbox_leave()`; `insert.rs`: `save_last_insert()`, `restore_last_insert()` | `replays keep the last inserted text`, `session captures its whole text with cursors` | Not reported |
| A multicursor Insert-mode session cascades only while the buffer it started in is current, and ends in that buffer wherever Insert mode ends. Keys typed in another buffer do not reach its cursors, and other buffers' cursors are left alone. | Replays keys typed in another buffer at the session's cursors once their buffer is current again, mirrors typing at another buffer's cursors after a mouse click, and ends the session in the buffer current after `InsertLeave`. That buffer's cursors move, and the session's buffer keeps its session marks, an empty undo step and cursors that missed the `<Esc>` step-back; a later session ending there deletes the text the earlier one inserted at its cursors. | `mcursor.rs`: `McInsPlace`, `mc_ins_cascade()`, `mc_ins_commit()`; `input_cmdatom.rs`: `atom_ins_end()`; `memline.rs`: `dec_buf()` | `insert session cascades only in the buffer it started in` | Not reported |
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
| Closing an embedded editor's input channel, or delivering SIGTERM, exits during `system()` and `jobwait()` after native child handles close. | Hangs waiting for references held by suspended synchronous wait frames, or for close events stranded in `jobwait()`'s private queue. | `event/proc.rs`: `proc_wait()`, `proc_teardown()`; `channel.rs`: `channel_teardown()` | `core/exit_spec.lua`: `exit while waiting for a child` | Not reported; tracked in [#326](https://github.com/freddiehaddad/nero/issues/326) |
| The NFA engine always tries a `\@>` atom. | Skips it when an equal state is already queued, so it misses matches. | `regexp_nfa.rs`: `NFA_START_PATTERN` | `finds matches after \@> in both engines` | Not reported |
| The NFA engine continues after a `\@>` atom whose match spans lines. | Continues at the atom's end column on the wrong line, so a buffer search misses the match. | `regexp_nfa.rs`: `NFA_START_PATTERN`, `NFA_SKIP`, `skip_len()` | `finds matches after a \@> that spans lines in both engines` | vim/vim#3651 |
| NFA alternatives keep their priority order. | A state queued by a later alternative blocks the same state from an earlier one. | `regexp_nfa.rs`: `addstate_here()` | `prefers the first matching alternative in both engines` | Not reported |
| NFA submatches come only from the path that matched. | Look-arounds and `\@>` share one submatch buffer, so groups leak or are lost. | `regexp_nfa.rs`: callers of `recursive_regmatch()` | `reports submatches only from the path that matched in both engines` | Not reported |
| The NFA engine honors `\zs` and `\ze` inside look-arounds and `\@>`. | Ignores them. | `regexp_nfa.rs`: `nfa_postprocess()`, `recursive_regmatch()` | `applies \zs and \ze inside look-arounds and \@> in both engines` | Not reported |
| `:s` and `substitute()` accept a match that `\zs` or `\ze` in a look-behind puts before the search position. | Copies with a negative length (heap corruption) or loops forever. | `ex_cmds.rs`: `do_sub()`; `eval.rs`: `do_string_sub()` | `substitutes matches that \zs or \ze puts before the search column` | Not reported |
| `'hlsearch'` and `matchadd()` highlighting moves past such matches. | Each redraw spins until `'redrawtime'`. | `match.rs`: `next_search_hl()` | `highlights matches that \zs or \ze in a look-behind puts before the search` | Not reported |
| Match highlighting reads lines from the window being drawn. | With `'cpoptions'` lacking `c`, a `matchaddpos()` call from a decoration provider during a redraw makes the redraw read the line through a NULL buffer and crash. | `match.rs`: `next_search_hl()` | `works from a decoration provider without "c" in cpoptions` | Not reported |
| Joined characters in ordinary NFA literals and collection members retain the order of their non-mark codepoints. Combining marks can be reordered on the same component. | The NFA treats all trailing codepoints as an unordered set, so substituting one joined family emoji can overwrite another. | `regexp.rs`: `cluster_tail_matches()`; `regexp_nfa.rs`: `match_composing()` | `replaces only the requested joined characters` | Not reported |
| Literal searches do not start or end inside a family emoji or a regional-indicator pair. | A byte hit can start a substitution inside the character; literal runs can also end before a joiner or the second indicator, leaving part of the old text on disk. | `regexp.rs`: `find_regstart()`; `regexp_bt.rs`: `EXACTLY`, `END`; `regexp_nfa.rs`: `find_match_text_in_bytes()` | `does not start a literal search inside a joined character`, `does not end a literal search in the middle of a family or flag` | Not reported |
| A look-behind limit (`\@123<=`, `\@123<!`) counts characters. Design change, documented in `:help /\@<=` and `news.txt`. | Counts bytes, and the engines disagree about a character that crosses the limit. | `regexp_bt.rs`: `behind_step_back()`; `regexp_nfa.rs`: `recursive_regmatch()` | `limits a look-behind to its character count in both engines` | Not reported |
| Finish file encoding conversion at EOF and after each write pass. | Can lose the final CP1255 character on read, or leave a UTF-7 file incomplete or in the wrong shift state on write. | `fileio.rs`, `bufwrite.rs`: `FileIconv::finish()` | `keeps the final decoded character of a CP1255 file`, `finishes UTF-7 on each write pass, not between chunks` | Not reported |
| Write a literal tilde in Windows HZ as `~~` (RFC 1843). | A normal write using bundled libiconv emits a single tilde: `USD ~200` then reopens as `USD ?200`, read-only. | `os/hz.rs`: `Hz::encode` | `preserves literal tildes on writing and reopening HZ on Windows` | Not reported |
| Leave non-hexadecimal escapes literal in Windows C99 and JAVA conversions. | Bundled libiconv decodes `\u00dG` as `Ð`, changing malformed text to a different character. | `os/escaped.rs`: `Escaped::decode` | `edits escaped C99 and Java text without decoding non-hex digits on Windows` | Not reported |
| Emit pending codec output at the end of `iconv()` and `vim.iconv()`. | May return an empty string for CP1255 alef, or the incomplete UTF-7 prefix `+AK` for pound sterling. | `mbyte.rs`: `Vimconv::convert_complete()` | `finishes decoding the last character of a complete string`, `finishes encoding a complete UTF-7 string` | Not reported |
| Count rejected NUL bytes as input and preserve the output reserve after replacement. | A complete-string conversion can fail to advance or miscalculate the remaining output capacity after replacing rejected input (#454). | `mbyte.rs`: `replace_iconv_input()` | `replacement_consumes_one_character_and_preserves_output_reserve` | Not reported |
| Apply `++bad` to incomplete input at EOF. | Drops an explicitly requested replacement byte after CP932 or UTF-16LE text, and `++bad=drop` can add a zero byte instead. | `fileio.rs`: `finish_read_conversion()` | `applies ++bad to the incomplete tail of a converted file` | Not reported |
| `submatch()` in a `\=` expression reads the buffer being substituted. | Reads the buffer of the last pattern compiled or matched, such as after a search in another window. | `regexp.rs`: `Regsubmatch` | `reads submatch() from the substituted buffer after a search elsewhere` | Not reported |
| The backtracking engine undoes the groups, `\zs`, `\ze` and `\z(\)` captures set since a look-around or `\@>` started when it fails or matching backs out past it. | Keeps those that `\@=`, `\@!`, `\@>` and `\&` set, and those set after a `\@<=` that fails, so groups leak and `\zs` or `\ze` move the match. | `regexp_bt.rs`: `BtRegStack::trail`, `RS_NOMATCH`, `RS_RESTORE`, `RS_BEHIND2` | `reports submatches only from the path that matched in both engines`, `resolves \z( \) captures in syntax regions in both engines` | Not reported (Vim's `todo.txt` lists the `\@>` case) |
| A backtracking-engine collection matches a whole character, including its composing characters. | Matches only the base character and leaves its composing characters, since Vim 9.1.0011. | `regexp_bt.rs`: `ANYOF`, `ANYBUT` in `regmatch()` | `matches a decomposed character as one character in both engines` | Not reported |
| Case-insensitive NFA searches fold the base of a letter with explicit composing marks, including inside a collection. The marks themselves are still required unless the pattern specifies `\Z`. | Compares the base literally even with `\c` or `'ignorecase'`, so an uppercase pattern misses a lowercase letter with the same accent. Inherited from Vim. | `regexp_nfa.rs`: `match_composing()` | `folds the base of an accented NFA literal and collection`, `finds and replaces both cases of an accented letter with ignorecase` | Not reported |
| An accented collection member tests its own marks, independently of other members, also when negated or repeated. | An accented item hides later items or imposes its marks on other items. The NFA can match the excluded item; backtracking repeats ignore its marks. | `regexp_bt.rs`: `Collection`; `regexp_nfa.rs`: `collection_matches()` | `matches accented collection alternatives independently` | Not reported |
| A backtracking literal matches a whole grapheme, with its requested combining marks in any order on the same component, including in a repeat. | Compares marks as literal bytes and can consume only a prefix of a longer joined character when the shorter literal is quantified. | `regexp_bt.rs`: `CLUSTER_LITERAL`, `character_match_len()` | `matches all requested marks on a literal in any order`, `repeats a joined literal without cutting another character in two` | Not reported |
| An NFA look-around or atomic group cannot finish after just the base of an accented character unless composing marks are ignored. | Enforces this boundary only at the end of the outer match, so `xe\@=` accepts the `x` before `e` plus a combining accent. | `regexp_nfa.rs`: match-end states in `nfa_regmatch()` | `does not finish a look-around or atomic group inside an accented character`, `does not replace text based on a partial-character look-ahead` | Not reported |
| An NFA alternative matching a base alone does not shorten a whole-character alternative or start a new search at a composing mark. Explicit `\%C` can still capture the marks. | Shares the shorter step between all alternatives; `e.` can consume just an accented `e`, and `e\|.` can return its accent alone. | `regexp_nfa.rs`: `input_step()`, `queue_transition()`, `nfa_regmatch_ctx()` | `keeps NFA alternatives and new searches on character boundaries`, `leaves accented values intact when substituting a plain letter and dot` | Not reported |
| An NFA backreference consumes the bytes it matched. An explicit following `\%C` can capture additional marks from the input. | Rounds up to the whole character, so replaying `n` can silently consume an uncaptured accent. | `regexp_nfa.rs`: backreference and `NFA_SKIP` transitions in `nfa_regmatch_ctx()` | `resumes a backreference at its measured byte endpoint` | Not reported |
| A backtracking-engine match does not end before a composing character, as in the NFA engine. | Can end after the base of a character, so a repeated or optional letter leaves its composing characters: `e*` matches the "e" of "é" written as "e" and a combining accent. | `regexp_bt.rs`: `END` in `regmatch()` | `matches a decomposed character as one character in both engines` | Not reported |
| With `\Z`, a backtracking literal matches the whole input character, including its ignored composing marks. | A literal or repeat can end just after the base, leaving its marks on replacement text or preventing the following atom from matching. | `regexp.rs`: `composing_prefix_len()`; `regexp_bt.rs`: literal and repeat matching | `consumes complete characters when ignoring composing marks`, `does not leave composing marks on a replacement with \Z` | Not reported |
| A multiline backreference matches its captured line breaks as well as its text. Trying a replay does not move competing NFA paths. | A prefix can stand for a whole intermediate line: replacing `cafe\nfin` can also delete `cafeteria\nfin`. A failed replay can prevent a valid alternative from matching. | `regexp.rs`: `replay_end()`; `regexp_nfa.rs`: `NFA_SKIP` | `requires each captured newline when replacing a multiline backreference`, `preserves other paths while testing a multiline backreference` | Not reported |
| With `'virtualedit'`, an exclusive motion moved back to the end of a line ends on the last screen column of its last character, as `$` does. | Ends on the first screen column of that character, so with the cursor further inside a last tab, `y}` or `d}` yanks a negative length and Nvim exits with "Data too large to fit into virtual memory space" (Vim: E341). | `ops.rs`: `do_pending_operator()`, `charwise_block_prep()` | `ends a motion moved back to the end of a line like $` | Not reported |
| `:sort f` and `sort()` with "f" put NaN before every number, keeping NaNs in their order. | Compares NaN as smaller than everything, from either side, which is not a total order, so the numbers around a NaN are left unsorted: glibc sorts `5 nan 2 8 nan 1 9 3` to `2 5 nan 8 nan 1 3 9`. | `math.rs`: `float_sort_order()`, used by `ex_cmds.rs`: `sort_compare()` and `eval/typval.rs`: `item_compare()` | `of :sort f and sort() with "f" puts NaN before every number` | Not reported |
| A composing character without a base character in a backtracking-engine pattern matches a character that has it, and matching goes on. Several in a row must all be on that character, in any order. | When it matches, ends the whole match and skips the rest of the pattern, so `\%u0301x` matches "é" without an "x". Since Vim 7.0. | `regexp_bt.rs`: `regatom()`, `MULTIBYTECODE` in `regmatch()`, `composing_match_len()` | `matches a decomposed character as one character in both engines` | Not reported |
| A repeated letter in the backtracking engine matches what the letter alone matches. | The repeat compares bytes, so `\cs\+` does not match "ſſ" though `\cs` matches "ſ", and a repeated composing character without a base character never matches. | `regexp_bt.rs`: `EXACTLY`, `MULTIBYTECODE` in `regrepeat()`, `multibytecode_len()` | `matches case-folded letters in and after repeats in both engines`, `matches a decomposed character as one character in both engines` | Not reported |
| A literal regional-indicator pair matches each complete flag in an adjacent run. | The backtracking engine skips all but the last flag; a global substitution leaves the earlier flags unchanged. | `regexp_bt.rs`: `CLUSTER_LITERAL`, `character_match_len()` | `substitutes every complete flag in a run of adjacent flags` | Not reported |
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
| After a reload fails, as when the file cannot be read or a `BufReadPre` or `BufReadPost` autocommand fails, the buffer has exactly its old lines. | Adds two empty lines after them. Saving the text in a hidden buffer and putting it back each turn the target's placeholder for a buffer without lines into a real line. Inherited from Vim. | `fileio.rs`: `move_lines()`, `buf_reload()` | `keeps the old text when BufReadPre fails during a reload`, `keeps the old text when BufReadPost fails during a reload`, `keeps the text when a reload fails` | Not reported |
| When the buffer's only line is empty, a reload gives the buffer exactly the lines of the file, and a failed reload keeps that line. | Keeps the empty line after the new text, which `:w` then adds to the file, and after a failed reload keeps the lines read before the error in front of it. Does not save the text before reading, as if the buffer had no lines. Inherited from Vim. | `fileio.rs`: `buf_reload()` | `replaces a buffer whose only line is empty on reload`, `keeps a buffer whose only line is empty when a reload fails` | Not reported |
| A failed reload does not add to the deleted byte counts that `on_lines` and `on_bytes` report. | Counts the lines that saving the text and putting it back delete, inflating the next change's counts: deleting a 4-byte line next reports 12 bytes after a `BufReadPre` error and 8 after a `BufReadPost` error. | `fileio.rs`: `move_lines()` | `checktime autoread failing in BufReadPre`, `checktime autoread failing in BufReadPost` | Not reported |
| Undo and redo commands trigger FileChangedRO and give W10 when they start and before each further step, not after their last step. | Checks again after the last step. When that step leaves a read-only buffer unmodified, as with `2u` or `2<C-R>` and one step left, `:undo 0`, `:undo {N}`, `g-` or `:earlier`, the command triggers FileChangedRO and gives W10 for a change it does not make, and the next change triggers neither. Since Vim 7.2.445. | `undo.rs`: `u_doit()`, `undo_time()` | `is not triggered after the last step of an undo or redo command`, `is triggered when an undo or redo command starts and before each further step` | Not reported |
| When a `FileChangedRO` autocommand changes the text, `nvim_buf_set_text()` resolves and checks its columns again in the new lines before it saves for undo, keeps its rows, gives E881 when its end row is gone, changes the new text and reports its byte counts to `on_bytes`. | Writes the old text of its start and end lines over the lines that the autocommand left, as after a reload, with columns resolved and checked in the old text, and reports the old byte counts to `on_bytes`. | `api/buffer.rs`: `nvim_buf_set_text()`, `TextChange::resolve()` | `changes the text that the autocommand left`, `resolves negative columns in that text`, `counts the replaced bytes in that text`, `rejects columns that are out of range in that text`, `gives E881 when the autocommand deletes its lines`, `changes the text that the autocommand reloads` | Not reported |
| API edits to a non-current read-only buffer trigger `FileChangedRO` before the edit with the target buffer current. Its modified state determines W10; a range removed by checkout gives E881 before the edit. | Since `0081549547` (0.10), the foreground buffer's modified state determines whether the hook or W10 occurs. The hook runs in the foreground buffer after the API edit. | `change.rs`: `change_warning()`; `undo.rs`: `prepare_edit()` | `before an API edit to another buffer` | Not reported |
| When a `FileChangedRO` autocommand sets 'nomodifiable', the change that triggered it gives E21 and changes nothing, also when it is an undo or redo with `u`, `CTRL-R`, `:undo` or `:redo`. | Makes the change anyway. Only Insert mode gives E21, because it saves the text for undo after the event. Inherited from Vim. | `undo.rs`: `warn_change()` | `cannot make the change when it sets 'nomodifiable'`, `cannot undo or redo when it sets 'nomodifiable'`, `gives E21 when the autocommand sets 'nomodifiable'` | Not reported |
| `u` and `:undo` keep their direction when `FileChangedRO` reloads the file. With undo history enabled, the first step undoes the reload; a count can reach earlier changes, and the next Vi-compatible `u` redoes. | Saving the reload resets the shared direction flag, so the undo tries to redo instead, reports "Already at newest change", and leaves the reloaded text in place. | `undo.rs`: `u_doit()` | `undoes the reload as the first step of a counted undo`, `keeps the direction for the next Vi-compatible undo` | Not reported |
| `g-`, `g+`, `:earlier`, `:later` and numbered `:undo` find their path again after `FileChangedRO`. At command entry a relative move starts from the reloaded history; between steps it keeps the original destination. | Uses the path marked before the hook. A reload adds an unmarked header, and even `:undolist` overwrites the marks without changing text. The command can stop on the wrong change. | `undo.rs`: `undo_time_path()`, `undo_time()` | `resolves a relative timeline move from the reloaded state`, `keeps the original destination when it reloads between steps`, `restores its path even if the hook only inspects the tree` | Not reported |
| `:substitute` finds its matches again in the requested range if `FileChangedRO` changes the text. It confirms the new match for `c` and evaluates `\=` only for accepted matches in the new text. A count, missing match or declined change does not trigger the event. | Evaluates the first replacement on the old text, then writes that text back over the reloaded line, even if the match moved or disappeared. | `ex_cmds.rs`: `do_sub()` | `:substitute after a FileChangedRO reload` | Not reported |
| With `shelltemp`, `:{range}!` gives `FileChangedRO` the opportunity to reload before `FilterWritePre` and before writing the filter's input. If the range disappeared, E881 aborts the filter. | Writes the pre-reload lines into the temporary file, then filters them over the text just reloaded by the hook. | `ex_cmds.rs`: `do_filter()` | `filters the reloaded range with shelltemp`, `does not write filter input if the reload removed the range` | Not reported |
| When `FileChangedRO` changes the text, `:spellrepall` searches the entire new buffer for the word to correct. If it is gone, E753 leaves the reloaded text unmodified. | Uses the previous match position after a reload; it can overwrite unrelated text and miss earlier occurrences. | `spell.rs`: `ex_spellrepall()`, `repeat_spell_replacement()` | `:spellrepall after FileChangedRO` | Not reported |
| Counted `z=` uses the requested rank on the reloaded text. An interactive `z=` offers the new suggestions before applying a choice, preserving the original Visual span. Cancellation and unavailable ranks do not change the file. | Applies the suggestion and line saved before `FileChangedRO`; the picker resumes as a counted command without asking about the new word. | `spellsuggest.rs`: `run_spell_suggest()`; `vim/_core/spell.lua` | `via z= after a FileChangedRO reload` | Not reported |
| `U` checks the saved line after `FileChangedRO`. If no line is left, it beeps without adding an undo entry. If the hook saved another line, `u` and redo operate on that line. | Opens an entry for the old line and restores whatever target the hook left, even if a reload cleared it. | `undo.rs`: `u_undoline()` | `saves the line that U will restore after FileChangedRO` | Not reported |
| `:retab` and `:retab!` rescan their range when `FileChangedRO` runs, using the current text and tab widths. A range with no eligible whitespace does not trigger the hook. | Applies the whitespace conversion computed before the hook and ignores earlier lines that now need conversion. Even a hook that changes only `'tabstop'` can produce the wrong indentation. | `indent.rs`: `ex_retab()`; `undo.rs`: `u_save_line_or_rescan()` | `recomputes tab widths set by FileChangedRO even without a text change`, `revisits earlier lines made eligible by FileChangedRO` | Not reported |
| Marker fold commands use the folding method, markers, comment format and folds left by `FileChangedRO`. `zE` covers the whole reloaded buffer. | Commits to marker edits before the hook. For example, `:fold` inserts marker text even when the hook switches to manual folding. | `fold.rs`: `fold_create()`, `delete_fold()` | `creates a manual fold if FileChangedRO switches the fold method`, `deletes the fold that is closed after FileChangedRO`, `erases all marker folds in the checked-out file, including new ones` | Not reported |
| Case operators keep each row's edits inside the selection after a `FileChangedRO` checkout. Undo saves the same rows the operator changes. | A byte count from the old text can carry case conversion over a line break and outside the saved undo range. | `ops.rs`: `op_tilde()`, `swap_case_range()`, `swapchars_on_line()` | `limits a counted character motion to the line saved for undo`, `keeps a case change within the selected rows after a checkout` | Not reported |
| `:sort` moves extmarks with their lines, as `:move` does, and undo and redo move them back and again. Marks on the duplicate lines that `:sort u` removes are deleted, invalidated or moved as when those lines are deleted. `on_bytes` reports the same change of the whole range. | Treats the range as replaced, so every mark in it moves to the start or end of the range: a mark's range can end before it starts and a mark can move past the last line. | `ex_cmds.rs`: `ex_sort()`; `extmark.rs`: `extmark_reorder()`; `marktree.rs`: `marktree_reorder_rows()` | `marks move with their lines #233`, `marks on removed duplicates move as if the lines were deleted`, `on_bytes describes the change, its undo and its redo` | Not reported |
| `:uniq` reports its change to `on_bytes` as one change of the whole range, and extmarks on the lines it keeps stay on them. Marks on the lines it removes are deleted, invalidated or moved as when those lines are deleted, and undo and redo move them back and again. | Reports the change as a deletion of the last lines of the range, whichever lines it removed, so listeners such as treesitter are left with different text from the buffer, and marks on kept lines after a removed line move to other lines or past the last line. | `ex_cmds.rs`: `ex_uniq()`; `extmark.rs`: `extmark_reorder()` | `marks on lines that :uniq keeps stay on them #441`, `marks on lines that :uniq removes move as if the lines were deleted`, `on_bytes describes :uniq, its undo and its redo #441` | Not reported |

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
version = "0.14.0-dev"
edition = "2024"

[package.metadata.nvim]
api_level = 15
api_prerelease = false
```

`build.rs` derives `NVIM_VERSION_{MAJOR,MINOR,PATCH,PRERELEASE}` from the
package version. Like upstream's `NVIM_API_LEVEL` and `NVIM_API_PRERELEASE`,
`api_level` and `api_prerelease` are set independently of the package version:
a new `-dev` cycle keeps the frozen level stable until its first API change.
API compatibility defaults to level 0. A stable `0.13.0` package and the
`0.14.0-dev` cycle before its first API change both report stable API level
15. Do not set `NVIM_VERSION_*` or `NVIM_API_*` environment overrides for
release builds.

### Preparing a release

Sync to the intended upstream release tag, not a moving `master` that may
already contain the next development cycle. Preserve the upstream frozen
`test/functional/fixtures/api_level_<N>.mpack` fixture and run the API version
tests against it; do not generate a Nero fixture that could conceal a porting
incompatibility. The v0.13.0 sync already freezes level 15 and removes `-dev`.

For future version changes, use the **version-only** cargo-release step, first
as a dry run, then with `--execute`:

```bash
cargo release version release -p nero --allow-branch '<release-branch>' --isolated
cargo release version release -p nero --allow-branch '<release-branch>' --isolated --execute
```

Commit both `Cargo.toml` and `Cargo.lock`, the upstream API fixture (for a new
API level, together with `api_prerelease = false`), and applicable release
documentation/appdata changes. Do not run the full `cargo release` command:
its publishing, tagging, and pushing steps are not Nero's release pipeline,
and other workspace packages are not editor releases.

Run release tests and lint, regenerate docs on Linux with `cargo xtask doc`,
and inspect `cargo xtask dist` packages before publishing. The Windows ZIP
and Unix tarballs contain a top-level `nero-<platform>` directory. Windows
MSI creation requires WiX (CI installs 5.0.2); local `dist` silently omits
the MSI if WiX is absent. Linux AppImages require the packaging tools used
by the release workflow. Test extracted packages without a checkout
`VIMRUNTIME` override.

Write `.github/releases/v<version>.md` for each stable release. The upstream
GitHub changelog points to the **message** of the upstream release commit,
which lists breaking changes, features and fixes. Link to that immutable
commit, not to the tip of a Nero sync or merge. Summarize Nero-specific
changes separately. The workflow adds commit-pinned news, benchmarks and
install instructions, the tested binary's version banner, and checksums.

### Rehearsing and publishing the first release

The release-preparation PR rehearses the six native builds **without write
permission or publication**. Check all six build jobs and `candidate`; the
`publish` job must be skipped. Download the `release-candidate` artifact,
inspect `notes.md`, and run `sha256sum -c SHA256SUMS`. There must be twelve
downloads: two Linux tarballs, two AppImages with their two `.zsync` files,
two macOS tarballs, and two Windows ZIP/MSI pairs. The workflow runs each
archive, extracted AppImage, and MSI administrative image outside the checkout
and checks its native architecture, runtime, help, Lua parser and plugin/API
versions. An MSI administrative extraction tests the payload, not a desktop
install/upgrade. Check the notices in `share/licenses/nero` before distributing;
packagers supplying their own dependencies must also supply their notices.

Land the complete PR stack first. Wait for the final `master` commit's CI
and rehearse that exact tip (`gh workflow run release.yml --ref master`,
leaving `publish_nightly` false). Verify the run SHA and candidate before
tagging. Then use a clean checkout of that exact commit. Confirm `cargo metadata`
reports `nero` version `0.13.0`, `nero --version` reports `Nero v0.13.0`, and
`nvim_get_api_info()` reports `api_level = 15`, `api_prerelease = false`.
Check that neither the Nero tag nor release `v0.13.0` already exists.
An upstream fetch can also create a local `v0.13.0` tag pointing to Neovim.
Do not push that tag or replace it in place. Use a fresh Nero-only clone
without inherited tags:

```bash
git clone --no-tags --branch master https://github.com/k6k6/nero.git nero-release
cd nero-release
```

Preview and then create a signed **Nero** tag, never the fetched upstream tag:

```bash
cargo release tag -p nero --allow-branch master --isolated --sign-tag --tag-name v0.13.0
cargo release tag -p nero --allow-branch master --isolated --sign-tag --tag-name v0.13.0 --execute
git tag --verify v0.13.0
git rev-parse HEAD 'v0.13.0^{commit}'
git push origin refs/tags/v0.13.0
```

The two `rev-parse` results must be identical and match the rehearsed final
commit **before** running the push. Never push `--tags` from a sync checkout.

The tag push triggers `.github/workflows/release.yml`, which builds Linux,
macOS, and Windows packages for x86_64 and ARM64, then publishes `v0.13.0`
and refreshes the moving `stable` release. Linux also publishes AppImages
and `.zsync` files; Windows publishes ZIPs and MSIs. Verify every expected
asset and checksum, the peeled version tag, and the installed version after
the workflow finishes. `/releases/latest` must resolve to `v0.13.0`, not
`stable`; both should serve the same twelve binaries and `SHA256SUMS`.
Tagging is the publication boundary, not part of a sync or release-prep PR.
Do not rerun publication blindly after a partial failure. Inspect existing
tags, drafts, assets and checksums. If only the alias failed, repair only
that alias from the canonical release; never delete or move a version tag.

Manual dispatch can never publish a versioned release. Publishing the
moving `nightly` prerelease requires explicitly selecting `publish_nightly`
on the default branch. A successful rehearsal does not prove GitHub will
authorize or complete the future write; inspect the tag-triggered run.

### Starting the next development cycle

Use the version-only step with an explicit next `-dev` version and commit
both Cargo files. Keep `api_level` and `api_prerelease = false` until an
upstream sync bumps `NVIM_API_LEVEL` and sets `NVIM_API_PRERELEASE`; then
increment `api_level` and set `api_prerelease = true` together.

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
* `src/nvim/os/ghostty_vt.rs`: Safe Rust binding to external `libghostty-vt` (1.1+)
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
