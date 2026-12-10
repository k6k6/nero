use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

const UNICODE_DATA: (&str, &str) = (
    "UCD/17.0.0/UnicodeData.txt",
    "2e1efc1dcb59c575eedf5ccae60f95229f706ee6d031835247d843c11d96470c",
);

const VIETNAMESE_MARKS: [u32; 5] = [0x300, 0x301, 0x303, 0x309, 0x323];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Family {
    /// Composes repeatedly, so a pointed letter can take another point.
    Hebrew,
    /// Composes a base with at most one of the five Vietnamese tone marks.
    Vietnamese,
}

struct Codec {
    path: &'static str,
    sha: &'static str,
    family: Family,
    aliases: &'static [&'static str],
}

const CODECS: [Codec; 3] = [
    Codec {
        path: "VENDORS/MICSFT/WINDOWS/CP1255.TXT",
        sha: "67ab4e3e7c088be41e0f230fa9c2c5b9a803395bec8027a5ee77df74432290c7",
        family: Family::Hebrew,
        aliases: &["cp1255", "ms-hebr", "windows-1255"],
    },
    Codec {
        path: "VENDORS/MICSFT/WINDOWS/CP1258.TXT",
        sha: "2457d5d0fbb1d444136c579edc488d0a34474d58a36b6eb2adacba88c068df2e",
        family: Family::Vietnamese,
        aliases: &["cp1258", "windows-1258"],
    },
    Codec {
        path: "GLIBC/c273b96cdfc505f1af6c97d5c21f8fc6d2290e25/localedata/charmaps/TCVN5712-1",
        sha: "e0249dfd77ce278c230aba5e6244fdc356e135d27a8fbe304b39cb4fa84199a7",
        family: Family::Vietnamese,
        aliases: &["tcvn", "tcvn-5712", "tcvn5712-1", "tcvn5712-1:1993"],
    },
];

fn hex(s: &str) -> Result<u32, String> {
    u32::from_str_radix(s, 16).map_err(|e| format!("{s}: {e}"))
}

fn scalar(s: &str) -> Result<char, String> {
    char::from_u32(hex(s)?).ok_or_else(|| format!("invalid scalar {s}"))
}

struct Unicode {
    classes: BTreeMap<u32, u8>,
    canonical: BTreeMap<u32, Vec<u32>>,
}

impl Unicode {
    fn parse(text: &str) -> Result<Self, String> {
        let mut classes = BTreeMap::new();
        let mut canonical = BTreeMap::new();
        for line in text.lines() {
            let fields: Vec<_> = line.split(';').collect();
            let [cp, _, _, class, _, decomposition, ..] = fields[..] else {
                return Err(format!("invalid UnicodeData line: {line}"));
            };
            let cp = hex(cp)?;
            let class: u8 = class.parse().map_err(|e| format!("{line}: {e}"))?;
            if class != 0 {
                classes.insert(cp, class);
            }
            if !decomposition.is_empty() && !decomposition.starts_with('<') {
                let parts = decomposition
                    .split(' ')
                    .map(hex)
                    .collect::<Result<Vec<_>, _>>()?;
                canonical.insert(cp, parts);
            }
        }
        Ok(Self { classes, canonical })
    }

    fn class(&self, cp: u32) -> u8 {
        self.classes.get(&cp).copied().unwrap_or(0)
    }

    fn decompose_into(&self, cp: u32, out: &mut Vec<u32>) {
        match self.canonical.get(&cp) {
            Some(parts) => parts
                .iter()
                .for_each(|&part| self.decompose_into(part, out)),
            None => out.push(cp),
        }
    }

    fn reorder(&self, seq: &mut [u32]) {
        for marks in seq.split_mut(|&cp| self.class(cp) == 0) {
            marks.sort_by_key(|&cp| self.class(cp));
        }
    }

    /// Returns the canonical decomposition of `cp` in canonical order.
    fn nfd(&self, cp: u32) -> Vec<u32> {
        let mut out = Vec::new();
        self.decompose_into(cp, &mut out);
        self.reorder(&mut out);
        out
    }
}

#[derive(Default)]
struct Overrides {
    decode: Vec<(u8, Option<char>, Option<char>)>,
    hold: BTreeSet<u32>,
    decompose: BTreeMap<u32, Vec<u32>>,
}

fn overrides() -> Result<BTreeMap<&'static str, Overrides>, String> {
    let optional = |s| {
        if s == "-" {
            Ok(None)
        } else {
            scalar(s).map(Some)
        }
    };
    let mut by_name = BTreeMap::<_, Overrides>::new();
    for row in include_str!("composing_overrides.txt")
        .lines()
        .filter(|s| !s.starts_with('#') && !s.is_empty())
    {
        let fields: Vec<_> = row.split_whitespace().collect();
        let Some((&[names, rule], rest)) = fields.split_first_chunk() else {
            return Err(format!("invalid override: {row}"));
        };
        for name in names.split(',') {
            let rules = by_name.entry(name).or_default();
            match (rule, rest) {
                ("decode", &[byte, old, new]) => {
                    let byte = u8::try_from(hex(byte)?).map_err(|e| e.to_string())?;
                    rules.decode.push((byte, optional(old)?, optional(new)?));
                }
                ("hold", &[cp]) => assert!(rules.hold.insert(hex(cp)?)),
                ("decompose", &[cp, ref parts @ ..]) if parts.len() >= 2 => {
                    let parts = parts.iter().copied().map(hex).collect::<Result<_, _>>()?;
                    assert!(rules.decompose.insert(hex(cp)?, parts).is_none());
                }
                _ => return Err(format!("invalid override: {row}")),
            }
        }
    }
    Ok(by_name)
}

/// Parses the single-byte entries of a GNU C Library charmap. Its multibyte
/// entries are decompositions, which are derived from Unicode data instead.
fn charmap(path: &str, text: &str) -> Result<[Option<char>; 256], String> {
    let mut table = [None; 256];
    let mut lines = text.lines().map(str::trim);
    if !lines.any(|line| line == "CHARMAP") {
        return Err(format!("{path}: no CHARMAP"));
    }
    for line in lines {
        if line == "END CHARMAP" {
            return Ok(table);
        }
        if line.is_empty() || line.starts_with('%') {
            continue;
        }
        let err = || format!("{path}: invalid mapping: {line}");
        let mut fields = line.split_whitespace();
        let ch = fields
            .next()
            .and_then(|s| s.strip_prefix("<U")?.strip_suffix('>'))
            .and_then(|s| scalar(s).ok())
            .ok_or_else(err)?;
        let bytes = fields
            .next()
            .and_then(|s| s.strip_prefix("/x"))
            .ok_or_else(err)?
            .split("/x")
            .map(|s| {
                if s.len() == 2 {
                    u8::from_str_radix(s, 16).ok()
                } else {
                    None
                }
            })
            .collect::<Option<Vec<_>>>()
            .ok_or_else(err)?;
        if let [byte] = bytes[..]
            && table[usize::from(byte)].replace(ch).is_some()
        {
            return Err(format!("{path}: duplicate decoding for {byte:02x}"));
        }
    }
    Err(format!("{path}: missing END CHARMAP"))
}

fn insert_composition(
    compose: &mut BTreeMap<(u32, u32), u32>,
    base: u32,
    mark: u32,
    cp: u32,
) -> Result<(), String> {
    match compose.insert((base, mark), cp) {
        Some(other) if other != cp => Err(format!(
            "U+{base:04X} U+{mark:04X} composes to both U+{other:04X} and U+{cp:04X}"
        )),
        _ => Ok(()),
    }
}

fn char_literal(cp: u32) -> String {
    format!("'\\u{{{cp:x}}}'")
}

pub fn generate(root: &Path, local: Option<&Path>) -> Result<(), String> {
    let unicode = Unicode::parse(&crate::codec_source::read(
        UNICODE_DATA.0,
        UNICODE_DATA.1,
        local,
    )?)?;
    let mut overrides = overrides()?;
    let mut aliases = BTreeMap::new();
    let mut out = String::from(
        "// Generated by `cargo xtask gen-composing`. Do not edit.\n// Sources: src/xtask/composing.rs. Unicode data terms: UNICODE-LICENSE.txt.\n// TCVN 5712 data: GNU C Library, localedata/charmaps/TCVN5712-1.\n\nuse super::{Composing, Table};\n\n#[rustfmt::skip]\npub(super) static TABLES: [Table; 3] = [\n",
    );
    for (idx, codec) in CODECS.iter().enumerate() {
        for &alias in codec.aliases {
            assert!(aliases.insert(alias, idx).is_none());
        }
        let rules = overrides.remove(codec.aliases[0]).unwrap_or_default();
        let text = crate::codec_source::read(codec.path, codec.sha, local)?;
        let mut decode = if codec.path.starts_with("GLIBC/") {
            charmap(codec.path, &text)?
        } else {
            crate::single_byte::vendor_mapping(codec.path, &text)?
        };
        for &(byte, old, new) in &rules.decode {
            let slot = &mut decode[usize::from(byte)];
            if *slot != old {
                return Err(format!("{}: unexpected source byte {byte:02x}", codec.path));
            }
            *slot = new;
        }
        let mut direct = BTreeMap::new();
        for (byte, &ch) in (0..=u8::MAX).zip(&decode) {
            if let Some(ch) = ch
                && direct.insert(u32::from(ch), byte).is_some()
            {
                return Err(format!("{}: duplicate decoding of {ch:?}", codec.path));
            }
        }
        let mut by_nfd = BTreeMap::new();
        for &cp in direct.keys() {
            assert!(by_nfd.insert(unicode.nfd(cp), cp).is_none());
        }

        let mut decompose = BTreeMap::new();
        let mut compose = BTreeMap::new();
        for (&cp, parts) in &unicode.canonical {
            let nfd = unicode.nfd(cp);
            let own_byte = direct.contains_key(&cp);
            match codec.family {
                Family::Hebrew => {
                    if !own_byte && nfd.len() > 1 && nfd.iter().all(|c| direct.contains_key(c)) {
                        decompose.insert(cp, nfd.iter().map(|c| direct[c]).collect::<Vec<_>>());
                    }
                }
                Family::Vietnamese => {
                    if let &[base, mark] = &parts[..]
                        && VIETNAMESE_MARKS.contains(&mark)
                        && direct.contains_key(&base)
                        && direct.contains_key(&mark)
                    {
                        insert_composition(&mut compose, base, mark, cp)?;
                    }
                    // Split off the first tone mark; the remaining character
                    // is the base, even if that reorders the marks.
                    let Some(i) = nfd.iter().position(|c| VIETNAMESE_MARKS.contains(c)) else {
                        continue;
                    };
                    let mark = nfd[i];
                    let Some(&mark_byte) = direct.get(&mark) else {
                        continue;
                    };
                    let mut rest = nfd;
                    rest.remove(i);
                    if rest.is_empty() {
                        if !own_byte {
                            decompose.insert(cp, vec![mark_byte]);
                        }
                    } else if let Some(&base) = by_nfd.get(&rest) {
                        if !own_byte {
                            decompose.insert(cp, vec![direct[&base], mark_byte]);
                        }
                        if parts.len() > 1 {
                            insert_composition(&mut compose, base, mark, cp)?;
                        }
                    }
                }
            }
        }
        if codec.family == Family::Hebrew {
            let mut composites = BTreeMap::new();
            for &cp in decompose.keys() {
                assert!(composites.insert(unicode.nfd(cp), cp).is_none());
            }
            let marks: Vec<_> = direct
                .keys()
                .copied()
                .filter(|&cp| unicode.class(cp) != 0)
                .collect();
            for &base in direct.keys().chain(decompose.keys()) {
                for &mark in &marks {
                    let mut seq = unicode.nfd(base);
                    seq.push(mark);
                    unicode.reorder(&mut seq);
                    if let Some(&cp) = composites.get(&seq) {
                        insert_composition(&mut compose, base, mark, cp)?;
                    }
                }
            }
        }
        for (&cp, parts) in &rules.decompose {
            if !direct.contains_key(&cp) {
                let bytes = parts
                    .iter()
                    .map(|c| direct.get(c).copied())
                    .collect::<Option<Vec<_>>>()
                    .ok_or_else(|| format!("{}: cannot decompose U+{cp:04X}", codec.path))?;
                assert!(decompose.insert(cp, bytes).is_none());
            }
        }

        let bases: BTreeSet<_> = compose.keys().map(|&(base, _)| base).collect();
        assert!(rules.hold.is_disjoint(&bases));
        let mut held = [0u64; 4];
        for (byte, ch) in (0..=u8::MAX).zip(decode) {
            if let Some(ch) = ch.map(u32::from)
                && (bases.contains(&ch) || rules.hold.contains(&ch))
            {
                held[usize::from(byte >> 6)] |= 1 << (byte & 63);
            }
        }
        for b in 0..=u8::MAX {
            if decode[usize::from(b)] == Some(char::from(b)) {
                assert_eq!(direct.get(&u32::from(b)), Some(&b), "{}", codec.path);
            }
        }

        writeln!(
            out,
            "    // {}\n    Table {{\n        decode: [",
            codec.path
        )
        .unwrap();
        for row in decode.chunks(6) {
            out.push_str("           ");
            for entry in row {
                match entry {
                    Some(ch) => write!(out, " Some({}),", char_literal(u32::from(*ch))).unwrap(),
                    None => out.push_str(" None,"),
                }
            }
            out.push('\n');
        }
        writeln!(
            out,
            "        ],\n        held: [{:#018x}, {:#018x}, {:#018x}, {:#018x}],\n        encode: &[",
            held[0], held[1], held[2], held[3]
        )
        .unwrap();
        for (&cp, &byte) in &direct {
            let decodes_to_itself =
                u8::try_from(cp).is_ok_and(|b| decode[usize::from(b)].map(u32::from) == Some(cp));
            if !decodes_to_itself {
                writeln!(out, "            ({}, 0x{byte:02x}),", char_literal(cp)).unwrap();
            }
        }
        out.push_str("        ],\n        decompose: &[\n");
        for (&cp, bytes) in &decompose {
            let bytes: Vec<_> = bytes.iter().map(|b| format!("0x{b:02x}")).collect();
            writeln!(
                out,
                "            ({}, &[{}]),",
                char_literal(cp),
                bytes.join(", ")
            )
            .unwrap();
        }
        out.push_str("        ],\n        compose: &[\n");
        for (&(base, mark), &cp) in &compose {
            let chained = codec.family == Family::Hebrew && bases.contains(&cp);
            writeln!(
                out,
                "            ({}, {}, {}, {chained}),",
                char_literal(base),
                char_literal(mark),
                char_literal(cp)
            )
            .unwrap();
        }
        out.push_str("        ],\n    },\n");
    }
    if !overrides.is_empty() {
        return Err("unknown codec in override table".into());
    }
    out.push_str("];\n\npub(super) static ALIASES: &[(&str, Composing)] = &[\n");
    for (name, idx) in aliases {
        writeln!(out, "    ({name:?}, Composing({idx})),").unwrap();
    }
    out.push_str("];\n");
    let dest = root.join("src/nvim/os/composing_data.rs");
    if fs::read(&dest).ok().as_deref() != Some(out.as_bytes()) {
        fs::write(dest, out).map_err(|e| e.to_string())?;
    }
    Ok(())
}
