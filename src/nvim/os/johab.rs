#![forbid(unsafe_code)]

use super::{DecodeError, Encoded, data, standard_code, standard_scalar};

fn syllable(code: u16) -> Option<char> {
    let lead = ((code >> 10) & 31).checked_sub(2).filter(|&n| n < 19)?;
    let vowel = (code >> 5) & 31;
    let vowel = match vowel {
        3..=7 => vowel - 3,
        10..=15 => vowel - 5,
        18..=23 => vowel - 7,
        26..=29 => vowel - 9,
        _ => return None,
    };
    let tail = code & 31;
    let tail = match tail {
        1..=17 => tail - 1,
        19..=29 => tail - 2,
        _ => return None,
    };
    char::from_u32(0xac00 + u32::from((lead * 21 + vowel) * 28 + tail))
}

fn syllable_code(index: u16) -> u16 {
    let lead = index / (21 * 28) + 2;
    let vowel = index / 28 % 21;
    let vowel = vowel
        + match vowel {
            0..=4 => 3,
            5..=10 => 5,
            11..=16 => 7,
            _ => 9,
        };
    let tail = index % 28;
    0x8000 | (lead << 10) | (vowel << 5) | (tail + if tail < 17 { 1 } else { 2 })
}

// Each symbol or Hanja lead packs two 94-cell KS X 1001 rows.
fn symbol(lead: u8, trail: u8) -> Option<char> {
    let row = match lead {
        0xd9..=0xde => 0x21 + 2 * (lead - 0xd9),
        0xe0..=0xf9 => 0x4a + 2 * (lead - 0xe0),
        _ => return None,
    };
    let (row, col) = match trail {
        0x31..=0x7e => (row, trail - 0x10),
        0x91..=0xa0 => (row, trail - 0x22),
        0xa1..=0xfe => (row + 1, trail - 0x80),
        _ => return None,
    };
    // Modern standalone jamo have their own Hangul codes, not a second symbol code.
    if row == 0x24 && (0x21..=0x53).contains(&col) {
        return None;
    }
    standard_scalar(row, col, 0x21)
}

fn symbol_code(cp: u16) -> Option<u16> {
    let [row, col] = standard_code(cp)?.to_be_bytes();
    let (lead, offset) = match row {
        0x21..=0x2c => (0xd9, row - 0x21),
        0x4a..=0x7d => (0xe0, row - 0x4a),
        _ => return None,
    };
    let trail = if offset % 2 == 1 {
        col + 0x80
    } else if col <= 0x6e {
        col + 0x10
    } else {
        col + 0x22
    };
    Some(u16::from_be_bytes([lead + offset / 2, trail]))
}

pub(super) fn decode(lead: u8, rest: &[u8]) -> Result<(char, usize), DecodeError> {
    if lead.is_ascii() {
        return Ok((
            if lead == b'\\' {
                '\u{20a9}'
            } else {
                char::from(lead)
            },
            1,
        ));
    }
    if !matches!(lead, 0x84..=0xd3 | 0xd9..=0xde | 0xe0..=0xf9) {
        return Err(DecodeError::Invalid);
    }
    let &trail = rest.first().ok_or(DecodeError::Incomplete)?;
    let ch = if lead <= 0xd3 {
        let code = u16::from_be_bytes([lead, trail]);
        syllable(code).or_else(|| data::johab_jamo(code))
    } else {
        symbol(lead, trail)
    };
    ch.map(|ch| (ch, 2)).ok_or(DecodeError::Invalid)
}

pub(super) fn encode(ch: char) -> Option<Encoded> {
    match ch {
        '\\' => return None,
        '\u{20a9}' => return Some(Encoded::Byte(b'\\')),
        ch if ch.is_ascii() => return Some(Encoded::Byte(ch as u8)),
        _ => {}
    }
    let cp = u16::try_from(u32::from(ch)).ok()?;
    let code = match cp {
        0xac00..=0xd7a3 => syllable_code(cp - 0xac00),
        0x3131..=0x3163 => data::JOHAB_JAMO[usize::from(cp - 0x3131)],
        _ => symbol_code(cp)?,
    };
    Some(Encoded::Pair(code.to_be_bytes()))
}
