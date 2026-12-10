use std::collections::BTreeMap;
use std::path::Path;

const SOURCE: &str = "ICU-DATA/6eac2f4d349d9f4a0825103bb41845d8e5ab7add/euc-tw-2014.ucm";
const SHA: &str = "91d658ade2ebe0032b4f71d5eaa2b7ac7d6cb41314aebcab1919a14094ff52a0";

pub fn generate(root: &Path, local: Option<&Path>) -> Result<(), String> {
    let text = crate::codec_source::read(SOURCE, SHA, local)?;
    let mut table = BTreeMap::new();
    crate::gb18030::ucm_rows(SOURCE, &text, |code, cp, kind| match kind {
        "|0" | "|3" => table.insert(code, cp).is_none(),
        "|1" | "|2" => true,
        _ => false,
    })?;
    let hex = |s: &str| u32::from_str_radix(s, 16).map_err(|e| e.to_string());
    for line in include_str!("cns_overrides.txt").lines() {
        let fields = line
            .split('#')
            .next()
            .unwrap()
            .split_whitespace()
            .collect::<Vec<_>>();
        match fields[..] {
            [] => {}
            ["-", first, last] => {
                for code in hex(first)?..=hex(last)? {
                    if table.remove(&code).is_none() {
                        return Err(format!("missing ICU mapping: {code:x}"));
                    }
                }
            }
            [code, old, new] => {
                let expected = (old != "-").then(|| hex(old)).transpose()?;
                if table.insert(hex(code)?, hex(new)?) != expected {
                    return Err(format!("source disagrees with override: {line}"));
                }
            }
            _ => return Err(format!("invalid override: {line}")),
        }
    }

    let mut planes: [Vec<u32>; 16] = Default::default();
    for (code, cp) in table {
        let (plane, row, col) = match code.to_be_bytes() {
            [0, 0, 0, _] | [0x8e, 0xac | 0xad, _, _] => continue,
            [0, 0, r, c] => (1, r, c),
            [0x8e, p @ (0xa2..=0xa7 | 0xaf), r, c] => (p - 0xa0, r, c),
            _ => return Err(format!("unexpected EUC-TW sequence {code:x}")),
        };
        if !(0xa1..=0xfe).contains(&row)
            || !(0xa1..=0xfe).contains(&col)
            || !matches!(cp, 1..=0xffff | 0x20000..=0x2ffff)
            || char::from_u32(cp).is_none()
        {
            return Err(format!("invalid EUC-TW mapping: {code:x} -> {cp:x}"));
        }
        let cells = &mut planes[usize::from(plane - 1)];
        let i = usize::from(row - 0xa1) * 94 + usize::from(col - 0xa1);
        cells.resize(cells.len().max(i + 1), 0);
        cells[i] = cp;
    }
    let mut out = Vec::new();
    let word = |v: usize| {
        u16::try_from(v)
            .expect("CNS index must fit in 16 bits")
            .to_le_bytes()
    };
    let mut len = 0;
    for plane in &planes {
        out.extend(word(len));
        len += plane.len();
    }
    out.extend(word(len));
    let mut high = vec![0u8; len.div_ceil(8)];
    let mut reverse = BTreeMap::new();
    for (i, cp) in planes.into_iter().flatten().enumerate() {
        out.extend((cp as u16).to_le_bytes());
        if cp != 0 {
            high[i / 8] |= u8::from(cp >= 0x20000) << (i % 8);
            // Only U+5344 has a second position. Write its plane-1 form.
            if reverse.contains_key(&cp) && cp != 0x5344 {
                return Err(format!("unexpected duplicate U+{cp:04X}"));
            }
            reverse.entry(cp).or_insert(i);
        }
    }
    out.extend(high);
    let mut limits = [0usize; 0x301];
    for (&cp, &i) in &reverse {
        limits[(cp as usize >> 8) + 1] += 1;
        debug_assert!(i < len);
    }
    let mut start = 0;
    for count in limits {
        start += count;
        out.extend(word(start));
    }
    for i in reverse.into_values() {
        out.extend(word(i));
    }
    let path = root.join("src/nvim/os/cns_data.bin");
    if std::fs::read(&path).ok().as_deref() != Some(&out) {
        std::fs::write(path, out).map_err(|e| e.to_string())?;
    }
    Ok(())
}
