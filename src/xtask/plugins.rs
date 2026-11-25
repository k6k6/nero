use crate::install::Result;
use serde::Deserialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Deserialize)]
struct Plugin {
    name: String,
    url: String,
    commit: String,
}

fn git_output(path: &Path, args: &[&str]) -> Result<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(path)
        .args(args)
        .output()?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned().into());
    }
    Ok(String::from_utf8(output.stdout)?.trim().into())
}

pub fn prepare(root: &Path, target: &Path) -> Result<PathBuf> {
    let plugins: Vec<Plugin> =
        serde_json::from_slice(&fs::read(root.join("test/compat/plugins.lock.json"))?)?;
    let cache = target.join("compat-plugins");
    fs::create_dir_all(&cache)?;
    for plugin in plugins {
        if plugin.commit.len() != 40
            || !plugin.commit.bytes().all(|b| b.is_ascii_hexdigit())
            || !plugin
                .name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b))
        {
            return Err("invalid plugin lock entry".into());
        }
        let path = cache.join(&plugin.name);
        fs::create_dir_all(&path)?;
        if !path.join(".git").exists() {
            crate::ghostty::checked_status(
                Command::new("git").arg("init").arg("--quiet").arg(&path),
            )?;
        }
        if !git_output(&path, &["status", "--porcelain"])?.is_empty() {
            return Err(format!("plugin cache has local changes: {}", path.display()).into());
        }
        if git_output(&path, &["rev-parse", "HEAD"]).ok().as_deref() != Some(&plugin.commit) {
            crate::ghostty::checked_status(Command::new("git").arg("-C").arg(&path).args([
                "fetch",
                "--depth=1",
                &plugin.url,
                &plugin.commit,
            ]))?;
            crate::ghostty::checked_status(Command::new("git").arg("-C").arg(&path).args([
                "checkout",
                "--quiet",
                "--detach",
                &plugin.commit,
            ]))?;
        }
        if git_output(&path, &["rev-parse", "HEAD"])? != plugin.commit {
            return Err("plugin revision verification failed".into());
        }
        println!("[plugins] {} {}", plugin.name, plugin.commit);
    }
    Ok(cache.canonicalize()?)
}

pub fn test(root: &Path, build_dir: &Path, binary: &Path, cache: &Path) -> Result<()> {
    let log = build_dir.join("plugin-test.log");
    let mut command = Command::new(std::env::current_exe()?);
    command
        .current_dir(root)
        .env("NERO_PLUGIN_DIR", cache)
        .env_remove("TEST_FILE")
        .env_remove("TEST_FILTER")
        .env_remove("TEST_FILTER_OUT")
        .env_remove("TEST_SHARD")
        .args(["functionaltest", "--nvim-bin"])
        .arg(binary)
        .arg("--build-dir")
        .arg(build_dir)
        .arg("test/compat/plugins_spec.lua");
    let result = crate::install::output_with_deadline(&mut command, 240, &log);
    if let Ok(text) = fs::read_to_string(&log) {
        print!("{text}");
    }
    result.map(|_| ())
}
