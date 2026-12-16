//! Checked installation with a journal and one complete rollback snapshot.
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const STATE: &str = ".nero-install";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Manifest {
    schema: u32,
    pub build: Value,
    files: BTreeMap<String, String>,
}

#[derive(Serialize, Deserialize)]
struct Snapshot {
    schema: u32,
    manifest: Option<Manifest>,
    // None means that the new install created the path: rollback removes it.
    files: BTreeMap<String, Option<String>>,
}

fn error(message: impl Into<String>) -> Box<dyn std::error::Error> {
    io::Error::other(message.into()).into()
}

pub fn hash(path: &Path) -> Result<String> {
    Ok(crate::deps_build::sha256_file(path)?)
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T> {
    Ok(serde_json::from_reader(File::open(path)?)?)
}

pub fn write_json(path: &Path, value: &impl Serialize) -> Result<()> {
    let mut file = File::create(path)?;
    serde_json::to_writer_pretty(&mut file, value)?;
    file.write_all(b"\n")?;
    file.sync_all()?;
    Ok(())
}

/// Never follow an installed symlink or permit manifest paths to escape prefix.
fn checked_path(root: &Path, relative: &str) -> Result<PathBuf> {
    let mut path = root.to_path_buf();
    if relative.is_empty() {
        return Err(error("empty manifest path"));
    }
    for part in Path::new(relative).components() {
        let Component::Normal(part) = part else {
            return Err(error("invalid manifest path"));
        };
        path.push(part);
        match fs::symlink_metadata(&path) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(error(format!("refusing symlink {}", path.display())));
            }
            Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(err.into()),
            _ => {}
        }
    }
    Ok(path)
}

fn lock(prefix: &Path) -> Result<(PathBuf, File)> {
    fs::create_dir_all(prefix)?;
    let prefix = prefix.canonicalize()?;
    let state = checked_path(&prefix, STATE)?;
    fs::create_dir_all(&state)?;
    let lock_path = checked_path(&state, "lock")?;
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(lock_path)?;
    fs2::FileExt::try_lock_exclusive(&file)
        .map_err(|err| error(format!("another installer holds the prefix lock: {err}")))?;
    Ok((prefix, file))
}

fn current(prefix: &Path) -> Result<Option<Manifest>> {
    let path = checked_path(prefix, ".nero-install/current.json")?;
    if !path.exists() {
        return Ok(None);
    }
    let manifest: Manifest = read_json(&path)?;
    if manifest.schema != 1 {
        return Err(error("unsupported installation manifest schema"));
    }
    Ok(Some(manifest))
}

pub fn inventory(root: &Path) -> Result<BTreeMap<String, String>> {
    inventory_impl(root, false)
}

pub fn native_inventory(root: &Path) -> Result<BTreeMap<String, String>> {
    inventory_impl(root, true)
}

fn inventory_impl(root: &Path, native_aliases: bool) -> Result<BTreeMap<String, String>> {
    fn visit(
        root: &Path,
        directory: &Path,
        files: &mut BTreeMap<String, String>,
        native_aliases: bool,
    ) -> Result<()> {
        for entry in fs::read_dir(directory)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            if kind.is_dir() {
                visit(root, &entry.path(), files, native_aliases)?;
            } else if kind.is_file()
                || (native_aliases
                    && kind.is_symlink()
                    && entry.path().is_file()
                    && entry
                        .path()
                        .canonicalize()?
                        .starts_with(root.canonicalize()?))
            {
                let path = entry.path();
                let name = path
                    .strip_prefix(root)?
                    .to_str()
                    .ok_or_else(|| error("non-UTF-8 installation path"))?
                    .replace('\\', "/");
                files.insert(name, hash(&path)?);
            } else {
                return Err(error(format!(
                    "unsupported install entry {}",
                    entry.path().display()
                )));
            }
        }
        Ok(())
    }
    let mut files = BTreeMap::new();
    visit(root, root, &mut files, native_aliases)?;
    Ok(files)
}

fn verify(root: &Path, files: &BTreeMap<String, String>) -> Result<()> {
    for (name, expected) in files {
        let path = checked_path(root, name)?;
        if !path.is_file() || hash(&path)? != *expected {
            return Err(error(format!(
                "missing or changed installed file: {}",
                path.display()
            )));
        }
    }
    Ok(())
}

fn replace(source: &Path, destination: &Path) -> Result<()> {
    fs::create_dir_all(destination.parent().unwrap())?;
    // The source stays in the journal until the complete transaction succeeds.
    let temp = destination.with_file_name(format!(".nero-{}-new", std::process::id()));
    let guard = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)?;
    drop(guard);
    let result = (|| {
        fs::copy(source, &temp)?;
        #[cfg(windows)]
        if destination.exists() {
            fs::remove_file(destination)?;
        }
        fs::rename(&temp, destination)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

fn snapshot(
    prefix: &Path,
    pending: &Path,
    names: BTreeSet<String>,
    manifest: Option<Manifest>,
) -> Result<()> {
    fs::create_dir(pending)?;
    let mut files = BTreeMap::new();
    for name in names {
        let path = checked_path(prefix, &name)?;
        if path.exists() {
            if !path.is_file() {
                return Err(error(format!(
                    "install destination is not a file: {}",
                    path.display()
                )));
            }
            let backup = pending.join("files").join(&name);
            fs::create_dir_all(backup.parent().unwrap())?;
            fs::copy(&path, &backup)?;
            files.insert(name, Some(hash(&backup)?));
        } else {
            files.insert(name, None);
        }
    }
    write_json(
        &pending.join("journal.tmp"),
        &Snapshot {
            schema: 1,
            manifest,
            files,
        },
    )?;
    fs::rename(pending.join("journal.tmp"), pending.join("journal.json"))?;
    Ok(())
}

fn restore(prefix: &Path, pending: &Path) -> Result<()> {
    let saved: Snapshot = read_json(&checked_path(pending, "journal.json")?)?;
    if saved.schema != 1 {
        return Err(error("unsupported rollback schema"));
    }
    let files = saved
        .files
        .iter()
        .filter_map(|(k, v)| v.clone().map(|v| (k.clone(), v)))
        .collect();
    verify(&pending.join("files"), &files)?;
    // Validate every destination before touching any file.
    for name in saved.files.keys() {
        checked_path(prefix, name)?;
    }
    for (name, content) in &saved.files {
        let destination = checked_path(prefix, name)?;
        if content.is_some() {
            replace(&pending.join("files").join(name), &destination)?;
        } else if destination.exists() {
            fs::remove_file(destination)?;
        }
    }
    let manifest_path = checked_path(prefix, ".nero-install/current.json")?;
    if let Some(manifest) = saved.manifest {
        write_json(&pending.join("restored.json"), &manifest)?;
        replace(&pending.join("restored.json"), &manifest_path)?;
    } else if manifest_path.exists() {
        fs::remove_file(manifest_path)?;
    }
    Ok(())
}

/// A timeout owned by xtask also works if the editor's event loop hangs.
pub fn output_with_deadline(cmd: &mut Command, seconds: u64, log: &Path) -> Result<Vec<u8>> {
    let output = File::create(log)?;
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(output)
        .stderr(Stdio::inherit())
        .spawn()?;
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if start.elapsed() > Duration::from_secs(seconds) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(error(format!(
                "command timed out after {seconds}s: {cmd:?}"
            )));
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    if !status.success() {
        return Err(error(format!(
            "command failed ({status}): {cmd:?}; output: {}",
            log.display()
        )));
    }
    Ok(fs::read(log)?)
}

fn probe(root: &Path, executable: &Path, runtime: Option<&Path>, log: &Path) -> Result<Value> {
    let mut cmd = Command::new(executable);
    cmd.current_dir(executable.parent().unwrap())
        .env_remove("VIM")
        .env_remove("VIMRUNTIME")
        .env_remove("LUA_INIT")
        .args(["--clean", "--headless", "-i", "NONE", "-l"])
        .arg(root.join("scripts/install_check.lua"));
    if let Some(runtime) = runtime {
        cmd.env("VIMRUNTIME", runtime).arg("--info-only");
    }
    let bytes = output_with_deadline(&mut cmd, 30, log)?;
    Ok(serde_json::from_slice(&bytes)?)
}

fn bundle_library(stage: &Path, info: &Value) -> Result<()> {
    let is_static = info.pointer("/ghostty/link_kind").and_then(Value::as_str) == Some("static");
    if is_static {
        if let Some(link_dir) = info
            .pointer("/ghostty/link_directory")
            .and_then(Value::as_str)
            && let Some(root) = Path::new(link_dir).parent()
        {
            let provenance = root.join("ghostty-build.json");
            if provenance.is_file() {
                fs::copy(provenance, stage.join("share/nero/ghostty-build.json"))?;
            }
            let licenses = root.join("share/licenses/libghostty-vt");
            if licenses.is_dir() {
                crate::deps_build::copy_dir_all(
                    &licenses,
                    &stage.join("share/licenses/libghostty-vt"),
                )?;
            }
        }
        return Ok(());
    }
    let Some(path) = info.pointer("/ghostty/loaded_path").and_then(Value::as_str) else {
        if info["terminal_backend"] == "ghostty-vt" {
            return Err(error("cannot locate loaded Ghostty library"));
        }
        return Ok(());
    };
    let source = Path::new(path).canonicalize()?;
    let destination = stage.join(if cfg!(windows) { "bin" } else { "lib/nero" });
    fs::create_dir_all(&destination)?;
    // Copy the real library and only aliases resolving to that same file.
    // Plain copies avoid symlinks and keep this snapshot self-contained.
    for entry in fs::read_dir(source.parent().unwrap())? {
        let entry = entry?;
        let name = entry.file_name();
        if name.to_string_lossy().contains("ghostty-vt")
            && entry.path().canonicalize().is_ok_and(|p| p == source)
        {
            fs::copy(entry.path(), destination.join(name))?;
        }
    }
    #[cfg(target_os = "macos")]
    {
        let id = Command::new("otool").arg("-D").arg(&source).output()?;
        if !id.status.success() {
            return Err(error("otool -D failed"));
        }
        let id = String::from_utf8(id.stdout)?;
        let id = id
            .lines()
            .nth(1)
            .ok_or_else(|| error("missing dylib install name"))?
            .trim();
        let status = Command::new("install_name_tool")
            .arg("-change")
            .arg(id)
            .arg(format!(
                "@rpath/{}",
                source.file_name().unwrap().to_string_lossy()
            ))
            .arg(stage.join("bin").join(crate::EXECUTABLE_NAME))
            .status()?;
        if !status.success() {
            return Err(error("install_name_tool failed"));
        }
        let status = Command::new("codesign")
            .args(["--force", "--sign", "-"])
            .arg(stage.join("bin").join(crate::EXECUTABLE_NAME))
            .status()?;
        if !status.success() {
            return Err(error("ad-hoc signing of relocated binary failed"));
        }
    }
    let provenance = source
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("ghostty-build.json");
    if provenance.is_file() {
        let record: Value = read_json(&provenance)?;
        let relative = source
            .strip_prefix(provenance.parent().unwrap())?
            .to_string_lossy()
            .replace('\\', "/");
        if record["files"][&relative].as_str() != Some(hash(&source)?.as_str()) {
            return Err(error(
                "loaded Ghostty library differs from ghostty-build.json",
            ));
        }
        fs::copy(provenance, stage.join("share/nero/ghostty-build.json"))?;
    }
    let licenses = source
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("share/licenses/libghostty-vt");
    if licenses.is_dir() {
        crate::deps_build::copy_dir_all(&licenses, &stage.join("share/licenses/libghostty-vt"))?;
    }
    Ok(())
}

fn verify_probe(prefix: &Path, info: &Value, manifest: &Manifest) -> Result<()> {
    let runtime = prefix.join("share/nvim/runtime").canonicalize()?;
    if info["runtime"]
        .as_str()
        .and_then(|p| Path::new(p).canonicalize().ok())
        .as_ref()
        != Some(&runtime)
    {
        return Err(error("installed binary selected a different runtime"));
    }
    if info["terminal_backend"] != manifest.build["terminal_backend"] {
        return Err(error("installed terminal backend does not match manifest"));
    }
    if let Some(ghostty) = info.get("ghostty") {
        if let (Some(actual_kind), Some(expected_kind)) = (
            ghostty.get("link_kind").and_then(Value::as_str),
            manifest
                .build
                .pointer("/ghostty/link_kind")
                .and_then(Value::as_str),
        ) && actual_kind != expected_kind
        {
            return Err(error("installed Ghostty link mode does not match manifest"));
        }
        let path = Path::new(
            ghostty["loaded_path"]
                .as_str()
                .ok_or_else(|| error("missing library path"))?,
        )
        .canonicalize()?;
        let relative = path
            .strip_prefix(prefix)
            .map_err(|_| error("Ghostty loaded outside installation; check loader environment"))?
            .to_string_lossy()
            .replace('\\', "/");
        if manifest.files.get(&relative) != Some(&hash(&path)?) {
            return Err(error("loaded Ghostty library does not match manifest"));
        }
    }
    Ok(())
}

fn commit_stage(
    prefix: &Path,
    stage: &Path,
    manifest: &Manifest,
    check: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let state = prefix.join(STATE);
    let pending = state.join("pending");
    if pending.exists() {
        return Err(error(
            "unfinished transaction: run cargo xtask rollback --prefix <dir> to recover",
        ));
    }
    let old = current(prefix)?;
    let mut names: BTreeSet<String> = manifest.files.keys().cloned().collect();
    if let Some(old) = &old {
        names.extend(old.files.keys().cloned());
    }
    snapshot(prefix, &pending, names, old)?;
    let result = (|| {
        let saved: Snapshot = read_json(&pending.join("journal.json"))?;
        for name in saved.files.keys() {
            let path = checked_path(prefix, name)?;
            if manifest.files.contains_key(name) {
                replace(&stage.join(name), &path)?;
            } else if path.exists() {
                fs::remove_file(path)?;
            }
        }
        check()?;
        write_json(&pending.join("new.json"), manifest)?;
        replace(&pending.join("new.json"), &state.join("current.json"))?;
        Ok(())
    })();
    if let Err(err) = result {
        restore(prefix, &pending)?;
        fs::remove_dir_all(&pending)?;
        return Err(err);
    }
    let previous = checked_path(&state, "previous")?;
    if previous.exists() {
        fs::remove_dir_all(&previous)?;
    }
    fs::rename(pending, previous)?;
    Ok(())
}

pub fn record_build(root: &Path, executable: &Path, destination: &Path) -> Result<()> {
    fs::create_dir_all(destination)?;
    let mut build = probe(
        root,
        &executable.canonicalize()?,
        Some(&root.join("runtime")),
        &destination.join("probe.log"),
    )?;
    for key in ["runtime", "runtimepath", "executable", "installation"] {
        build.as_object_mut().unwrap().remove(key);
    }
    let inputs = ["Cargo.lock", "deps.txt"]
        .into_iter()
        .map(|name| Ok((name.to_owned(), hash(&root.join(name))?)))
        .collect::<Result<BTreeMap<_, _>>>()?;
    build["inputs_sha256"] = json!(inputs);
    // This also works in release source archives and CI checkouts without .git.
    let mut sources = BTreeMap::new();
    for directory in ["src", "runtime", "scripts", ".cargo"] {
        if root.join(directory).is_dir() {
            for (name, digest) in native_inventory(&root.join(directory))? {
                sources.insert(format!("{directory}/{name}"), digest);
            }
        }
    }
    for name in [
        "Cargo.toml",
        "Cargo.lock",
        "build.rs",
        "deps.txt",
        "MAINTAIN.md",
    ] {
        sources.insert(name.to_owned(), hash(&root.join(name))?);
    }
    let serialized = serde_json::to_vec(&sources)?;
    build["source_files_sha256"] = json!(crate::deps_build::sha256_reader(serialized.as_slice())?);
    write_json(&destination.join("source-files.json"), &sources)?;
    build["binary_sha256"] = json!(hash(executable)?);
    write_json(&destination.join("build.json"), &build)
}

pub fn run(root: &Path, profile: &Path, build_dir: &Path, prefix: &Path) -> Result<()> {
    let (prefix, _lock) = lock(prefix)?;
    let state = prefix.join(STATE);
    if state.join("pending").exists() {
        return Err(error(
            "unfinished transaction: run cargo xtask rollback --prefix <dir>",
        ));
    }
    let stage = checked_path(&state, "stage")?;
    if stage.exists() {
        fs::remove_dir_all(&stage)?;
    }
    crate::install_prefix(root, profile, build_dir, &stage);
    fs::create_dir_all(stage.join("share/nero"))?;
    let executable = format!("{}{}", crate::EXECUTABLE_NAME, crate::exe_suffix());
    let build: Value = read_json(&stage.join("share/nero/build.json"))?;
    bundle_library(&stage, &build)?;
    write_json(&stage.join("share/nero/build.json"), &build)?;
    let manifest = Manifest {
        schema: 1,
        build,
        files: inventory(&stage)?,
    };
    let staged = probe(
        root,
        &stage.join("bin").join(&executable),
        None,
        &state.join("stage-check.log"),
    )?;
    verify_probe(&stage, &staged, &manifest)?;
    commit_stage(&prefix, &stage, &manifest, || {
        verify(&prefix, &manifest.files)?;
        let installed = probe(
            root,
            &prefix.join("bin").join(&executable),
            None,
            &state.join("install-check.log"),
        )?;
        verify_probe(&prefix, &installed, &manifest)
    })?;
    fs::remove_dir_all(stage)?;
    eprintln!(
        "[install] Checked installation: {} (rollback snapshot saved)",
        prefix.display()
    );
    Ok(())
}

pub fn check(root: &Path, prefix: &Path) -> Result<()> {
    let (prefix, _lock) = lock(prefix)?;
    if prefix.join(STATE).join("pending").exists() {
        return Err(error("unfinished transaction; run rollback first"));
    }
    let manifest = current(&prefix)?.ok_or_else(|| error("no managed installation manifest"))?;
    verify(&prefix, &manifest.files)?;
    let executable =
        prefix
            .join("bin")
            .join(format!("{}{}", crate::EXECUTABLE_NAME, crate::exe_suffix()));
    let info = probe(
        root,
        &executable,
        None,
        &prefix.join(STATE).join("install-check.log"),
    )?;
    verify_probe(&prefix, &info, &manifest)?;
    println!(
        "[install-check] {} files verified; runtime, terminal and help checks passed",
        manifest.files.len()
    );
    Ok(())
}

pub fn rollback(prefix: &Path, force: bool) -> Result<()> {
    let (prefix, _lock) = lock(prefix)?;
    let state = prefix.join(STATE);
    let pending = checked_path(&state, "pending")?;
    if !pending.exists() {
        if !force && let Some(manifest) = current(&prefix)? {
            verify(&prefix, &manifest.files).map_err(|err| {
                error(format!(
                    "{err}; use --force to discard changed installation files"
                ))
            })?;
        }
        let previous = checked_path(&state, "previous")?;
        if !previous.exists() {
            return Err(error("no previous installation"));
        }
        fs::rename(previous, &pending)?;
    }
    if pending.join("journal.json").exists() {
        restore(&prefix, &pending)?;
    }
    // No journal means snapshot preparation failed before any installed writes.
    fs::remove_dir_all(pending)?;
    println!(
        "[rollback] Restored previous files and manifest in {}",
        prefix.display()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "nero install test {} {}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(path.join(STATE)).unwrap();
            Self(path)
        }
        fn stage(&self, entries: &[(&str, &str)]) -> (PathBuf, Manifest) {
            let stage = self.0.join("stage");
            if stage.exists() {
                fs::remove_dir_all(&stage).unwrap();
            }
            for (path, text) in entries {
                fs::create_dir_all(stage.join(path).parent().unwrap()).unwrap();
                fs::write(stage.join(path), text).unwrap();
            }
            let manifest = Manifest {
                schema: 1,
                build: json!({"terminal_backend": "test"}),
                files: inventory(&stage).unwrap(),
            };
            (stage, manifest)
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn upgrade_removes_stale_files_and_rollback_restores_complete_version() {
        let f = Fixture::new();
        fs::write(f.0.join("unrelated"), "keep").unwrap();
        let (stage, first) = f.stage(&[
            ("bin/nero", "old"),
            ("lib/nero/native", "old library"),
            ("runtime/retired", "old runtime"),
        ]);
        commit_stage(&f.0, &stage, &first, || Ok(())).unwrap();
        let (stage, second) = f.stage(&[("bin/nero", "new"), ("runtime/added", "new runtime")]);
        commit_stage(&f.0, &stage, &second, || Ok(())).unwrap();
        assert!(!f.0.join("runtime/retired").exists());
        rollback(&f.0, false).unwrap();
        verify(&f.0, &first.files).unwrap();
        assert!(!f.0.join("runtime/added").exists());
        assert_eq!(fs::read_to_string(f.0.join("unrelated")).unwrap(), "keep");
    }

    #[test]
    fn failing_self_check_restores_legacy_install_without_touching_other_files() {
        let f = Fixture::new();
        fs::create_dir(f.0.join("bin")).unwrap();
        fs::write(f.0.join("bin/nero"), "legacy").unwrap();
        let (stage, manifest) = f.stage(&[("bin/nero", "new"), ("runtime/new", "new")]);
        assert!(
            commit_stage(&f.0, &stage, &manifest, || Err(error(
                "injected self-test failure"
            )))
            .is_err()
        );
        assert_eq!(fs::read_to_string(f.0.join("bin/nero")).unwrap(), "legacy");
        assert!(!f.0.join("runtime/new").exists());
        assert!(current(&f.0).unwrap().is_none());
    }

    #[test]
    fn interrupted_install_recovers_and_corrupt_backup_is_rejected_before_writes() {
        let f = Fixture::new();
        fs::write(f.0.join("existing"), "old").unwrap();
        let pending = f.0.join(STATE).join("pending");
        snapshot(
            &f.0,
            &pending,
            BTreeSet::from(["existing".into(), "created".into()]),
            None,
        )
        .unwrap();
        fs::write(f.0.join("existing"), "partially updated").unwrap();
        fs::write(f.0.join("created"), "new").unwrap();
        fs::write(pending.join("files/existing"), "corrupt").unwrap();
        assert!(rollback(&f.0, false).is_err());
        assert!(f.0.join("created").exists());
        fs::write(pending.join("files/existing"), "old").unwrap();
        rollback(&f.0, false).unwrap();
        assert_eq!(fs::read_to_string(f.0.join("existing")).unwrap(), "old");
        assert!(!f.0.join("created").exists());
    }

    #[test]
    fn rejects_escape_paths_and_concurrent_installers() {
        let f = Fixture::new();
        for name in ["../outside", "/absolute", "", "a/../../outside"] {
            assert!(checked_path(&f.0, name).is_err());
        }
        let (_, _guard) = lock(&f.0).unwrap();
        assert!(lock(&f.0).is_err());
    }

    #[test]
    fn rollback_requires_force_to_discard_modified_managed_files() {
        let f = Fixture::new();
        let (stage, manifest) = f.stage(&[("bin/nero", "installed")]);
        commit_stage(&f.0, &stage, &manifest, || Ok(())).unwrap();
        fs::write(f.0.join("bin/nero"), "local change").unwrap();
        assert!(rollback(&f.0, false).is_err());
        assert_eq!(
            fs::read_to_string(f.0.join("bin/nero")).unwrap(),
            "local change"
        );
        rollback(&f.0, true).unwrap();
        assert!(!f.0.join("bin/nero").exists());
    }

    #[test]
    fn loaded_library_must_be_the_bundled_file() {
        let f = Fixture::new();
        fs::create_dir_all(f.0.join("share/nvim/runtime")).unwrap();
        fs::create_dir_all(f.0.join("lib/nero")).unwrap();
        let native = f.0.join("lib/nero/ghostty");
        fs::write(&native, "native library").unwrap();
        let manifest = Manifest {
            schema: 1,
            build: json!({"terminal_backend": "ghostty-vt"}),
            files: BTreeMap::from([("lib/nero/ghostty".into(), hash(&native).unwrap())]),
        };
        let mut info = json!({
            "runtime": f.0.join("share/nvim/runtime"), "terminal_backend": "ghostty-vt",
            "ghostty": {"loaded_path": native}
        });
        verify_probe(&f.0, &info, &manifest).unwrap();
        fs::write(&native, "different library").unwrap();
        assert!(verify_probe(&f.0, &info, &manifest).is_err());
        info["ghostty"]["loaded_path"] = json!(std::env::current_exe().unwrap());
        assert!(verify_probe(&f.0, &info, &manifest).is_err());
    }

    #[test]
    fn static_ghostty_verifies_executable_without_bundling_shared_library() {
        let f = Fixture::new();
        fs::create_dir_all(f.0.join("share/nvim/runtime")).unwrap();
        fs::create_dir_all(f.0.join("bin")).unwrap();
        let exe = f.0.join("bin/nero");
        fs::write(&exe, "static binary").unwrap();
        let manifest = Manifest {
            schema: 1,
            build: json!({
                "terminal_backend": "ghostty-vt",
                "ghostty": {"link_kind": "static"}
            }),
            files: BTreeMap::from([("bin/nero".into(), hash(&exe).unwrap())]),
        };
        let info = json!({
            "runtime": f.0.join("share/nvim/runtime"),
            "terminal_backend": "ghostty-vt",
            "ghostty": {"link_kind": "static", "loaded_path": exe}
        });
        verify_probe(&f.0, &info, &manifest).unwrap();

        let stage = f.0.join("stage-static");
        fs::create_dir_all(stage.join("share/nero")).unwrap();
        bundle_library(&stage, &info).unwrap();
        assert!(!stage.join("lib/nero").exists());
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlink_destinations() {
        let f = Fixture::new();
        std::os::unix::fs::symlink(std::env::temp_dir(), f.0.join("bin")).unwrap();
        assert!(checked_path(&f.0, "bin/nero").is_err());
    }
}
