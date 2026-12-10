#![forbid(unsafe_code)]

use super::dbcs::DecodeError;

#[derive(Clone, Copy)]
pub(super) enum Escaped {
    C99,
    Java,
}

fn hex(src: &[u8], digits: usize) -> Result<Option<u32>, DecodeError> {
    let mut value = 0;
    for i in 0..digits {
        let b = *src.get(i).ok_or(DecodeError::Incomplete)?;
        let Some(n) = char::from(b).to_digit(16) else {
            return Ok(None);
        };
        value = (value << 4) | n;
    }
    Ok(Some(value))
}

fn write_escape(value: u32, prefix: u8, out: &mut [u8]) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    out[..2].copy_from_slice(&[b'\\', prefix]);
    let mut v = value;
    for digit in out[2..].iter_mut().rev() {
        *digit = HEX[(v & 15) as usize];
        v >>= 4;
    }
}

impl Escaped {
    pub(super) fn decode(self, src: &[u8]) -> Result<(u32, usize), DecodeError> {
        let literal = Ok((u32::from(src[0]), 1));
        if src[0] != b'\\' {
            return if matches!(self, Self::C99) && src[0] >= 0xa0 {
                Err(DecodeError::Invalid)
            } else {
                literal
            };
        }
        let width = match (self, *src.get(1).ok_or(DecodeError::Incomplete)?) {
            (_, b'u') => 4,
            (Self::C99, b'U') => 8,
            _ => return literal,
        };
        let Some(v) = hex(&src[2..], width)? else {
            return literal;
        };
        match (self, v) {
            (Self::C99, 0x24 | 0x40 | 0x60) => {}
            (Self::C99, 0..0xa0 | 0xd800..=0xdfff) => return Err(DecodeError::Invalid),
            (Self::Java, 0xd800..=0xdbff) => {
                for (offset, expected) in [(6, b'\\'), (7, b'u')] {
                    if *src.get(offset).ok_or(DecodeError::Incomplete)? != expected {
                        return literal;
                    }
                }
                let Some(low @ 0xdc00..=0xdfff) = hex(&src[8..], 4)? else {
                    return literal;
                };
                return Ok((0x10000 + ((v - 0xd800) << 10) + low - 0xdc00, 12));
            }
            (Self::Java, 0xdc00..=0xdfff) => return literal,
            _ => {}
        }
        Ok((v, width + 2))
    }

    pub(super) fn encode(self, v: u32, out: &mut [u8; 12]) -> Option<usize> {
        match (self, v) {
            (_, 0..0x80) | (Self::C99, 0x80..0xa0) => {
                out[0] = v as u8;
                Some(1)
            }
            (_, 0..=0xffff) => {
                write_escape(v, b'u', &mut out[..6]);
                Some(6)
            }
            (Self::C99, _) => {
                write_escape(v, b'U', &mut out[..10]);
                Some(10)
            }
            (Self::Java, 0x10000..=0x10ffff) => {
                let offset = v - 0x10000;
                write_escape(0xd800 + (offset >> 10), b'u', &mut out[..6]);
                write_escape(0xdc00 + (offset & 0x3ff), b'u', &mut out[6..]);
                Some(12)
            }
            _ => None,
        }
    }
}
