//! Windows' CP50221 extensions of JIS X 0208 and JIS X 0212, as libiconv
//! converts them.

use crate::dbcs_table::{self, Table, hex, write_values};
use crate::shift_jis;
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

/// NEC's special characters extend JIS X 0208 by this row.
const NEC_ROW: u8 = 0x2d;
/// IBM's extensions extend JIS X 0212 by this row and the next.
const IBM_ROW: u8 = 0x73;

/// Returns the Shift-JIS bytes of the 7-bit JIS `code`.
fn shift_jis_code(code: u16) -> u16 {
    let [row, cell] = code.to_be_bytes().map(|b| b - 0x21);
    let lead = 0x81 + row / 2;
    let lead = if lead < 0xa0 { lead } else { lead + 0x40 };
    let index = 94 * (row % 2) + cell;
    let trail = if index < 63 {
        0x40 + index
    } else {
        0x41 + index
    };
    u16::from_be_bytes([lead, trail])
}

/// Returns the 7-bit JIS code of the Shift-JIS bytes `code`.
fn jis_code(code: u16) -> u16 {
    let [lead, trail] = code.to_be_bytes();
    let pair = if lead < 0xa0 {
        lead - 0x81
    } else {
        lead - 0xc1
    };
    let index = if trail < 0x80 {
        trail - 0x40
    } else {
        trail - 0x41
    };
    u16::from_be_bytes([0x21 + 2 * pair + index / 94, 0x21 + index % 94])
}

fn cells(table: &Table, first_row: u8, rows: u8) -> Vec<u16> {
    (first_row..first_row + rows)
        .flat_map(|row| (0x21..=0x7e).map(move |cell| u16::from_be_bytes([row, cell])))
        .map(|code| table.get(&code).copied().unwrap_or(0))
        .collect()
}

fn write_reverse(out: &mut String, name: &str, table: Table) {
    out.push_str(&format!(
        "#[rustfmt::skip]\npub(super) static {name}: &[(u16, u16)] = &[\n"
    ));
    let entries: Vec<_> = table.into_iter().collect();
    write_values(out, &entries, 6, "    ", |(cp, code)| {
        format!("(0x{cp:04x}, 0x{code:04x})")
    });
    out.push_str("];\n");
}

pub fn generate(root: &Path, local: Option<&Path>) -> Result<(), String> {
    let read = |name: &str| {
        let (_, path, sha) = shift_jis::SOURCES
            .into_iter()
            .find(|source| source.0 == name)
            .unwrap();
        crate::codec_source::read(path, sha, local)
    };
    let cp932_text = read("cp932")?;
    // Windows' own mapping, without the libiconv changes of gen-shift-jis.
    let windows = dbcs_table::parse("cp932", &cp932_text)?;
    let (cp932, _) = shift_jis::load("cp932", &cp932_text)?;
    let (jis_x0208, _) = shift_jis::load("shift_jis", &read("shift_jis")?)?;
    let jis_x0208: BTreeSet<u16> = jis_x0208.into_values().collect();
    let jis_x0212: BTreeSet<u16> = crate::jis_x0212::load(local)?.into_values().collect();
    // Windows' JIS X 0208 is CP932 outside its extension rows.
    let ms_x0208: BTreeSet<u16> = windows
        .range(0x100..)
        .filter(|&(&code, _)| !shift_jis::extension(code.to_be_bytes()[0]))
        .map(|(_, &cp)| cp)
        .collect();

    let mut decode = Vec::new();
    let mut skip = BTreeSet::new();
    let mut empty = Vec::new();
    let mut moves = Vec::new();
    for line in include_str!("cp50221_overrides.txt").lines() {
        let fields: Vec<_> = line
            .split('#')
            .next()
            .unwrap_or("")
            .split_whitespace()
            .collect();
        match fields[..] {
            [] => {}
            ["decode", code, old, new] => decode.push((hex(code)?, hex(old)?, hex(new)?)),
            ["skip", cp] => {
                skip.insert(hex(cp)?);
            }
            ["empty", cp, code] => empty.push((hex(cp)?, hex(code)?)),
            ["move", cp, from, to] => moves.push((hex(cp)?, hex(from)?, hex(to)?)),
            _ => return Err(format!("invalid override: {line}")),
        }
    }

    // Row 0x2D holds the CP932 characters of NEC row 13 that JIS X 0208
    // lacks.
    let mut nec = Table::new();
    for cell in 0x21..=0x7e {
        let code = u16::from_be_bytes([NEC_ROW, cell]);
        if let Some(&cp) = windows.get(&shift_jis_code(code))
            && !ms_x0208.contains(&cp)
        {
            nec.insert(code, cp);
        }
    }
    let mut x0208_encode: Table = nec.iter().map(|(&code, &cp)| (cp, code)).collect();
    for (code, old, new) in decode {
        if nec.insert(code, new) != Some(old) || x0208_encode.insert(new, code).is_some() {
            return Err(format!("source disagrees with override for {code:04x}"));
        }
    }
    let nec_chars: BTreeSet<u16> = nec.values().copied().collect();

    // Rows 0x73-0x74 number the IBM extensions that neither JIS X 0208 nor
    // JIS X 0212 holds, in CP932 order. Those of row 0x2D keep an empty
    // cell, even when JIS X 0212 also holds them.
    let mut ibm = Table::new();
    let mut codes = (0u8..2 * 94).map(|i| u16::from_be_bytes([IBM_ROW + i / 94, 0x21 + i % 94]));
    for &cp in windows.range(0xfa00..).map(|(_, cp)| cp) {
        if ms_x0208.contains(&cp)
            || (jis_x0212.contains(&cp) && !nec_chars.contains(&cp))
            || skip.remove(&cp)
        {
            continue;
        }
        let code = codes.next().ok_or("too many IBM extensions")?;
        if !nec_chars.contains(&cp) {
            ibm.insert(code, cp);
        }
    }
    if !skip.is_empty() {
        return Err(format!("no IBM extensions to skip: {skip:04x?}"));
    }
    for (cp, code) in empty {
        if ibm.remove(&code) != Some(cp) {
            return Err(format!("source disagrees with override for {cp:04x}"));
        }
    }
    for (cp, from, to) in moves {
        if ibm.remove(&from) != Some(cp) || ibm.insert(to, cp).is_some() {
            return Err(format!("source disagrees with override for {cp:04x}"));
        }
    }

    // libiconv reads the NEC-selected IBM extension rows as CP932 does, and
    // writes there the characters that no other cell holds.
    let held: BTreeSet<u16> = jis_x0208
        .iter()
        .chain(&jis_x0212)
        .chain(nec.values())
        .chain(ibm.values())
        .copied()
        .collect();
    for (&code, &cp) in cp932.range(0xed00..0xef00) {
        if !held.contains(&cp) {
            assert!(x0208_encode.insert(cp, jis_code(code)).is_none());
        }
    }

    let mut out = String::from(
        "// Generated by `cargo xtask gen-cp50221`. Do not edit.\n// Microsoft mapping source: src/xtask/cp50221.rs and UNICODE-LICENSE.txt.\n\n#[rustfmt::skip]\npub(super) static NEC_ROW: [u16; 94] = [\n",
    );
    write_values(&mut out, &cells(&nec, NEC_ROW, 1), 12, "    ", |v| {
        format!("0x{v:04x}")
    });
    out.push_str("];\n\n#[rustfmt::skip]\npub(super) static IBM_ROWS: [u16; 188] = [\n");
    write_values(&mut out, &cells(&ibm, IBM_ROW, 2), 12, "    ", |v| {
        format!("0x{v:04x}")
    });
    out.push_str("];\n\n");
    write_reverse(&mut out, "X0208_ENCODE", x0208_encode);
    out.push('\n');
    let x0212_encode = ibm.into_iter().map(|(code, cp)| (cp, code)).collect();
    write_reverse(&mut out, "X0212_ENCODE", x0212_encode);
    let dest = root.join("src/nvim/os/cp50221_data.rs");
    if fs::read(&dest).ok().as_deref() != Some(out.as_bytes()) {
        fs::write(dest, out).map_err(|e| e.to_string())?;
    }
    Ok(())
}
