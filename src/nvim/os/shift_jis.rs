#![forbid(unsafe_code)]

#[path = "shift_jis_data.rs"]
mod data;

use super::dbcs::{self, DecodeError, Encoded};
use std::num::NonZeroU16;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ShiftJis {
    Standard,
    Cp932,
}

fn extension(lead: u8) -> bool {
    matches!(lead, 0x87 | 0xed | 0xee | 0xfa..=0xfc)
}

fn trail_index(byte: u8) -> Option<u8> {
    match byte {
        0x40..=0x7e => Some(byte - 0x40),
        0x80..=0xfc => Some(byte - 0x41),
        _ => None,
    }
}

/// Returns the CP932 character at the 1-based JIS `row` and `cell`, if
/// `accept` admits the lead byte that holds them.
#[inline(always)]
fn cp932_char(row: u8, cell: u8, accept: impl FnOnce(u8) -> bool) -> Option<char> {
    if !(1..=94).contains(&row) || !(1..=94).contains(&cell) {
        return None;
    }
    // Shift-JIS packs two rows into each lead byte and skips the
    // single-byte katakana leads.
    let lead = 0x81 + (row - 1) / 2;
    let lead = if lead < 0xa0 { lead } else { lead + 0x40 };
    if !accept(lead) {
        return None;
    }
    let index = 94 * usize::from((row - 1) % 2) + usize::from(cell - 1);
    let cp = NonZeroU16::new(data::PAIRS[usize::from(data::ROW[usize::from(lead)])][index])?;
    char::from_u32(u32::from(cp.get()))
}

/// Returns the JIS X 0208 character at the 1-based `row` and `cell`.
pub(super) fn jis_x0208(row: u8, cell: u8) -> Option<char> {
    cp932_char(row, cell, |lead| !extension(lead))
}

/// Returns the CP932 character at the 1-based `row` and `cell` of rows 89
/// to 92, which hold NEC's selection of IBM's extensions.
pub(super) fn nec_selected(row: u8, cell: u8) -> Option<char> {
    cp932_char(row, cell, |lead| matches!(lead, 0xed | 0xee))
}

/// Returns the 1-based row and cell of `ch` in JIS X 0208.
#[inline]
pub(super) fn jis_x0208_position(ch: char) -> Option<(u8, u8)> {
    let cp = u16::try_from(u32::from(ch)).ok()?;
    let [lead, trail] = dbcs::reverse(cp, &data::PAGE, data::ENCODE)?.to_be_bytes();
    if extension(lead) {
        return None;
    }
    let index = trail_index(trail)?;
    let pair = if lead < 0xe0 {
        lead - 0x81
    } else {
        lead - 0xc1
    };
    Some((2 * pair + 1 + index / 94, index % 94 + 1))
}

impl ShiftJis {
    pub(super) fn decode(self, src: &[u8]) -> Result<(char, usize), DecodeError> {
        let (&lead, rest) = src.split_first().ok_or(DecodeError::Incomplete)?;
        match lead {
            0x5c if self == Self::Standard => return Ok(('\u{a5}', 1)),
            0x7e if self == Self::Standard => return Ok(('\u{203e}', 1)),
            0..=0x7f => return Ok((char::from(lead), 1)),
            0xa1..=0xdf => {
                let cp = 0xff61 + u32::from(lead - 0xa1);
                return Ok((char::from_u32(cp).unwrap(), 1));
            }
            0x81..=0x9f | 0xe0..=0xea | 0xf0..=0xf9 => {}
            0xed..=0xee | 0xfa..=0xff if self == Self::Cp932 => {}
            _ => return Err(DecodeError::Invalid),
        }
        let &trail = rest.first().ok_or(DecodeError::Incomplete)?;
        let index = trail_index(trail).ok_or(DecodeError::Invalid)?;
        if (0xf0..=0xf9).contains(&lead) {
            let cp = 0xe000 + 188 * u32::from(lead - 0xf0) + u32::from(index);
            return Ok((char::from_u32(cp).unwrap(), 2));
        }
        if self == Self::Standard && extension(lead) {
            return Err(DecodeError::Invalid);
        }
        let row = data::ROW[usize::from(lead)];
        // No double-byte sequence represents NUL; zero cells denote unassigned pairs.
        let cp = NonZeroU16::new(data::PAIRS[usize::from(row)][usize::from(index)])
            .ok_or(DecodeError::Invalid)?;
        Ok((char::from_u32(u32::from(cp.get())).unwrap(), 2))
    }

    pub(super) fn encode(self, ch: char) -> Option<Encoded> {
        match ch {
            '\\' | '~' if self == Self::Standard => return None,
            '\u{a5}' if self == Self::Standard => return Some(Encoded::Byte(0x5c)),
            '\u{203e}' if self == Self::Standard => return Some(Encoded::Byte(0x7e)),
            c if c.is_ascii() => return Some(Encoded::Byte(c as u8)),
            '\u{ff61}'..='\u{ff9f}' => {
                return Some(Encoded::Byte(0xa1 + (ch as u32 - 0xff61) as u8));
            }
            '\u{e000}'..='\u{e757}' => {
                let index = ch as u32 - 0xe000;
                let trail = (index % 188) as u8;
                return Some(Encoded::Pair([
                    0xf0 + (index / 188) as u8,
                    trail + if trail < 63 { 0x40 } else { 0x41 },
                ]));
            }
            _ => {}
        }
        let cp = u16::try_from(u32::from(ch)).ok()?;
        let code = match dbcs::reverse(cp, &data::PAGE, data::ENCODE) {
            Some(code) => code,
            None if self == Self::Cp932 => data::encode_alias(cp)?,
            None => return None,
        };
        let bytes = code.to_be_bytes();
        (self == Self::Cp932 || !extension(bytes[0])).then_some(Encoded::Pair(bytes))
    }
}
