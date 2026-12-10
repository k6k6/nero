# AGENTS.md

Instructions for AI coding agents working in this repository.

## Project Overview

This repository (**Nero**) is a pure-Rust port of [Neovim](https://github.com/neovim/neovim) (`edition = "2024"`).
- **Zero `.c` or `.h` files exist in the repository.** Do not add C source/header files, CMake files, or Zig build files.
- **100% behavioral, API, and plugin compatibility with upstream Neovim** is the primary invariant. Compatibility means upstream's intended behavior, not its bugs; see [Upstream Bugs](#upstream-bugs). Every change must preserve LuaJIT C API compatibility, Msgpack-RPC wire compatibility, and Vimscript/editor semantics.
- The workspace builds three application binaries (`nero`, `tee`, `xxd`), the `nero` library crate (`src/nvim/lib.rs`), the `xtask` runner, and the FFI-free `event-lifetimes-tests` package.
- Rust display and executable names are centralized in `src/branding.rs`, shared by the editor and build tools. Keep Neovim API, protocol, configuration, and file-format identifiers independent of those branding values.

## Build, Test, and Lint Commands

Always use `cargo` and `cargo xtask` (never `cmake`, `make`, or `ninja`):

```bash
# Compile and run Rust unit tests
cargo test --lib
cargo test -p event-lifetimes-tests

# Check production ownership primitives without linking libuv or Lua
cargo +nightly-2026-11-16 miri test -p event-lifetimes-tests

# Lint Rust (clippy -D warnings), Lua (stylua), error codes, and :help docs
cargo xtask lint
cargo xtask lintrust

# Run functional tests (pass --release to test the optimized binary)
cargo xtask functionaltest test/functional/<path>_spec.lua
cargo xtask functionaltest --release test/functional/<path>_spec.lua

# Run legacy Vim tests
cargo xtask oldtest test_<name>.vim
cargo xtask oldtest --release test_<name>.vim

# Run performance benchmarks
cargo xtask benchmark --release
cargo xtask benchmark --release test/benchmark/event_spec.lua
cargo xtask benchmark --release test/benchmark/timer_spec.lua
cargo xtask benchmark --release test/benchmark/socket_spec.lua
cargo xtask benchmark --release test/benchmark/signal_spec.lua
cargo xtask benchmark --release test/benchmark/object_spec.lua
cargo xtask benchmark --release test/benchmark/typval_spec.lua
cargo xtask benchmark --release test/benchmark/directory_spec.lua
```

## Critical Rust Soundness & Architecture Invariants

The Neovim core uses `#![forbid(unsafe_code)]` / `#![deny(unsafe_code)]` across non-FFI modules, modeling editor graph objects (`WinPtr`, `BufPtr`, `TabpagePtr`, `FramePtr`) with `Rc<T>` and interior mutability (`Cell`, `CloneCell`, `RefCell`). Only genuine C-ABI boundaries (`src/nvim/lua/`, `src/nvim/event/`, `src/nvim/os/`, and exported LuaJIT `ffi.C` shims) use `unsafe` FFI and `#[repr(C)]`.

Follow these rules strictly when modifying `src/nvim/`:

1. **Never hold `RefCell` (`Ref` / `RefMut`) guards across reentrant boundaries**:
   - Functions that trigger autocommands (`apply_autocmds*`), Lua callbacks (`nlua_call*`), Vimscript evaluation (`eval*`, `do_cmdline*`), UI prompts (`msg_putchar`, `do_more_prompt`, `ui_refresh`), regex execution (`vim_regexec*`), or `libuv` event loop ticks (`uv_run`, `Loop::poll_events`) can re-enter any editor subsystem.
   - Scope `RefCell::borrow()` and `RefCell::borrow_mut()` guards to pure synchronous data access; clone `Rc` handles, copy small values, or step by index before invoking callbacks or UI output, and never take `borrow_mut()` for read-only queries.
2. **Use shared handles (`WinPtr`, `BufPtr`, `TabpagePtr`, `FramePtr`), `Deref`, and domain subsystem accessors**:
   - Access current editor state via `curwin()`, `curbuf()`, `curtab()`, `firstwin()`, `lastwin()`, `topframe()`, and `first_tabpage()`, and mutate `curwin` exclusively via `set_curwin()` so `CURWIN_FFI` stays synchronized.
   - Single-module globals belong in their owning module's `thread_local!` state struct; cross-module globals live in the 9 decentralized domain subsystem structs (`workspace_state()` in `globals.rs`, `msg_state()` in `message.rs`, `exc_state()` in `ex_eval.rs`, `screen_state()` in `drawscreen.rs`, `input_state()` in `input.rs`, `cmdline_state()` in `ex_getln.rs`, `autocmd_state()` in `autocmd.rs`, `search_state()` in `search.rs`, `edit_state()` in `normal.rs`).
   - Do not expose `pub RefCell<...>` fields on `FileBuf`, `WinInfoInfo`, `TabPageInfo`, or domain subsystem structs; keep `RefCell` fields private behind reentrancy-safe domain methods, use `Cell<T>` / `CloneCell<T>` for scalars and shared slices (`VisualinfoCell`, `FmarkCell`, `LcsCharsCell`, `TabstopArray`), and use `#[must_use]` RAII guards (`ScopedCellDeltaGuard`, `ScopedCellValueGuard`) for lexical state counter/value scopes.
   - `WinPtr`, `BufPtr`, `TabpagePtr`, and `FramePtr` implement `Deref` for non-null access and `.opt()` for `Option<&T>`. Reserve `.borrow()` and `.borrow_mut()` for `RefCell` fields so interior mutability borrows remain explicit and auditable.
3. **Use local stack buffers or owned values instead of global scratch buffers**:
   - Format transient messages and paths into local stack arrays (`[0u8; IOSIZE]`, `[0u8; MAXPATHL]`) or owned `Vec<u8>` / `CString` values rather than shared mutable state.
4. **Restrict `#[repr(C)]` and raw pointers to true C-ABI / FFI boundaries**:
   - Keep `#[repr(C)]` only on types that cross C FFI (`lua/ffi.rs`, `event/ffi.rs`, `os/`, swapfile/undo binary headers, and `#[unsafe(no_mangle)]` / `#[unsafe(export_name = ...)]` LuaJIT `ffi.C` shims).
   - Note that LuaJIT's `ffi.C` tests declare several types (such as `Error`) as 0-byte `typedef struct {}`; exported `extern "C"` shims must not write larger Rust structs through such pointers.
   - In `src/nvim/event/`, `Proc` and `Stream` are shared handles to address-stable, interior-mutable state. Waiting/draining APIs take shared handles, never `&mut` references to callback-visible state or its containing `Channel`/`Loop`. Casting an incoming `&mut T` to a raw pointer does not remove its exclusivity contract; volatile accesses do not repair aliasing or provide thread synchronization.
   - Libuv storage is accessed through `CallbackHandle::as_ptr()`, `SharedCallbackHandle::as_ptr()`, or `Loop::uv_ptr()`, never by casting the Rust wrapper's address or assuming its first field matches C storage. `register` retains its containing `Rc` allocation after native initialization; callbacks recover the correct state type with `from_callback`. Initiate close once and release the registration only in the native close callback with `finish_close`. Queued work must own any referenced data/storage; self-contained value payloads need not retain their source handle. A failed initialization, cancelled event, or shutdown path must obey the same lifetime rules.
   - Never construct `&c_void` / `&mut c_void`, including references to opaque aliases such as `uv_stream_t`. Opaque native bytes are not valid Rust enum values. Keep them behind private interior-mutable storage and pass raw pointers at the FFI boundary. Represent owned native allocations with RAII guards, not invented `&'static mut` references; transfer each allocation's ownership exactly once.
   - `main_loop()` returns shared main-thread state, not `&'static mut Loop`. Channel lookup returns `Rc<Channel>`. Keep registry/reader/parser borrows local; snapshot decoded RPC messages and callback payloads before dispatch. Logical Neovim reference counts and close-event timing are separate from physical Rust ownership: never substitute `Rc::strong_count()` for protocol counters.
   - During final cleanup, cancel queued requests before dropping channel registry owners or destroying the Lua/Vimscript runtimes. Cancel shared oneshot payloads across all queue aliases, not just individual entries. Keep channel owners alive and registry borrows released during cancellation; a channel destructor cannot break a cycle through requests in its own queue.
   - Each loop context is thread-local. Workers receive a `ThreadSender` captured from the owning loop and send only owned `ThreadEvent` payloads through its synchronized inbox. Never send `Rc`, `NvimString`, arbitrary `Event` values, or pointers to editor state across threads. The inbox lock covers both wakeup and shutdown; do not restore a blanket `unsafe impl Sync` for the editor loop.
   - Read dispatch owns a `ReadBatch`; callbacks borrow its bytes rather than mutable stream storage. Preserve unread bytes across reentry and reuse the allocation on ordinary dispatch. Do not retain a `RefCell` guard, whole-object mutable reference, or pointer into a replaceable buffer while calling user code.
   - On Windows, identify a TTY by its initialized native handle type, not a process stream's `fd` label. Stop TTY reading before resetting its mode during close: libuv can restart reading and lease a buffer to a console worker during a mode change, and that allocation must not be replaced while the read is outstanding.
   - Distinguish logical stream closure from native handle closure. ConPTY shutdown still drains output after logical close; permit read resumption only while the native handle is active and reading is wanted, never once native close begins.
   - `TimeWatcher` and `UvRawTimer` use `TimerHandle`, an alias of `SharedCallbackHandle` with timer-sized storage; their Rust wrappers may move, but native registrations and queued events retain the stable allocation. Initialize shared native storage once. Never pass an exclusive watcher reference through callback dispatch or reconstruct/free a `Box` through a borrowed watcher.
   - `WaitTimer` and the unique `UvRawTimer` owner are `#[must_use]` RAII close guards. `TimerCloseEvent` is created only after native close completes and performs internal cleanup on drop, including queue cancellation. Finish native loop shutdown, then release timer registry owners with `timer_free_all_mem()` before destroying Vimscript/Lua state.
   - Preserve timer scheduling policy separately from ownership: `time_watcher_start` refreshes cached loop time, while `UvRawTimer::start` retains its existing cached-time behavior. Keep repeat counts, pause/stop flags, callback activity, and timer IDs independent of physical reference counts.
   - `SocketWatcher` is a unique `#[must_use]` RAII listener owner, stored by value in the server registry. Its address and owned `AddrInfo` result are separate from the shared, address-stable `SocketHandle` callback state. Dropping the owner requests close; native registrations and queued connection events retain storage until they finish. Ignore queued connections once the listener closes, and do not close already accepted client streams when stopping their listener.
   - Listener queue association is fixed at initialization. Close the listener before freeing its queue, and drop server registry owners outside registry borrows. Stale Unix-socket recovery must await the old native close callback before allocating a fresh handle and retrying bind; never reuse closed storage while old events may retain it. Preserve duplicate-address errors, address-family ordering, live-socket protection, and `serverlist()` / `v:servername` behavior.
   - `SignalWatcher` is a unique `#[must_use]` close guard over `SharedCallbackHandle`. Its `SignalTarget` and queue are fixed at construction; callbacks copy the delivered signal number instead of writing a Rust `signum` mirror or following a wrapper self-pointer. Start/stop use shared access. A stopped watcher can restart; a closed watcher cannot. Unsupported starts remain errors, not unconditional panics.
   - Libuv signal callbacks run on the owning loop thread, not in the raw POSIX signal handler. Keep `Rc`, allocation, Lua/Vimscript, and editor access out of raw asynchronous signal handlers. The OS layer owns deadly-signal rejection and the stop -> ignore -> close teardown policy; generic watcher destruction must not change process-wide policy. Snapshot OS watcher-group ownership outside registry borrows and allow early stop when no group is initialized.
   - `Event::Signal` owns copied signal/routing values, not a watcher pointer. Preserve delivery of already queued signals after watcher close; do not apply listener-style closed-event suppression to them. TUI routing, resize, suspend, autowrite, and platform-specific signal support must remain unchanged.
   - Synchronous directory scans use the unique `Directory` owner in `os/scandir.rs`. Its private, address-stable request allocation is sized by libuv; successful and failed opens both clean up exactly once. `next_entry(&mut self)` lends a name only until the next scan operation or owner destruction. Copy a name when it must outlive that borrow; never restore a `'static` entry reference, public native storage, or manual close API. Keep libuv enumeration, filtering, dot-entry handling, and diagnostics unchanged rather than switching filesystem backends.
5. **Preserve NUL-termination invariants on C-string buffers and use `Memline` chunk APIs**:
   - Use `RcCStr`, `RcSlice`, `CString`, or `c"..."` literals for NUL-terminated strings; never pass `Vec::new().as_ptr()` to C functions expecting a valid NUL-terminated `*const c_char`.
   - `Memline` (`src/nvim/memline.rs`) stores in-memory buffer lines in `Chunks`, a list of `Send + Sync` `LineChunk`s in a private module (a 400-entry packing target and 800-entry split threshold, with `totalsize` and cached `swap_blocks`). Chunks do not store line numbers: `Chunks` finds lines and byte offsets with a Fenwick tree of chunk line and byte counts, updated in O(log chunks) per added or removed line and dropped when chunks split or merge until the next search counts again; only its methods add or remove lines. A chunk holds either `LineEntry`s (`RcCStr` text and a mark bit) or, for lines read from a file, one immutable page of NUL-terminated text with an end offset and mark bit per line (at most 400 lines and 64 KiB, unless one line is longer). The first edit of a packed chunk keeps the page and indexes original and changed rows separately; only a split, a merge or the loss of its last original row converts it to entries. Line snapshots (`RcCStr::Packed`, `RcSlice`, API strings) retain the page and a byte range, not a copy or a chunk borrow. Read lines in turn through `HeldLine` (`ml_get_buf_held`, `with_ml_buf_line`, `with_ml_buf_bytes_with_nul`), which takes the memline's spare page handle instead of updating the shared page count per line and holds no `RefCell` borrow; keep its page, range and text in separate fields so the compiler keeps a held line in registers. Dirty chunks serialize into 4KB `PointerBlock`/`DataBlock` pages when syncing `.swp` files (`ml_sync_swap_blocks`).
   - File loading inserts before the original final line, not at the storage end. `readfile` publishes each read block's lines through `ml_append_file_lines` before it reports progress, checks for an interrupt or retries another format; `Chunks::insert_file_lines` moves the complete final line to its own chunk and inserts packed chunks before it. For other appends, `Chunks::insert_after` routes that gap to the last chunk even at chunk boundaries and moves the complete final `LineEntry` to a new chunk at the packing target. Preserve the final line's text and mark, update byte counts and lookup caches, and invalidate changed swap snapshots; do not special-case empty text or remove the reader's placeholder. Loading `N` lines and deleting the placeholder must retain at most `N + MLCS_MINL` entry slots. Measure loading, first edits and shared bulk reads separately.
6. **Keep pure compute engines stateless (`Send + Sync`) and run them through `src/nvim/parallel.rs`**:
   - Compiled regex programs (`NfaRegprog`, `BtRegprog` in `src/nvim/regexp.rs`) are immutable (`Send + Sync`), storing per-run NFA state (`lastlist_buf`, `rec_listbuf`) in thread-local scratch buffers so pure single-line patterns (`ml_try_mark_global_lines`, `ml_try_vimgrep_lines`), fuzzy candidate scoring (`src/nvim/fuzzy.rs`), diff `linematch` (`src/nvim/linematch.rs`), and spell soundalike scoring (`src/nvim/spellsuggest.rs`) can execute across worker threads while keeping autocommands, Lua callbacks, and UI updates on the main thread.
   - Spawn workers only through `parallel::map_ranges`, `map_chunks`, or `map_chunks_mut`. They return per-group results in input order and resume a worker panic on the caller; never discard a failed worker's results. Each call site keeps its own serial threshold and combines results (truncation, `try_fold`) on the main thread.
   - Editor thread-locals (options, buffers, character tables, spell tables, messages, `got_int`) hold their defaults on a worker. Capture every input on the main thread into a `Send + Sync` value (`CaseMap`, `MatchEnv`, `FuzzyEnv`, `SpellCase`) and lend it to workers; main-thread wrappers call `X::current()`. Capture again after any point where callbacks can change options. The exception is 'arabicshape', which decides character boundaries in every text function: `parallel::run` copies it into each worker. Workers report failure as values (for example `TooExpensive`) for the main thread to handle; they never call `emsg`, poll for interrupts, or touch `Rc` editor objects.
   - Domain-state initializers and the spell/charset state accessors call `parallel::debug_assert_editor_thread()`; do the same for any new editor state reachable from worker code, and exercise parallel paths with debug-build functional tests.
7. **Keep API value kinds and payloads in one Rust enum**:
   - `Object` in `api/private/validate.rs` is the authoritative value representation. Construct its variants (or use the existing typed constructors), match variants to access or mutate payloads, and derive metadata through `obj_type()`. Do not reintroduce `ObjectData`, an independently writable kind, or generic accessors that silently return zero/empty values for the wrong variant. Fallible projections return `Option`; assertions require an established internal invariant, not unchecked client input.
   - Keep `Unset` distinct from `Nil`, and `Buffer`, `Window`, and `Tabpage` distinct from `Integer`. Handle variants retain `i64` payloads until the existing boundary performs validation/narrowing. Preserve `ObjectType` metadata values and explicit Msgpack extension mappings; Rust enum layout is not a wire format or C ABI.
   - Preserve accepted coercions, defaults, and errors at their owning boundaries. Integer/Boolean conversion, empty arrays accepted as dictionaries, option text snapshots, TUI scalar values, and namespace window lists do not all use the same policy. Do not move those policies into universal payload getters or tighten them as part of representation changes. Preserve binary strings, empty container kinds, and Lua nil-push flags.
   - `Object::Clone` shares container storage and copies Lua reference IDs; it does not duplicate Lua registry ownership. Use `copy_object` when an owned API copy needs new Lua references. Preserve explicit copy, consume/reset-to-`LUA_NOREF`, and release paths; do not add a blanket `Drop` that unreferences shallowly cloned IDs. Keep `NvimString` storage, `Array`/`Dict` copy-on-write, and pooling independent of this invariant.
8. **Keep Vimscript value kinds and payloads in one Rust enum**:
   - `TvValue` in `eval/value.rs` is authoritative; `TypVal` contains that value and separate lock metadata. Construct semantic variants and derive `VarType` through `var_type()`. Do not reintroduce a writable kind beside the payload or a generic retagging setter.
   - Preserve `Unknown` argument/initialization sentinels, `Null`, `Bool(bool)`, numbers, floats, strings, function references, and nullable list/dictionary/blob/partial handles as distinct states. `TvValue` also encodes owned/inline text modes; use derived kinds or text projections when handling both modes. Keep `InlineText` bytes/length private and null/empty strings distinguishable. Keep `VarType` metadata codes and external `type()`/serialization mappings unchanged.
   - Numeric/string/Boolean coercions and error reporting belong in the existing evaluator and API conversion boundaries. Match variants or use fallible projections for unchecked inputs. Infallible payload access requires an established internal invariant; never mask a wrong variant with zero, an empty string, or a null handle. Initialize domain slots such as `b:changedtick` with their actual value kind instead of depending on uninitialized-value fallbacks.
   - Upstream union-field shortcuts are not Rust projections: compare list/dictionary identities through their matching handle variants, and extract partial handles only from `Partial`. Keep plain-function versus bound-partial equality and identity policies explicit at the comparison boundary.
   - Physical ownership is not Vimscript's logical reference counting. `Clone`, `tv_copy`, consuming helpers, `tv_clear`, function-reference registration, and cyclic-container collection have different contracts. Do not add a blanket `Drop` to `TypVal` or `TvValue`, replace logical counts with `Rc::strong_count()`, or silently duplicate/release function references. Temporary `v:` scopes must save and restore the complete value and lock state, including `Unknown`.
9. **Always validate nontrivial core changes in `--release` mode**:
   - Test core changes with `cargo xtask functionaltest --release` to validate both optimized codegen and runtime `RefCell` invariants.
   - Match release CI's `NVIM_TEST_INTEG=1` when covering live-network integration cases. Record environment-dependent failures and gated skips separately; do not silently count skipped coverage as passing tests.
   - For event/ownership changes, also run the Rust lifetime package under Miri with both the default model and `MIRIFLAGS=-Zmiri-tree-borrows`, plus affected process, listener, signal, channel, RPC, thread, timer, clipboard, and terminal cases on Windows and Linux. Use a native Linux checkout for WSL tests, not a Windows-mounted filesystem with different permission/socket behavior.
   - Add deterministic tests for the invariant being changed: retention through close callbacks, initialization failure, cancellation, reentry, and shutdown races as applicable. Use handshakes/barriers and test-runner deadlines, not timing-dependent sleeps or a timeout inside an editor that may be hung. Do not turn regressions into skips or weaker assertions.
   - Rust unit tests that need editor initialization must retain the `main_init::test_editor()` guard for their scope. The guard owns `TEST_GLOBAL_LOCK` through native teardown; do not acquire that lock before calling `test_editor()`. It initializes and closes native event resources on that test's own thread; do not share one initialized loop across Rust test threads or drop its storage before native teardown.
   - API value changes need wire-format/handle-width cases plus Lua, RPC, Vimscript, option, and UI compatibility coverage. Check reference copying and consumption with real Lua functions, and characterize boundary behavior on the unchanged binary before changing it. A smaller value layout is not evidence of a runtime speedup; compare representative release workloads on both platforms.
   - Vimscript value changes also need null-container/string, Boolean/numeric coercion, bound-function copying, nested `v:key`/`v:val` restoration, lock, and error-path coverage. Use `test/functional/vimscript/typval_spec.lua`, the existing null/evaluator/API suites, and affected legacy tests. Compare `test/benchmark/typval_spec.lua` and API conversion workloads against preserved baseline binaries.
   - Directory ownership changes use the production adapter imported by `test/event-lifetimes/tests/directories.rs` with a controlled native driver under both Miri models. Also exercise real libuv scanning and `readdir()`/path expansion on Windows and Linux; the controlled driver does not establish native filesystem behavior.
   - Miri covers production ownership primitives and the production signal adapter imported by `test/event-lifetimes/tests/signals.rs` with a controlled native driver, not real libuv/Lua or the entire editor. Keep the driver separate from the implementation and validate native/OS behavior with real integration tests confined to owned child processes. Review each remaining unsafe boundary's allocation ownership, address stability, aliasing, callback lifetime, and threading obligations. Passing CI or reducing the number of `unsafe` blocks is not a soundness proof.
   - Measure hot-path changes with relevant release benchmarks against the unchanged binary. Preserve externally observable ordering and allow legitimate interleavings between independent streams; do not claim a performance improvement without measurements.

## Syncing Upstream `neovim/neovim` Commits

- Upstream C files `src/nvim/<path>.c` and `src/nvim/<path>.h` map 1:1 to `src/nvim/<path>.rs`.
- Upstream `runtime/` and `test/` changes apply directly.
- See [MAINTAIN.md](./MAINTAIN.md) for the upstream sync checklist and the last synced commit SHA.
- Keep the [intentional differences from upstream](./MAINTAIN.md#4-intentional-differences-from-upstream) unless upstream fixes the same bug; then take the upstream fix and delete the row.

## Upstream Bugs

Never reproduce an upstream bug on purpose, and never change upstream behavior without the maintainer's approval.

- **Nero differs from upstream:** this is a porting bug. Fix it to match upstream in its own commit, with a regression test.
- **Nero matches upstream, but the behavior looks wrong:** stop and report it to the maintainer before changing anything. Include a minimal reproducer with the upstream result and what `:help` documents; whether upstream knows about it (issues, `TODO` comments, Vim's `todo.txt`, skipped tests) and the patch that introduced it; the evidence that it is a bug (a crash, hang, or memory error; a contradiction of `:help`; two implementations of the same behavior, such as the two regex engines, disagreeing; results that depend on earlier commands); who may rely on it (bundled runtime files, plugins); and the cost of the fix.
- **If a fix is approved:** commit it separately with a regression test, name the upstream bug and its reproducer in the commit message, and add a row to the [intentional differences from upstream](./MAINTAIN.md#4-intentional-differences-from-upstream). Update `:help` and `news.txt` only when documented behavior changes.
- **If the behavior is kept,** record the reason in a test or code comment so it is not rediscovered. **If the fix is postponed,** track it in a GitHub issue.

## AI Disclosure

If AI was used for a commit, add a generic `AI-assisted` trailer to the commit message.
Do NOT add any info mentioning the particular model or the AI service.
Do NOT list an AI service as the author name/email.

