#![forbid(unsafe_code)]

use super::chinese::Chinese;
use super::dbcs::Encoded;
use super::iso2022_jp::Decoded;

#[derive(Clone, Copy, Default)]
pub(super) struct Hz {
    gb: bool,
}

impl Hz {
    pub(super) fn reset_sequence(self) -> &'static [u8] {
        if self.gb { b"~}" } else { b"" }
    }

    pub(super) fn decode(&mut self, src: &[u8]) -> Decoded {
        let mut start = 0;
        loop {
            let rest = &src[start..];
            let incomplete = if start == 0 {
                Decoded::Incomplete
            } else {
                Decoded::Shift(start)
            };
            match rest {
                [] | [b'~'] => return incomplete,
                [b'~', b'{', ..] if !self.gb => self.gb = true,
                [b'~', b'}', ..] if self.gb => self.gb = false,
                [b'~', b'~', ..] if !self.gb => return Decoded::Char('~', start + 2),
                [b'~', b'\n', ..] if !self.gb => {}
                [b'~', ..] => return Decoded::Invalid(start),
                [b, ..] if !self.gb => return Decoded::Char(char::from(*b), start + 1),
                [_] => return incomplete,
                _ => {
                    return match Chinese::Gb2312.decode(rest) {
                        Ok((ch, n)) => Decoded::Char(ch, start + n),
                        Err(_) => Decoded::Invalid(start),
                    };
                }
            }
            start += 2;
        }
    }

    pub(super) fn encode(&mut self, ch: char, out: &mut [u8; 8]) -> Option<usize> {
        if ch.is_ascii() {
            let end = self.reset_sequence();
            out[..end.len()].copy_from_slice(end);
            self.gb = false;
            out[end.len()] = ch as u8;
            if ch == '~' {
                out[end.len() + 1] = b'~';
                return Some(end.len() + 2);
            }
            return Some(end.len() + 1);
        }
        let Encoded::Pair(pair) = Chinese::Gb2312.encode(ch)? else {
            return None;
        };
        let offset = if self.gb { 0 } else { 2 };
        if !self.gb {
            out[..2].copy_from_slice(b"~{");
        }
        out[offset..offset + 2].copy_from_slice(&pair);
        self.gb = true;
        Some(offset + 2)
    }
}
