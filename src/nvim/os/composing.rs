#![forbid(unsafe_code)]

//! Single-byte encodings whose decoders compose combining marks with the
//! preceding character, as GNU libiconv does for CP1255, CP1258 and TCVN.

#[path = "composing_data.rs"]
mod data;

struct Table {
    decode: [Option<char>; 256],
    /// Bytes whose character waits for a following mark before it is emitted.
    held: [u64; 4],
    /// Characters with their own byte, sorted, except those encoded as
    /// their own code point.
    encode: &'static [(char, u8)],
    /// Byte sequences for characters without their own byte, sorted.
    decompose: &'static [(char, &'static [u8])],
    /// `(base, mark, result, held)` sorted by base and mark. A held result
    /// waits for another mark.
    compose: &'static [(char, char, char, bool)],
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Composing(u8);

pub(super) enum Decoded {
    /// Consume the byte and wait for a mark that may compose with this
    /// character.
    Held(char),
    /// Emit the character, consuming the given number of bytes. Emitting a
    /// held character that no mark follows consumes nothing.
    Char(char, usize),
}

pub(super) enum Encoded {
    Byte(u8),
    Sequence(&'static [u8]),
}

impl Composing {
    pub(super) fn from_name(name: &str) -> Option<Self> {
        let i = data::ALIASES
            .binary_search_by_key(&name, |&(n, _)| n)
            .ok()?;
        Some(data::ALIASES[i].1)
    }

    fn table(self) -> &'static Table {
        &data::TABLES[usize::from(self.0)]
    }

    /// Decodes `b` after `held`, the character waiting for a mark. Returns
    /// `None` for an invalid byte, which leaves the held character waiting.
    pub(super) fn decode(self, held: Option<char>, b: u8) -> Option<Decoded> {
        let t = self.table();
        let ch = t.decode[usize::from(b)]?;
        let Some(base) = held else {
            let waits = (t.held[usize::from(b >> 6)] >> (b & 63)) & 1 != 0;
            return Some(if waits {
                Decoded::Held(ch)
            } else {
                Decoded::Char(ch, 1)
            });
        };
        Some(
            match t
                .compose
                .binary_search_by_key(&(base, ch), |&(base, mark, ..)| (base, mark))
            {
                Ok(i) => match t.compose[i] {
                    (.., result, true) => Decoded::Held(result),
                    (.., result, false) => Decoded::Char(result, 1),
                },
                Err(_) => Decoded::Char(base, 0),
            },
        )
    }

    pub(super) fn encode(self, ch: char) -> Option<Encoded> {
        let t = self.table();
        if let Ok(b) = u8::try_from(ch)
            && t.decode[usize::from(b)] == Some(ch)
        {
            return Some(Encoded::Byte(b));
        }
        if let Ok(i) = t.encode.binary_search_by_key(&ch, |&(c, _)| c) {
            return Some(Encoded::Byte(t.encode[i].1));
        }
        let i = t.decompose.binary_search_by_key(&ch, |&(c, _)| c).ok()?;
        Some(Encoded::Sequence(t.decompose[i].1))
    }
}
