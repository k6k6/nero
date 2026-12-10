use std::collections::BTreeMap;
use std::path::Path;

const SOURCE: &str = "ICU-DATA/6eac2f4d349d9f4a0825103bb41845d8e5ab7add/ibm-1375_P100-2008.ucm";
const SHA: &str = "e9d0486e7f8a1647fdbc5f72dce4ce21fdfb40294280d71aa34fc019f6300dd7";

pub fn generate(root: &Path, local: Option<&Path>) -> Result<(), String> {
    let mut ext = BTreeMap::new();
    crate::gb18030::ucm_rows(
        SOURCE,
        &crate::codec_source::read(SOURCE, SHA, local)?,
        |code, cp, kind| {
            if matches!(kind, "|0" | "|3")
                && matches!(code,0x8740..=0xa0fe | 0xc6a1..=0xc8fe | 0xf9d6..=0xfefe)
            {
                return ext.insert(code as u16, cp).is_none();
            }
            matches!(kind, "|0" | "|1" | "|2" | "|3")
        },
    )?;
    for row in include_str!("hkscs_overrides.txt").lines() {
        let fields = row
            .split('#')
            .next()
            .unwrap()
            .split_whitespace()
            .collect::<Vec<_>>();
        if fields.is_empty() {
            continue;
        }
        let [key, old, new] = fields[..] else {
            return Err(format!("invalid override: {row}"));
        };
        let cp = |s: &str| u32::from_str_radix(s, 16).map_err(|e| e.to_string());
        if ext.insert(crate::dbcs_table::hex(key)?, cp(new)?)
            != (old != "-").then(|| cp(old)).transpose()?
        {
            return Err(format!("source disagrees with override: {row}"));
        }
    }
    // The remaining private-use cells are unassigned, apart from four
    // decomposed Latin letters that the codec handles as sequences.
    ext.retain(|_, cp| !(0xe000..=0xf8ff).contains(cp));
    let mut out = Vec::new();
    let mut inverse = BTreeMap::new();
    for (i, (key, cp)) in ext.into_iter().enumerate() {
        if char::from_u32(cp).is_none() || inverse.insert(cp, u16::try_from(i).unwrap()).is_some() {
            return Err(format!("invalid or duplicate extension: {key:04x}"));
        }
        out.extend(key.to_le_bytes());
        out.extend(&cp.to_le_bytes()[..3]);
    }
    for i in inverse.into_values() {
        out.extend(i.to_le_bytes())
    }
    let dest = root.join("src/nvim/os/hkscs_data.bin");
    if std::fs::read(&dest).ok().as_deref() != Some(&out) {
        std::fs::write(dest, out).map_err(|e| e.to_string())?;
    }
    Ok(())
}
