use std::collections::BTreeMap;
use std::fmt::Write as _;

pub type Table = BTreeMap<u16, u16>;

pub fn hex(s: &str) -> Result<u16, String> {
    u16::from_str_radix(s, 16).map_err(|e| format!("{s}: {e}"))
}

pub fn parse(name: &str, text: &str) -> Result<Table, String> {
    let mut table = Table::new();
    for line in text.lines() {
        let mut fields = line.split('#').next().unwrap_or("").split_whitespace();
        let mut number = || {
            fields
                .next()
                .map(|s| hex(s.strip_prefix("0x").ok_or("missing 0x")?))
                .transpose()
        };
        let Some(key) = number()? else { continue };
        let Some(value) = number()? else { continue };
        if fields.next().is_some() || table.insert(key, value).is_some() {
            return Err(format!("{name}: invalid mapping: {line}"));
        }
    }
    Ok(table)
}

pub fn parse_roundtrip_ucm(name: &str, text: &str) -> Result<Table, String> {
    let rows = text
        .split_once("\nCHARMAP\n")
        .and_then(|(_, data)| data.split_once("\nEND CHARMAP"))
        .ok_or_else(|| format!("{name}: missing CHARMAP"))?
        .0;
    let mut table = Table::new();
    for line in rows.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let error = || format!("{name}: invalid roundtrip row: {line}");
        let mut fields = line.split_whitespace();
        let scalar = hex(fields
            .next()
            .and_then(|s| s.strip_prefix("<U")?.strip_suffix('>'))
            .ok_or_else(error)?)?;
        let mut bytes = fields
            .next()
            .and_then(|s| s.strip_prefix("\\x"))
            .ok_or_else(error)?
            .split("\\x");
        let byte = |s: &str| {
            u8::from_str_radix(s, 16)
                .ok()
                .filter(|_| s.len() == 2)
                .ok_or_else(error)
        };
        let first = byte(bytes.next().ok_or_else(error)?)?;
        let code = match bytes.next() {
            None => u16::from(first),
            Some(s) => u16::from_be_bytes([first, byte(s)?]),
        };
        if bytes.next().is_some() || !fields.eq(["|0"]) || table.insert(code, scalar).is_some() {
            return Err(error());
        }
    }
    Ok(table)
}

pub fn write_values<T>(
    out: &mut String,
    values: &[T],
    columns: usize,
    indent: &str,
    format: impl Fn(&T) -> String,
) {
    for chunk in values.chunks(columns) {
        let cells = chunk.iter().map(&format).collect::<Vec<_>>().join(", ");
        writeln!(out, "{indent}{cells},").unwrap();
    }
}

pub fn write_reverse(out: &mut String, reverse: Table) {
    let mut pages = [0u16; 257];
    for cp in reverse.keys() {
        pages[usize::from(cp >> 8) + 1] += 1;
    }
    for n in 1..pages.len() {
        pages[n] += pages[n - 1];
    }
    assert_eq!(usize::from(pages[256]), reverse.len());
    out.push_str("#[rustfmt::skip]\npub(super) static PAGE: [u16; 257] = [\n");
    write_values(out, &pages, 16, "    ", u16::to_string);
    out.push_str("];\n\n#[rustfmt::skip]\npub(super) static ENCODE: &[(u16, u16)] = &[\n");
    let entries: Vec<_> = reverse.into_iter().collect();
    write_values(out, &entries, 6, "    ", |(cp, code)| {
        format!("(0x{cp:04x}, 0x{code:04x})")
    });
    out.push_str("];\n\n");
}
