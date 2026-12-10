#![forbid(unsafe_code)]

use super::iso2022_jp::Decoded;
use super::korean::Korean;
use super::{chinese::Chinese, cns, dbcs::Encoded, ir165};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Profile {
    Kr,
    Cn,
    CnExt,
}

#[derive(Clone, Copy)]
pub(super) struct Iso2022Shift {
    profile: Profile,
    // Final designation bytes of G1, G2 and G3; zero until designated.
    sets: [u8; 3],
    shifted: bool,
}

fn mapped(set: u8, r: u8, c: u8) -> Option<char> {
    match set {
        b'C' => Korean::KsX1001.decode(&[r, c]).ok().map(|(ch, _)| ch),
        b'A' => Chinese::Gb2312.decode(&[r, c]).ok().map(|(ch, _)| ch),
        b'E' => ir165::decode(&[r, c]).ok().map(|(ch, _)| ch),
        b'G'..=b'M' => cns::lookup(set - b'F', r.wrapping_sub(0x20), c.wrapping_sub(0x20)),
        _ => None,
    }
}

impl Iso2022Shift {
    pub(super) fn from_name(name: &str) -> Option<Self> {
        let profile = match name {
            "iso-2022-kr" | "csiso2022kr" => Profile::Kr,
            "iso-2022-cn" | "csiso2022cn" => Profile::Cn,
            "iso-2022-cn-ext" => Profile::CnExt,
            _ => return None,
        };
        Some(Self {
            profile,
            sets: [0; 3],
            shifted: false,
        })
    }

    pub(super) fn reset(&mut self) {
        self.sets = [0; 3];
        self.shifted = false;
    }

    pub(super) fn reset_sequence(self) -> &'static [u8] {
        if self.shifted { b"\x0f" } else { b"" }
    }

    pub(super) fn decode(&mut self, src: &[u8]) -> Decoded {
        let mut i = 0;
        loop {
            let rest = &src[i..];
            let incomplete = if i == 0 {
                Decoded::Incomplete
            } else {
                Decoded::Shift(i)
            };
            match rest {
                [] => return incomplete,
                [0x1b, ..] if rest.len() < 4 => return incomplete,
                [0x1b, b'$', group @ b')'..=b'+', set, ..] => {
                    if !matches!(
                        (self.profile, group, set),
                        (Profile::Kr, b')', b'C')
                            | (Profile::Cn | Profile::CnExt, b')', b'A' | b'G')
                            | (Profile::Cn | Profile::CnExt, b'*', b'H')
                            | (Profile::CnExt, b')', b'E')
                            | (Profile::CnExt, b'+', b'I'..=b'M')
                    ) {
                        return Decoded::Invalid(i);
                    }
                    self.sets[usize::from(group - b')')] = *set;
                    i += 4;
                    continue;
                }
                [0x1b, ss @ (b'N' | b'O'), r, c, ..] => {
                    let set = self.sets[usize::from(ss - b'N') + 1];
                    return mapped(set, *r, *c)
                        .map_or(Decoded::Invalid(i), |ch| Decoded::Char(ch, i + 4));
                }
                [0x1b, ..] => return Decoded::Invalid(i),
                [0x0e, ..] if self.sets[0] == 0 => return Decoded::Invalid(i),
                [0x0e, ..] => self.shifted = true,
                [0x0f, ..] => self.shifted = false,
                [b, ..] if !self.shifted => {
                    if self.profile != Profile::Kr && matches!(b, b'\r' | b'\n') {
                        self.reset();
                    }
                    return if b.is_ascii() {
                        Decoded::Char(char::from(*b), i + 1)
                    } else {
                        Decoded::Invalid(i)
                    };
                }
                [_] => return incomplete,
                _ => {
                    return mapped(self.sets[0], rest[0], rest[1])
                        .map_or(Decoded::Invalid(i), |ch| Decoded::Char(ch, i + 2));
                }
            }
            i += 1;
        }
    }

    pub(super) fn encode(&mut self, ch: char, out: &mut [u8; 8]) -> Option<usize> {
        if ch.is_ascii() {
            let end = self.reset_sequence();
            out[..end.len()].copy_from_slice(end);
            out[end.len()] = ch as u8;
            self.shifted = false;
            if matches!(ch, '\r' | '\n') {
                self.reset();
            }
            return Some(end.len() + 1);
        }
        let (set, pair) = if self.profile == Profile::Kr {
            (b'C', Korean::KsX1001.encode(ch)?)
        } else if let Some(pair) = Chinese::Gb2312.encode(ch) {
            (b'A', pair)
        } else if let Some((p, r, c)) = cns::position(ch)
            .filter(|&(p, _, _)| p <= 2 || (self.profile == Profile::CnExt && p <= 7))
        {
            (b'F' + p, Encoded::Pair([r + 0x20, c + 0x20]))
        } else if self.profile == Profile::CnExt {
            (b'E', ir165::encode(ch)?)
        } else {
            return None;
        };
        let Encoded::Pair(pair) = pair else {
            return None;
        };
        let group = match set {
            b'H' => 1,
            b'I'..=b'M' => 2,
            _ => 0,
        };
        let mut i = 0;
        if self.sets[group] != set {
            out[..4].copy_from_slice(&[0x1b, b'$', b')' + group as u8, set]);
            self.sets[group] = set;
            i += 4;
        }
        if group != 0 {
            out[i..i + 2].copy_from_slice(&[0x1b, b'M' + group as u8]);
            i += 2;
        } else if !self.shifted {
            out[i] = 0x0e;
            self.shifted = true;
            i += 1;
        }
        out[i..i + 2].copy_from_slice(&pair);
        Some(i + 2)
    }
}
