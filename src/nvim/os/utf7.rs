#![forbid(unsafe_code)]

//! UTF-7 (RFC 2152), as GNU libiconv converts it: `+` starts base64 text
//! that holds UTF-16, and the first byte that is not a base64 digit ends
//! it. A `-` that ends base64 text is dropped.

/// The base64 digits, in order of value.
const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Each digit, followed by the `-` that ends base64 text.
static ENDINGS: [[u8; 2]; 64] = {
    let mut endings = [[0; 2]; 64];
    let mut i = 0;
    while i < 64 {
        endings[i] = [DIGITS[i], b'-'];
        i += 1;
    }
    endings
};

const fn ascii_set(bytes: &[u8]) -> u128 {
    let mut set = 0;
    let mut i = 0;
    while i < bytes.len() {
        set |= 1 << bytes[i];
        i += 1;
    }
    set
}

/// The characters that libiconv writes as themselves.
const DIRECT: u128 =
    ascii_set(b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789'(),-./:? \t\n\r");

/// The characters that libiconv reads as themselves: the direct characters
/// and the optional direct characters, which it writes in base64.
const READ_DIRECTLY: u128 = DIRECT | ascii_set(b"!\"#$%&*;<=>@[]^_`{|}");

/// The characters that a reader would take as part of base64 text before
/// them.
const EXTENDS_BASE64: u128 = ascii_set(DIGITS) | ascii_set(b"-");

fn contains(set: u128, byte: u8) -> bool {
    byte < 128 && set >> byte & 1 != 0
}

fn digit_value(byte: u8) -> Option<u32> {
    Some(u32::from(match byte {
        b'A'..=b'Z' => byte - b'A',
        b'a'..=b'z' => byte - b'a' + 26,
        b'0'..=b'9' => byte - b'0' + 52,
        b'+' => 62,
        b'/' => 63,
        _ => return None,
    }))
}

/// The bits of base64 text that do not fill a byte yet, when reading, or a
/// digit, when writing.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Bits {
    value: u32,
    count: u32,
}

impl Bits {
    fn push(&mut self, value: u32, count: u32) {
        self.value = self.value << count | value;
        self.count += count;
    }

    /// Removes the first `count` bits, if there are that many.
    fn pop(&mut self, count: u32) -> Option<u32> {
        self.count = self.count.checked_sub(count)?;
        let first = self.value >> self.count;
        self.value &= (1 << self.count) - 1;
        Some(first)
    }

    /// The value of the digit that holds the bits, padded with zero bits,
    /// if there are any.
    fn last_digit(self) -> Option<usize> {
        (self.count > 0).then(|| (self.value << (6 - self.count)) as usize)
    }
}

/// What base64 text holds next.
enum Unit {
    /// A UTF-16 unit, or the scalar value of a surrogate pair, the number of
    /// digits that hold it, and the bits after it.
    Read(u32, usize, Bits),
    /// The base64 text ends at a byte that is not a digit.
    End {
        dash: bool,
    },
    Incomplete,
    Invalid,
}

/// Reads a UTF-16 unit, or a surrogate pair, from base64 text that has
/// `bits` left over from earlier digits.
fn read_unit(mut bits: Bits, src: &[u8]) -> Unit {
    let mut unit = 0;
    let mut bytes = 0;
    for (read, &byte) in src.iter().enumerate() {
        let Some(digit) = digit_value(byte) else {
            // Base64 text ends only between units, and the bits that pad its
            // last digit must be zero.
            return if read == 0 && bits.value == 0 {
                Unit::End { dash: byte == b'-' }
            } else {
                Unit::Invalid
            };
        };
        bits.push(digit, 6);
        let Some(byte) = bits.pop(8) else {
            continue;
        };
        unit = unit << 8 | byte;
        bytes += 1;
        match bytes {
            // A high surrogate is read with the low surrogate after it.
            2 if (0xd800..0xdc00).contains(&unit) => {}
            2 => return Unit::Read(unit, read + 1, bits),
            4 => {
                let (high, low) = (unit >> 16, unit & 0xffff);
                if !(0xdc00..0xe000).contains(&low) {
                    return Unit::Invalid;
                }
                let scalar = 0x10000 + ((high - 0xd800) << 10) + (low - 0xdc00);
                return Unit::Read(scalar, read + 1, bits);
            }
            _ => {}
        }
    }
    Unit::Incomplete
}

pub(super) enum Decoded {
    /// A character and the bytes up to its end, including any `+` or `-`
    /// before it that starts or ends base64 text.
    Char(char, usize),
    /// A low surrogate without a high surrogate before it, which libiconv
    /// reads as a value, and the bytes up to its end.
    Surrogate(u32, usize),
    /// Bytes that only start or end base64 text, with nothing after them
    /// yet.
    Shift(usize),
    Incomplete,
    /// Invalid bytes after this many bytes that start or end base64 text.
    Invalid(usize),
}

/// A UTF-7 converter and its state.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Utf7 {
    /// The bits left over in base64 text, or `None` outside it.
    base64: Option<Bits>,
}

impl Utf7 {
    pub(super) fn copy_ascii_prefix(&self, src: &[u8], out: &mut [u8]) -> usize {
        if self.base64.is_some() {
            return 0;
        }
        let copied = src[..src.len().min(out.len())]
            .iter()
            .take_while(|&&byte| contains(DIRECT, byte))
            .count();
        out[..copied].copy_from_slice(&src[..copied]);
        copied
    }

    pub(super) fn reset(&mut self) {
        self.base64 = None;
    }

    /// The bytes that end base64 text, if it has started.
    pub(super) fn reset_sequence(self) -> &'static [u8] {
        match self.base64.map(Bits::last_digit) {
            None => &[],
            Some(None) => b"-",
            Some(Some(digit)) => &ENDINGS[digit],
        }
    }

    /// Decodes the next character, starting or ending base64 text at the
    /// bytes before it. As in libiconv, an invalid byte that ends base64
    /// text still ends it.
    pub(super) fn decode(&mut self, src: &[u8]) -> Decoded {
        let mut start = 0;
        loop {
            let wait = if start == 0 {
                Decoded::Incomplete
            } else {
                Decoded::Shift(start)
            };
            let Some(bits) = self.base64 else {
                let Some(&byte) = src.get(start) else {
                    return wait;
                };
                if contains(READ_DIRECTLY, byte) {
                    return Decoded::Char(char::from(byte), start + 1);
                }
                if byte != b'+' {
                    return Decoded::Invalid(start);
                }
                match src.get(start + 1) {
                    None => return wait,
                    Some(b'-') => return Decoded::Char('+', start + 2),
                    Some(_) => {
                        start += 1;
                        self.base64 = Some(Bits::default());
                    }
                }
                continue;
            };
            match read_unit(bits, &src[start..]) {
                Unit::Read(value, digits, bits) => {
                    self.base64 = Some(bits);
                    let end = start + digits;
                    return match char::from_u32(value) {
                        Some(ch) => Decoded::Char(ch, end),
                        None => Decoded::Surrogate(value, end),
                    };
                }
                Unit::End { dash } => {
                    start += usize::from(dash);
                    self.base64 = None;
                }
                Unit::Incomplete => return wait,
                Unit::Invalid => return Decoded::Invalid(start),
            }
        }
    }

    /// Encodes `value`, a character or a surrogate. As in libiconv, base64
    /// holds every character but the direct ones, and a `-` ends it only
    /// before a character that would otherwise be read as part of it.
    pub(super) fn encode(&mut self, value: u32, out: &mut [u8; 8]) -> Option<usize> {
        let direct = u8::try_from(value)
            .ok()
            .filter(|&byte| contains(DIRECT, byte));
        let (mut bits, mut len) = match (self.base64, direct) {
            (None, Some(byte)) => {
                out[0] = byte;
                return Some(1);
            }
            (None, None) if value == u32::from(b'+') => {
                out[..2].copy_from_slice(b"+-");
                return Some(2);
            }
            (None, None) => {
                out[0] = b'+';
                (Bits::default(), 1)
            }
            (Some(bits), Some(byte)) => {
                let mut len = 0;
                if let Some(digit) = bits.last_digit() {
                    out[len] = DIGITS[digit];
                    len += 1;
                }
                if contains(EXTENDS_BASE64, byte) {
                    out[len] = b'-';
                    len += 1;
                }
                out[len] = byte;
                self.base64 = None;
                return Some(len + 1);
            }
            (Some(bits), None) => (bits, 0),
        };
        let (units, bytes) = match value {
            0..0x10000 => (value, 2),
            0x10000..0x110000 => {
                let offset = value - 0x10000;
                let high = 0xd800 + (offset >> 10);
                let low = 0xdc00 + (offset & 0x3ff);
                (high << 16 | low, 4)
            }
            _ => return None,
        };
        for byte in (0..bytes).rev() {
            bits.push(units >> (8 * byte) & 0xff, 8);
            while let Some(digit) = bits.pop(6) {
                out[len] = DIGITS[digit as usize];
                len += 1;
            }
        }
        self.base64 = Some(bits);
        Some(len)
    }
}
