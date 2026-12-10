#![forbid(unsafe_code)]

#[path = "korean_data.rs"]
mod data;
#[path = "johab.rs"]
mod johab;

use super::dbcs::{self, DecodeError, Encoded};
use std::num::NonZeroU16;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Korean {
    KsX1001,
    EucKr,
    Cp949,
    Johab,
}

fn standard_scalar(row: u8, col: u8, origin: u8) -> Option<char> {
    let row = data::KS.get(usize::from(row.checked_sub(origin)?))?;
    let cp = NonZeroU16::new(*row.get(usize::from(col.checked_sub(origin)?))?)?;
    char::from_u32(u32::from(cp.get()))
}

fn standard_code(cp: u16) -> Option<u16> {
    dbcs::reverse(cp, &data::PAGE, data::ENCODE)
}

fn extended_index(lead: u8, trail: u8) -> Option<usize> {
    let col = usize::from(match trail {
        0x41..=0x5a => trail - 0x41,
        0x61..=0x7a => 26 + (trail - 0x61),
        0x81..=0xfe => 52 + (trail - 0x81),
        _ => return None,
    });
    match lead {
        0x81..=0xa0 => Some(178 * usize::from(lead - 0x81) + col),
        0xa1..=0xc5 if col < 84 => Some(32 * 178 + 84 * usize::from(lead - 0xa1) + col),
        0xc6 if col < 18 => Some(32 * 178 + 37 * 84 + col),
        _ => None,
    }
}

fn extended_pair(index: usize) -> [u8; 2] {
    let (lead, col) = if index < 32 * 178 {
        (0x81 + (index / 178) as u8, (index % 178) as u8)
    } else {
        let rest = index - 32 * 178;
        (0xa1 + (rest / 84) as u8, (rest % 84) as u8)
    };
    let trail = match col {
        0..=25 => 0x41 + col,
        26..=51 => 0x61 + (col - 26),
        _ => 0x81 + (col - 52),
    };
    [lead, trail]
}

impl Korean {
    pub(super) fn decode(self, src: &[u8]) -> Result<(char, usize), DecodeError> {
        let (&lead, rest) = src.split_first().ok_or(DecodeError::Incomplete)?;
        let is_lead = match self {
            Self::Johab => return johab::decode(lead, rest),
            Self::EucKr | Self::Cp949 if lead.is_ascii() => return Ok((char::from(lead), 1)),
            Self::KsX1001 => matches!(lead, 0x21..=0x2c | 0x30..=0x48 | 0x4a..=0x7d),
            Self::EucKr => (0xa1..=0xfe).contains(&lead),
            Self::Cp949 => (0x81..=0xfe).contains(&lead),
        };
        if !is_lead {
            return Err(DecodeError::Invalid);
        }
        let &trail = rest.first().ok_or(DecodeError::Incomplete)?;
        if self == Self::Cp949 {
            if let Some(index) = extended_index(lead, trail) {
                let cp = data::EXTENDED_HANGUL[index];
                return Ok((char::from_u32(u32::from(cp)).unwrap(), 2));
            }
            if matches!(lead, 0xc9 | 0xfe) && (0xa1..=0xfe).contains(&trail) {
                let cp = if lead == 0xc9 { 0xe000 } else { 0xe05e } + u32::from(trail - 0xa1);
                return Ok((char::from_u32(cp).unwrap(), 2));
            }
            if [lead, trail] == [0xa2, 0xe8] {
                return Err(DecodeError::Invalid);
            }
        }
        let first = if self == Self::KsX1001 { 0x21 } else { 0xa1 };
        standard_scalar(lead, trail, first)
            .map(|ch| (ch, 2))
            .ok_or(DecodeError::Invalid)
    }

    pub(super) fn encode(self, ch: char) -> Option<Encoded> {
        if self == Self::Johab {
            return johab::encode(ch);
        }
        if ch.is_ascii() && self != Self::KsX1001 {
            return Some(Encoded::Byte(ch as u8));
        }
        let cp = u16::try_from(u32::from(ch)).ok()?;
        if self == Self::Cp949 {
            if (0xe000..=0xe0bb).contains(&cp) {
                let index = (cp - 0xe000) as u8;
                return Some(Encoded::Pair([
                    if index < 94 { 0xc9 } else { 0xfe },
                    0xa1 + index % 94,
                ]));
            }
            if (0xac00..=0xd7a3).contains(&cp)
                && let Ok(i) = data::EXTENDED_HANGUL.binary_search(&cp)
            {
                return Some(Encoded::Pair(extended_pair(i)));
            }
        }
        let code = standard_code(cp)?;
        let pair = match self {
            Self::KsX1001 => code,
            Self::Cp949 if code == 0x2268 => return None,
            _ => code | 0x8080,
        };
        Some(Encoded::Pair(pair.to_be_bytes()))
    }
}
