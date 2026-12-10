use crate::dbcs_table::{Table, hex};
use std::path::Path;

const SOURCE: &str = "NETBSD/56f9a9807d7fe73a936d59b53ea40ca42c66df71/GB/ISO-IR-165EXT%UCS.src";
const SHA: &str = "ad550f0a2aaf00f1e5e91cf96496cd7fb4ee0e8756236919f122ec61f72b1d50";

pub fn generate(root: &Path, local: Option<&Path>) -> Result<(), String> {
    let text = crate::codec_source::read(SOURCE, SHA, local)?;
    let (_, rows) = text.split_once("BEGIN_MAP").ok_or("missing BEGIN_MAP")?;
    let (rows, _) = rows.split_once("END_MAP").ok_or("missing END_MAP")?;
    let mut ext = Table::new();
    for row in rows.lines() {
        let row = row.split('#').next().unwrap().trim();
        if row.is_empty() {
            continue;
        }
        let (key, value) = row.split_once('=').ok_or("invalid ISO-IR-165 row")?;
        let field = |s: &str| hex(s.trim().strip_prefix("0x").ok_or("missing 0x")?);
        if ext.insert(field(key)?, field(value)?).is_some() {
            return Err(format!("duplicate mapping: {row}"));
        }
    }
    // The width variants of row 28 share one mapping; row 2A is ISO 646-CN.
    for &(key, old, scalar) in &[
        (0x2821, None, 0x1fb1),
        (0x2822, None, 0x03ac),
        (0x2823, None, 0x1fb0),
        (0x2824, None, 0x1f70),
        (0x283b, Some(0x0251), 0x03b1),
        (0x283c, Some(0xe7c7), 0x1e3f),
        (0x2840, Some(0x0261), 0xff47),
        (0x7c38, Some(0x527a), 0x6f26),
    ] {
        if ext.insert(key, scalar) != old {
            return Err(format!("source disagrees at {key:04x}"));
        }
    }
    if ext.remove(&0x2a7e) != Some(0x203e) {
        return Err("unexpected ISO 646-CN row".into());
    }
    let mut data = Vec::new();
    let mut inverse = Table::new();
    for (i, (key, cp)) in ext.into_iter().enumerate() {
        if char::from_u32(u32::from(cp)).is_none()
            || inverse.insert(cp, u16::try_from(i).unwrap()).is_some()
        {
            return Err(format!("invalid or duplicate scalar {cp:04x}"));
        }
        data.extend(key.to_le_bytes());
        data.extend(cp.to_le_bytes());
    }
    for index in inverse.into_values() {
        data.extend(index.to_le_bytes())
    }
    let dest = root.join("src/nvim/os/ir165_data.bin");
    if std::fs::read(&dest).ok().as_deref() != Some(&data) {
        std::fs::write(dest, data).map_err(|e| e.to_string())?;
    }
    Ok(())
}
