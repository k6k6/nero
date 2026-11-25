//! Reproducible external Ghostty build. No foreign sources are vendored in Nero.
use crate::install::{Result, hash, write_json};
use serde_json::{Value, json};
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

pub fn run(root: &Path, target: &Path, prefix: &Path, stock: bool, args: &[String]) -> Result<()> {
    let mut zig = PathBuf::from("zig");
    let mut archive = None;
    let mut cpu = "native".to_owned();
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
                    .ok_or("--cpu needs a target (native, baseline, or a Zig CPU model)")?
                    .to_owned()
            }
            _ => return Err(format!("unknown ghostty-deps option {arg}").into()),
        }
    }
    if zig.components().count() > 1 {
        zig = zig.canonicalize()?;
    }
    let lock_path = root.join("src/nvim/vterm/patches/ghostty.lock.json");
    let lock: Value = serde_json::from_slice(&fs::read(&lock_path)?)?;
    let version = Command::new(&zig).arg("version").output()?;
    if !version.status.success()
        || String::from_utf8_lossy(&version.stdout).trim()
            != lock["zig"]["version"].as_str().unwrap()
    {
        return Err(format!("requires Zig {}; use --zig <path>", lock["zig"]["version"]).into());
    }
    // Zig 0.17 prints ZON. Retain the native target (model and feature list),
    // not the unrelated catalog of every architecture supported by the compiler.
    let targets = Command::new(&zig).arg("targets").output()?;
    if !targets.status.success() {
        return Err("could not query the Zig host CPU".into());
    }
    let targets = String::from_utf8(targets.stdout)?;
    let host_target = targets
        .split_once("\n    .native = ")
        .and_then(|(_, native)| native.trim_end().strip_suffix('}'))
        .and_then(|native| native.trim_end().strip_suffix(','))
        .ok_or("unrecognized Zig 0.17 native target format")?;
    let patch = root.join("src/nvim/vterm/patches/libghostty-vt-nero-compat.patch");
    if hash(&patch)? != lock["patch_sha256"].as_str().unwrap() {
        return Err("compatibility patch differs from ghostty.lock.json".into());
    }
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
        if hash(&path)? != lock["source"]["sha256"].as_str().unwrap() {
            return Err(
                "source archive differs from immutable commit archive in ghostty.lock.json".into(),
            );
        }
        path.canonicalize()?
    } else {
        let path = cache.join("ghostty-source.tar.gz");
        download(
            lock["source"]["url"].as_str().unwrap(),
            lock["source"]["sha256"].as_str().unwrap(),
            &path,
        )?;
        path
    };
    // Always unpack clean sources and dependencies. Cached archives are hashed
    // on every use; a changed extracted tree cannot silently enter this build.
    let work = target.join(format!("ghostty-work-{}", std::process::id()));
    fs::create_dir(&work)?;
    let work = work.canonicalize()?;
    let source = work.join("source");
    extract(&source_archive, &source)?;
    fs::write(
        source.join("LIB_VERSION"),
        lock["version"].as_str().unwrap(),
    )?;
    if !stock {
        checked_status(
            Command::new("patch")
                .current_dir(&source)
                .args(["--dry-run", "--batch", "--fuzz=0", "-p1", "-i"])
                .arg(&patch),
        )?;
        checked_status(
            Command::new("patch")
                .current_dir(&source)
                .args(["--batch", "--fuzz=0", "-p1", "-i"])
                .arg(&patch),
        )?;
    }
    let deps = work.join("dependencies");
    for dep in lock["dependencies"].as_array().unwrap() {
        let name = dep["directory"].as_str().unwrap();
        let path = cache.join(format!("{name}.tar.gz"));
        download(
            dep["url"].as_str().unwrap(),
            dep["sha256"].as_str().unwrap(),
            &path,
        )?;
        extract(&path, &deps.join(name))?;
    }
    // ReleaseFast is the highest speed-oriented mode exposed by this pinned
    // Ghostty build. Keep SIMD explicit and tune for the build host by default;
    // portable packages can select --cpu baseline. Stripping removes debug
    // sections; it does not introduce a stronger code optimization level.
    // Upstream has no -Dlto option: passing one would fail configuration.
    let options = vec![
        "-Demit-lib-vt=true".to_owned(),
        "-Demit-exe=false".to_owned(),
        "-Doptimize=fast".to_owned(),
        format!("-Dcpu={cpu}"),
        "-Dsimd=true".to_owned(),
        "-Dstrip=true".to_owned(),
    ];
    eprintln!("[ghostty-deps] Build options: {}", options.join(" "));
    let mut build = Command::new(&zig);
    build
        .current_dir(&source)
        .env("ZIG_GLOBAL_CACHE_DIR", work.join("build-cache"))
        .args(["build", "--system"])
        .arg(&deps)
        .args(&options)
        .arg("--prefix")
        .arg(&prefix);
    checked_status(&mut build)?;
    let licenses = prefix.join("share/licenses/libghostty-vt");
    fs::create_dir_all(&licenses)?;
    fs::copy(source.join("LICENSE"), licenses.join("LICENSE"))?;
    for dep in fs::read_dir(&deps)? {
        let dep = dep?;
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
    let manifest = json!({
        "schema": 1, "source": lock, "stock": stock,
        "zig_version": String::from_utf8_lossy(&version.stdout).trim(),
        "host": format!("{}-{}", std::env::consts::ARCH, std::env::consts::OS),
        "options": options,
        "host_target_zon": host_target,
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
