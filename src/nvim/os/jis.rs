#![forbid(unsafe_code)]

//! EUC-JP and the 94x94 JIS X 0208 and JIS X 0212 character sets, as GNU
//! libiconv converts them.

#[path = "jis_x0212_data.rs"]
mod data;

use super::dbcs::{self, DecodeError, Encoded};
use super::shift_jis::{jis_x0208, jis_x0208_position};
use std::num::NonZeroU16;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Jis {
    EucJp,
    X0208,
    X0212,
}

/// EUC-JP and CP50221 rows from here on hold user-defined characters,
/// which map to consecutive private-use scalars.
pub(super) const USER_ROWS: u8 = 85;
/// Private-use scalars of the JIS X 0208 user-defined rows, then those of
/// JIS X 0212.
pub(super) const USER_CHARS: u32 = 0xe000;
pub(super) const USER_CHARS_PER_SET: u32 = 94 * (94 - USER_ROWS as u32 + 1);

/// Returns the JIS X 0212 character at the 1-based `row` and `cell`.
pub(super) fn jis_x0212(row: u8, cell: u8) -> Option<char> {
    let row = data::X0212.get(usize::from(row.checked_sub(1)?))?;
    let cp = NonZeroU16::new(*row.get(usize::from(cell.checked_sub(1)?))?)?;
    char::from_u32(u32::from(cp.get()))
}

/// Returns the 1-based row and cell of `ch` in JIS X 0212.
pub(super) fn jis_x0212_position(ch: char) -> Option<(u8, u8)> {
    let cp = u16::try_from(u32::from(ch)).ok()?;
    let [row, cell] = dbcs::reverse(cp, &data::PAGE, data::ENCODE)?.to_be_bytes();
    Some((row - 0x20, cell - 0x20))
}

/// Returns the row or cell that the EUC-JP byte at `i` selects.
fn euc_position(src: &[u8], i: usize) -> Result<u8, DecodeError> {
    match src.get(i) {
        None => Err(DecodeError::Incomplete),
        Some(&b @ 0xa1..=0xfe) => Ok(b - 0xa0),
        Some(_) => Err(DecodeError::Invalid),
    }
}

fn euc_char(
    row: u8,
    cell: u8,
    set: u32,
    lookup: fn(u8, u8) -> Option<char>,
) -> Result<char, DecodeError> {
    if row < USER_ROWS {
        return lookup(row, cell).ok_or(DecodeError::Invalid);
    }
    let index = 94 * u32::from(row - USER_ROWS) + u32::from(cell - 1);
    Ok(char::from_u32(USER_CHARS + set * USER_CHARS_PER_SET + index).unwrap())
}

fn decode_euc_jp(src: &[u8]) -> Result<(char, usize), DecodeError> {
    let &lead = src.first().ok_or(DecodeError::Incomplete)?;
    match lead {
        0..=0x7f => Ok((char::from(lead), 1)),
        0x8e => match *src.get(1).ok_or(DecodeError::Incomplete)? {
            kana @ 0xa1..=0xdf => {
                let cp = 0xff61 + u32::from(kana - 0xa1);
                Ok((char::from_u32(cp).unwrap(), 2))
            }
            _ => Err(DecodeError::Invalid),
        },
        0x8f => {
            let row = euc_position(src, 1)?;
            let cell = euc_position(src, 2)?;
            Ok((euc_char(row, cell, 1, jis_x0212)?, 3))
        }
        0xa1..=0xfe => {
            let cell = euc_position(src, 1)?;
            Ok((euc_char(lead - 0xa0, cell, 0, jis_x0208)?, 2))
        }
        _ => Err(DecodeError::Invalid),
    }
}

fn encode_euc_jp(ch: char) -> Option<Encoded> {
    let euc = |position: u8| position + 0xa0;
    Some(match ch {
        _ if ch.is_ascii() => Encoded::Byte(ch as u8),
        // libiconv writes the JIS-Roman yen sign and overline at their
        // JIS X 0201 bytes.
        '\u{a5}' => Encoded::Byte(0x5c),
        '\u{203e}' => Encoded::Byte(0x7e),
        '\u{ff61}'..='\u{ff9f}' => Encoded::Pair([0x8e, 0xa1 + (ch as u32 - 0xff61) as u8]),
        '\u{e000}'..='\u{e757}' => {
            let index = ch as u32 - USER_CHARS;
            let (set, index) = (index / USER_CHARS_PER_SET, index % USER_CHARS_PER_SET);
            let pair = [
                euc(USER_ROWS + (index / 94) as u8),
                euc(1 + (index % 94) as u8),
            ];
            if set == 0 {
                Encoded::Pair(pair)
            } else {
                Encoded::Triple([0x8f, pair[0], pair[1]])
            }
        }
        _ => {
            if let Some((row, cell)) = jis_x0208_position(ch) {
                Encoded::Pair([euc(row), euc(cell)])
            } else {
                let (row, cell) = jis_x0212_position(ch)?;
                Encoded::Triple([0x8f, euc(row), euc(cell)])
            }
        }
    })
}

impl Jis {
    pub(super) fn decode(self, src: &[u8]) -> Result<(char, usize), DecodeError> {
        let lookup = match self {
            Self::EucJp => return decode_euc_jp(src),
            Self::X0208 => jis_x0208,
            Self::X0212 => jis_x0212,
        };
        let (&lead, rest) = src.split_first().ok_or(DecodeError::Incomplete)?;
        let row = lead.wrapping_sub(0x20);
        let Some(&trail) = rest.first() else {
            // Only a row with characters waits for a second byte.
            return Err(if (1..=94).any(|cell| lookup(row, cell).is_some()) {
                DecodeError::Incomplete
            } else {
                DecodeError::Invalid
            });
        };
        lookup(row, trail.wrapping_sub(0x20))
            .map(|ch| (ch, 2))
            .ok_or(DecodeError::Invalid)
    }

    pub(super) fn encode(self, ch: char) -> Option<Encoded> {
        let (row, cell) = match self {
            Self::EucJp => return encode_euc_jp(ch),
            Self::X0208 => jis_x0208_position(ch)?,
            Self::X0212 => jis_x0212_position(ch)?,
        };
        Some(Encoded::Pair([row + 0x20, cell + 0x20]))
    }
}
