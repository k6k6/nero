#![forbid(unsafe_code)]

//! GB18030, as GNU libiconv converts it.

#[path = "gb18030_data.rs"]
mod data;

use super::chinese;
use super::dbcs::DecodeError;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Gb18030 {
    /// GB 18030-2005, which libiconv also calls plain GB18030.
    V2005,
    /// GB 18030-2022, which gives private-use characters the four-byte
    /// sequences of the characters it moves to their pairs.
    V2022,
}

/// Consecutive characters at consecutive positions: `from` to
/// `from + len - 1` map to `to` to `to + len - 1`.
struct Run {
    from: u16,
    to: u16,
    len: u16,
}

/// The mappings that differ between the editions.
struct Edition {
    /// Two-byte codes outside GBK and the user-defined areas, by code.
    pairs: &'static [(u16, u32)],
    /// Characters written outside GBK, the user-defined areas and the
    /// four-byte sequences of the rest of Unicode, by character. Codes
    /// above 0xFFFF are four bytes long.
    codes: &'static [(u32, u32)],
    /// The rest of the BMP, from the index of its four-byte sequence.
    bmp: &'static [Run],
    /// The same runs, from the character.
    bmp_index: &'static [Run],
}

/// The four-byte sequences of the rest of the BMP.
const BMP_SEQUENCES: u32 = 39420;
const FIRST_SUPPLEMENTARY: u32 = 0x10000;

fn lookup(runs: &[Run], value: u16) -> Option<u16> {
    let run = &runs[runs
        .partition_point(|run| run.from <= value)
        .checked_sub(1)?];
    let offset = value - run.from;
    (offset < run.len).then(|| run.to + offset)
}

/// Returns the private-use character of a user-defined pair.
fn user_char(lead: u8, trail: u8) -> Option<u32> {
    match (lead, trail) {
        (0xaa..=0xaf, 0xa1..=0xfe) => {
            Some(0xe000 + 94 * u32::from(lead - 0xaa) + u32::from(trail - 0xa1))
        }
        (0xf8..=0xfe, 0xa1..=0xfe) => {
            Some(0xe234 + 94 * u32::from(lead - 0xf8) + u32::from(trail - 0xa1))
        }
        (0xa1..=0xa7, 0x40..=0x7e | 0x80..=0xa0) => {
            let col = trail - if trail < 0x80 { 0x40 } else { 0x41 };
            Some(0xe4c6 + 96 * u32::from(lead - 0xa1) + u32::from(col))
        }
        _ => None,
    }
}

/// Returns the user-defined pair of a private-use character.
fn user_pair(cp: u32) -> Option<u16> {
    let pair = match cp {
        0xe000..=0xe4c5 => {
            let i = cp - 0xe000;
            let row = (i / 94) as u8;
            [
                if row < 6 { 0xaa + row } else { 0xf2 + row },
                0xa1 + (i % 94) as u8,
            ]
        }
        0xe4c6..=0xe765 => {
            let i = cp - 0xe4c6;
            let col = (i % 96) as u8;
            [
                0xa1 + (i / 96) as u8,
                if col < 0x3f { 0x40 + col } else { 0x41 + col },
            ]
        }
        _ => return None,
    };
    Some(u16::from_be_bytes(pair))
}

/// Returns the index of the four-byte sequence `bytes`, whose second and
/// fourth bytes are digits.
fn index([a, b, c, d]: [u8; 4], first_lead: u8) -> u32 {
    let lead = u32::from(a - first_lead);
    ((lead * 10 + u32::from(b - 0x30)) * 126 + u32::from(c - 0x81)) * 10 + u32::from(d - 0x30)
}

fn sequence(index: u32, first_lead: u8) -> u32 {
    u32::from_be_bytes([
        first_lead + (index / 12600) as u8,
        0x30 + (index / 1260 % 10) as u8,
        0x81 + (index / 10 % 126) as u8,
        0x30 + (index % 10) as u8,
    ])
}

fn char_at(cp: u32) -> Result<char, DecodeError> {
    char::from_u32(cp).ok_or(DecodeError::Invalid)
}

impl Gb18030 {
    pub(super) fn from_name(name: &str) -> Option<Self> {
        match name {
            "gb18030" | "gb18030:2005" => Some(Self::V2005),
            "gb18030:2022" => Some(Self::V2022),
            _ => None,
        }
    }

    fn edition(self) -> &'static Edition {
        match self {
            Self::V2005 => &data::V2005,
            Self::V2022 => &data::V2022,
        }
    }

    pub(super) fn decode(self, src: &[u8]) -> Result<(char, usize), DecodeError> {
        let &lead = src.first().ok_or(DecodeError::Incomplete)?;
        if lead.is_ascii() {
            return Ok((char::from(lead), 1));
        }
        let Some(&second) = src.get(1) else {
            // A GBK lead byte waits for its trail byte.
            return Err(if (0x81..=0xfe).contains(&lead) {
                DecodeError::Incomplete
            } else {
                DecodeError::Invalid
            });
        };
        if let Some(cp) = chinese::gbk_char(lead, second) {
            return Ok((char_at(u32::from(cp))?, 2));
        }
        if !(0x30..=0x39).contains(&second) {
            let edition = self.edition();
            let code = u16::from_be_bytes([lead, second]);
            let cp = match edition.pairs.binary_search_by_key(&code, |&(code, _)| code) {
                Ok(i) => edition.pairs[i].1,
                Err(_) => user_char(lead, second).ok_or(DecodeError::Invalid)?,
            };
            return Ok((char_at(cp)?, 2));
        }
        let first_lead = match lead {
            0x81..=0x84 => 0x81,
            0x90..=0xe3 => 0x90,
            _ => return Err(DecodeError::Invalid),
        };
        let &third = src.get(2).ok_or(DecodeError::Incomplete)?;
        if !(0x81..=0xfe).contains(&third) {
            return Err(DecodeError::Invalid);
        }
        let &fourth = src.get(3).ok_or(DecodeError::Incomplete)?;
        if !(0x30..=0x39).contains(&fourth) {
            return Err(DecodeError::Invalid);
        }
        let i = index([lead, second, third, fourth], first_lead);
        let cp = if first_lead == 0x90 {
            FIRST_SUPPLEMENTARY + i
        } else if i < BMP_SEQUENCES {
            let bmp = self.edition().bmp;
            u32::from(lookup(bmp, i as u16).ok_or(DecodeError::Invalid)?)
        } else {
            return Err(DecodeError::Invalid);
        };
        Ok((char_at(cp)?, 4))
    }

    /// Returns the code of `cp`, outside ASCII. Codes above 0xFFFF are four
    /// bytes long.
    fn code(self, cp: u32) -> Option<u32> {
        if let Some(code) = u16::try_from(cp).ok().and_then(chinese::gbk_code) {
            return Some(u32::from(code));
        }
        let edition = self.edition();
        if let Ok(i) = edition.codes.binary_search_by_key(&cp, |&(cp, _)| cp) {
            return Some(edition.codes[i].1);
        }
        if let Some(pair) = user_pair(cp) {
            return Some(u32::from(pair));
        }
        Some(match u16::try_from(cp) {
            Ok(cp) => sequence(u32::from(lookup(edition.bmp_index, cp)?), 0x81),
            Err(_) => sequence(cp - FIRST_SUPPLEMENTARY, 0x90),
        })
    }

    /// Writes `ch` to `out` and returns its length.
    pub(super) fn encode(self, ch: char, out: &mut [u8; 8]) -> Option<usize> {
        if ch.is_ascii() {
            out[0] = ch as u8;
            return Some(1);
        }
        let code = self.code(u32::from(ch))?;
        let len = if code > 0xffff { 4 } else { 2 };
        out[..len].copy_from_slice(&code.to_be_bytes()[4 - len..]);
        Some(len)
    }
}
