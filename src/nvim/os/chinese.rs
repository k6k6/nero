#![forbid(unsafe_code)]

#[path = "chinese_data.rs"]
mod data;

use super::dbcs::{self, DecodeError, Encoded};
use std::num::NonZeroU16;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Chinese {
    Gb2312,
    EucCn,
    Gbk,
    Cp936,
}

fn standard_cell([lead, trail]: [u8; 2]) -> bool {
    let (Some(row), Some(col)) = (lead.checked_sub(0xa1), trail.checked_sub(0xa1)) else {
        return false;
    };
    row < 94
        && col < 94
        && data::GB2312[usize::from(row)][usize::from(col / 8)] & (1 << (col % 8)) != 0
}

fn private_scalar(lead: u8, trail: u8, col: u8) -> Option<u16> {
    match (lead, trail) {
        (0xaa..=0xaf, 0xa1..=0xfe) => {
            Some(0xe000 + 94 * u16::from(lead - 0xaa) + u16::from(trail - 0xa1))
        }
        (0xf8..=0xfe, 0xa1..=0xfe) => {
            Some(0xe234 + 94 * u16::from(lead - 0xf8) + u16::from(trail - 0xa1))
        }
        (0xa1..=0xa2, 0x40..=0xa0) => Some(0xe4c6 + 96 * u16::from(lead - 0xa1) + u16::from(col)),
        _ => None,
    }
}

fn private_pair(cp: u16) -> Option<[u8; 2]> {
    let (start, width, lead) = match cp {
        0xe000..=0xe233 => (0xe000, 94, 0xaa),
        0xe234..=0xe4c5 => (0xe234, 94, 0xf8),
        0xe4c6..=0xe585 => (0xe4c6, 96, 0xa1),
        _ => return None,
    };
    let i = cp - start;
    let col = (i % width) as u8;
    let trail = if width == 94 {
        0xa1 + col
    } else if col < 63 {
        0x40 + col
    } else {
        0x41 + col
    };
    Some([lead + (i / width) as u8, trail])
}

/// Returns the GBK pair of `cp`, which GB18030 shares.
pub(super) fn gbk_code(cp: u16) -> Option<u16> {
    dbcs::reverse(cp, &data::PAGE, data::ENCODE)
}

/// Returns the column of `trail` in a row of GBK pairs.
#[inline]
fn column(trail: u8) -> Option<u8> {
    match trail {
        0x40..=0x7e => Some(trail - 0x40),
        0x80..=0xfe => Some(trail - 0x41),
        _ => None,
    }
}

/// Returns the character of the GBK pair `lead`, `trail`, which GB18030
/// shares. Inlined, as GB18030 reads most text through it.
#[inline]
pub(super) fn gbk_char(lead: u8, trail: u8) -> Option<u16> {
    let row = data::GBK.get(usize::from(lead.checked_sub(0x81)?))?;
    NonZeroU16::new(row[usize::from(column(trail)?)]).map(NonZeroU16::get)
}

impl Chinese {
    fn standard(self) -> bool {
        matches!(self, Self::Gb2312 | Self::EucCn)
    }

    pub(super) fn decode(self, src: &[u8]) -> Result<(char, usize), DecodeError> {
        let (&lead, rest) = src.split_first().ok_or(DecodeError::Incomplete)?;
        if lead.is_ascii() && self != Self::Gb2312 {
            return Ok((char::from(lead), 1));
        }
        if lead == 0x80 && self == Self::Cp936 {
            return Ok(('\u{20ac}', 1));
        }
        if !match self {
            Self::Gb2312 => matches!(lead, 0x21..=0x29 | 0x30..=0x77),
            Self::EucCn => (0xa1..=0xfe).contains(&lead),
            Self::Gbk | Self::Cp936 => (0x81..=0xfe).contains(&lead),
        } {
            return Err(DecodeError::Invalid);
        }
        let &trail = rest.first().ok_or(DecodeError::Incomplete)?;
        let pair = if self == Self::Gb2312 {
            if !(0x21..=0x7e).contains(&trail) {
                return Err(DecodeError::Invalid);
            }
            [lead | 0x80, trail | 0x80]
        } else {
            [lead, trail]
        };
        let [lead, trail] = pair;
        if self.standard() && !standard_cell(pair) {
            return Err(DecodeError::Invalid);
        }
        let col = column(trail).ok_or(DecodeError::Invalid)?;
        let alternative = match self {
            Self::Gb2312 | Self::EucCn => data::standard_scalar(u16::from_be_bytes(pair)),
            Self::Cp936 => private_scalar(lead, trail, col),
            Self::Gbk => None,
        };
        let cp = alternative
            .or_else(|| gbk_char(lead, trail))
            .ok_or(DecodeError::Invalid)?;
        Ok((char::from_u32(u32::from(cp)).unwrap(), 2))
    }

    pub(super) fn encode(self, ch: char) -> Option<Encoded> {
        if ch.is_ascii() && self != Self::Gb2312 {
            return Some(Encoded::Byte(ch as u8));
        }
        let cp = u16::try_from(u32::from(ch)).ok()?;
        if self == Self::Cp936 {
            if cp == 0x20ac {
                return Some(Encoded::Byte(0x80));
            }
            if let Some(pair) = private_pair(cp) {
                return Some(Encoded::Pair(pair));
            }
        }
        let common = || gbk_code(cp);
        let code = if self.standard() {
            data::standard_code(cp).or_else(|| {
                common().filter(|&v| {
                    standard_cell(v.to_be_bytes()) && data::standard_scalar(v).is_none()
                })
            })?
        } else {
            common()?
        };
        let code = if self == Self::Gb2312 {
            code & 0x7f7f
        } else {
            code
        };
        Some(Encoded::Pair(code.to_be_bytes()))
    }
}
