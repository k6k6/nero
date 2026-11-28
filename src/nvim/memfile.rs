#![forbid(unsafe_code)]

//! Memory file block cache and swap file backing store (`src/nvim/memfile.c`).

use crate::buffer::{FileBuf, MF_DIRTY_YES, MF_DIRTY_YES_NOSYNC};
use crate::errors::*;
use crate::fileio::{Off, SEEK_END, SEEK_SET, close, read_eintr, vim_lseek, write_eintr};
use crate::globals::*;
use crate::memline::{MFS_FLUSH, ml_get_buf, ml_open_file};

use crate::message::{emsg, iemsg, semsg};
use crate::os::fs::{
    FileInfo, O_CREAT, O_EXCL, O_NOFOLLOW, O_RDWR, O_TRUNC, os_fileinfo_blocksize, os_fileinfo_fd,
    os_fileinfo_link, os_fsync, os_open, os_remove, os_set_cloexec,
};
use crate::os::input::{os_breakcheck, os_char_avail};
use crate::path::FullName_save;
use crate::strings::{gettext, strerror};

pub type Blocknr = i64;
pub type Mfdirty = i32;

const MEMFILE_PAGE_SIZE: u32 = 4096;
pub(crate) const MIN_SWAP_PAGE_SIZE: u32 = 1048;
const MAX_SWAP_PAGE_SIZE: u64 = 50000;
const SWAP_WRITE_BATCH_SIZE: usize = 1024 * 1024;

pub(crate) const BH_DIRTY: u32 = 1;
pub(crate) const BH_LOCKED: u32 = 2;

const MF_DIRTY_NO: Mfdirty = 0;

pub(crate) const MFS_ALL: i32 = 1;
pub(crate) const MFS_STOP: i32 = 2;
pub(crate) const MFS_ZERO: i32 = 8;
#[cfg(windows)]
const S_IREAD: i32 = 0x0100;
#[cfg(windows)]
const S_IWRITE: i32 = 0x0080;
#[cfg(target_os = "linux")]
const S_IREAD: i32 = 0o400;
#[cfg(target_os = "linux")]
const S_IWRITE: i32 = 0o200;
#[cfg(not(any(windows, target_os = "linux")))]
const S_IREAD: i32 = 0o400;
#[cfg(not(any(windows, target_os = "linux")))]
const S_IWRITE: i32 = 0o200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BhdrId(pub(crate) usize);

pub struct Bhdr {
    pub bh_bnum: Blocknr,
    pub bh_data: Vec<u8>,
    pub bh_page_count: u32,
    pub bh_flags: u32,
    pub(crate) bh_data_evicted: bool,
    pub(crate) bh_deferred: Option<crate::memline::SwapDataBlock>,
}

impl Bhdr {
    /// Expand into a reusable batch without retaining a second copy in the cache.
    fn append_bytes(&self, bytes: &mut Vec<u8>, size: usize) {
        if let Some(recipe) = &self.bh_deferred {
            let start = bytes.len();
            bytes.resize(start + size, 0);
            recipe.write(&mut bytes[start..]);
        } else {
            bytes.extend_from_slice(&self.bh_data[..size]);
        }
    }

    pub(crate) fn materialize(&mut self, size: usize) {
        if let Some(recipe) = self.bh_deferred.take() {
            self.bh_data = vec![0; size];
            recipe.write(&mut self.bh_data);
        }
    }

    fn written(&mut self) {
        self.bh_flags &= !BH_DIRTY;
        if self.bh_deferred.take().is_some() {
            debug_assert!(self.bh_data.is_empty());
            self.bh_data_evicted = true;
        }
    }

    #[inline]
    pub fn data_slice_mut(&mut self) -> &mut [u8] {
        &mut self.bh_data
    }
}

pub struct Memfile {
    pub mf_fname: Option<std::ffi::CString>,
    pub mf_ffname: Option<std::ffi::CString>,
    pub mf_fd: i32,
    pub mf_flags: i32,
    pub mf_reopen: bool,
    pub mf_free_list: Vec<Bhdr>,
    pub mf_blocks: Vec<Option<Bhdr>>,
    pub mf_free_slots: Vec<usize>,
    pub mf_hash: std::collections::HashMap<i64, BhdrId>,
    pub mf_trans: std::collections::HashMap<i64, i64>,
    pub mf_blocknr_max: Blocknr,
    pub mf_blocknr_min: Blocknr,
    pub mf_neg_count: Blocknr,
    pub mf_infile_count: Blocknr,
    pub mf_page_size: u32,
    pub mf_dirty: Mfdirty,
    // A sync cursor must not survive replacement or mutation during input polling.
    identity: std::rc::Rc<()>,
    revision: u64,
}

impl Memfile {
    #[inline(always)]
    pub fn bhdr(&self, id: BhdrId) -> &Bhdr {
        self.mf_blocks[id.0].as_ref().expect("invalid BhdrId")
    }

    #[inline(always)]
    pub fn bhdr_mut(&mut self, id: BhdrId) -> &mut Bhdr {
        self.revision = self.revision.wrapping_add(1);
        self.mf_blocks[id.0].as_mut().expect("invalid BhdrId")
    }

    #[inline(always)]
    pub fn find_bhdr(&self, bnum: Blocknr) -> Option<BhdrId> {
        self.mf_hash.get(&bnum).copied()
    }

    pub fn insert_bhdr(&mut self, bhdr: Bhdr) -> BhdrId {
        self.revision = self.revision.wrapping_add(1);
        let bnum = bhdr.bh_bnum;
        let id = if let Some(slot) = self.mf_free_slots.pop() {
            self.mf_blocks[slot] = Some(bhdr);
            BhdrId(slot)
        } else {
            let slot = self.mf_blocks.len();
            self.mf_blocks.push(Some(bhdr));
            BhdrId(slot)
        };
        self.mf_hash.insert(bnum, id);
        id
    }

    pub fn remove_bhdr(&mut self, id: BhdrId) -> Option<Bhdr> {
        self.revision = self.revision.wrapping_add(1);
        let bhdr = self.mf_blocks[id.0].take()?;
        self.mf_hash.remove(&bhdr.bh_bnum);
        self.mf_free_slots.push(id.0);
        Some(bhdr)
    }
}

#[inline]
fn perror_msg(msg: &std::ffi::CStr) {
    let err = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
    let _ = semsg!(c"%s: %s", gettext(msg), strerror(err));
}

/// Open a new or existing memory block file.
pub fn mf_open(fname: Option<std::ffi::CString>, flags: i32) -> Option<Box<Memfile>> {
    let mut mfp = Box::new(Memfile {
        mf_fname: None,
        mf_ffname: None,
        mf_fd: -1,
        mf_flags: 0,
        mf_reopen: false,
        mf_free_list: Vec::new(),
        mf_blocks: Vec::new(),
        mf_free_slots: Vec::new(),
        mf_hash: std::collections::HashMap::new(),
        mf_trans: std::collections::HashMap::new(),
        mf_blocknr_max: 0,
        mf_blocknr_min: -1,
        mf_neg_count: 0,
        mf_infile_count: 0,
        mf_page_size: MEMFILE_PAGE_SIZE,
        mf_dirty: MF_DIRTY_NO,
        identity: std::rc::Rc::new(()),
        revision: 0,
    });

    if let Some(fname) = fname
        && !mf_do_open(&mut mfp, fname, flags)
    {
        return None;
    }

    if mfp.mf_fd >= 0 {
        let mut file_info = FileInfo::new();
        if os_fileinfo_fd(mfp.mf_fd, &mut file_info) {
            let blocksize = os_fileinfo_blocksize(&file_info);
            if (u64::from(MIN_SWAP_PAGE_SIZE)..=MAX_SWAP_PAGE_SIZE).contains(&blocksize) {
                mfp.mf_page_size = blocksize as u32;
            }
        }
    }

    let size: Off;
    if mfp.mf_fd < 0 || (flags & (O_TRUNC | O_EXCL)) != 0 || {
        size = vim_lseek(mfp.mf_fd, 0, SEEK_END);
        size <= 0
    } {
        mfp.mf_blocknr_max = 0;
    } else {
        assert!(mfp.mf_page_size > 0 && i64::from(mfp.mf_page_size - 1) <= i64::MAX - size);
        mfp.mf_blocknr_max = (size + i64::from(mfp.mf_page_size) - 1) / i64::from(mfp.mf_page_size);
    }
    mfp.mf_blocknr_min = -1;
    mfp.mf_neg_count = 0;
    mfp.mf_infile_count = mfp.mf_blocknr_max;

    Some(mfp)
}

/// Open a file for an existing memfile.
pub fn mf_open_file(mfp: &mut Memfile, fname: std::ffi::CString) -> bool {
    if mf_do_open(mfp, fname, O_RDWR | O_CREAT | O_EXCL) {
        mfp.mf_dirty = MF_DIRTY_YES;
        true
    } else {
        false
    }
}

/// Close a memory file and optionally delete the associated file.
pub fn mf_close(mfp: Option<Box<Memfile>>, del_file: bool) {
    let Some(mfp) = mfp else {
        return;
    };
    {
        if mfp.mf_fd >= 0 && close(mfp.mf_fd) < 0 {
            emsg(gettext(E_SWAPCLOSE));
        }
        if del_file && let Some(ref fname) = mfp.mf_fname {
            os_remove(fname);
        }

        drop(mfp);
    }
}

/// Close the swap file for a memfile. Used when 'swapfile' is reset.
pub fn mf_close_file(buf: &FileBuf, getlines: bool) {
    if buf.b_ml.mfp_opt().is_none_or(|m| m.mf_fd < 0) {
        return;
    }

    if getlines {
        for lnum in 1..=buf.b_ml.ml_line_count.get() {
            let _ = ml_get_buf(buf, lnum);
        }
    }

    let Some(mut mfp_ref) = buf.b_ml.mfp_opt() else {
        return;
    };
    if !mf_restore_evicted_blocks(&mut mfp_ref) {
        return;
    }
    if close(mfp_ref.mf_fd) < 0 {
        emsg(gettext(E_SWAPCLOSE));
    }

    mfp_ref.mf_fd = -1;
    mfp_ref.revision = mfp_ref.revision.wrapping_add(1);

    if let Some(fname) = mfp_ref.mf_fname.clone() {
        os_remove(fname.as_c_str());

        mf_free_fnames(&mut mfp_ref);
    }
}

/// Set new size for a memfile.
pub fn mf_new_page_size(mfp: &mut Memfile, new_size: u32) {
    mfp.revision = mfp.revision.wrapping_add(1);
    mfp.mf_page_size = new_size;
}

/// Allocate a block number for `page_count` pages.
fn mf_alloc_bnum(mfp: &mut Memfile, negative: bool, page_count: u32) -> Blocknr {
    if !negative
        && let Some(freep) = mfp.mf_free_list.last_mut()
        && freep.bh_page_count >= page_count
    {
        if freep.bh_page_count > page_count {
            let b = freep.bh_bnum;
            freep.bh_bnum += i64::from(page_count);
            freep.bh_page_count -= page_count;
            b
        } else {
            let free_blk = mfp.mf_free_list.pop().unwrap();
            free_blk.bh_bnum
        }
    } else if negative {
        let b = mfp.mf_blocknr_min;
        mfp.mf_blocknr_min -= 1;
        mfp.mf_neg_count += 1;
        b
    } else {
        let b = mfp.mf_blocknr_max;
        mfp.mf_blocknr_max += i64::from(page_count);
        b
    }
}

/// Get a new block.
pub fn mf_new(mfp: &mut Memfile, negative: bool, page_count: u32) -> BhdrId {
    let bnum = mf_alloc_bnum(mfp, negative, page_count);
    let bhdr = mf_alloc_bhdr(mfp, bnum, page_count, BH_LOCKED | BH_DIRTY);
    mfp.mf_dirty = MF_DIRTY_YES;
    mfp.insert_bhdr(bhdr)
}

/// Insert a pre-serialized dirty data block into `mfp`.
pub fn mf_insert_new_bhdr(mfp: &mut Memfile, mut bhdr: Bhdr) -> (BhdrId, Blocknr) {
    let bnum = mf_alloc_bnum(mfp, false, bhdr.bh_page_count);
    bhdr.bh_bnum = bnum;
    bhdr.bh_flags = BH_DIRTY;
    if mfp.mf_dirty != MF_DIRTY_YES_NOSYNC {
        mfp.mf_dirty = MF_DIRTY_YES;
    }
    (mfp.insert_bhdr(bhdr), bnum)
}

/// Get existing block `nr` with `page_count` pages.
pub fn mf_get(mfp: &mut Memfile, nr: Blocknr, page_count: u32) -> Option<BhdrId> {
    if nr >= mfp.mf_blocknr_max || nr <= mfp.mf_blocknr_min {
        return None;
    }

    if let Some(hp_id) = mfp.find_bhdr(nr) {
        if mfp.bhdr(hp_id).bh_deferred.is_some() {
            let size = mfp.bhdr(hp_id).bh_page_count as usize * mfp.mf_page_size as usize;
            mfp.bhdr_mut(hp_id).materialize(size);
        }
        if mfp.bhdr(hp_id).bh_data_evicted {
            let page_count = mfp.bhdr(hp_id).bh_page_count;
            let mut bhdr = mf_alloc_bhdr(mfp, nr, page_count, BH_LOCKED);
            if !mf_read(mfp, &mut bhdr) {
                return None;
            }
            let cached = mfp.bhdr_mut(hp_id);
            cached.bh_data = bhdr.bh_data;
            cached.bh_data_evicted = false;
        }
        mfp.bhdr_mut(hp_id).bh_flags |= BH_LOCKED;
        return Some(hp_id);
    }

    if nr < 0 || nr >= mfp.mf_infile_count || page_count == 0 {
        return None;
    }

    let mut bhdr = mf_alloc_bhdr(mfp, nr, page_count, BH_LOCKED);
    if !mf_read(mfp, &mut bhdr) {
        return None;
    }
    Some(mfp.insert_bhdr(bhdr))
}

/// Release the block `hp_id`.
pub fn mf_put(mfp: &mut Memfile, hp_id: BhdrId, dirty: bool, infile: bool) {
    let mut flags = mfp.bhdr(hp_id).bh_flags;

    if (flags & BH_LOCKED) == 0 {
        iemsg(gettext(c"E293: Block was not locked"));
    }
    flags &= !BH_LOCKED;
    if dirty {
        flags |= BH_DIRTY;
        if mfp.mf_dirty != MF_DIRTY_YES_NOSYNC {
            mfp.mf_dirty = MF_DIRTY_YES;
        }
    }
    mfp.bhdr_mut(hp_id).bh_flags = flags;
    if infile {
        let _ = mf_trans_add(mfp, hp_id);
    }
}

/// Signal block as no longer used (may put it in the free list).
pub fn mf_free(mfp: &mut Memfile, hp_id: BhdrId) {
    let Some(bhdr) = mfp.remove_bhdr(hp_id) else {
        return;
    };
    let bnum = bhdr.bh_bnum;
    let page_count = bhdr.bh_page_count;
    if bnum < 0 {
        mfp.mf_neg_count -= 1;
    } else {
        mfp.mf_free_list.push(Bhdr {
            bh_bnum: bnum,
            bh_data: Vec::new(),
            bh_page_count: page_count,
            bh_flags: 0,
            bh_data_evicted: false,
            bh_deferred: None,
        });
    }
}

/// A bounded write buffer, reused for all adjacent runs in a sync.
#[derive(Default)]
struct SwapBatch {
    bytes: Vec<u8>,
    blocks: Vec<BhdrId>,
}

struct SwapSync {
    next: usize,
    end: usize,
    flags: i32,
    status: bool,
    complete: bool,
    batch: SwapBatch,
}

impl SwapSync {
    fn new(mfp: &Memfile, flags: i32) -> Self {
        Self {
            next: 0,
            end: mfp.mf_blocks.len(),
            flags,
            status: true,
            complete: true,
            batch: SwapBatch::default(),
        }
    }

    fn eligible(&self, mfp: &Memfile, hp: &Bhdr) -> bool {
        (self.flags & MFS_ALL != 0 || hp.bh_bnum >= 0)
            && hp.bh_flags & BH_DIRTY != 0
            && (self.status || (hp.bh_bnum >= 0 && hp.bh_bnum < mfp.mf_infile_count))
            && (self.flags & MFS_ZERO == 0 || hp.bh_bnum == 0)
    }

    /// No event polling or error reporting while the caller borrows the cache.
    fn step(
        &mut self,
        mfp: &mut Memfile,
        io: &mut impl SwapIo,
    ) -> Option<Result<(), SwapWriteError>> {
        while self.next < self.end {
            let idx = self.next;
            self.next += 1;
            let Some(hp) = mfp.mf_blocks[idx].as_ref() else {
                continue;
            };
            if !self.eligible(mfp, hp) {
                continue;
            }
            let id = BhdrId(idx);
            if hp.bh_bnum < 0 || hp.bh_bnum > mfp.mf_infile_count {
                return Some(mf_write_block(mfp, id, io, &mut self.batch));
            }

            self.batch.bytes.clear();
            self.batch.blocks.clear();
            let first_bnum = hp.bh_bnum;
            let mut next_bnum = first_bnum;
            let mut slot = idx;
            while let Some(hp) = mfp.mf_blocks[slot].as_ref() {
                if !self.eligible(mfp, hp) || hp.bh_bnum != next_bnum {
                    break;
                }
                let size = mfp.mf_page_size as usize * hp.bh_page_count as usize;
                if !self.batch.bytes.is_empty()
                    && self.batch.bytes.len() + size > SWAP_WRITE_BATCH_SIZE
                {
                    break;
                }
                hp.append_bytes(&mut self.batch.bytes, size);
                self.batch.blocks.push(BhdrId(slot));
                next_bnum += i64::from(hp.bh_page_count);
                slot += 1;
                if slot == self.end {
                    break;
                }
            }
            self.next = slot;
            let result = mf_write_bytes(mfp, io, first_bnum, &self.batch.bytes);
            if result.is_ok() {
                for &id in &self.batch.blocks {
                    mfp.bhdr_mut(id).written();
                }
                mfp.mf_infile_count = mfp.mf_infile_count.max(next_bnum);
            }
            return Some(result);
        }
        None
    }

    fn finish(&self, mfp: &mut Memfile) {
        // Preserve the existing automatic-sync policy after an I/O error.
        // Failed blocks themselves remain dirty for a later explicit retry.
        if self.flags & MFS_ZERO == 0 && (self.complete || !self.status) {
            mfp.mf_dirty = MF_DIRTY_NO;
        }
    }
}

/// Sync memory file to disk, releasing the cache borrow before input/event polling.
pub fn mf_sync(buf: &FileBuf, flags: i32) -> bool {
    mf_sync_with(buf, flags, &mut NativeSwapIo, || {
        if flags & MFS_STOP != 0 {
            os_char_avail()
        } else {
            os_breakcheck();
            false
        }
    })
}

fn mf_sync_with(
    buf: &FileBuf,
    flags: i32,
    io: &mut impl SwapIo,
    mut poll: impl FnMut() -> bool,
) -> bool {
    let Some((identity, mut revision, mut sync)) = buf.b_ml.mfp_opt().and_then(|mut mfp| {
        if mfp.mf_fd < 0 {
            mfp.mf_dirty = MF_DIRTY_NO;
            None
        } else {
            Some((
                mfp.identity.clone(),
                mfp.revision,
                SwapSync::new(&mfp, flags),
            ))
        }
    }) else {
        return false;
    };
    let got_int_save = input_state().got_int.replace(false);
    loop {
        let result = {
            let Some(mut mfp) = buf.b_ml.mfp_opt() else {
                sync.status = false;
                break;
            };
            if !std::rc::Rc::ptr_eq(&identity, &mfp.identity)
                || revision != mfp.revision
                || (mfp.mf_fd < 0 && !mfp.mf_reopen)
            {
                // A callback replaced, edited, closed, or recursively synced the cache.
                // Its dirty state belongs to that operation, not to this cursor.
                sync.status = false;
                break;
            }
            let result = sync.step(&mut mfp, io);
            revision = mfp.revision;
            result
        };
        let Some(result) = result else { break };
        match result {
            Ok(()) => workspace_state().did_swapwrite_msg.set(false),
            Err(err) => {
                err.report();
                if !sync.status {
                    sync.complete = false;
                    break;
                }
                sync.status = false;
            }
        }
        if poll() || input_state().got_int.get() {
            sync.complete = false;
            break;
        }
    }
    if let Some(mut mfp) = buf.b_ml.mfp_opt()
        && std::rc::Rc::ptr_eq(&identity, &mfp.identity)
        && revision == mfp.revision
    {
        sync.finish(&mut mfp);
        if flags & MFS_FLUSH != 0 && os_fsync(mfp.mf_fd) != 0 {
            sync.status = false;
        }
    }
    input_state()
        .got_int
        .set(input_state().got_int.get() | got_int_save);
    sync.status
}

/// Set dirty flag for all blocks in memory file with a positive block number.
pub fn mf_set_dirty(mfp: &mut Memfile) {
    mfp.revision = mfp.revision.wrapping_add(1);
    for hp in mfp.mf_blocks.iter_mut().flatten() {
        if hp.bh_bnum > 0 {
            hp.bh_flags |= BH_DIRTY;
        }
    }
    mfp.mf_dirty = MF_DIRTY_YES;
}

fn mf_restore_evicted_blocks(mfp: &mut Memfile) -> bool {
    let evicted_blocks: Vec<(Blocknr, u32)> = mfp
        .mf_blocks
        .iter()
        .flatten()
        .filter(|bhdr| bhdr.bh_data_evicted)
        .map(|bhdr| (bhdr.bh_bnum, bhdr.bh_page_count))
        .collect();

    for (bnum, page_count) in evicted_blocks {
        let Some(hp_id) = mf_get(mfp, bnum, page_count) else {
            return false;
        };
        mf_put(mfp, hp_id, false, false);
    }
    true
}

/// Release clean block payloads that are backed by the swap file.
///
/// Keep block headers and IDs resident: Memline chunks retain IDs for their serialized blocks.
pub fn mf_release_clean_blocks(mfp: &mut Memfile) -> usize {
    if mfp.mf_fd < 0 {
        return 0;
    }

    let mut released = 0;
    for bhdr in mfp.mf_blocks.iter_mut().flatten() {
        let Some(end) = bhdr.bh_bnum.checked_add(i64::from(bhdr.bh_page_count)) else {
            continue;
        };
        if bhdr.bh_bnum <= 1
            || end > mfp.mf_infile_count
            || bhdr.bh_page_count == 0
            || bhdr.bh_data.is_empty()
            || bhdr.bh_flags & (BH_DIRTY | BH_LOCKED) != 0
            || bhdr.bh_data_evicted
        {
            continue;
        }

        bhdr.bh_data = Vec::new();
        bhdr.bh_data_evicted = true;
        released += 1;
    }

    released
}

/// Release as many blocks as possible.
pub fn mf_release_all() -> bool {
    let mut retval = false;

    for buf in for_all_buffers_ptr() {
        if buf.b_ml.mfp_opt().is_some_and(|mfp| mfp.mf_fd < 0) && buf.b_may_swap.get() {
            ml_open_file(&buf);
        }
        let mut batch = SwapBatch::default();
        let error = if let Some(mut mfp) = buf.b_ml.mfp_opt()
            && mfp.mf_fd >= 0
        {
            let blocks: Vec<BhdrId> = mfp.mf_hash.values().copied().collect();
            let mut error = None;
            for id in blocks {
                let flags = mfp.bhdr(id).bh_flags;
                if flags & BH_LOCKED != 0 {
                    continue;
                }
                if flags & BH_DIRTY != 0
                    && let Err(err) = mf_write_block(&mut mfp, id, &mut NativeSwapIo, &mut batch)
                {
                    error.get_or_insert(err);
                    continue;
                }
                let _ = mfp.remove_bhdr(id);
                retval = true;
            }
            error
        } else {
            None
        };
        if let Some(error) = error {
            error.report();
        }
    }

    retval
}

fn mf_alloc_bhdr(mfp: &mut Memfile, bnum: Blocknr, page_count: u32, flags: u32) -> Bhdr {
    let len = (mfp.mf_page_size as usize) * (page_count as usize);
    Bhdr {
        bh_bnum: bnum,
        bh_data: vec![0u8; len],
        bh_page_count: page_count,
        bh_flags: flags,
        bh_data_evicted: false,
        bh_deferred: None,
    }
}

fn mf_read(mfp: &mut Memfile, hp: &mut Bhdr) -> bool {
    if mfp.mf_fd < 0 {
        return false;
    }

    let page_size = mfp.mf_page_size;
    let offset = i64::from(page_size).wrapping_mul(hp.bh_bnum);
    if vim_lseek(mfp.mf_fd, offset, SEEK_SET) != offset {
        perror_msg(c"E294: Seek error in swap file read");
        return false;
    }
    assert!(hp.bh_page_count <= u32::MAX / page_size);
    let size = (page_size * hp.bh_page_count) as usize;
    let nread = read_eintr(mfp.mf_fd, &mut hp.data_slice_mut()[..size]);
    if (nread as usize) != size {
        perror_msg(c"E295: Read error in swap file");
        return false;
    }

    true
}

#[derive(Debug, PartialEq, Eq)]
enum SwapWriteError {
    Seek(i32),
    Write,
}

impl SwapWriteError {
    fn report(self) {
        match self {
            Self::Seek(errno) => {
                let _ = semsg!(
                    c"%s: %s",
                    gettext(c"E296: Seek error in swap file write"),
                    strerror(errno)
                );
            }
            Self::Write => {
                if !workspace_state().did_swapwrite_msg.replace(true) {
                    emsg(gettext(c"E297: Write error in swap file"));
                }
            }
        }
    }
}

// Keep the production retry/commit policy testable with short writes and ENOSPC.
trait SwapIo {
    fn seek(&mut self, fd: i32, offset: i64) -> Result<(), i32>;
    fn write(&mut self, fd: i32, data: &[u8]) -> isize;
    fn reopen(&mut self, fd: i32, name: &std::ffi::CStr, flags: i32) -> i32;
}

struct NativeSwapIo;
impl SwapIo for NativeSwapIo {
    fn seek(&mut self, fd: i32, offset: i64) -> Result<(), i32> {
        if vim_lseek(fd, offset, SEEK_SET) == offset {
            Ok(())
        } else {
            Err(std::io::Error::last_os_error().raw_os_error().unwrap_or(0))
        }
    }
    fn write(&mut self, fd: i32, data: &[u8]) -> isize {
        write_eintr(fd, data)
    }
    fn reopen(&mut self, fd: i32, name: &std::ffi::CStr, flags: i32) -> i32 {
        if fd >= 0 {
            let _ = close(fd);
        }
        os_open(name, flags, S_IREAD | S_IWRITE)
    }
}

fn mf_write_bytes(
    mfp: &mut Memfile,
    io: &mut impl SwapIo,
    bnum: Blocknr,
    data: &[u8],
) -> Result<(), SwapWriteError> {
    if mfp.mf_fd < 0 && !mfp.mf_reopen {
        return Err(SwapWriteError::Write);
    }
    let offset = i64::from(mfp.mf_page_size).wrapping_mul(bnum);
    for attempt in 0..2 {
        if mfp.mf_fd >= 0 {
            // Polling can seek this descriptor, so each batch establishes its offset.
            io.seek(mfp.mf_fd, offset).map_err(SwapWriteError::Seek)?;
            if io.write(mfp.mf_fd, data) == data.len() as isize {
                return Ok(());
            }
        }
        if attempt == 0 {
            let Some(name) = mfp.mf_fname.as_deref() else {
                return Err(SwapWriteError::Write);
            };
            mfp.mf_fd = io.reopen(mfp.mf_fd, name, mfp.mf_flags);
            mfp.mf_reopen = mfp.mf_fd < 0;
            if mfp.mf_reopen {
                break;
            }
        }
    }
    Err(SwapWriteError::Write)
}

/// Preserve the existing hole-filling and negative-block translation policy.
fn mf_write_block(
    mfp: &mut Memfile,
    hp_id: BhdrId,
    io: &mut impl SwapIo,
    batch: &mut SwapBatch,
) -> Result<(), SwapWriteError> {
    if mfp.bhdr(hp_id).bh_bnum < 0 && !mf_trans_add(mfp, hp_id) {
        return Err(SwapWriteError::Write);
    }
    loop {
        let target = mfp.bhdr(hp_id).bh_bnum;
        let (nr, id) = if target > mfp.mf_infile_count {
            (mfp.mf_infile_count, mfp.find_bhdr(mfp.mf_infile_count))
        } else {
            (target, Some(hp_id))
        };
        let pages = id.map_or(1, |id| mfp.bhdr(id).bh_page_count);
        let size = mfp.mf_page_size as usize * pages as usize;
        batch.bytes.clear();
        let source = mfp.bhdr(id.unwrap_or(hp_id));
        // A filler page can be the prefix of an oversized target block.
        source.append_bytes(
            &mut batch.bytes,
            mfp.mf_page_size as usize * source.bh_page_count as usize,
        );
        batch.bytes.truncate(size);
        mf_write_bytes(mfp, io, nr, &batch.bytes)?;
        if let Some(id) = id {
            mfp.bhdr_mut(id).written();
        }
        mfp.mf_infile_count = mfp.mf_infile_count.max(nr + i64::from(pages));
        if nr == target {
            return Ok(());
        }
    }
}

fn mf_trans_add(mfp: &mut Memfile, hp_id: BhdrId) -> bool {
    let old_bnum = mfp.bhdr(hp_id).bh_bnum;
    if old_bnum >= 0 {
        return true;
    }

    let page_count = mfp.bhdr(hp_id).bh_page_count;
    let new_bnum: Blocknr = if let Some(freep) = mfp.mf_free_list.last_mut()
        && freep.bh_page_count >= page_count
    {
        let bnum = freep.bh_bnum;
        if freep.bh_page_count > page_count {
            freep.bh_bnum += i64::from(page_count);
            freep.bh_page_count -= page_count;
        } else {
            let _ = mfp.mf_free_list.pop();
        }
        bnum
    } else {
        let bnum = mfp.mf_blocknr_max;
        mfp.mf_blocknr_max += i64::from(page_count);
        bnum
    };

    mfp.mf_hash.remove(&old_bnum);
    mfp.bhdr_mut(hp_id).bh_bnum = new_bnum;
    mfp.mf_hash.insert(new_bnum, hp_id);

    mfp.mf_trans.insert(old_bnum, new_bnum);

    true
}

/// Lookup translation from trans list and delete the entry.
#[cfg(test)]
pub fn mf_trans_del(mfp: &mut Memfile, old_nr: Blocknr) -> Blocknr {
    let Some(new_bnum) = mfp.mf_trans.remove(&old_nr) else {
        return old_nr;
    };

    mfp.mf_neg_count -= 1;

    new_bnum
}

/// Frees `mf_fname` and `mf_ffname`.
pub fn mf_free_fnames(mfp: &mut Memfile) {
    mfp.mf_fname = None;
    mfp.mf_ffname = None;
}

/// Set the simple file name and the full file name of memfile's swapfile.
pub fn mf_set_fnames(mfp: &mut Memfile, fname: std::ffi::CString) {
    mfp.mf_ffname = FullName_save(Some(fname.as_bytes()), false);
    mfp.mf_fname = Some(fname);
}

/// Make name of memfile's swapfile a full path.
pub fn mf_fullname(mut mfp: Option<&mut Memfile>) {
    if mfp.is_none() {
        return;
    }
    {
        if mfp.as_deref_mut().unwrap().mf_fname.is_none()
            || mfp.as_deref_mut().unwrap().mf_ffname.is_none()
        {
            return;
        }

        mfp.unwrap().mf_fname = mfp.as_deref_mut().unwrap().mf_ffname.take();
    }
}

fn mf_do_open(mfp: &mut Memfile, fname: std::ffi::CString, mut flags: i32) -> bool {
    mfp.revision = mfp.revision.wrapping_add(1);
    mf_set_fnames(mfp, fname);
    let fname_cstr = mfp.mf_fname.clone().unwrap();

    {
        let mut file_info = FileInfo::new();
        if (flags & O_CREAT) != 0 && os_fileinfo_link(&fname_cstr, &mut file_info) {
            mfp.mf_fd = -1;
            emsg(gettext(c"E300: Swap file already exists (symlink attack?)"));
        } else {
            flags |= O_NOFOLLOW;
            mfp.mf_flags = flags;
            mfp.mf_fd = os_open(&fname_cstr, flags, S_IREAD | S_IWRITE);
        }
    }

    if mfp.mf_fd < 0 {
        mf_free_fnames(mfp);
        return false;
    }

    os_set_cloexec(mfp.mf_fd);

    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sync_file(mfp: &mut Memfile) {
        let mut sync = SwapSync::new(mfp, 0);
        while let Some(result) = sync.step(mfp, &mut NativeSwapIo) {
            result.unwrap();
        }
        sync.finish(mfp);
    }

    #[derive(Default)]
    struct FakeSwapIo {
        offset: usize,
        disk: Vec<u8>,
        writes: Vec<(usize, usize)>,
        short_writes: std::collections::VecDeque<usize>,
        reopens: usize,
        seek_error: bool,
    }

    impl SwapIo for FakeSwapIo {
        fn seek(&mut self, _: i32, offset: i64) -> Result<(), i32> {
            if self.seek_error {
                return Err(5);
            }
            self.offset = offset as usize;
            Ok(())
        }
        fn write(&mut self, _: i32, data: &[u8]) -> isize {
            self.writes.push((self.offset, data.len()));
            let len = self
                .short_writes
                .pop_front()
                .unwrap_or(data.len())
                .min(data.len());
            self.disk.resize(self.disk.len().max(self.offset + len), 0);
            self.disk[self.offset..self.offset + len].copy_from_slice(&data[..len]);
            self.offset += len;
            len as isize
        }
        fn reopen(&mut self, _: i32, _: &std::ffi::CStr, _: i32) -> i32 {
            self.reopens += 1;
            42
        }
    }

    fn dirty_file(pages: usize) -> Box<Memfile> {
        let mut mfp = mf_open(None, 0).unwrap();
        mfp.mf_fd = 42; // FakeSwapIo only; never passed to the native driver.
        mfp.mf_fname = Some(c"test-swap".into());
        for i in 0..pages {
            let id = mf_new(&mut mfp, false, 1);
            mfp.bhdr_mut(id).bh_data.fill((i % 251) as u8);
            mf_put(&mut mfp, id, true, false);
        }
        mfp
    }

    #[test]
    fn swap_batches_respect_size_zero_flag_and_slot_gaps() {
        let mut mfp = dirty_file(600);
        let mut io = FakeSwapIo::default();
        let mut sync = SwapSync::new(&mfp, MFS_ZERO);
        while let Some(result) = sync.step(&mut mfp, &mut io) {
            result.unwrap();
        }
        sync.finish(&mut mfp);
        assert_eq!(io.writes, [(0, 4096)]);
        assert_eq!(mfp.mf_dirty, MF_DIRTY_YES);
        // Keep the page in the file but remove its cache slot.
        mfp.mf_infile_count = 600;
        let _ = mfp.remove_bhdr(BhdrId(100));
        let mut sync = SwapSync::new(&mfp, 0);
        while let Some(result) = sync.step(&mut mfp, &mut io) {
            result.unwrap();
        }
        sync.finish(&mut mfp);
        assert_eq!(
            io.writes,
            [
                (0, 4096),
                (4096, 99 * 4096),
                (101 * 4096, 256 * 4096),
                (357 * 4096, 243 * 4096)
            ]
        );
        for i in [1, 99, 101, 356, 357, 599] {
            assert!(
                io.disk[i * 4096..(i + 1) * 4096]
                    .iter()
                    .all(|&b| b == (i % 251) as u8)
            );
        }
        assert_eq!(mfp.mf_dirty, MF_DIRTY_NO);
    }

    #[test]
    fn failed_batch_retains_dirty_pages_and_retries_from_original_offset() {
        let mut mfp = dirty_file(4);
        let mut io = FakeSwapIo::default();
        io.short_writes.extend([5000, 6000]);
        let mut sync = SwapSync::new(&mfp, 0);
        assert_eq!(
            sync.step(&mut mfp, &mut io),
            Some(Err(SwapWriteError::Write))
        );
        assert_eq!(mfp.mf_infile_count, 0);
        assert!(
            mfp.mf_blocks
                .iter()
                .flatten()
                .all(|hp| hp.bh_flags & BH_DIRTY != 0)
        );
        assert_eq!(io.writes, [(0, 16384), (0, 16384)]);
        assert_eq!(io.reopens, 1);
        sync.status = false;
        sync.finish(&mut mfp);
        // Automatic retry scheduling is unchanged, but explicit sync still
        // finds the failed blocks by their retained BH_DIRTY flags.
        assert_eq!(mfp.mf_dirty, MF_DIRTY_NO);
        let mut sync = SwapSync::new(&mfp, 0);
        io.short_writes.push_back(8000);
        assert_eq!(sync.step(&mut mfp, &mut io), Some(Ok(())));
        assert_eq!(mfp.mf_infile_count, 4);
        assert!(
            mfp.mf_blocks
                .iter()
                .flatten()
                .all(|hp| hp.bh_flags & BH_DIRTY == 0)
        );
        assert_eq!(io.writes[2..], [(0, 16384), (0, 16384)]);
        for i in 0..4 {
            assert!(
                io.disk[i * 4096..(i + 1) * 4096]
                    .iter()
                    .all(|&b| b == i as u8)
            );
        }
        mf_set_dirty(&mut mfp);
        io.seek_error = true;
        let mut sync = SwapSync::new(&mfp, 0);
        assert_eq!(
            sync.step(&mut mfp, &mut io),
            Some(Err(SwapWriteError::Seek(5)))
        );
        assert_ne!(mfp.bhdr(BhdrId(1)).bh_flags & BH_DIRTY, 0);
    }

    #[test]
    fn swap_batches_keep_negative_translation_and_hole_filling() {
        let mut mfp = dirty_file(3);
        // Move the first slot to the end so it has to fill the gap first.
        let mut first = mfp.remove_bhdr(BhdrId(0)).unwrap();
        first.bh_bnum = 3;
        mfp.mf_blocknr_max = 4;
        mfp.insert_bhdr(first);
        let neg = mf_new(&mut mfp, true, 2);
        mf_put(&mut mfp, neg, true, false);
        let mut io = FakeSwapIo::default();
        let mut sync = SwapSync::new(&mfp, MFS_ALL);
        while let Some(result) = sync.step(&mut mfp, &mut io) {
            result.unwrap();
        }
        assert_eq!(mfp.bhdr(neg).bh_bnum, 4);
        assert_eq!(mfp.mf_infile_count, 6);
        assert_eq!(
            io.writes,
            [
                (0, 4096),
                (4096, 4096),
                (8192, 4096),
                (12288, 4096),
                (16384, 8192)
            ]
        );
    }

    #[test]
    fn swap_sync_releases_borrows_and_stops_on_interrupt_or_reentry() {
        let _editor = crate::main_init::test_editor();
        let buf = curbuf();
        let original = buf.b_ml.ml_mfp.replace(Some(dirty_file(600)));
        let mut io = FakeSwapIo::default();
        assert!(mf_sync_with(&buf, MFS_STOP, &mut io, || {
            assert!(buf.b_ml.mfp_ref().is_some());
            true
        }));
        assert_eq!(io.writes.len(), 1);
        assert_eq!(buf.b_ml.mfp_ref().unwrap().mf_dirty, MF_DIRTY_YES);
        assert!(!mf_sync_with(&buf, 0, &mut io, || {
            // Mutation/replacement is allowed here; the old cursor must stop.
            buf.b_ml.ml_mfp.replace(Some(dirty_file(4)));
            false
        }));
        assert_eq!(io.writes.len(), 2);
        assert_eq!(buf.b_ml.mfp_ref().unwrap().mf_infile_count, 0);
        assert!(!mf_sync_with(&buf, 0, &mut io, || {
            mf_set_dirty(&mut buf.b_ml.mfp_mut());
            false
        }));
        assert_eq!(buf.b_ml.mfp_ref().unwrap().mf_dirty, MF_DIRTY_YES);
        buf.b_ml.ml_mfp.replace(original);
    }

    #[test]
    fn memory_only_memfile_allocates_gets_puts_and_frees_blocks() {
        let mut mfp_box = mf_open(None, 0).expect("mf_open failed");
        let mfp = &mut *mfp_box;
        assert_eq!(mfp.mf_page_size, 4096);

        let hp1 = mf_new(mfp, true, 1);
        assert_eq!(mfp.bhdr(hp1).bh_bnum, -1);
        mf_put(&mut *mfp, hp1, true, true);
        assert_eq!(mf_trans_del(mfp, -1), 0);

        let hp2 = mf_get(mfp, 0, 1).expect("mf_get failed");
        assert_eq!(hp1, hp2);
        mf_put(&mut *mfp, hp2, false, false);
        mf_free(mfp, hp2);

        mf_close(Some(mfp_box), false);
    }

    #[test]
    fn mf_hash_inserts_expands_removes_and_frees_50000_items() {
        const TEST_COUNT: usize = 50_000;
        const fn index_to_key(i: usize) -> Blocknr {
            (i as Blocknr) ^ 15167
        }

        let mut mfp = mf_open(None, 0).expect("mf_open failed");

        for i in 0..TEST_COUNT {
            assert_eq!(mfp.mf_hash.len(), i);
            let key = index_to_key(i);
            assert!(mfp.find_bhdr(key).is_none());

            let bhdr = Bhdr {
                bh_bnum: key,
                bh_data: Vec::new(),
                bh_page_count: 1,
                bh_flags: 0,
                bh_data_evicted: false,
                bh_deferred: None,
            };
            let id = mfp.insert_bhdr(bhdr);
            assert_eq!(Some(id), mfp.find_bhdr(key));
        }

        for i in 0..TEST_COUNT {
            let key = index_to_key(i);
            let id = mfp.find_bhdr(key).unwrap();
            assert_eq!(mfp.bhdr(id).bh_bnum, key);
        }

        for i in 0..TEST_COUNT {
            if i % 100 < 70 {
                let key = index_to_key(i);
                let id = mfp.find_bhdr(key).unwrap();
                assert_eq!(mfp.bhdr(id).bh_bnum, key);

                let removed = mfp.remove_bhdr(id).unwrap();
                assert!(mfp.find_bhdr(key).is_none());

                let new_id = mfp.insert_bhdr(removed);
                assert_eq!(id, new_id);
                assert_eq!(Some(id), mfp.find_bhdr(key));

                let _ = mfp.remove_bhdr(id);
                assert!(mfp.find_bhdr(key).is_none());
            }
        }

        for i in 0..TEST_COUNT {
            let key = index_to_key(i);
            if i % 100 < 70 {
                assert!(mfp.find_bhdr(key).is_none());
            } else {
                let id = mfp.find_bhdr(key).unwrap();
                assert_eq!(mfp.bhdr(id).bh_bnum, key);
            }
        }
    }

    #[test]
    fn clean_swap_block_payloads_are_evicted_and_reloaded_on_demand() {
        let _editor = crate::main_init::test_editor();
        static NEXT_TEST_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

        let path = std::env::temp_dir().join(format!(
            "nero-memfile-eviction-{}-{}.swp",
            std::process::id(),
            NEXT_TEST_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        ));
        let fname = std::ffi::CString::new(path.to_string_lossy().as_bytes()).unwrap();
        let mut mfp = mf_open(Some(fname), O_CREAT | O_TRUNC | O_RDWR).expect("mf_open failed");

        let block0 = mf_new(&mut mfp, false, 1);
        let block1 = mf_new(&mut mfp, false, 1);
        let data_block = mf_new(&mut mfp, false, 2);
        let mut expected: Vec<u8> = (0..(mfp.mf_page_size as usize * 2))
            .map(|i| (i % 251) as u8)
            .collect();
        mfp.bhdr_mut(data_block).bh_data.copy_from_slice(&expected);
        let data_bnum = mfp.bhdr(data_block).bh_bnum;

        sync_file(&mut mfp);
        assert_eq!(mf_release_clean_blocks(&mut mfp), 0); // Locked pages stay resident.
        mf_put(&mut mfp, block0, false, false);
        mf_put(&mut mfp, block1, false, false);
        mf_put(&mut mfp, data_block, false, false);

        assert_eq!(mf_release_clean_blocks(&mut mfp), 1);
        assert!(mfp.bhdr(data_block).bh_data_evicted);
        assert!(mfp.bhdr(data_block).bh_data.is_empty());

        let reloaded = mf_get(&mut mfp, data_bnum, 2).expect("mf_get failed");
        assert_eq!(reloaded, data_block);
        assert!(!mfp.bhdr(reloaded).bh_data_evicted);
        assert_eq!(mfp.bhdr(reloaded).bh_data, expected);

        let changed_byte = expected[0] ^ 0xff;
        mfp.bhdr_mut(reloaded).bh_data[0] = changed_byte;
        expected[0] = changed_byte;
        mf_put(&mut mfp, reloaded, true, false);
        sync_file(&mut mfp);
        assert_eq!(mf_release_clean_blocks(&mut mfp), 1);
        assert!(mfp.bhdr(reloaded).bh_data_evicted);

        let reloaded_again = mf_get(&mut mfp, data_bnum, 2).expect("mf_get failed");
        assert_eq!(reloaded_again, data_block);
        assert_eq!(mfp.bhdr(reloaded_again).bh_data, expected);
        mf_put(&mut mfp, reloaded_again, false, false);

        mf_close(Some(mfp), true);
        assert!(!path.exists());
    }
}
