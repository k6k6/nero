//! GB18030 and GB18030:2022, as libiconv converts them.

use crate::dbcs_table::{Table, write_values};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

const UCM: (&str, &str) = (
    "ICU-DATA/6eac2f4d349d9f4a0825103bb41845d8e5ab7add/gb-18030-2005.ucm",
    "556780b1054bebdf7ccb3ff7f9c6bf4e58b01667b8b807f6d2f0aada15bd1a60",
);
const RANGES: (&str, &str) = (
    "ICU-CHARSET/6eac2f4d349d9f4a0825103bb41845d8e5ab7add/source/gb18030/ranges.txt",
    "2379162c18b0b621ee04b2c6628e2a6aa37244e63544ca36fb30ec3ee952de1d",
);

/// The four-byte sequences from 81308130, which hold the rest of the BMP.
const BMP_SEQUENCES: u32 = 39420;
/// The index of 90308130, the sequence of U+10000.
const FIRST_SUPPLEMENTARY: u32 = 15 * 12600;

/// Characters by byte sequence, or byte sequences by character. Sequences
/// are big-endian numbers.
type Map = BTreeMap<u32, u32>;

/// Consecutive values from `from` that map to consecutive values from
/// `to`, as in gb18030.rs.
struct Run {
    from: u16,
    to: u16,
    len: u16,
}

fn hex(s: &str) -> Result<u32, String> {
    u32::from_str_radix(s, 16).map_err(|e| format!("{s}: {e}"))
}

/// Returns the index of a four-byte sequence.
fn index(code: u32) -> Option<u32> {
    let [a, b, c, d] = code.to_be_bytes();
    let digit = |b: u8| (0x30..=0x39).contains(&b);
    ((0x81..=0xfe).contains(&a) && digit(b) && (0x81..=0xfe).contains(&c) && digit(d)).then(|| {
        ((u32::from(a - 0x81) * 10 + u32::from(b - 0x30)) * 126 + u32::from(c - 0x81)) * 10
            + u32::from(d - 0x30)
    })
}

fn sequence(index: u32) -> u32 {
    u32::from_be_bytes([
        0x81 + (index / 12600) as u8,
        0x30 + (index / 1260 % 10) as u8,
        0x81 + (index / 10 % 126) as u8,
        0x30 + (index % 10) as u8,
    ])
}

/// The private-use character of a pair in a user-defined area, as
/// gb18030.rs computes it.
fn user_char(code: u32) -> Option<u32> {
    let [_, _, lead, trail] = code.to_be_bytes();
    if code > 0xffff {
        return None;
    }
    match (lead, trail) {
        (0xaa..=0xaf, 0xa1..=0xfe) => {
            Some(0xe000 + 94 * u32::from(lead - 0xaa) + u32::from(trail - 0xa1))
        }
        (0xf8..=0xfe, 0xa1..=0xfe) => {
            Some(0xe234 + 94 * u32::from(lead - 0xf8) + u32::from(trail - 0xa1))
        }
        (0xa1..=0xa7, 0x40..=0x7e | 0x80..=0xa0) => {
            let col = trail - if trail < 0x80 { 0x40 } else { 0x41 };
            Some(0xe4c6 + 96 * u32::from(lead - 0xa1) + u32::from(col))
        }
        _ => None,
    }
}

/// The pair of a private-use character in a user-defined area, as
/// gb18030.rs computes it.
fn user_pair(cp: u32) -> Option<u32> {
    let [lead, trail] = match cp {
        0xe000..=0xe4c5 => {
            let i = cp - 0xe000;
            let row = (i / 94) as u8;
            [
                if row < 6 { 0xaa + row } else { 0xf2 + row },
                0xa1 + (i % 94) as u8,
            ]
        }
        0xe4c6..=0xe765 => {
            let i = cp - 0xe4c6;
            let col = (i % 96) as u8;
            [
                0xa1 + (i / 96) as u8,
                if col < 0x3f { 0x40 + col } else { 0x41 + col },
            ]
        }
        _ => return None,
    };
    Some(u32::from(u16::from_be_bytes([lead, trail])))
}

pub(crate) fn ucm_rows(
    name: &str,
    text: &str,
    mut add: impl FnMut(u32, u32, &str) -> bool,
) -> Result<(), String> {
    let rows = text
        .split_once("\nCHARMAP\n")
        .and_then(|(_, data)| data.split_once("\nEND CHARMAP"))
        .ok_or_else(|| format!("{name}: missing CHARMAP"))?
        .0;
    for line in rows.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let error = || format!("{name}: invalid row: {line}");
        let fields: Vec<_> = line.split_whitespace().collect();
        let [scalar, bytes, kind] = fields[..] else {
            return Err(error());
        };
        let cp = scalar
            .strip_prefix("<U")
            .and_then(|s| s.strip_suffix('>'))
            .and_then(|s| hex(s).ok())
            .ok_or_else(error)?;
        let bytes = bytes
            .strip_prefix("\\x")
            .ok_or_else(error)?
            .split("\\x")
            .map(|b| u8::from_str_radix(b, 16).ok().filter(|_| b.len() == 2))
            .collect::<Option<Vec<_>>>()
            .filter(|bytes| matches!(bytes.len(), 1 | 2 | 4))
            .ok_or_else(error)?;
        let code = bytes.iter().fold(0, |code, &b| code << 8 | u32::from(b));
        if !add(code, cp, kind) {
            return Err(error());
        }
    }
    Ok(())
}

fn parse_ucm(text: &str) -> Result<(Map, Map), String> {
    let (mut decode, mut encode) = (Map::new(), Map::new());
    ucm_rows(UCM.0, text, |code, cp, kind| {
        let (decodes, encodes) = match kind {
            "|0" => (true, true),
            "|1" => (false, true),
            "|3" => (true, false),
            _ => return false,
        };
        (!decodes || decode.insert(code, cp).is_none())
            && (!encodes || encode.insert(cp, code).is_none())
    })?;
    Ok((decode, encode))
}

/// Adds the ranges of consecutive BMP characters that the UCM leaves to
/// ICU's algorithm, where the UCM lists no mapping.
fn add_ranges(text: &str, decode: &mut Map, encode: &mut Map) -> Result<(), String> {
    let mut lines = text.lines();
    if lines.next() != Some("ranges") {
        return Err(format!("{}: missing header", RANGES.0));
    }
    for line in lines {
        let error = || format!("{}: invalid range: {line}", RANGES.0);
        let bounds = |s: Option<&str>| {
            let (first, last) = s.and_then(|s| s.split_once('-')).ok_or_else(error)?;
            Ok::<_, String>((hex(first)?, hex(last)?))
        };
        let fields: Vec<_> = line.split_whitespace().collect();
        let [count, scalars, codes] = fields[..] else {
            return Err(error());
        };
        let count = hex(count)?;
        let (first, last) = bounds(scalars.strip_prefix("U+"))?;
        let (first_code, last_code) = bounds(codes.strip_prefix("GB+"))?;
        let (first_index, last_index) = (index(first_code), index(last_code));
        let (Some(first_index), Some(last_index)) = (first_index, last_index) else {
            return Err(error());
        };
        if last.checked_sub(first) != Some(count - 1)
            || last_index.checked_sub(first_index) != Some(count - 1)
            || last > 0xffff
            || last_index >= BMP_SEQUENCES
        {
            return Err(error());
        }
        for k in 0..count {
            let code = sequence(first_index + k);
            decode.entry(code).or_insert(first + k);
            encode.entry(first + k).or_insert(code);
        }
    }
    Ok(())
}

fn runs(pairs: impl IntoIterator<Item = (u32, u32)>) -> Vec<Run> {
    let mut runs: Vec<Run> = Vec::new();
    for (from, to) in pairs {
        let next = |run: &Run| {
            let len = u32::from(run.len);
            u32::from(run.from) + len == from && u32::from(run.to) + len == to
        };
        match runs.last_mut() {
            Some(run) if next(run) => run.len += 1,
            _ => runs.push(Run {
                from: u16::try_from(from).unwrap(),
                to: u16::try_from(to).unwrap(),
                len: 1,
            }),
        }
    }
    runs
}

fn lookup(runs: &[Run], value: u32) -> Option<u32> {
    let value = u16::try_from(value).ok()?;
    let run = &runs[runs
        .partition_point(|run| run.from <= value)
        .checked_sub(1)?];
    let offset = value - run.from;
    (offset < run.len).then(|| u32::from(run.to + offset))
}

/// One edition's tables, in the form gb18030.rs reads them.
struct Edition {
    pairs: Vec<(u32, u32)>,
    codes: Vec<(u32, u32)>,
    bmp: Vec<Run>,
    bmp_index: Vec<Run>,
}

/// Derives the tables that let gb18030.rs convert as `decode` and
/// `encode` say, after GBK and the user-defined areas.
fn derive(name: &str, decode: &Map, encode: &Map, gbk: &Table) -> Result<Edition, String> {
    let gbk_codes: Table = gbk.iter().map(|(&code, &cp)| (cp, code)).collect();
    for (&code, &cp) in gbk {
        if decode.get(&u32::from(code)) != Some(&u32::from(cp))
            || encode.get(&u32::from(cp)) != Some(&u32::from(code))
        {
            return Err(format!("{name}: GBK disagrees at {code:04X}"));
        }
    }

    let mut pairs = Vec::new();
    let mut bmp = Vec::new();
    for (&code, &cp) in decode {
        if char::from_u32(cp).is_none() {
            return Err(format!("{name}: {code:X} reads as {cp:X}"));
        }
        if code < 0x80 {
            if cp != code {
                return Err(format!("{name}: {code:02X} is not ASCII"));
            }
        } else if code <= 0xffff {
            let [lead, trail] = (code as u16).to_be_bytes();
            if !(0x81..=0xfe).contains(&lead) || !matches!(trail, 0x40..=0x7e | 0x80..=0xfe) {
                return Err(format!("{name}: invalid pair {code:04X}"));
            }
            if !gbk.contains_key(&(code as u16)) && user_char(code) != Some(cp) {
                pairs.push((code, cp));
            }
        } else {
            match index(code) {
                Some(i) if i < BMP_SEQUENCES && cp <= 0xffff => bmp.push((i, cp)),
                _ => return Err(format!("{name}: unexpected sequence {code:08X}")),
            }
        }
    }
    // gb18030.rs reads a pair in a user-defined area that the tables omit.
    for code in 0x8140..=0xfefe {
        if user_char(code).is_some() && !decode.contains_key(&code) {
            return Err(format!(
                "{name}: {code:04X} reads as a private-use character"
            ));
        }
    }

    let bmp_index: Vec<_> = encode
        .range(..=0xffff)
        .filter_map(|(&cp, &code)| {
            let i = index(code).filter(|&i| i < BMP_SEQUENCES)?;
            Some((cp, i))
        })
        .collect();
    let bmp_index = runs(bmp_index);
    let written = |cp: u32| {
        if let Some(&code) = u16::try_from(cp).ok().and_then(|cp| gbk_codes.get(&cp)) {
            Some(u32::from(code))
        } else if let Some(pair) = user_pair(cp) {
            Some(pair)
        } else if cp > 0xffff {
            Some(sequence(FIRST_SUPPLEMENTARY + cp - 0x10000))
        } else {
            lookup(&bmp_index, cp).map(sequence)
        }
    };
    let mut codes = Vec::new();
    for cp in (0x80..=0xffff).filter(|cp| char::from_u32(*cp).is_some()) {
        let &code = encode
            .get(&cp)
            .ok_or_else(|| format!("{name}: U+{cp:04X} has no code"))?;
        if written(cp) != Some(code) {
            codes.push((cp, code));
        }
    }
    for (&cp, &code) in encode {
        if cp < 0x80 && code != cp {
            return Err(format!("{name}: U+{cp:04X} is not ASCII"));
        }
        if cp > 0xffff && written(cp) != Some(code) {
            codes.push((cp, code));
        }
    }
    Ok(Edition {
        pairs,
        codes,
        bmp: runs(bmp),
        bmp_index,
    })
}

pub fn generate(root: &Path, local: Option<&Path>) -> Result<(), String> {
    let read = |(path, sha)| crate::codec_source::read(path, sha, local);
    let (mut decode, mut encode) = parse_ucm(&read(UCM)?)?;
    add_ranges(&read(RANGES)?, &mut decode, &mut encode)?;
    let gbk = crate::chinese::gbk(local)?;

    let mut editions = [
        ("V2005", decode.clone(), encode.clone()),
        ("V2022", decode, encode),
    ];
    for line in include_str!("gb18030_overrides.txt").lines() {
        let fields: Vec<_> = line
            .split('#')
            .next()
            .unwrap_or("")
            .split_whitespace()
            .collect();
        let (edition, direction, from, to) = match fields[..] {
            [] => continue,
            [
                edition @ ("2005" | "2022"),
                direction @ ("decode" | "encode"),
                from,
                to,
            ] => (edition, direction, hex(from)?, hex(to)?),
            _ => return Err(format!("invalid override: {line}")),
        };
        let (_, decode, encode) = &mut editions[usize::from(edition == "2022")];
        let map = if direction == "decode" {
            decode
        } else {
            encode
        };
        if map.insert(from, to).is_none_or(|old| old == to) {
            return Err(format!("source disagrees with override: {line}"));
        }
    }

    let mut out = String::from(
        "// Generated by `cargo xtask gen-gb18030`. Do not edit.\n// ICU and Microsoft mapping sources: src/xtask/gb18030.rs and UNICODE-LICENSE.txt.\n\nuse super::{Edition, Run};\n",
    );
    for (name, decode, encode) in &editions {
        let edition = derive(name, decode, encode, &gbk)?;
        let run = |run: &Run| {
            format!(
                "Run {{ from: {}, to: {}, len: {} }}",
                run.from, run.to, run.len
            )
        };
        writeln!(
            out,
            "\n#[rustfmt::skip]\npub(super) static {name}: Edition = Edition {{\n    pairs: &["
        )
        .unwrap();
        write_values(&mut out, &edition.pairs, 4, "        ", |(code, cp)| {
            format!("(0x{code:04x}, 0x{cp:05x})")
        });
        out.push_str("    ],\n    codes: &[\n");
        write_values(&mut out, &edition.codes, 4, "        ", |(cp, code)| {
            format!("(0x{cp:05x}, 0x{code:08x})")
        });
        out.push_str("    ],\n    bmp: &[\n");
        write_values(&mut out, &edition.bmp, 3, "        ", run);
        out.push_str("    ],\n    bmp_index: &[\n");
        write_values(&mut out, &edition.bmp_index, 3, "        ", run);
        out.push_str("    ],\n};\n");
    }
    let dest = root.join("src/nvim/os/gb18030_data.rs");
    if fs::read(&dest).ok().as_deref() != Some(out.as_bytes()) {
        fs::write(dest, out).map_err(|e| e.to_string())?;
    }
    Ok(())
}
