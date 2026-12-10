#![forbid(unsafe_code)]

//! Big5 and Microsoft's CP950, as GNU libiconv converts them.

#[path = "big5_data.rs"]
mod data;

use super::dbcs::{self, DecodeError, Encoded};
use std::num::NonZeroU16;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Big5 {
    Standard,
    Cp950,
}

/// The pairs of each user-defined lead byte of CP950.
const USER_ROW: u32 = 157;

fn trail_index(trail: u8) -> Option<usize> {
    match trail {
        0x40..=0x7e => Some(usize::from(trail - 0x40)),
        0xa1..=0xfe => Some(usize::from(trail - 0x62)),
        _ => None,
    }
}

/// Returns the private-use character of a CP950 user-defined pair. Its
/// lead bytes FA-FE, 8E-A0 and 81-8D hold U+E000 to U+F6B0 in turn.
fn user_char(lead: u8, index: usize) -> Option<char> {
    let row = match lead {
        0xfa..=0xfe => lead - 0xfa,
        0x8e..=0xa0 => lead - 0x8e + 5,
        0x81..=0x8d => lead - 0x81 + 24,
        _ => return None,
    };
    char::from_u32(0xe000 + USER_ROW * u32::from(row) + index as u32)
}

fn user_pair(ch: char) -> Option<[u8; 2]> {
    let i = u32::from(ch)
        .checked_sub(0xe000)
        .filter(|&i| i < 37 * USER_ROW)?;
    let row = (i / USER_ROW) as u8;
    let lead = match row {
        0..5 => 0xfa + row,
        5..24 => 0x8e + row - 5,
        _ => 0x81 + row - 24,
    };
    let col = (i % USER_ROW) as u8;
    let trail = if col < 63 { 0x40 + col } else { 0x62 + col };
    Some([lead, trail])
}

impl Big5 {
    fn rows(self) -> &'static [u8; 256] {
        match self {
            Self::Standard => &data::BIG5_ROW,
            Self::Cp950 => &data::CP950_ROW,
        }
    }

    fn pair_char(self, lead: u8, index: usize) -> Option<char> {
        let row = self.rows()[usize::from(lead)];
        let cp = NonZeroU16::new(data::PAIRS[usize::from(row)][index])?;
        char::from_u32(u32::from(cp.get()))
    }

    /// Inlined into the double-byte loop, which reads most Big5 text
    /// through it.
    #[inline(always)]
    pub(super) fn decode(self, src: &[u8]) -> Result<(char, usize), DecodeError> {
        let (&lead, rest) = src.split_first().ok_or(DecodeError::Incomplete)?;
        if lead.is_ascii() {
            return Ok((char::from(lead), 1));
        }
        let first_lead = match self {
            Self::Standard => 0xa1,
            Self::Cp950 => 0x81,
        };
        if !(first_lead..=0xfe).contains(&lead) {
            return Err(DecodeError::Invalid);
        }
        let &trail = rest.first().ok_or(DecodeError::Incomplete)?;
        let index = trail_index(trail).ok_or(DecodeError::Invalid)?;
        self.pair_char(lead, index)
            .or_else(|| match self {
                Self::Standard => None,
                Self::Cp950 => user_char(lead, index),
            })
            .map(|ch| (ch, 2))
            .ok_or(DecodeError::Invalid)
    }

    pub(super) fn encode(self, ch: char) -> Option<Encoded> {
        if ch.is_ascii() {
            return Some(Encoded::Byte(ch as u8));
        }
        if self == Self::Cp950
            && let Some(pair) = user_pair(ch)
        {
            return Some(Encoded::Pair(pair));
        }
        let cp = u16::try_from(u32::from(ch)).ok()?;
        let big5 = || dbcs::reverse(cp, &data::PAGE, data::ENCODE);
        let code = match self {
            Self::Standard => big5()?,
            Self::Cp950 => data::cp950_code(cp).or_else(|| {
                big5().filter(|&code| {
                    let [lead, trail] = code.to_be_bytes();
                    trail_index(trail).and_then(|i| self.pair_char(lead, i)) == Some(ch)
                })
            })?,
        };
        Some(Encoded::Pair(code.to_be_bytes()))
    }
}
