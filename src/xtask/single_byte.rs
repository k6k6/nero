use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

const SOURCES: &str = include_str!("single_byte_sources.txt");
const OVERRIDES: &str = include_str!("single_byte_overrides.txt");

#[derive(Clone, Copy)]
struct Override<'a> {
    first: u8,
    last: u8,
    old: &'a str,
    new: &'a str,
}

#[derive(Default)]
struct Rules<'a> {
    decode: Vec<Override<'a>>,
    encode: BTreeMap<char, u8>,
}

fn overrides() -> BTreeMap<&'static str, Rules<'static>> {
    let mut by_name = BTreeMap::<_, Rules<'_>>::new();
    for row in OVERRIDES
        .lines()
        .filter(|s| !s.starts_with('#') && !s.is_empty())
    {
        let fields: Vec<_> = row.split_whitespace().collect();
        let [names, range, old, new] = fields[..] else {
            panic!("invalid override: {row}")
        };
        if range == "encode" {
            let ch = char::from_u32(u32::from_str_radix(old, 16).unwrap()).unwrap();
            let byte = u8::from_str_radix(new, 16).unwrap();
            for name in names.split(',') {
                assert!(
                    by_name
                        .entry(name)
                        .or_default()
                        .encode
                        .insert(ch, byte)
                        .is_none()
                );
            }
            continue;
        }
        let (first, last) = range.split_once('-').unwrap_or((range, range));
        let first = u8::from_str_radix(first, 16).unwrap();
        let last = u8::from_str_radix(last, 16).unwrap();
        assert!(first <= last);
        for name in names.split(',') {
            by_name.entry(name).or_default().decode.push(Override {
                first,
                last,
                old,
                new,
            });
        }
    }
    by_name
}

fn apply_overrides(table: &mut [Option<char>; 256], rules: &[Override<'_>]) {
    let scalar = |field: &str, b, offset| match field {
        "-" => None,
        "self" => Some(char::from(b)),
        _ => {
            let (field, add) = field.strip_suffix('+').map_or((field, 0), |s| (s, offset));
            Some(char::from_u32(u32::from_str_radix(field, 16).unwrap() + u32::from(add)).unwrap())
        }
    };
    let mut seen = BTreeSet::new();
    for rule in rules {
        for b in rule.first..=rule.last {
            assert!(seen.insert(b), "overlapping overrides for {b:02x}");
            let slot = &mut table[usize::from(b)];
            assert_eq!(
                *slot,
                scalar(rule.old, b, b - rule.first),
                "source byte {b:02x}"
            );
            *slot = scalar(rule.new, b, b - rule.first);
        }
    }
}

fn mapping<'a>(
    path: &str,
    rows: impl Iterator<Item = &'a str>,
) -> Result<[Option<char>; 256], String> {
    let hex = |s: &str| {
        s.strip_prefix("0x")
            .and_then(|s| u32::from_str_radix(s, 16).ok())
            .ok_or_else(|| format!("{path}: invalid hexadecimal field {s}"))
    };
    let mut table = [None; 256];
    let mut seen = BTreeSet::new();
    for (i, line) in rows.enumerate() {
        let mut fields = line.split('#').next().unwrap_or("").split_whitespace();
        let Some(byte) = fields.next() else { continue };
        let byte = u8::try_from(hex(byte)?).map_err(|e| e.to_string())?;
        let scalar = fields
            .next()
            .map(|s| char::from_u32(hex(s)?).ok_or_else(|| format!("{path}: invalid scalar {s}")))
            .transpose()?;
        if !seen.insert(byte) || fields.next().is_some() {
            return Err(format!(
                "{path}: unexpected or duplicate entry at line {}",
                i + 1
            ));
        }
        table[usize::from(byte)] = scalar;
    }
    Ok(table)
}

/// Parses a Unicode, Apple or Microsoft mapping file.
pub(crate) fn vendor_mapping(path: &str, text: &str) -> Result<[Option<char>; 256], String> {
    let text = text
        .trim_end_matches(['\r', '\n'])
        .trim_end_matches('\u{1a}');
    mapping(path, text.lines())
}

/// Reads the single-byte ROWCOL maps used for CP853 and MULELAO-1.
fn rowcol(path: &str, text: &str) -> Result<[Option<char>; 256], String> {
    let (header, rows) = text.split_once("BEGIN_MAP").ok_or("missing BEGIN_MAP")?;
    let (rows, _) = rows.split_once("END_MAP").ok_or("missing END_MAP")?;
    if !header
        .lines()
        .any(|line| line.split_whitespace().eq(["OOB_MODE", "ILSEQ"]))
    {
        return Err(format!("{path}: unmapped bytes must be invalid"));
    }
    let mut table = [None; 256];
    for row in rows.lines() {
        let fields: Vec<_> = row
            .split('#')
            .next()
            .unwrap_or("")
            .split_whitespace()
            .collect();
        let (first, last, scalar) = match fields.as_slice() {
            [] => continue,
            [byte, "=", value] => (byte, byte, value),
            [first, "-", last, "=", value, "-"] => (first, last, value),
            _ => return Err(format!("{path}: invalid map row: {row}")),
        };
        let hex = |s: &str| {
            s.strip_prefix("0x")
                .and_then(|s| u32::from_str_radix(s, 16).ok())
        };
        let byte = |s| hex(s).and_then(|b| u8::try_from(b).ok());
        let (Some(first), Some(last), Some(cp)) = (byte(first), byte(last), hex(scalar)) else {
            return Err(format!("{path}: invalid map value: {row}"));
        };
        if first > last {
            return Err(format!("{path}: reversed byte range: {row}"));
        }
        for b in first..=last {
            let ch = cp
                .checked_add(u32::from(b - first))
                .and_then(char::from_u32)
                .ok_or_else(|| format!("{path}: invalid scalar in {row}"))?;
            if table[usize::from(b)].replace(ch).is_some() {
                return Err(format!("{path}: duplicate byte in {row}"));
            }
        }
    }
    Ok(table)
}

fn ucm(path: &str, data: &str) -> Result<[Option<char>; 256], String> {
    let mut lines = data.lines().enumerate().filter_map(|(i, line)| {
        let line = line.split('#').next()?.trim();
        (!line.is_empty()).then_some((i + 1, line))
    });
    let mut single_byte = false;
    loop {
        let (_, line) = lines.next().ok_or_else(|| format!("{path}: no CHARMAP"))?;
        if line == "CHARMAP" {
            break;
        }
        single_byte |= line.split_whitespace().eq(["<uconv_class>", "\"SBCS\""]);
    }
    if !single_byte {
        return Err(format!("{path}: expected a single-byte mapping"));
    }
    let mut table = [None; 256];
    for (i, line) in lines {
        if line == "END CHARMAP" {
            return Ok(table);
        }
        let err = || format!("{path}:{i}: invalid mapping: {line}");
        let mut fields = line.split_whitespace();
        let ch = fields
            .next()
            .and_then(|s| s.strip_prefix("<U")?.strip_suffix('>'))
            .and_then(|s| u32::from_str_radix(s, 16).ok())
            .and_then(char::from_u32)
            .ok_or_else(err)?;
        let byte = fields
            .next()
            .and_then(|s| s.strip_prefix("\\x"))
            .filter(|s| s.len() == 2)
            .and_then(|s| u8::from_str_radix(s, 16).ok())
            .ok_or_else(err)?;
        match (fields.next(), fields.next()) {
            // Round-trip and reverse fallback entries specify byte-to-scalar mappings.
            (Some("|0" | "|3"), None) => {
                if table[usize::from(byte)].replace(ch).is_some() {
                    return Err(format!("{path}:{i}: duplicate decoding for {byte:02x}"));
                }
            }
            (Some("|1" | "|2"), None) => {}
            _ => return Err(err()),
        }
    }
    Err(format!("{path}: missing END CHARMAP"))
}

fn reverse_mapping(
    path: &str,
    table: &[Option<char>; 256],
    mut preferred: BTreeMap<char, u8>,
) -> Result<BTreeMap<char, u8>, String> {
    let mut inverse = BTreeMap::new();
    let mut ambiguous = BTreeSet::new();
    for (b, &entry) in (0..=u8::MAX).zip(table) {
        if let Some(ch) = entry
            && inverse.insert(ch, b).is_some()
        {
            ambiguous.insert(ch);
        }
    }
    for ch in ambiguous {
        let Some(byte) = preferred
            .remove(&ch)
            .filter(|&b| table[usize::from(b)] == Some(ch))
        else {
            return Err(format!(
                "{path}: missing or invalid preferred byte for {ch:?}"
            ));
        };
        inverse.insert(ch, byte);
    }
    if !preferred.is_empty() {
        return Err(format!(
            "{path}: preferred byte for unambiguous or unmapped scalar"
        ));
    }
    Ok(inverse)
}

pub fn generate(root: &Path, local: Option<&Path>) -> Result<(), String> {
    let mut aliases = BTreeMap::new();
    let mut overrides = overrides();
    let mut data = String::from(
        "// Generated by `cargo xtask gen-single-byte`. Do not edit.\n// Sources and terms: src/xtask/single_byte_sources.txt and UNICODE-LICENSE.txt.\n// Macintosh data: Apple Computer, Inc.; ICU data: IBM Corp., Unicode, Inc., and others.\n// PTCP154 mapping: IANA charset registration. MULELAO-1: X-TT Project, see LICENSE.txt.\n// See individual notices in the sources.\n\nuse super::{Mapping, SingleByte};\n\n#[rustfmt::skip]\npub(super) static TABLES: &[Mapping] = &[\n",
    );
    for (idx, source) in SOURCES
        .lines()
        .filter(|s| !s.starts_with('#') && !s.is_empty())
        .enumerate()
    {
        let mut fields = source.split_whitespace();
        let sha = fields.next().unwrap();
        let path = fields.next().unwrap();
        let mut added = false;
        let mut rules = Rules::default();
        for alias in fields {
            assert_eq!(alias.to_ascii_lowercase(), alias);
            assert!(aliases.insert(alias, idx).is_none());
            if let Some(mut found) = overrides.remove(alias) {
                rules.decode.append(&mut found.decode);
                for (ch, byte) in found.encode {
                    assert!(rules.encode.insert(ch, byte).is_none());
                }
            }
            added = true;
        }
        assert!(added);
        let text = crate::codec_source::read(path, sha, local)?;
        let mut table = if path.ends_with(".ucm") {
            ucm(path, &text)?
        } else if path.starts_with("NETBSD/") {
            rowcol(path, &text)?
        } else if path.starts_with("IANA/") {
            let rows = text
                .lines()
                .skip_while(|s| !s.starts_with("0x"))
                .take_while(|s| s.starts_with("0x"));
            let table = mapping(path, rows)?;
            if table.iter().any(Option::is_none) {
                return Err(format!("{path}: incomplete registered mapping"));
            }
            table
        } else {
            vendor_mapping(path, &text)?
        };
        apply_overrides(&mut table, &rules.decode);
        let inverse = reverse_mapping(path, &table, rules.encode)?;
        // The fast path must be identity in both directions, including duplicate decodings.
        let first = (0..=u8::MAX)
            .position(|b| {
                table[usize::from(b)] != Some(char::from(b))
                    || inverse.get(&char::from(b)) != Some(&b)
            })
            .unwrap_or(256);
        writeln!(
            data,
            "    // {path}\n    Mapping {{ identity_prefix: {first}, high: &["
        )
        .unwrap();
        for row in table[first..].chunks(6) {
            data.push_str("        ");
            for entry in row {
                match entry {
                    Some(ch) => write!(data, "Some('\\u{{{:x}}}'), ", u32::from(*ch)).unwrap(),
                    None => data.push_str("None, "),
                }
            }
            data.truncate(data.trim_end().len());
            data.push('\n');
        }
        data.push_str("    ], by_scalar: &[");
        let high: Vec<_> = inverse
            .values()
            .copied()
            .filter(|&b| usize::from(b) >= first)
            .collect();
        for row in high.chunks(16) {
            data.push_str("\n        ");
            for b in row {
                write!(data, "{b}, ").unwrap();
            }
            data.pop();
        }
        data.push_str("\n    ] },\n");
    }
    assert!(overrides.is_empty(), "unknown codec in override table");
    data.push_str("];\n\npub(super) static ALIASES: &[(&str, SingleByte)] = &[\n");
    for (name, idx) in aliases {
        writeln!(data, "    ({name:?}, SingleByte({idx})),").unwrap();
    }
    data.push_str("];\n");
    let dest = root.join("src/nvim/os/single_byte_data.rs");
    if fs::read(&dest).ok().as_deref() != Some(data.as_bytes()) {
        fs::write(dest, data).map_err(|e| e.to_string())?;
    }
    Ok(())
}
