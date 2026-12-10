#![forbid(unsafe_code)]

#[path = "single_byte_data.rs"]
mod data;

struct Mapping {
    identity_prefix: usize,
    high: &'static [Option<char>],
    by_scalar: &'static [u8],
}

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
        let m = &data::TABLES[usize::from(self.0)];
        if (ch as usize) < m.identity_prefix {
            return Some(ch as u8);
        }
        let i = m
            .by_scalar
            .binary_search_by_key(&Some(ch), |&b| m.high[usize::from(b) - m.identity_prefix])
            .ok()?;
        Some(m.by_scalar[i])
    }
}
