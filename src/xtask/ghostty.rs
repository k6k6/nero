//! Reproducible external libghostty-vt build from the official release tarball in `deps.txt`.
//! No foreign sources or private patches are vendored in Nero.
use crate::install::{Result, hash, write_json};
use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn checked_status(command: &mut Command) -> Result<()> {
    let status = command.status()?;
    if !status.success() {
        return Err(format!("command failed ({status}): {command:?}").into());
    }
    Ok(())
}

pub fn download(url: &str, sha256: &str, path: &Path) -> Result<()> {
    if path.exists() {
        if hash(path)? == sha256 {
            return Ok(());
        }
        return Err(format!(
            "cached archive checksum mismatch: {}; remove it to fetch again",
            path.display()
        )
        .into());
    }
    fs::create_dir_all(path.parent().unwrap())?;
    let temp = path.with_extension(format!("{}-download", std::process::id()));
    checked_status(
        Command::new("curl")
            .args([
                "--fail",
                "--location",
                "--retry",
                "2",
                "--max-time",
                "180",
                "--output",
            ])
            .arg(&temp)
            .arg(url),
    )?;
    if hash(&temp)? != sha256 {
        return Err(format!("download checksum mismatch: {}", temp.display()).into());
    }
    fs::rename(temp, path)?;
    Ok(())
}

fn extract(archive: &Path, destination: &Path) -> Result<()> {
    fs::create_dir_all(destination)?;
    checked_status(
        Command::new("tar")
            .arg("-xf")
            .arg(archive)
            .args(["--strip-components=1", "-C"])
            .arg(destination),
    )
}

fn read_deps_entry(deps_txt: &str, key: &str) -> Result<String> {
    for line in deps_txt.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once(char::is_whitespace)
            && k == key
        {
            return Ok(v.trim().to_owned());
        }
    }
    Err(format!("missing {key} in deps.txt").into())
}

fn check_zig_version(zig: &Path) -> Result<String> {
    let output = Command::new(zig).arg("version").output()?;
    if !output.status.success() {
        return Err("failed to query Zig version; use --zig <path>".into());
    }
    let version = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    let mut parts = version.split(['.', '-', '+']);
    let major = parts.next().and_then(|s| s.parse::<u32>().ok());
    let minor = parts.next().and_then(|s| s.parse::<u32>().ok());
    if !matches!((major, minor), (Some(0), Some(17))) {
        return Err(format!("requires Zig 0.17.x (found {version}); use --zig <path>").into());
    }
    Ok(version)
}

fn host_memory_mib() -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let content = fs::read_to_string("/proc/meminfo").ok()?;
        for line in content.lines() {
            if let Some(rest) = line.strip_prefix("MemTotal:") {
                let kib: u64 = rest.split_whitespace().next()?.parse().ok()?;
                return Some(kib / 1024);
            }
        }
        None
    }
    #[cfg(target_os = "macos")]
    {
        let out = Command::new("sysctl")
            .args(["-n", "hw.memsize"])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let bytes: u64 = String::from_utf8_lossy(&out.stdout).trim().parse().ok()?;
        Some(bytes / (1024 * 1024))
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        None
    }
}

pub fn run(root: &Path, target: &Path, prefix: &Path, args: &[String]) -> Result<()> {
    let mut zig = PathBuf::from("zig");
    let mut archive = None;
    // Portable baseline CPU by default (matches upstream Neovim BuildGhostty.cmake)
    // so cached or distributed builds do not crash with SIGILL on other CPUs.
    let mut cpu = "baseline".to_owned();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--zig" => zig = args.next().ok_or("--zig needs a path")?.into(),
            "--source-archive" => {
                archive = Some(PathBuf::from(
                    args.next().ok_or("--source-archive needs a path")?,
                ))
            }
            "--stock" => {}
            "--cpu" => {
                cpu = args
                    .next()
                    .ok_or("--cpu needs a target (baseline, native, or a Zig CPU model)")?
                    .to_owned()
            }
            _ => return Err(format!("unknown ghostty-deps option {arg}").into()),
        }
    }
    if zig.components().count() > 1 {
        zig = zig.canonicalize()?;
    }

    let zig_version = check_zig_version(&zig)?;
    let deps_txt = fs::read_to_string(root.join("deps.txt"))?;
    let url = read_deps_entry(&deps_txt, "GHOSTTY_URL")?;
    let sha256 = read_deps_entry(&deps_txt, "GHOSTTY_SHA256")?;

    if prefix.exists() && fs::read_dir(prefix)?.next().is_some() {
        return Err(format!(
            "Ghostty prefix must be empty: {}; choose a new directory",
            prefix.display()
        )
        .into());
    }
    fs::create_dir_all(prefix)?;
    let prefix = prefix.canonicalize()?;

    let cache = target.join("ghostty-downloads");
    fs::create_dir_all(&cache)?;
    let cache = cache.canonicalize()?;

    let source_archive = if let Some(path) = archive {
        if hash(&path)? != sha256 {
            return Err("source archive checksum differs from GHOSTTY_SHA256 in deps.txt".into());
        }
        path.canonicalize()?
    } else {
        let filename = url
            .rsplit('/')
            .next()
            .filter(|name| !name.is_empty())
            .unwrap_or("libghostty-vt.tar.gz");
        let path = cache.join(filename);
        download(&url, &sha256, &path)?;
        path
    };

    let work = target.join(format!("ghostty-work-{}", std::process::id()));
    fs::create_dir(&work)?;
    let work = work.canonicalize()?;
    let source = work.join("source");
    extract(&source_archive, &source)?;

    let lib_version = fs::read_to_string(source.join("LIB_VERSION"))
        .map(|v| v.trim().to_owned())
        .unwrap_or_else(|_| "unknown".to_owned());

    let mut options = vec![
        "-Demit-lib-vt=true".to_owned(),
        "-Demit-exe=false".to_owned(),
        "-Doptimize=fast".to_owned(),
        format!("-Dcpu={cpu}"),
        "-Dsimd=true".to_owned(),
        "-Dstrip=true".to_owned(),
    ];
    if cfg!(target_os = "macos") {
        options.push("-Demit-xcframework=false".to_owned());
    }
    // Avoid OOM on memory-constrained systems where Zig parallelizes shared + static builds.
    let low_memory = host_memory_mib().is_some_and(|mib| mib < 4096);
    if low_memory {
        options.push("-j1".to_owned());
    }

    eprintln!("[ghostty-deps] Building libghostty-vt {lib_version} with Zig {zig_version}");
    eprintln!("[ghostty-deps] Build options: {}", options.join(" "));

    let mut build = Command::new(&zig);
    build
        .current_dir(&source)
        .env("ZIG_GLOBAL_CACHE_DIR", work.join("build-cache"))
        .arg("build");
    let vendored_deps = source.join("zig-pkg");
    if vendored_deps.is_dir() {
        build.arg("--system").arg(&vendored_deps);
    }
    build.args(&options).arg("--prefix").arg(&prefix);
    checked_status(&mut build)?;

    let licenses = prefix.join("share/licenses/libghostty-vt");
    fs::create_dir_all(&licenses)?;
    if source.join("LICENSE").is_file() {
        fs::copy(source.join("LICENSE"), licenses.join("LICENSE"))?;
    }
    if vendored_deps.is_dir() {
        for dep in fs::read_dir(&vendored_deps)? {
            let dep = dep?;
            if !dep.file_type()?.is_dir() {
                continue;
            }
            for entry in fs::read_dir(dep.path())? {
                let entry = entry?;
                let name = entry.file_name().to_string_lossy().into_owned();
                if entry.file_type()?.is_file()
                    && (name.starts_with("LICENSE")
                        || name.starts_with("COPYING")
                        || name.starts_with("NOTICE"))
                {
                    let destination = licenses.join(dep.file_name());
                    fs::create_dir_all(&destination)?;
                    fs::copy(entry.path(), destination.join(name))?;
                }
            }
        }
    }

    let manifest = json!({
        "schema": 2,
        "version": lib_version,
        "url": url,
        "sha256": sha256,
        "zig_version": zig_version,
        "host": format!("{}-{}", std::env::consts::ARCH, std::env::consts::OS),
        "options": options,
        "files": crate::install::native_inventory(&prefix)?,
    });
    write_json(&prefix.join("ghostty-build.json"), &manifest)?;
    fs::remove_dir_all(work)?;
    println!(
        "[ghostty-deps] GHOSTTY_VT_LIB_DIR={}",
        prefix.join("lib").display()
    );
    Ok(())
}
