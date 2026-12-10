#![forbid(unsafe_code)]

use super::{big5::Big5, chinese::Chinese, jis::Jis, korean::Korean, shift_jis::ShiftJis};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Dbcs {
    Big5(Big5),
    Chinese(Chinese),
    Ir165,
    Jis(Jis),
    Korean(Korean),
    ShiftJis(ShiftJis),
}

impl Dbcs {
    pub(super) fn from_name(name: &str) -> Option<Self> {
        match name {
            "big5" | "big-5" | "big-five" | "bigfive" | "cn-big5" | "csbig5" => {
                Some(Self::Big5(Big5::Standard))
            }
            "cp950" => Some(Self::Big5(Big5::Cp950)),
            "cn-gb-isoir165" | "iso-ir-165" => Some(Self::Ir165),
            "chinese" | "gb_2312-80" | "iso-ir-58" | "csiso58gb231280" => {
                Some(Self::Chinese(Chinese::Gb2312))
            }
            "cn-gb" | "euc-cn" | "euccn" | "gb2312" | "csgb2312" => {
                Some(Self::Chinese(Chinese::EucCn))
            }
            "gbk" => Some(Self::Chinese(Chinese::Gbk)),
            "cp936" | "ms936" | "windows-936" => Some(Self::Chinese(Chinese::Cp936)),
            "sjis" | "shift-jis" | "shift_jis" | "ms_kanji" | "csshiftjis" => {
                Some(Self::ShiftJis(ShiftJis::Standard))
            }
            "cp932" => Some(Self::ShiftJis(ShiftJis::Cp932)),
            "euc-jp"
            | "eucjp"
            | "extended_unix_code_packed_format_for_japanese"
            | "cseucpkdfmtjapanese" => Some(Self::Jis(Jis::EucJp)),
            "iso-ir-87" | "jis0208" | "jis_c6226-1983" | "jis_x0208" | "jis_x0208-1983"
            | "jis_x0208-1990" | "x0208" | "csiso87jisx0208" => Some(Self::Jis(Jis::X0208)),
            "iso-ir-159"
            | "jis_x0212"
            | "jis_x0212-1990"
            | "jis_x0212.1990-0"
            | "x0212"
            | "csiso159jisx02121990" => Some(Self::Jis(Jis::X0212)),
            "euc-kr" | "euckr" | "cseuckr" => Some(Self::Korean(Korean::EucKr)),
            "cp949" | "uhc" => Some(Self::Korean(Korean::Cp949)),
            "johab" | "cp1361" => Some(Self::Korean(Korean::Johab)),
            "ksc_5601" | "ks_c_5601-1987" | "ks_c_5601-1989" | "csksc56011987" | "iso-ir-149"
            | "korean" => Some(Self::Korean(Korean::KsX1001)),
            _ => None,
        }
    }

    /// Inlined, so that each conversion loop calls the decoders directly.
    #[inline(always)]
    pub(super) fn decode(self, src: &[u8]) -> Result<(char, usize), DecodeError> {
        match self {
            Self::Big5(codec) => codec.decode(src),
            Self::Chinese(codec) => codec.decode(src),
            Self::Ir165 => super::ir165::decode(src),
            Self::Jis(codec) => codec.decode(src),
            Self::Korean(codec) => codec.decode(src),
            Self::ShiftJis(codec) => codec.decode(src),
        }
    }

    #[inline]
    pub(super) fn encode(self, ch: char) -> Option<Encoded> {
        match self {
            Self::Big5(codec) => codec.encode(ch),
            Self::Chinese(codec) => codec.encode(ch),
            Self::Ir165 => super::ir165::encode(ch),
            Self::Jis(codec) => codec.encode(ch),
            Self::Korean(codec) => codec.encode(ch),
            Self::ShiftJis(codec) => codec.encode(ch),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum DecodeError {
    Invalid,
    Incomplete,
}

pub(super) enum Encoded {
    Byte(u8),
    Pair([u8; 2]),
    Triple([u8; 3]),
}

impl Encoded {
    pub(super) fn write_to(self, out: &mut [u8; 8]) -> usize {
        match self {
            Self::Byte(b) => {
                out[0] = b;
                1
            }
            Self::Pair(pair) => {
                out[..2].copy_from_slice(&pair);
                2
            }
            Self::Triple(triple) => {
                out[..3].copy_from_slice(&triple);
                3
            }
        }
    }
}

pub(super) fn reverse(cp: u16, pages: &[u16; 257], codes: &[(u16, u16)]) -> Option<u16> {
    let page = usize::from(cp >> 8);
    let entries = &codes[usize::from(pages[page])..usize::from(pages[page + 1])];
    let i = entries
        .binary_search_by_key(&cp, |&(value, _)| value)
        .ok()?;
    Some(entries[i].1)
}
