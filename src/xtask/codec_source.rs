use std::fs;
use std::path::Path;
use std::process::Command;

fn url(path: &str) -> Result<String, String> {
    if let Some((kind @ ("ICU" | "ICU-DATA" | "ICU-CHARSET"), rest)) = path.split_once('/') {
        let (rev, file) = rest.split_once('/').ok_or("missing ICU revision")?;
        // ICU-CHARSET names any file below icu-data's charset directory.
        let nested = kind == "ICU-CHARSET";
        if rev.len() != 40
            || !rev.bytes().all(|b| b.is_ascii_hexdigit())
            || (!nested && file.contains('/'))
            || file.split('/').any(|part| part.is_empty() || part == "..")
        {
            return Err(format!("invalid ICU source: {path}"));
        }
        let (repo, dir) = match kind {
            "ICU" => ("icu", "icu4c/source/data/mappings"),
            "ICU-DATA" => ("icu-data", "charset/data/ucm"),
            _ => ("icu-data", "charset"),
        };
        Ok(format!(
            "https://raw.githubusercontent.com/unicode-org/{repo}/{rev}/{dir}/{file}"
        ))
    } else if let Some(file) = path.strip_prefix("IANA/") {
        Ok(format!(
            "https://www.iana.org/assignments/charset-reg/{file}"
        ))
    } else if let Some(rest) = path.strip_prefix("UCD/") {
        let (version, file) = rest.split_once('/').ok_or("missing UCD version")?;
        if !version
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
            || file.contains('/')
        {
            return Err(format!("invalid UCD source: {path}"));
        }
        Ok(format!(
            "https://www.unicode.org/Public/{version}/ucd/{file}"
        ))
    } else if let Some((kind @ ("GLIBC" | "NETBSD"), rest)) = path.split_once('/') {
        let (rev, file) = rest.split_once('/').ok_or("missing source revision")?;
        if rev.len() != 40
            || !rev.bytes().all(|b| b.is_ascii_hexdigit())
            || file.split('/').any(|part| part.is_empty() || part == "..")
        {
            return Err(format!("invalid {kind} source: {path}"));
        }
        let (repo, prefix) = match kind {
            "GLIBC" => ("bminor/glibc", ""),
            _ => ("NetBSD/src", "share/i18n/csmapper/"),
        };
        let file = file.replace('%', "%25");
        Ok(format!(
            "https://raw.githubusercontent.com/{repo}/{rev}/{prefix}{file}"
        ))
    } else {
        Ok(format!("https://www.unicode.org/Public/MAPPINGS/{path}"))
    }
}

pub fn read(path: &str, sha: &str, local: Option<&Path>) -> Result<String, String> {
    let bytes = if let Some(dir) = local {
        fs::read(dir.join(path)).map_err(|e| format!("{path}: {e}"))?
    } else {
        let url = url(path)?;
        let result = Command::new("curl")
            .args([
                "--fail",
                "--silent",
                "--show-error",
                "--location",
                "--proto",
                "=https",
                "--proto-redir",
                "=https",
                "--max-time",
                "45",
                &url,
            ])
            .output()
            .map_err(|e| e.to_string())?;
        if !result.status.success() {
            return Err(format!(
                "{url}: {}",
                String::from_utf8_lossy(&result.stderr)
            ));
        }
        result.stdout
    };
    if crate::deps_build::sha256_reader(bytes.as_slice()).map_err(|e| e.to_string())? != sha {
        return Err(format!("SHA-256 mismatch: {path}"));
    }
    String::from_utf8(bytes).map_err(|e| format!("{path}: {e}"))
}
