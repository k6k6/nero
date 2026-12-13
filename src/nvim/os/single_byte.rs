#![forbid(unsafe_code)]

#[path = "single_byte_data.rs"]
mod data;

struct Mapping {
    identity_prefix: usize,
    high: &'static [Option<char>],
    by_scalar: &'static [u8],
}

// Search canonical scalars directly instead of decoding a byte at every search step.
// Only the populated prefix, with the length of by_scalar, is searched.
static ENCODING_SCALARS: [[char; 256]; data::TABLES.len()] = {
    let mut scalars = [['\0'; 256]; data::TABLES.len()];
    let mut i = 0;
    while i < scalars.len() {
        let m = &data::TABLES[i];
        let mut j = 0;
        while j < m.by_scalar.len() {
            scalars[i][j] = m.high[m.by_scalar[j] as usize - m.identity_prefix].unwrap();
            j += 1;
        }
        i += 1;
    }
    scalars
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct SingleByte(u8);

impl SingleByte {
    pub(super) fn from_name(name: &str) -> Option<Self> {
        let i = data::ALIASES
            .binary_search_by_key(&name, |&(n, _)| n)
            .ok()?;
        Some(data::ALIASES[i].1)
    }

    /// The table named `name`, for constants of codecs built on one.
    pub(super) const fn named(name: &str) -> Self {
        let name = name.as_bytes();
        let mut i = 0;
        'aliases: while i < data::ALIASES.len() {
            let (alias, set) = data::ALIASES[i];
            let alias = alias.as_bytes();
            i += 1;
            if alias.len() != name.len() {
                continue;
            }
            let mut j = 0;
            while j < name.len() {
                if alias[j] != name[j] {
                    continue 'aliases;
                }
                j += 1;
            }
            return set;
        }
        panic!("unknown single-byte table");
    }

    pub(super) fn decode(self, b: u8) -> Option<char> {
        let m = &data::TABLES[usize::from(self.0)];
        if usize::from(b) < m.identity_prefix {
            Some(char::from(b))
        } else {
            m.high[usize::from(b) - m.identity_prefix]
        }
    }

    pub(super) fn encode(self, ch: char) -> Option<u8> {
        let index = usize::from(self.0);
        let m = &data::TABLES[index];
        if (ch as usize) < m.identity_prefix {
            return Some(ch as u8);
        }
        let i = ENCODING_SCALARS[index][..m.by_scalar.len()]
            .binary_search(&ch)
            .ok()?;
        Some(m.by_scalar[i])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_encoding_and_unmapped_neighbors() {
        for (index, m) in data::TABLES.iter().enumerate() {
            let encoding = SingleByte(index.try_into().unwrap());
            let check = |ch: char| {
                let expected = if (ch as usize) < m.identity_prefix {
                    Some(ch as u8)
                } else {
                    m.by_scalar
                        .iter()
                        .copied()
                        .find(|&b| m.high[usize::from(b) - m.identity_prefix] == Some(ch))
                };
                assert_eq!(encoding.encode(ch), expected, "table {index}, {ch:?}");
            };
            for b in 0..=u8::MAX {
                if let Some(ch) = encoding.decode(b) {
                    check(ch);
                    for scalar in [u32::from(ch).checked_sub(1), Some(u32::from(ch) + 1)]
                        .into_iter()
                        .flatten()
                    {
                        if let Some(neighbor) = char::from_u32(scalar) {
                            check(neighbor);
                        }
                    }
                }
            }
            check('\u{10ffff}');
        }
    }
}
