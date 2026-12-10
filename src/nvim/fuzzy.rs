//! Fuzzy matching algorithm and functions (`src/nvim/fuzzy.c`).
#![forbid(unsafe_code)]

use crate::buffer::{FileBuf, VAR_FIXED};
use crate::charset::{ascii_isalnum, ascii_iswhite};
use crate::cursor::{CursorPos, equalpos};
use crate::errors::{E_INVARG_NVAL, E_INVARG2, E_INVARGVAL, E_LISTARG};
use crate::eval::callback_call;
use crate::eval::fs::K_LIST_LEN_UNKNOWN;
use crate::eval::typval::{
    Callback, EvalFuncData, TvList, TvValue, TypVal, VAR_UNLOCKED, VarType, callback_free,
    tv_check_for_nonnull_dict_arg, tv_clear, tv_dict_find_opt, tv_dict_get_callback,
    tv_dict_get_string, tv_dict_has_key, tv_dict_unref, tv_get_number_chk, tv_get_string,
    tv_list_alloc, tv_list_alloc_ret, tv_list_append_list, tv_list_append_number,
    tv_list_append_tv, tv_list_len, tv_list_set_lock,
};
use crate::eval::vars::tv_list_locked;
use crate::globals::*;
use crate::insexpand::ctrl_x_mode_whole_line;
use crate::mbyte::{CaseMap, CharClasses, cluster_indices};
use crate::message::semsg;
use crate::option_vars::*;
use crate::parallel;
use crate::search::FORWARD;
use std::ffi::{CStr, CString};
use std::ops::Range;

pub const FUZZY_MATCH_MAX_LEN: usize = 1024;
pub const FUZZY_SCORE_NONE: i32 = i32::MIN;

const MATCH_MAX_LEN: usize = FUZZY_MATCH_MAX_LEN;
const SCORE_MAX: f64 = f64::INFINITY;
const SCORE_MIN: f64 = f64::NEG_INFINITY;
const SCORE_SCALE: f64 = 1000.0;

const SCORE_GAP_LEADING: f64 = -0.005;
const SCORE_GAP_TRAILING: f64 = -0.005;
const SCORE_GAP_INNER: f64 = -0.01;
const SCORE_MATCH_CONSECUTIVE: f64 = 1.0;
const SCORE_MATCH_SLASH: f64 = 0.9;
const SCORE_MATCH_WORD: f64 = 0.8;
const SCORE_MATCH_CAPITAL: f64 = 0.7;
const SCORE_MATCH_DOT: f64 = 0.6;

const K_CALLBACK_NONE: i32 = 0;

#[derive(Clone)]
pub struct FuzmatchStr {
    pub idx: i32,
    pub str_cstr: CString,
    pub score: i32,
}

struct FuzzyItem {
    idx: i32,
    item: crate::eval::typval::ListitemId,
    score: i32,
    matchpos: Vec<i64>,
    exact_match: bool,
}

struct MatchStruct {
    needle_len: usize,
    haystack_len: usize,
    lower_needle: [i32; MATCH_MAX_LEN],
    lower_haystack: [i32; MATCH_MAX_LEN],
    match_bonus: [f64; MATCH_MAX_LEN],
}

struct FuzzyScratch {
    match_st: MatchStruct,
    d_table: Vec<f64>,
    m_table: Vec<f64>,
}

thread_local! {
    static FUZZY_SCRATCH: std::cell::RefCell<Box<FuzzyScratch>> = std::cell::RefCell::new(Box::new(FuzzyScratch {
        match_st: MatchStruct {
            needle_len: 0,
            haystack_len: 0,
            lower_needle: [0; MATCH_MAX_LEN],
            lower_haystack: [0; MATCH_MAX_LEN],
            match_bonus: [0.0; MATCH_MAX_LEN],
        },
        d_table: Vec::new(),
        m_table: Vec::new(),
    }));
}

/// The options fuzzy matching reads: the 'iskeyword' table of the current buffer, which
/// decides where words start, and 'casemap'. A value captured on the main thread lets a worker
/// thread match as the main thread does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FuzzyEnv {
    iskeyword: [u64; 4],
    casemap: CaseMap,
}

impl FuzzyEnv {
    /// The current options.
    pub(crate) fn current() -> Self {
        Self {
            iskeyword: workspace_state()
                .curbuf
                .with(|b| b.opt().map_or([0; 4], |b| b.b_chartab.get())),
            casemap: CaseMap::current(),
        }
    }

    /// Fuzzy match `pat_bytes` in `str_bytes` (`fuzzy_match`).
    ///
    /// Returns the match score, or `None` if the pattern does not match. The position of each
    /// matched pattern character is stored in `matches`, whose length limits how many are
    /// kept.
    pub(crate) fn fuzzy_match(
        &self,
        str_bytes: &[u8],
        pat_bytes: &[u8],
        matchseq: bool,
        matches: &mut [u32],
    ) -> Option<i32> {
        self.score_words(str_bytes, pat_bytes, matchseq, Some(matches))
            .map(|(score, _)| score)
    }

    /// The byte range of a fuzzy `:vimgrep` match in `text`: from the first character the
    /// first word matched, which is the jump location, to the end of the furthest character
    /// any word matched. Words can match out of order. `positions` is scratch space.
    pub(crate) fn vimgrep_span(
        &self,
        text: &[u8],
        pattern: &[u8],
        positions: &mut [u32; FUZZY_MATCH_MAX_LEN],
    ) -> Option<Range<usize>> {
        let (_, count) = self.score_words(text, pattern, false, Some(positions))?;
        let first = positions[0] as usize;
        let last = *positions[..count].iter().max()? as usize;
        let mut chars = cluster_indices(text);
        let (start, _) = chars.nth(first)?;
        let end = chars.nth(last - first).map_or(text.len(), |(byte, _)| byte);
        Some(start..end)
    }

    /// Returns the score [`Self::fuzzy_match`] gives with room for [`FUZZY_MATCH_MAX_LEN`]
    /// positions, without finding the positions.
    fn fuzzy_score(&self, str_bytes: &[u8], pat_bytes: &[u8], matchseq: bool) -> Option<i32> {
        self.score_words(str_bytes, pat_bytes, matchseq, None)
            .map(|(score, _)| score)
    }

    /// Scores the words of `pat_bytes` matched one after another in `str_bytes`. With
    /// `positions`, the position of each matched pattern character is stored in it, and its
    /// length limits how many are kept; otherwise the limit is [`FUZZY_MATCH_MAX_LEN`].
    /// Returns the score and the number of positions used.
    fn score_words(
        &self,
        str_bytes: &[u8],
        pat_bytes: &[u8],
        matchseq: bool,
        mut positions: Option<&mut [u32]>,
    ) -> Option<(i32, usize)> {
        let max_matches = positions
            .as_deref()
            .map_or(FUZZY_MATCH_MAX_LEN, <[u32]>::len);
        let mut num_matches = 0;
        let mut total_score: i32 = 0;

        for word in pattern_words(pat_bytes, matchseq) {
            // Every character of the word takes one of the positions, so bail out if they
            // won't fit.
            let word_chars = cluster_indices(word).count().min(max_matches);
            if num_matches > max_matches - word_chars {
                return None;
            }

            if !self.has_match(word, str_bytes) {
                return None;
            }
            let word_positions = positions.as_deref_mut().map(|p| &mut p[num_matches..]);
            let fzy_score = self.match_positions(word, str_bytes, word_positions);
            if fzy_score == SCORE_MIN {
                return None;
            }
            let score = if fzy_score == SCORE_MAX {
                i32::MAX
            } else if fzy_score < 0.0 {
                (fzy_score * SCORE_SCALE - 0.5).ceil() as i32
            } else {
                (fzy_score * SCORE_SCALE + 0.5).floor() as i32
            };

            // Saturate short of FUZZY_SCORE_NONE, which callers use for "no match".
            total_score = total_score.saturating_add(score).max(FUZZY_SCORE_NONE + 1);

            num_matches += word_chars;
            if num_matches >= max_matches {
                break;
            }
        }

        (num_matches != 0).then_some((total_score, num_matches))
    }

    /// Returns whether every word of `pat` can match `text`; a quick test that rejects most
    /// texts [`Self::fuzzy_match`] would not match.
    fn has_all_words(&self, text: &[u8], pat: &[u8], matchseq: bool) -> bool {
        let mut words = pattern_words(pat, matchseq);
        words.next().is_some_and(|word| self.has_match(word, text))
            && words.all(|word| self.has_match(word, text))
    }

    /// Returns whether the characters of `needle` occur in `haystack` in order. A character
    /// of `needle` also matches its upper-case form.
    fn has_match(&self, needle: &[u8], haystack: &[u8]) -> bool {
        let mut haystack_chars = cluster_indices(haystack);
        let mut occurs =
            |(_, n): (usize, i32)| haystack_chars.find_char(n, self.fold_upper(n)).is_some();
        let mut needle_chars = cluster_indices(needle);
        needle_chars.next().is_some_and(&mut occurs) && needle_chars.all(occurs)
    }

    /// The bonus for matching `c` after `last_c` in the text.
    #[inline]
    fn bonus(&self, last_c: i32, c: i32) -> f64 {
        if ascii_isalnum(c) || crate::charset::vim_iswordc_tab(c, &self.iskeyword) {
            if last_c == (b'/' as i32) {
                return SCORE_MATCH_SLASH;
            }
            if last_c == (b'-' as i32) || last_c == (b'_' as i32) || last_c == (b' ' as i32) {
                return SCORE_MATCH_WORD;
            }
            if last_c == (b'.' as i32) {
                return SCORE_MATCH_DOT;
            }
            if self.casemap.is_upper(c) && self.casemap.is_lower(last_c) {
                return SCORE_MATCH_CAPITAL;
            }
        }
        0.0
    }

    fn setup_match_struct(&self, match_st: &mut MatchStruct, needle: &[u8], haystack: &[u8]) {
        let mut needle_len = 0;
        for (lower, (_, c)) in match_st
            .lower_needle
            .iter_mut()
            .zip(cluster_indices(needle))
        {
            *lower = self.fold_lower(c);
            needle_len += 1;
        }
        match_st.needle_len = needle_len;

        let mut haystack_len = 0;
        let mut prev_c = i32::from(b'/');
        let slots = match_st
            .lower_haystack
            .iter_mut()
            .zip(&mut match_st.match_bonus);
        for ((lower, bonus), (_, c)) in slots.zip(cluster_indices(haystack)) {
            *lower = self.fold_lower(c);
            *bonus = self.bonus(prev_c, c);
            prev_c = c;
            haystack_len += 1;
        }
        match_st.haystack_len = haystack_len;
    }

    /// Returns the fzy score of `needle` in `haystack`. With `positions`, the position of each
    /// character of `needle` is stored in it.
    fn match_positions(
        &self,
        needle: &[u8],
        haystack: &[u8],
        positions: Option<&mut [u32]>,
    ) -> f64 {
        if needle.is_empty() || haystack.is_empty() {
            return SCORE_MIN;
        }

        FUZZY_SCRATCH.with(|cell| {
            let mut scratch = cell.borrow_mut();
            let FuzzyScratch {
                match_st,
                d_table,
                m_table,
            } = &mut **scratch;

            self.setup_match_struct(match_st, needle, haystack);

            let n = match_st.needle_len;
            let m = match_st.haystack_len;

            if m > MATCH_MAX_LEN || n > m || n == 0 {
                return SCORE_MIN;
            } else if n == m && match_st.lower_needle[..n] == match_st.lower_haystack[..n] {
                for (i, slot) in positions.into_iter().flatten().take(n).enumerate() {
                    *slot = i as u32;
                }
                return SCORE_MAX;
            }

            if n > (usize::MAX / std::mem::size_of::<f64>()) / MATCH_MAX_LEN / 2 {
                return SCORE_MIN;
            }

            let table_len = m * n;
            if d_table.len() < table_len {
                d_table.resize(table_len, 0.0);
                m_table.resize(table_len, 0.0);
            }

            match_row_first(match_st, &mut d_table[..m], &mut m_table[..m]);
            for i in 1..n {
                let row_off = i * m;
                let (d_prev, d_curr) = d_table.split_at_mut(row_off);
                let (m_prev, m_curr) = m_table.split_at_mut(row_off);
                let prev_off = (i - 1) * m;
                match_row(
                    match_st,
                    i,
                    &mut d_curr[..m],
                    &mut m_curr[..m],
                    &d_prev[prev_off..prev_off + m],
                    &m_prev[prev_off..prev_off + m],
                );
            }

            if let Some(positions) = positions {
                let mut match_required = false;
                let mut j = (m as isize) - 1;
                for i in (0..n).rev() {
                    while j >= 0 {
                        let ju = j as usize;
                        let dij = d_table[i * m + ju];
                        let mij = m_table[i * m + ju];
                        if dij != SCORE_MIN && (match_required || dij == mij) {
                            match_required = i > 0
                                && ju > 0
                                && mij == d_table[(i - 1) * m + (ju - 1)] + SCORE_MATCH_CONSECUTIVE;
                            if let Some(slot) = positions.get_mut(i) {
                                *slot = ju as u32;
                            }
                            j -= 1;
                            break;
                        }
                        j -= 1;
                    }
                }
            }

            m_table[(n - 1) * m + (m - 1)]
        })
    }

    /// Folds `c` to lower case for comparing pattern and text characters.
    #[inline]
    fn fold_lower(&self, c: i32) -> i32 {
        match u8::try_from(c) {
            Ok(b) if b.is_ascii() => i32::from(b.to_ascii_lowercase()),
            _ => self.casemap.to_lower(c),
        }
    }

    /// Folds `c` to upper case for comparing pattern and text characters.
    #[inline]
    fn fold_upper(&self, c: i32) -> i32 {
        match u8::try_from(c) {
            Ok(b) if b.is_ascii() => i32::from(b.to_ascii_uppercase()),
            _ => self.casemap.to_upper(c),
        }
    }
}

/// Fuzzy match `pat_bytes` in `str_bytes` with the current options (`fuzzy_match`); see
/// [`FuzzyEnv::fuzzy_match`].
pub fn fuzzy_match(
    str_bytes: &[u8],
    pat_bytes: &[u8],
    matchseq: bool,
    matches: &mut [u32],
) -> Option<i32> {
    FuzzyEnv::current().fuzzy_match(str_bytes, pat_bytes, matchseq, matches)
}

#[inline]
fn match_row_first(match_st: &MatchStruct, curr_d: &mut [f64], curr_m: &mut [f64]) {
    let n = match_st.needle_len;
    let m = match_st.haystack_len;
    let mut prev_score = SCORE_MIN;
    let gap_score = if n == 1 {
        SCORE_GAP_TRAILING
    } else {
        SCORE_GAP_INNER
    };
    let needle_c = match_st.lower_needle[0];
    for j in 0..m {
        if needle_c == match_st.lower_haystack[j] {
            let score = ((j as f64) * SCORE_GAP_LEADING) + match_st.match_bonus[j];
            curr_d[j] = score;
            prev_score = score.max(prev_score + gap_score);
            curr_m[j] = prev_score;
        } else {
            curr_d[j] = SCORE_MIN;
            prev_score += gap_score;
            curr_m[j] = prev_score;
        }
    }
}

#[inline]
fn match_row(
    match_st: &MatchStruct,
    row: usize,
    curr_d: &mut [f64],
    curr_m: &mut [f64],
    last_d: &[f64],
    last_m: &[f64],
) {
    let n = match_st.needle_len;
    let m = match_st.haystack_len;
    let i = row;

    let mut prev_score = SCORE_MIN;
    let gap_score = if i == n - 1 {
        SCORE_GAP_TRAILING
    } else {
        SCORE_GAP_INNER
    };

    let mut prev_m = SCORE_MIN;
    let mut prev_d = SCORE_MIN;
    let needle_c = match_st.lower_needle[i];

    for j in 0..m {
        if needle_c == match_st.lower_haystack[j] {
            let mut score = SCORE_MIN;
            if j > 0 {
                score = (prev_m + match_st.match_bonus[j]).max(prev_d + SCORE_MATCH_CONSECUTIVE);
            }
            prev_d = last_d[j];
            prev_m = last_m[j];
            curr_d[j] = score;
            prev_score = score.max(prev_score + gap_score);
            curr_m[j] = prev_score;
        } else {
            prev_d = last_d[j];
            prev_m = last_m[j];
            curr_d[j] = SCORE_MIN;
            prev_score += gap_score;
            curr_m[j] = prev_score;
        }
    }
}

/// Splits `pat` into the words that [`fuzzy_match`] matches one after another: the runs of
/// characters between white space, or the whole of `pat` when `matchseq` is set.
fn pattern_words(pat: &[u8], matchseq: bool) -> impl Iterator<Item = &[u8]> {
    let mut rest = Some(crate::memory::bytes_until_nul(pat));
    std::iter::from_fn(move || {
        let text = rest.take()?;
        if matchseq {
            return Some(text);
        }
        let text = &text[text.iter().position(|&b| !ascii_iswhite(i32::from(b)))?..];
        let end = cluster_indices(text)
            .find(|&(_, c)| ascii_iswhite(c))
            .map_or(text.len(), |(offset, _)| offset);
        // The white space character that ends a word is a single byte.
        rest = text.get(end + 1..);
        Some(&text[..end])
    })
}

/// Returns how many match positions [`fuzzy_match`] reports for `pat`: one for each
/// character that is not white space, or for every character when `matchseq` is set.
fn pattern_position_count(pat: &[u8], matchseq: bool) -> usize {
    cluster_indices(pat)
        .filter(|&(_, c)| matchseq || !ascii_iswhite(c))
        .take(FUZZY_MATCH_MAX_LEN)
        .count()
}

fn fuzzy_match_item_compare(item1: &FuzzyItem, item2: &FuzzyItem) -> std::cmp::Ordering {
    item2
        .score
        .cmp(&item1.score)
        .then_with(|| item2.exact_match.cmp(&item1.exact_match))
        .then_with(|| item1.idx.cmp(&item2.idx))
}

fn fuzzy_match_in_list(
    l: Option<&TvList>,
    pat_bytes: &[u8],
    matchseq: bool,
    key: Option<&CStr>,
    item_cb: &mut Callback,
    retmatchpos: bool,
    fmatchlist: &TvList,
    max_matches: i32,
) {
    let mut len = tv_list_len(l);
    if len == 0 {
        if retmatchpos {
            tv_list_append_list(fmatchlist, Some(&tv_list_alloc(K_LIST_LEN_UNKNOWN)));
            tv_list_append_list(fmatchlist, Some(&tv_list_alloc(K_LIST_LEN_UNKNOWN)));
            tv_list_append_list(fmatchlist, Some(&tv_list_alloc(K_LIST_LEN_UNKNOWN)));
        }
        return;
    }
    if max_matches > 0 && len > max_matches {
        len = max_matches;
    }

    let mut items: Vec<FuzzyItem> = Vec::with_capacity(len as usize);
    let mut match_count: i32 = 0;
    let mut matches = [0u32; FUZZY_MATCH_MAX_LEN];

    // The "text_cb" callback must not change the List, it could free the
    // current item.  VAR_FIXED, so that :unlockvar can't undo it.
    let prev_lock = tv_list_locked(l);
    tv_list_set_lock(l, VAR_FIXED);

    let pat_nonwhite_count = if retmatchpos {
        pattern_position_count(pat_bytes, matchseq)
    } else {
        0
    };

    if item_cb.cb_type() == K_CALLBACK_NONE && len >= 256 && max_matches == 0 {
        // Nothing can change the options while the items are matched without a callback.
        let env = FuzzyEnv::current();
        let mut matched_candidates = Vec::new();
        for li in crate::eval::typval::list_iter_ptr(l.and_then(|l| l.first_opt())) {
            let v_type = li.tv().var_type();
            let matched_bytes = if v_type == VarType::VarString {
                let tv = li.tv();
                tv.value.string_cstr().and_then(|cstr| {
                    let b = cstr.to_bytes();
                    env.has_all_words(b, pat_bytes, matchseq)
                        .then(|| b.to_vec())
                })
            } else if v_type == VarType::VarDict
                && let Some(k) = key
            {
                let d_id = li.tv().value.dict();
                d_id.opt()
                    .and_then(|d| tv_dict_get_string(Some(d), k))
                    .and_then(|cstr| {
                        let b = cstr.to_bytes();
                        env.has_all_words(b, pat_bytes, matchseq)
                            .then(|| b.to_vec())
                    })
            } else {
                None
            };
            if let Some(b) = matched_bytes {
                matched_candidates.push((li, b));
            }
        }

        if matched_candidates.len() >= 2048 {
            let texts: Vec<&[u8]> = matched_candidates
                .iter()
                .map(|(_, b)| b.as_slice())
                .collect();
            let env = &env;
            let scored: Vec<Option<(i32, Vec<i64>, bool)>> =
                parallel::map_chunks(&texts, |slice| {
                    let mut out = Vec::with_capacity(slice.len());
                    let mut loc_matches = [0u32; FUZZY_MATCH_MAX_LEN];
                    for &item_bytes in slice {
                        if let Some(score) =
                            env.fuzzy_match(item_bytes, pat_bytes, matchseq, &mut loc_matches)
                        {
                            let exact_match = item_bytes
                                .get(loc_matches[0] as usize..)
                                .is_some_and(|s| s.starts_with(pat_bytes));
                            let mut matchpos = Vec::new();
                            if retmatchpos && pat_nonwhite_count > 0 {
                                matchpos.reserve_exact(pat_nonwhite_count);
                                for &m in &loc_matches[..pat_nonwhite_count] {
                                    matchpos.push(i64::from(m));
                                }
                            }
                            out.push(Some((score, matchpos, exact_match)));
                        } else {
                            out.push(None);
                        }
                    }
                    out
                })
                .into_iter()
                .flatten()
                .collect();

            for ((li, _), res) in matched_candidates.into_iter().zip(scored) {
                if let Some((score, matchpos, exact_match)) = res {
                    items.push(FuzzyItem {
                        idx: match_count,
                        item: li,
                        score,
                        matchpos,
                        exact_match,
                    });
                    match_count += 1;
                }
            }
        } else {
            for (li, item_bytes) in matched_candidates {
                if let Some(score) = env.fuzzy_match(&item_bytes, pat_bytes, matchseq, &mut matches)
                {
                    let exact_match = item_bytes
                        .get(matches[0] as usize..)
                        .is_some_and(|s| s.starts_with(pat_bytes));
                    let mut matchpos: Vec<i64> = Vec::new();
                    if retmatchpos && pat_nonwhite_count > 0 {
                        matchpos.reserve_exact(pat_nonwhite_count);
                        for &m in &matches[..pat_nonwhite_count] {
                            matchpos.push(i64::from(m));
                        }
                    }
                    items.push(FuzzyItem {
                        idx: match_count,
                        item: li,
                        score,
                        matchpos,
                        exact_match,
                    });
                    match_count += 1;
                }
            }
        }
    } else {
        for li in crate::eval::typval::list_iter_ptr(l.and_then(|l| l.first_opt())) {
            if max_matches > 0 && match_count >= max_matches {
                break;
            }

            let mut rettv = TypVal {
                v_lock: VAR_UNLOCKED,
                value: crate::eval::typval::TvValue::Unknown,
            };
            let itemstr_cow;
            let d_id;
            let mut li_tv_opt = None;
            let mut itemstr: Option<&CStr> = None;

            let v_type = li.tv().var_type();
            if v_type == VarType::VarString {
                li_tv_opt = Some(li.tv());
                itemstr = li_tv_opt.as_ref().unwrap().value.string_cstr();
            } else if v_type == VarType::VarDict
                && (key.is_some() || item_cb.cb_type() != K_CALLBACK_NONE)
            {
                d_id = li.tv().value.dict();
                if let Some(d) = d_id.opt() {
                    if let Some(k) = key {
                        itemstr_cow = tv_dict_get_string(Some(d), k);
                        itemstr = itemstr_cow.as_deref();
                    } else {
                        d.dv_refcount.set(d.dv_refcount.get() + 1);
                        let mut argv = [
                            TypVal {
                                v_lock: VAR_UNLOCKED,
                                value: TvValue::Dict(d_id.clone()),
                            },
                            TypVal {
                                v_lock: VAR_UNLOCKED,
                                value: crate::eval::typval::TvValue::Unknown,
                            },
                        ];
                        if callback_call(item_cb, 1, &mut argv, &mut rettv)
                            && rettv.var_type() == VarType::VarString
                        {
                            itemstr = rettv.value.string_cstr();
                        }
                        tv_dict_unref(d_id.opt());
                    }
                }
            }

            let matched = itemstr.and_then(|item_cstr| {
                let item_bytes = item_cstr.to_bytes();
                fuzzy_match(item_bytes, pat_bytes, matchseq, &mut matches).map(|score| {
                    let exact_match = item_bytes
                        .get(matches[0] as usize..)
                        .is_some_and(|s| s.starts_with(pat_bytes));
                    (score, exact_match)
                })
            });
            drop(li_tv_opt);

            if let Some((score, exact_match)) = matched {
                let mut matchpos: Vec<i64> = Vec::new();
                if retmatchpos && pat_nonwhite_count > 0 {
                    matchpos.reserve_exact(pat_nonwhite_count);
                    for &m in &matches[..pat_nonwhite_count] {
                        matchpos.push(i64::from(m));
                    }
                }

                items.push(FuzzyItem {
                    idx: match_count,
                    item: li,
                    score,
                    matchpos,
                    exact_match,
                });

                match_count += 1;
            }
            if rettv.var_type() != VarType::VarUnknown {
                tv_clear(&mut rettv);
            }
        }
    }

    tv_list_set_lock(l, prev_lock);

    if !items.is_empty() {
        items.sort_unstable_by(fuzzy_match_item_compare);

        if retmatchpos {
            let match_list = tv_list_alloc(K_LIST_LEN_UNKNOWN);
            let pos_list = tv_list_alloc(K_LIST_LEN_UNKNOWN);
            let score_list = tv_list_alloc(K_LIST_LEN_UNKNOWN);

            for cur in &mut items {
                tv_list_append_tv(&match_list, &cur.item.tv());

                let match_positions_list = tv_list_alloc(cur.matchpos.len() as isize);
                for &pos in &cur.matchpos {
                    tv_list_append_number(&match_positions_list, pos);
                }
                tv_list_append_list(&pos_list, Some(&match_positions_list));

                tv_list_append_number(&score_list, i64::from(cur.score));
            }

            tv_list_append_list(fmatchlist, Some(&match_list));
            tv_list_append_list(fmatchlist, Some(&pos_list));
            tv_list_append_list(fmatchlist, Some(&score_list));
        } else {
            for cur in &mut items {
                tv_list_append_tv(fmatchlist, &cur.item.tv());
            }
        }
    } else if retmatchpos {
        tv_list_append_list(fmatchlist, Some(&tv_list_alloc(K_LIST_LEN_UNKNOWN)));
        tv_list_append_list(fmatchlist, Some(&tv_list_alloc(K_LIST_LEN_UNKNOWN)));
        tv_list_append_list(fmatchlist, Some(&tv_list_alloc(K_LIST_LEN_UNKNOWN)));
    }
}

fn do_fuzzymatch(argvars: &[TypVal], rettv: &mut TypVal, retmatchpos: bool) {
    let arg0 = &argvars[0];
    let arg1 = &argvars[1];
    let arg2 = &argvars[2];

    if arg0.var_type() != VarType::VarList || arg0.value.list().is_null() {
        semsg!(
            E_LISTARG,
            if retmatchpos {
                c"matchfuzzypos()"
            } else {
                c"matchfuzzy()"
            },
        );
        return;
    }
    if arg1.var_type() != VarType::VarString || arg1.value.string_is_null() {
        semsg!(E_INVARG2, tv_get_string(arg1));
        return;
    }

    let mut cb = Callback::NONE;
    let mut key_owned: Option<CString> = None;
    let mut matchseq = false;
    let mut max_matches: i32 = 0;

    if arg2.var_type() != VarType::VarUnknown {
        if !tv_check_for_nonnull_dict_arg(argvars, 2) {
            return;
        }

        let d = arg2.value.dict_ref();
        if let Some(di_key) = tv_dict_find_opt(Some(d), c"key", -1) {
            let di_tv = di_key.tv();
            let key_cstr = di_tv.value.string_cstr();
            if di_tv.var_type() != VarType::VarString
                || key_cstr.is_none_or(|s| s.to_bytes().is_empty())
            {
                semsg!(E_INVARG_NVAL, c"key", tv_get_string(&di_tv));
                return;
            }
            key_owned = key_cstr.map(CStr::to_owned);
        } else if !tv_dict_get_callback(Some(d), c"text_cb", -1, &cb) {
            semsg!(E_INVARGVAL, c"text_cb");
            return;
        }

        if let Some(di_limit) = tv_dict_find_opt(Some(d), c"limit", -1) {
            if di_limit.tv().var_type() != VarType::VarNumber {
                callback_free(&cb);
                semsg!(E_INVARGVAL, c"limit");
                return;
            }
            max_matches = tv_get_number_chk(&di_limit.tv(), None) as i32;
        }

        if tv_dict_has_key(Some(d), c"matchseq") {
            matchseq = true;
        }
    }

    tv_list_alloc_ret(
        &mut *rettv,
        if retmatchpos { 3 } else { K_LIST_LEN_UNKNOWN },
    );
    let out_list = rettv.value.list_ref();
    let in_list = arg0.value.list_ref();
    let pat_cow = tv_get_string(arg1);
    let pat_bytes = pat_cow.to_bytes();

    fuzzy_match_in_list(
        Some(in_list),
        pat_bytes,
        matchseq,
        key_owned.as_deref(),
        &mut cb,
        retmatchpos,
        out_list,
        max_matches,
    );

    callback_free(&cb);
}

/// `"matchfuzzy()"` function (`f_matchfuzzy`).
pub fn f_matchfuzzy(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    do_fuzzymatch(argvars, rettv, false);
}

/// `"matchfuzzypos()"` function (`f_matchfuzzypos`).
pub fn f_matchfuzzypos(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    do_fuzzymatch(argvars, rettv, true);
}

fn fuzzy_match_str_compare(f1: &FuzmatchStr, f2: &FuzmatchStr) -> std::cmp::Ordering {
    f2.score.cmp(&f1.score).then_with(|| f1.idx.cmp(&f2.idx))
}

fn fuzzy_match_func_compare(f1: &FuzmatchStr, f2: &FuzmatchStr) -> i32 {
    let b1 = f1.str_cstr.as_bytes().first().copied().unwrap_or(0);
    let b2 = f2.str_cstr.as_bytes().first().copied().unwrap_or(0);

    if b1 != b'<' && b2 == b'<' {
        return -1;
    }
    if b1 == b'<' && b2 != b'<' {
        return 1;
    }
    if f1.score == f2.score {
        return f1.idx.cmp(&f2.idx) as i32;
    }
    if f1.score > f2.score { -1 } else { 1 }
}

/// Fuzzy match `pat` in `str` (`fuzzy_match_str`).
pub fn fuzzy_match_str(str_bytes: Option<&[u8]>, pat_bytes: Option<&[u8]>) -> i32 {
    let (Some(str_bytes), Some(pat_bytes)) = (str_bytes, pat_bytes) else {
        return 0;
    };

    FuzzyEnv::current()
        .fuzzy_score(str_bytes, pat_bytes, true)
        .unwrap_or(FUZZY_SCORE_NONE)
}

/// Fuzzy match positions of `pat` in `str` (`fuzzy_match_str_with_pos`).
pub fn fuzzy_match_str_with_pos(
    str_bytes: Option<&[u8]>,
    pat_bytes: Option<&[u8]>,
) -> Option<Vec<u32>> {
    let (Some(str_bytes), Some(pat_bytes)) = (str_bytes, pat_bytes) else {
        return None;
    };

    let mut matches = [0u32; FUZZY_MATCH_MAX_LEN];
    fuzzy_match(str_bytes, pat_bytes, false, &mut matches)?;
    Some(matches[..pattern_position_count(pat_bytes, false)].to_vec())
}

/// A word of a line that fuzzy-matches a pattern.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FuzzyWordMatch {
    /// Byte offset of the word in the line.
    pub start: usize,
    /// Byte offset just past the word.
    pub end: usize,
    pub score: i32,
}

/// The first word of `line` that fuzzy-matches `pat`
/// (`fuzzy_match_str_in_line`).
///
/// Words start before the trailing CR and NL characters of the line and
/// end where the character class changes, so `foo日本` holds the words
/// `foo` and `日本`. Characters are stepped over with their composing
/// characters, like [`find_word_start()`] and [`find_word_end()`] do, and
/// each one is classified once.
///
/// [`find_word_start()`]: crate::insexpand::find_word_start
/// [`find_word_end()`]: crate::insexpand::find_word_end
pub fn fuzzy_match_str_in_line(line: &[u8], pat: &[u8]) -> Option<FuzzyWordMatch> {
    let classes = CharClasses::of_curbuf();
    let env = FuzzyEnv::current();
    let char_at = |off: usize| classes.char_at(&line[off..]);
    let mut off = 0;
    let mut ch = char_at(off);
    // The offset of a byte other than CR or NL at or after `off` and before
    // any NUL, as words start only before the trailing CR and NL characters.
    // It is found lazily, so that each byte is looked at once.
    let mut content = None;

    while let Some(next) = content
        .filter(|&next| next >= off)
        .or_else(|| next_content_byte(line, off))
    {
        content = Some(next);
        // Skip to the next word or NL; a NUL ends the line.
        let first = loop {
            let c = ch?;
            if line[off] == b'\n' || c.class > 1 {
                break c;
            }
            off += c.len;
            ch = char_at(off);
        };
        let start = off;
        if first.class > 1 {
            off += first.len;
            ch = char_at(off);
            while let Some(c) = ch
                && c.class == first.class
            {
                off += c.len;
                ch = char_at(off);
            }
        }

        if let Some(score) = env.fuzzy_score(&line[start..off], pat, true) {
            return Some(FuzzyWordMatch {
                start,
                end: off,
                score,
            });
        }

        while let Some(c) = ch
            && !classes.is_word(c)
        {
            off += c.len;
            ch = char_at(off);
        }
    }

    None
}

/// The offset of the first byte at or after `from` in `line` that is not a
/// CR or NL, or `None` if only those are left before a NUL or the end of
/// `line`.
fn next_content_byte(line: &[u8], from: usize) -> Option<usize> {
    line[from..]
        .iter()
        .take_while(|&&b| b != b'\0')
        .position(|&b| b != b'\r' && b != b'\n')
        .map(|i| from + i)
}

/// A fuzzy completion match in a buffer.
pub struct FuzzyBufMatch {
    /// Where the next search starts: just past the matched word, or on the
    /// matched line for whole-line completion.
    pub pos: CursorPos,
    /// The line containing the match.
    pub line: RcSlice,
    /// Byte range of the matched text in `line`.
    pub text: Range<usize>,
    /// Score of the matched word; whole lines are not scored.
    pub score: Option<i32>,
}

/// The next word, or line for whole-line completion, in `buf` that
/// fuzzy-matches `pattern`, searching from `pos` in direction `dir`
/// (`search_for_fuzzy_match`).
pub fn search_for_fuzzy_match(
    buf: &FileBuf,
    pos: CursorPos,
    pattern: &[u8],
    dir: i32,
    start_pos: CursorPos,
) -> Option<FuzzyBufMatch> {
    let mut current_pos = pos;
    let mut looped_around = false;

    let whole_line = ctrl_x_mode_whole_line();
    let line_count = buf.b_ml.ml_line_count.get();
    let circly_end = if workspace_state().curbuf.get() == buf {
        start_pos
    } else {
        CursorPos {
            lnum: line_count,
            col: 0,
            coladd: 0,
        }
    };

    if whole_line && start_pos.lnum != pos.lnum {
        current_pos.lnum += dir;
    }

    loop {
        if looped_around
            && if whole_line {
                current_pos.lnum == circly_end.lnum
            } else {
                equalpos(current_pos, circly_end)
            }
        {
            return None;
        }

        if (1..=line_count).contains(&current_pos.lnum) {
            let line = crate::memline::ml_get_buf_slice(buf, current_pos.lnum);
            let col = if whole_line {
                0
            } else {
                (current_pos.col as usize).min(line.len())
            };

            if col < line.len() {
                if !whole_line {
                    if let Some(word) = fuzzy_match_str_in_line(&line[col..], pattern) {
                        current_pos.col += word.end as i32;
                        return Some(FuzzyBufMatch {
                            pos: current_pos,
                            text: col + word.start..col + word.end,
                            score: Some(word.score),
                            line,
                        });
                    } else if looped_around && current_pos.lnum == circly_end.lnum {
                        return None;
                    }
                } else {
                    let start = line.len() - crate::charset::skipwhite_slice(&line).len();
                    if FuzzyEnv::current()
                        .fuzzy_score(&line[start..], pattern, true)
                        .is_some()
                    {
                        return Some(FuzzyBufMatch {
                            pos: current_pos,
                            text: start..line.len(),
                            score: None,
                            line,
                        });
                    }
                }
            }
        }

        if dir == FORWARD {
            current_pos.lnum += 1;
            if current_pos.lnum > line_count {
                if opt_vars().p_ws.get() {
                    current_pos.lnum = 1;
                    looped_around = true;
                } else {
                    return None;
                }
            }
        } else {
            current_pos.lnum -= 1;
            if current_pos.lnum < 1 {
                if opt_vars().p_ws.get() {
                    current_pos.lnum = line_count;
                    looped_around = true;
                } else {
                    return None;
                }
            }
        }
        current_pos.col = 0;
    }
}
/// Sort `fuzmatch` by score and move strings into `matches`.
pub fn fuzzymatches_slice_to_strmatches(
    fuzmatch: &mut [FuzmatchStr],
    matches: &mut Vec<CString>,
    funcsort: bool,
) {
    matches.clear();
    if !fuzmatch.is_empty() {
        if funcsort {
            fuzmatch.sort_by(|a, b| fuzzy_match_func_compare(a, b).cmp(&0));
        } else {
            fuzmatch.sort_unstable_by(fuzzy_match_str_compare);
        }

        matches.extend(
            fuzmatch
                .iter_mut()
                .map(|item| std::mem::take(&mut item.str_cstr)),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fuzzymatches_to_strmatches_sorts_snr_functions_last() {
        let mut fm = [
            FuzmatchStr {
                idx: 0,
                str_cstr: c"<SNR>1_foo".to_owned(),
                score: 100,
            },
            FuzmatchStr {
                idx: 1,
                str_cstr: c"Bar".to_owned(),
                score: 50,
            },
        ];
        let mut matches: Vec<CString> = Vec::new();
        fuzzymatches_slice_to_strmatches(&mut fm, &mut matches, true);
        assert_eq!(matches[0].as_bytes(), b"Bar");
        assert_eq!(matches[1].as_bytes(), b"<SNR>1_foo");
    }

    #[test]
    fn fuzzy_match_positions_and_tiebreak() {
        let _editor = crate::main_init::test_editor();
        let mut pos = [0u32; FUZZY_MATCH_MAX_LEN];
        assert!(fuzzy_match(b"src/nvim/drawline.rs", b"nvim draw", false, &mut pos).is_some());
        assert_eq!(&pos[..8], &[4, 5, 6, 7, 9, 10, 11, 12]);
    }

    #[test]
    fn fuzzy_score_is_the_score_of_fuzzy_match() {
        let _editor = crate::main_init::test_editor();
        let long_word = "a".repeat(600);
        let long_words = format!("{long_word} {long_word}");
        let long_text = "a".repeat(1024);
        let cases: [(&str, &str, bool); 8] = [
            ("src/nvim/drawline.rs", "nvim draw", false),
            ("src/nvim/drawline.rs", "nvim draw", true),
            ("foo_bar", "foo_bar", true),
            ("FooBar baz", "fb", true),
            ("e\u{301}te\u{301}", "e\u{301}t", true),
            ("abc", "xyz", true),
            (&long_text, &long_word, false),
            (&long_text, &long_words, false),
        ];
        for (text, pat, matchseq) in cases {
            let mut pos = [0u32; FUZZY_MATCH_MAX_LEN];
            assert_eq!(
                FuzzyEnv::current().fuzzy_score(text.as_bytes(), pat.as_bytes(), matchseq),
                fuzzy_match(text.as_bytes(), pat.as_bytes(), matchseq, &mut pos),
                "{pat:?} in {text:?}",
            );
        }
    }

    #[test]
    fn fuzzy_match_parallel_threads_deterministic() {
        let _editor = crate::main_init::test_editor();

        let candidates: Vec<String> = (0..400)
            .map(|i| format!("src/nvim/module_{i:03}/drawline_helper_{i}.rs"))
            .collect();
        let pat = b"nvim draw";

        let expected: Vec<(i32, [u32; 8])> = candidates
            .iter()
            .map(|c| {
                let mut pos = [0u32; FUZZY_MATCH_MAX_LEN];
                assert!(FuzzyEnv::current().has_all_words(c.as_bytes(), pat, false));
                let sc = fuzzy_match(c.as_bytes(), pat, false, &mut pos).unwrap();
                let mut p8 = [0u32; 8];
                p8.copy_from_slice(&pos[..8]);
                (sc, p8)
            })
            .collect();

        let env = FuzzyEnv::current();
        let parallel_res: Vec<(i32, [u32; 8])> = parallel::map_chunks(&candidates, |chunk| {
            chunk
                .iter()
                .map(|c| {
                    let mut pos = [0u32; FUZZY_MATCH_MAX_LEN];
                    let sc = env.fuzzy_match(c.as_bytes(), pat, false, &mut pos).unwrap();
                    let mut p8 = [0u32; 8];
                    p8.copy_from_slice(&pos[..8]);
                    (sc, p8)
                })
                .collect::<Vec<_>>()
        })
        .into_iter()
        .flatten()
        .collect();

        assert_eq!(parallel_res, expected);
    }

    #[test]
    fn fuzzy_match_in_list_parallel_over_2048_candidates_preserves_order() {
        let _editor = crate::main_init::test_editor();

        let in_list = tv_list_alloc(2500);
        for i in 0..2500 {
            let s = format!("src/nvim/item_{i:04}/target_handler.rs");
            crate::eval::typval::tv_list_append_bytes(&in_list, s.as_bytes());
        }
        let out_list = tv_list_alloc(K_LIST_LEN_UNKNOWN);
        let mut cb = Callback::NONE;
        // All 2,500 candidates match "nvim target", exercising matched_candidates.len() >= 2048
        fuzzy_match_in_list(
            Some(&in_list),
            b"nvim target",
            false,
            None,
            &mut cb,
            true,
            &out_list,
            0,
        );
        assert_eq!(tv_list_len(Some(&out_list)), 3);
        let matched_items = out_list.first_opt().unwrap().tv().value.list();
        assert_eq!(tv_list_len(matched_items.opt()), 2500);
        // Tie-breaking must preserve original 0..2500 index order for equal-score items
        let first_str = matched_items
            .opt()
            .unwrap()
            .first_opt()
            .unwrap()
            .tv()
            .value
            .string_owned();
        assert_eq!(
            first_str.as_bytes(),
            b"src/nvim/item_0000/target_handler.rs"
        );
    }

    /// `fuzzy_match_str_in_line()` as upstream composes it from
    /// `find_word_start()`, `find_word_end()` and `vim_iswordp()`.
    fn fuzzy_match_str_in_line_by_steps(line: &[u8], pat: &[u8]) -> Option<FuzzyWordMatch> {
        use crate::charset::vim_iswordp;
        use crate::insexpand::find_line_end;
        use crate::mbyte::{mb_get_class, utfc_slice2len};

        let at = |off: usize| line.get(off).copied().unwrap_or(b'\0');
        let step = |off: usize| off + utfc_slice2len(&line[off..]).max(1);
        let line_end = line.len() - find_line_end(line).len();
        let mut off = 0;
        while off < line_end {
            let mut start = off;
            while at(start) != b'\0' && at(start) != b'\n' && mb_get_class(&line[start..]) <= 1 {
                start = step(start);
            }
            if at(start) == b'\0' {
                break;
            }
            let class = mb_get_class(&line[start..]);
            let mut end = start;
            if class > 1 {
                end = step(end);
                while mb_get_class(&line[end..]) == class {
                    end = step(end);
                }
            }
            if let Some(score) = FuzzyEnv::current().fuzzy_score(&line[start..end], pat, true) {
                return Some(FuzzyWordMatch { start, end, score });
            }
            off = end;
            while at(off) != b'\0' && !vim_iswordp(&line[off..]) {
                off = step(off);
            }
        }
        None
    }

    #[test]
    fn fuzzy_match_str_in_line_agrees_with_word_steps() {
        let _editor = crate::main_init::test_editor();
        let pieces: &[&[u8]] = &[
            b"foo",
            b"Bar",
            b"b_z",
            b" ",
            b"\t",
            b"-",
            b"\0",
            b"\n",
            b"\r",
            b"\xa0",
            b"\xff",
            "\u{a0}".as_bytes(),
            "e\u{301}t".as_bytes(),
            "\u{301}".as_bytes(),
            "\u{65e5}\u{672c}".as_bytes(),
            "\u{3002}".as_bytes(),
            "\u{1f600}".as_bytes(),
            "\u{3b1}\u{3b2}".as_bytes(),
        ];
        let patterns: [&[u8]; 8] = [
            b"fb",
            b"oz",
            b"t",
            b"\r",
            b"\n",
            "\u{672c}".as_bytes(),
            "e\u{301}".as_bytes(),
            "\u{3b2}".as_bytes(),
        ];
        let default = curbuf().b_chartab.get();
        assert!(crate::charset::vim_iswordc_tab(i32::from(b'a'), &default));
        // A space, U+00A0, a CR and a NL (a NUL in the file) are words too.
        let mut with_blanks = default;
        for c in [b' ', b'\r', b'\n', 0xa0] {
            with_blanks[usize::from(c >> 6)] |= 1 << (c & 0x3f);
        }
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut random = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        for chartab in [default, with_blanks] {
            curbuf().b_chartab.set(chartab);
            for _ in 0..3000 {
                let mut line: Vec<u8> = (0..1 + random(10))
                    .flat_map(|_| pieces[random(pieces.len())])
                    .copied()
                    .collect();
                line.extend_from_slice([&b""[..], b"\n", b"\r\n"][random(3)]);
                for pat in patterns {
                    assert_eq!(
                        fuzzy_match_str_in_line(&line, pat),
                        fuzzy_match_str_in_line_by_steps(&line, pat),
                        "{pat:x?} in {line:x?}",
                    );
                }
            }
        }
        curbuf().b_chartab.set(default);
    }
}
