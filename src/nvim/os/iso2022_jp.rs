#![forbid(unsafe_code)]

//! ISO-2022-JP, ISO-2022-JP-1, ISO-2022-JP-2 and Microsoft's CP50221, as
//! GNU libiconv converts them: escape sequences switch the character set of
//! the 7-bit bytes after them.

#[path = "cp50221_data.rs"]
mod cp50221;

use super::chinese::Chinese;
use super::dbcs::{DecodeError, Encoded};
use super::jis::{USER_CHARS, USER_CHARS_PER_SET, USER_ROWS, jis_x0212, jis_x0212_position};
use super::korean::Korean;
use super::shift_jis::{jis_x0208, jis_x0208_position, nec_selected};
use super::single_byte::SingleByte;
use std::num::NonZeroU16;

const ESC: u8 = 0x1b;
const SO: u8 = 0x0e;
const SI: u8 = 0x0f;

/// The 1-based JIS X 0208 row of NEC's special characters in CP50221.
const NEC_ROW: u8 = 13;
/// The first 1-based JIS X 0212 row of IBM's extensions in CP50221, which
/// fill the rows up to the user-defined ones.
const IBM_ROW: u8 = 83;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Variant {
    Jp,
    /// Adds JIS X 0212.
    Jp1,
    /// Adds JIS X 0201 katakana, GB 2312, KS C 5601, and the upper halves
    /// of ISO-8859-1 and ISO-8859-7.
    Jp2,
    /// Microsoft's ISO-2022-JP-MS: JIS X 0201 katakana, and JIS X 0208 and
    /// JIS X 0212 with Windows' extensions.
    Ms,
}

/// A character set designated to G0, the set of the bytes that follow.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Charset {
    Ascii,
    /// JIS X 0201 Roman: ASCII with a yen sign and an overline.
    Roman,
    /// JIS X 0201 katakana.
    Katakana,
    X0208,
    X0212,
    Gb2312,
    Ksc5601,
}

impl Charset {
    fn escape(self) -> &'static [u8] {
        match self {
            Self::Ascii => b"\x1b(B",
            Self::Roman => b"\x1b(J",
            Self::Katakana => b"\x1b(I",
            Self::X0208 => b"\x1b$B",
            Self::X0212 => b"\x1b$(D",
            Self::Gb2312 => b"\x1b$A",
            Self::Ksc5601 => b"\x1b$(C",
        }
    }

    fn width(self) -> usize {
        match self {
            Self::Ascii | Self::Roman | Self::Katakana => 1,
            Self::X0208 | Self::X0212 | Self::Gb2312 | Self::Ksc5601 => 2,
        }
    }

    fn decode_byte(self, byte: u8) -> Option<char> {
        match (self, byte) {
            (_, 0x80..) => None,
            (Self::Roman, 0x5c) => Some('\u{a5}'),
            (Self::Roman, 0x7e) => Some('\u{203e}'),
            (Self::Ascii | Self::Roman, _) => Some(char::from(byte)),
            (Self::Katakana, 0x21..=0x5f) => char::from_u32(0xff61 + u32::from(byte - 0x21)),
            _ => None,
        }
    }

    /// Decodes a pair of 7-bit bytes, with CP50221's extensions to JIS X 0208
    /// and JIS X 0212 if `MS`.
    fn decode_pair<const MS: bool>(self, pair: [u8; 2]) -> Option<char> {
        let [row, cell] = pair.map(|b| b.wrapping_sub(0x20));
        match self {
            Self::X0208 if MS => ms_x0208(row, cell),
            Self::X0212 if MS => ms_x0212(row, cell),
            Self::X0208 => jis_x0208(row, cell),
            Self::X0212 => jis_x0212(row, cell),
            Self::Gb2312 => Some(Chinese::Gb2312.decode(&pair).ok()?.0),
            Self::Ksc5601 => Some(Korean::KsX1001.decode(&pair).ok()?.0),
            Self::Ascii | Self::Roman | Self::Katakana => None,
        }
    }
}

/// Returns the character at `index` in `cells`, consecutive rows of a
/// CP50221 extension.
fn extension_char(cells: &[u16], index: usize) -> Option<char> {
    let cp = NonZeroU16::new(*cells.get(index)?)?;
    char::from_u32(u32::from(cp.get()))
}

/// Returns the private-use character at the 1-based `row` and `cell` of the
/// user-defined rows of a set whose first such cell is `first`.
fn user_char(first: u32, row: u8, cell: u8) -> Option<char> {
    if !(USER_ROWS..=94).contains(&row) || !(1..=94).contains(&cell) {
        return None;
    }
    let index = 94 * u32::from(row - USER_ROWS) + u32::from(cell - 1);
    char::from_u32(first + index)
}

/// Returns the character at the 1-based `row` and `cell` of CP50221's
/// JIS X 0208.
fn ms_x0208(row: u8, cell: u8) -> Option<char> {
    match row {
        NEC_ROW => extension_char(&cp50221::NEC_ROW, usize::from(cell.checked_sub(1)?)),
        // libiconv reads the rows of NEC's selection of IBM's extensions as
        // CP932 does, and the rest as user-defined characters.
        USER_ROWS.. => nec_selected(row, cell).or_else(|| user_char(USER_CHARS, row, cell)),
        _ => jis_x0208(row, cell),
    }
}

/// Returns the character at the 1-based `row` and `cell` of CP50221's
/// JIS X 0212.
fn ms_x0212(row: u8, cell: u8) -> Option<char> {
    match row {
        IBM_ROW..USER_ROWS if (1..=94).contains(&cell) => {
            let index = 94 * usize::from(row - IBM_ROW) + usize::from(cell - 1);
            extension_char(&cp50221::IBM_ROWS, index)
        }
        USER_ROWS.. => user_char(USER_CHARS + USER_CHARS_PER_SET, row, cell),
        _ => jis_x0212(row, cell),
    }
}

/// Returns the 7-bit bytes of `ch` in a CP50221 extension.
fn extension_bytes(codes: &[(u16, u16)], ch: char) -> Option<[u8; 2]> {
    let cp = u16::try_from(u32::from(ch)).ok()?;
    let i = codes.binary_search_by_key(&cp, |&(cp, _)| cp).ok()?;
    Some(codes[i].1.to_be_bytes())
}

/// An ISO-8859 upper half designated to G2. Each of its characters follows
/// the single shift ESC N.
#[derive(Clone, Copy, PartialEq, Eq)]
enum G2 {
    Latin1,
    Greek,
}

impl G2 {
    fn escape(self) -> &'static [u8] {
        match self {
            Self::Latin1 => b"\x1b.A",
            Self::Greek => b"\x1b.F",
        }
    }

    fn set(self) -> SingleByte {
        const LATIN1: SingleByte = SingleByte::named("iso-8859-1");
        const GREEK: SingleByte = SingleByte::named("iso-8859-7");
        match self {
            Self::Latin1 => LATIN1,
            Self::Greek => GREEK,
        }
    }

    fn decode(self, byte: u8) -> Option<char> {
        if byte >= 0x80 {
            return None;
        }
        self.set().decode(byte | 0x80)
    }

    fn encode(self, ch: char) -> Option<u8> {
        match self.set().encode(ch)? {
            byte @ 0x80.. => Some(byte - 0x80),
            _ => None,
        }
    }
}

/// The language that tag characters select in ISO-2022-JP-2, which decides
/// the character sets the writer prefers, or how much of a language tag has
/// been read.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tag {
    Untagged,
    Ja,
    Ko,
    Zh,
    /// After LANGUAGE TAG.
    Start,
    J,
    K,
    Z,
}

impl Tag {
    fn partial(self) -> bool {
        matches!(self, Self::Start | Self::J | Self::K | Self::Z)
    }

    fn next(self, tag: char) -> Self {
        match ((tag as u32 & 0x7f) as u8).to_ascii_lowercase() {
            0x01 => Self::Start,
            0x7f => Self::Untagged,
            b'j' if self == Self::Start => Self::J,
            b'a' if self == Self::J => Self::Ja,
            b'k' if self == Self::Start => Self::K,
            b'o' if self == Self::K => Self::Ko,
            b'z' if self == Self::Start => Self::Z,
            b'h' if self == Self::Z => Self::Zh,
            _ if self.partial() => Self::Untagged,
            _ => self,
        }
    }
}

enum Escape {
    G0(Charset, usize),
    G2(G2),
    /// ESC N and the byte of a G2 character.
    SingleShift(u8),
}

/// Where to write a character: in a set designated to G0, or after a single
/// shift into G2.
enum Target {
    G0(Charset, [u8; 2]),
    G2(G2, u8),
}

fn european(ch: char) -> Option<Target> {
    [G2::Latin1, G2::Greek]
        .into_iter()
        .find_map(|set| Some(Target::G2(set, set.encode(ch)?)))
}

fn pair(charset: Charset, encoded: Encoded) -> Option<Target> {
    match encoded {
        Encoded::Pair(pair) => Some(Target::G0(charset, pair)),
        _ => None,
    }
}

fn chinese(ch: char) -> Option<Target> {
    pair(Charset::Gb2312, Chinese::Gb2312.encode(ch)?)
}

fn korean(ch: char) -> Option<Target> {
    pair(Charset::Ksc5601, Korean::KsX1001.encode(ch)?)
}

fn katakana(ch: char) -> Option<Target> {
    let offset = u32::from(ch).checked_sub(0xff61).filter(|&i| i < 0x3f)?;
    Some(Target::G0(Charset::Katakana, [0x21 + offset as u8, 0]))
}

/// Finds where CP50221 writes `ch`, which is neither ASCII nor a tag,
/// trying character sets in libiconv's order.
fn microsoft(ch: char) -> Option<Target> {
    let at = |charset, (row, cell): (u8, u8)| Target::G0(charset, [row + 0x20, cell + 0x20]);
    if let Some(target) = katakana(ch) {
        return Some(target);
    }
    let user = u32::from(ch)
        .checked_sub(USER_CHARS)
        .filter(|&i| i < 2 * USER_CHARS_PER_SET);
    if let Some(index) = user {
        let charset = if index < USER_CHARS_PER_SET {
            Charset::X0208
        } else {
            Charset::X0212
        };
        let index = index % USER_CHARS_PER_SET;
        return Some(at(
            charset,
            (USER_ROWS + (index / 94) as u8, 1 + (index % 94) as u8),
        ));
    }
    if let Some(position) = jis_x0208_position(ch) {
        return Some(at(Charset::X0208, position));
    }
    if let Some(bytes) = extension_bytes(cp50221::X0208_ENCODE, ch) {
        return Some(Target::G0(Charset::X0208, bytes));
    }
    if let Some(position) = jis_x0212_position(ch) {
        return Some(at(Charset::X0212, position));
    }
    Some(Target::G0(
        Charset::X0212,
        extension_bytes(cp50221::X0212_ENCODE, ch)?,
    ))
}

/// A converter and its shift state, for every variant but CP50221.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Iso2022Jp {
    variant: Variant,
    charset: Charset,
    g2: Option<G2>,
    tag: Tag,
}

/// A CP50221 converter. CP50221 alone also reads SO and SI and extends
/// JIS X 0208 and JIS X 0212, so its own type keeps both out of the
/// decoders of the other variants.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Cp50221(Iso2022Jp);

pub(super) enum Decoded {
    /// A character and the bytes up to its end, escape sequences included.
    Char(char, usize),
    /// Escape sequences with nothing after them yet.
    Shift(usize),
    Incomplete,
    /// Invalid bytes after this many bytes of escape sequences.
    Invalid(usize),
}

fn put(out: &mut [u8; 8], len: &mut usize, bytes: &[u8]) {
    out[*len..*len + bytes.len()].copy_from_slice(bytes);
    *len += bytes.len();
}

impl Cp50221 {
    pub(super) fn from_name(name: &str) -> Option<Self> {
        matches!(name, "iso-2022-jp-ms" | "cp50221").then(|| Self(Iso2022Jp::new(Variant::Ms)))
    }

    pub(super) fn reset(&mut self) {
        self.0.reset();
    }

    pub(super) fn reset_sequence(self) -> &'static [u8] {
        self.0.reset_sequence()
    }

    pub(super) fn decode(&mut self, src: &[u8]) -> Decoded {
        self.0.decode_with::<true>(src)
    }

    pub(super) fn encode(&mut self, ch: char, out: &mut [u8; 8]) -> Option<usize> {
        self.0.encode(ch, out)
    }
}

impl Iso2022Jp {
    fn new(variant: Variant) -> Self {
        Self {
            variant,
            charset: Charset::Ascii,
            g2: None,
            tag: Tag::Untagged,
        }
    }

    pub(super) fn from_name(name: &str) -> Option<Self> {
        let variant = match name {
            "iso-2022-jp" | "csiso2022jp" => Variant::Jp,
            "iso-2022-jp-1" => Variant::Jp1,
            "iso-2022-jp-2" | "csiso2022jp2" => Variant::Jp2,
            _ => return None,
        };
        Some(Self::new(variant))
    }

    pub(super) fn reset(&mut self) {
        self.charset = Charset::Ascii;
        self.g2 = None;
        self.tag = Tag::Untagged;
    }

    /// The escape sequence that returns written text to ASCII.
    pub(super) fn reset_sequence(self) -> &'static [u8] {
        if self.charset == Charset::Ascii {
            &[]
        } else {
            Charset::Ascii.escape()
        }
    }

    /// Reads the escape sequence at the start of `src`, for CP50221 if `MS`.
    fn escape<const MS: bool>(self, src: &[u8]) -> Result<Escape, DecodeError> {
        let x0212 = self.variant != Variant::Jp;
        let jp2 = self.variant == Variant::Jp2;
        Ok(match src {
            [_, b'(', b'B', ..] => Escape::G0(Charset::Ascii, 3),
            [_, b'(', b'J', ..] => Escape::G0(Charset::Roman, 3),
            [_, b'(', b'I', ..] if jp2 || MS => Escape::G0(Charset::Katakana, 3),
            [_, b'$', b'@' | b'B', ..] => Escape::G0(Charset::X0208, 3),
            [_, b'$', b'A', ..] if jp2 => Escape::G0(Charset::Gb2312, 3),
            [_, b'$', b'(', b'D', ..] if x0212 => Escape::G0(Charset::X0212, 4),
            [_, b'$', b'(', b'C', ..] if jp2 => Escape::G0(Charset::Ksc5601, 4),
            [_, b'$', b'('] if x0212 => return Err(DecodeError::Incomplete),
            [_, b'.', b'A', ..] if jp2 => Escape::G2(G2::Latin1),
            [_, b'.', b'F', ..] if jp2 => Escape::G2(G2::Greek),
            [_, b'N', byte, ..] if jp2 => Escape::SingleShift(*byte),
            [_] | [_, _] => return Err(DecodeError::Incomplete),
            _ => return Err(DecodeError::Invalid),
        })
    }

    /// Decodes the next character, switching character sets at the escape
    /// sequences before it.
    pub(super) fn decode(&mut self, src: &[u8]) -> Decoded {
        self.decode_with::<false>(src)
    }

    /// Decodes the next character, switching character sets at the escape
    /// sequences before it. `MS` selects CP50221, which also switches sets at
    /// SO and SI, and extends JIS X 0208 and JIS X 0212.
    fn decode_with<const MS: bool>(&mut self, src: &[u8]) -> Decoded {
        let wait = |start| {
            if start == 0 {
                Decoded::Incomplete
            } else {
                Decoded::Shift(start)
            }
        };
        let mut start = 0;
        let byte = loop {
            while src.get(start) == Some(&ESC) {
                match self.escape::<MS>(&src[start..]) {
                    Ok(Escape::G0(charset, len)) => {
                        self.charset = charset;
                        start += len;
                    }
                    Ok(Escape::G2(set)) => {
                        self.g2 = Some(set);
                        start += 3;
                    }
                    Ok(Escape::SingleShift(byte)) => {
                        return match self.g2.and_then(|set| set.decode(byte)) {
                            Some(ch) => Decoded::Char(ch, start + 3),
                            None => Decoded::Invalid(start),
                        };
                    }
                    Err(DecodeError::Incomplete) => return wait(start),
                    Err(DecodeError::Invalid) => return Decoded::Invalid(start),
                }
            }
            let Some(&byte) = src.get(start) else {
                return wait(start);
            };
            if MS && self.shift(byte) {
                start += 1;
            } else {
                break byte;
            }
        };
        if self.charset.width() == 1 {
            let Some(ch) = self.charset.decode_byte(byte) else {
                return Decoded::Invalid(start);
            };
            // A new line ends the G2 designation.
            if matches!(ch, '\n' | '\r') {
                self.g2 = None;
            }
            return Decoded::Char(ch, start + 1);
        }
        let Some(&second) = src.get(start + 1) else {
            return wait(start);
        };
        match self.charset.decode_pair::<MS>([byte, second]) {
            Some(ch) => Decoded::Char(ch, start + 2),
            None => Decoded::Invalid(start),
        }
    }

    /// Follows SO or SI, which CP50221 accepts in every set: libiconv also
    /// reads JIS X 0201 katakana written as shifted out JIS X 0201 Roman, as
    /// CP50222 writes it.
    fn shift(&mut self, byte: u8) -> bool {
        self.charset = match (byte, self.charset) {
            (SO, Charset::Roman) => Charset::Katakana,
            (SI, Charset::Katakana) => Charset::Roman,
            (SO | SI, charset) => charset,
            _ => return false,
        };
        true
    }

    /// Finds the Japanese set to write `ch` in.
    fn japanese(self, ch: char) -> Option<Target> {
        let (charset, (row, cell)) = match ch {
            '\u{a5}' => return Some(Target::G0(Charset::Roman, [0x5c, 0])),
            '\u{203e}' => return Some(Target::G0(Charset::Roman, [0x7e, 0])),
            _ => match jis_x0208_position(ch) {
                Some(at) => (Charset::X0208, at),
                None if self.variant != Variant::Jp => (Charset::X0212, jis_x0212_position(ch)?),
                None => return None,
            },
        };
        Some(Target::G0(charset, [row + 0x20, cell + 0x20]))
    }

    /// Finds where to write `ch`, which is neither ASCII nor a tag, trying
    /// character sets in libiconv's order.
    fn target(self, ch: char) -> Option<Target> {
        match self.variant {
            Variant::Jp | Variant::Jp1 => return self.japanese(ch),
            Variant::Ms => return microsoft(ch),
            Variant::Jp2 => {}
        }
        let japanese = || self.japanese(ch);
        match self.tag {
            Tag::Ko => korean(ch)
                .or_else(|| european(ch))
                .or_else(japanese)
                .or_else(|| chinese(ch)),
            Tag::Zh => chinese(ch)
                .or_else(|| european(ch))
                .or_else(japanese)
                .or_else(|| korean(ch)),
            _ => japanese()
                .or_else(|| european(ch))
                .or_else(|| chinese(ch))
                .or_else(|| korean(ch)),
        }
        // RFC 1554 lacks JIS X 0201 katakana, so it comes last.
        .or_else(|| katakana(ch))
    }

    /// Writes a character of `charset`, after the escape sequence that
    /// designates the set if it is not designated already.
    fn write_g0(&mut self, charset: Charset, bytes: [u8; 2], out: &mut [u8; 8]) -> usize {
        let mut len = 0;
        if charset != self.charset {
            put(out, &mut len, charset.escape());
        }
        // Only the width of the set counts; the scratch buffer has room for
        // both bytes after any escape sequence.
        out[len..len + 2].copy_from_slice(&bytes);
        self.charset = charset;
        len + charset.width()
    }

    /// Writes a G2 character after the single shift ESC N, and before that
    /// the escape sequence that designates the set if needed.
    fn write_g2(&mut self, set: G2, byte: u8, out: &mut [u8; 8]) -> usize {
        let mut len = 0;
        if self.g2 != Some(set) {
            put(out, &mut len, set.escape());
        }
        put(out, &mut len, &[ESC, b'N', byte]);
        self.g2 = Some(set);
        len
    }

    /// Encodes `ch` after the escape sequence of its character set, when
    /// that differs from the current one.
    pub(super) fn encode(&mut self, ch: char, out: &mut [u8; 8]) -> Option<usize> {
        let len = match ch {
            '\0'..='\u{7f}' => {
                // A new line ends the G2 designation.
                if matches!(ch, '\n' | '\r') {
                    self.g2 = None;
                }
                self.write_g0(Charset::Ascii, [ch as u8, 0], out)
            }
            '\u{e0000}'..='\u{e007f}' => {
                // libiconv drops tag characters, but ISO-2022-JP-2 follows
                // the language they select.
                if self.variant == Variant::Jp2 {
                    self.tag = self.tag.next(ch);
                }
                return Some(0);
            }
            _ => match self.target(ch)? {
                Target::G0(charset, bytes) => self.write_g0(charset, bytes, out),
                Target::G2(set, byte) => self.write_g2(set, byte, out),
            },
        };
        // A character ends a partial language tag.
        if self.tag.partial() {
            self.tag = Tag::Untagged;
        }
        Some(len)
    }
}
