use std::collections::HashMap;
use std::env;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::Command;

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

fn sha256_process_block(state: &mut [u32; 8], block: &[u8; 64]) {
    let mut w = [0u32; 64];
    for i in 0..16 {
        w[i] = u32::from_be_bytes([
            block[i * 4],
            block[i * 4 + 1],
            block[i * 4 + 2],
            block[i * 4 + 3],
        ]);
    }
    for i in 16..64 {
        let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
        let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
        w[i] = w[i - 16]
            .wrapping_add(s0)
            .wrapping_add(w[i - 7])
            .wrapping_add(s1);
    }
    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
    for i in 0..64 {
        let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let ch = (e & f) ^ ((!e) & g);
        let temp1 = h
            .wrapping_add(s1)
            .wrapping_add(ch)
            .wrapping_add(K[i])
            .wrapping_add(w[i]);
        let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        let temp2 = s0.wrapping_add(maj);
        h = g;
        g = f;
        f = e;
        e = d.wrapping_add(temp1);
        d = c;
        c = b;
        b = a;
        a = temp1.wrapping_add(temp2);
    }
    state[0] = state[0].wrapping_add(a);
    state[1] = state[1].wrapping_add(b);
    state[2] = state[2].wrapping_add(c);
    state[3] = state[3].wrapping_add(d);
    state[4] = state[4].wrapping_add(e);
    state[5] = state[5].wrapping_add(f);
    state[6] = state[6].wrapping_add(g);
    state[7] = state[7].wrapping_add(h);
}

pub fn sha256_reader<R: Read>(mut reader: R) -> io::Result<String> {
    let mut state: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut total_bytes: u64 = 0;
    let mut buf = [0u8; 64];
    let mut buf_len = 0usize;

    loop {
        let n = reader.read(&mut buf[buf_len..])?;
        if n == 0 {
            break;
        }
        buf_len += n;
        total_bytes += n as u64;
        if buf_len == 64 {
            sha256_process_block(&mut state, &buf);
            buf_len = 0;
        }
    }

    let mut pad = [0u8; 128];
    pad[..buf_len].copy_from_slice(&buf[..buf_len]);
    pad[buf_len] = 0x80;
    let total_bits = total_bytes * 8;
    if buf_len < 56 {
        pad[56..64].copy_from_slice(&total_bits.to_be_bytes());
        let block: &[u8; 64] = pad[0..64].try_into().unwrap();
        sha256_process_block(&mut state, block);
    } else {
        pad[120..128].copy_from_slice(&total_bits.to_be_bytes());
        let block1: &[u8; 64] = pad[0..64].try_into().unwrap();
        let block2: &[u8; 64] = pad[64..128].try_into().unwrap();
        sha256_process_block(&mut state, block1);
        sha256_process_block(&mut state, block2);
    }

    let mut hex = String::with_capacity(64);
    for word in state {
        for byte in word.to_be_bytes() {
            use std::fmt::Write;
            let _ = write!(hex, "{byte:02x}");
        }
    }
    Ok(hex)
}

pub fn sha256_file(path: &Path) -> io::Result<String> {
    let file = fs::File::open(path)?;
    sha256_reader(io::BufReader::new(file))
}

fn parse_deps_txt(manifest_dir: &Path) -> HashMap<String, String> {
    let deps_path = manifest_dir.join("deps.txt");
    let text = fs::read_to_string(&deps_path)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", deps_path.display()));
    let mut map = HashMap::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once(char::is_whitespace) {
            map.insert(k.trim().to_string(), v.trim().to_string());
        }
    }
    map
}

// Only explicitly scoped flags affect bundled dependencies; ambient CFLAGS
// remain untouched. Keep the same list for Cargo reruns and cache keys.
pub const BUILD_ENV_VARS: &[&str] = &[
    "USE_BUNDLED",
    "DEPS_IGNORE_SHA",
    "DEPS_PREFIX",
    "CC",
    "AR",
    "PATH",
    "CL",
    "_CL_",
    "INCLUDE",
    "LIB",
    "MACOSX_DEPLOYMENT_TARGET",
    "SDKROOT",
    "CARGO_BUILD_TARGET",
    "HOST_CC",
    "HOST_CFLAGS",
    "TARGET_CFLAGS",
    "TARGET_FLAGS",
    "TARGET_LDFLAGS",
    "TARGET_SHLDFLAGS",
    "CROSS",
    "HOST_SYS",
    "TARGET_SYS",
    "MAKEFLAGS",
    "NERO_DEPS_CFLAGS",
    "NERO_DEPS_LIBUV_CFLAGS",
    "NERO_DEPS_LUAJIT_CFLAGS",
    "NERO_DEPS_LUA_CFLAGS",
    "NERO_DEPS_LUV_CFLAGS",
    "NERO_DEPS_TREESITTER_CFLAGS",
    "NERO_DEPS_PARSERS_CFLAGS",
    "GHOSTTY_VT_LIB_DIR",
    "ZIG",
];

const FLAG_GROUPS: &[&str] = &["LIBUV", "LUAJIT", "LUA", "LUV", "TREESITTER", "PARSERS"];

#[derive(Debug, Default)]
struct NativeFlags {
    groups: HashMap<&'static str, Vec<String>>,
}

impl NativeFlags {
    fn from_env(mut get: impl FnMut(&str) -> Option<String>) -> Result<Self, String> {
        let common = parse_cflags(&get("NERO_DEPS_CFLAGS").unwrap_or_default())
            .map_err(|e| format!("NERO_DEPS_CFLAGS: {e}"))?;
        let mut groups = HashMap::new();
        for &group in FLAG_GROUPS {
            let name = format!("NERO_DEPS_{group}_CFLAGS");
            let mut flags = common.clone();
            flags.extend(
                parse_cflags(&get(&name).unwrap_or_default())
                    .map_err(|e| format!("{name}: {e}"))?,
            );
            groups.insert(group, flags);
        }
        Ok(Self { groups })
    }

    fn for_group(&self, group: &str) -> &[String] {
        &self.groups[group]
    }
}

// Shell-style quoting, but no expansion or command execution. Within double
// quotes preserve backslashes before ordinary characters (including Windows paths).
fn parse_cflags(value: &str) -> Result<Vec<String>, String> {
    let mut flags = Vec::new();
    let mut word = String::new();
    let mut quote = None;
    let mut started = false;
    let mut chars = value.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\\' && quote != Some('\'') {
            let next = chars.next().ok_or("trailing backslash")?;
            if quote == Some('"') && !matches!(next, '\\' | '"' | '$' | '`' | '\n') {
                word.push('\\');
            }
            if next != '\n' {
                word.push(next);
                started = true;
            }
        } else if quote == Some(ch) {
            quote = None;
        } else if quote.is_none() && matches!(ch, '\'' | '"') {
            quote = Some(ch);
            started = true;
        } else if quote.is_none() && ch.is_ascii_whitespace() {
            if started {
                flags.push(std::mem::take(&mut word));
                started = false;
            }
        } else {
            word.push(ch);
            started = true;
        }
    }
    if quote.is_some() {
        return Err("unterminated quote".into());
    }
    if started {
        flags.push(word);
    }
    Ok(flags)
}

fn make_cflags(flags: &[String]) -> String {
    flags
        .iter()
        .map(|flag| {
            // Make expands dollars even inside shell quotes.
            format!("'{}'", flag.replace('$', "$$").replace('\'', "'\\''"))
        })
        .collect::<Vec<_>>()
        .join(" ")
}

// These shared-module/compiler-driver links can select a different linker
// without changing CC. Track the effective selection, not overridden switches.
fn selected_linker(flags: &[String]) -> Option<String> {
    flags.iter().rev().find_map(|flag| {
        flag.strip_prefix("-fuse-ld=").map(|name| {
            if name.contains('/') || name.contains('\\') {
                name.to_string()
            } else {
                format!("ld.{name}")
            }
        })
    })
}

fn configured_linkers(
    flags: &NativeFlags,
    prefer_lua: bool,
    mut get: impl FnMut(&str) -> Option<String>,
) -> Result<Vec<String>, String> {
    let mut linkers: Vec<_> = selected_linker(flags.for_group("PARSERS"))
        .into_iter()
        .collect();
    if !prefer_lua {
        let common = parse_cflags(&get("TARGET_FLAGS").unwrap_or_default())
            .map_err(|error| format!("TARGET_FLAGS: {error}"))?;
        for key in ["TARGET_LDFLAGS", "TARGET_SHLDFLAGS"] {
            let mut effective = common.clone();
            effective.extend(
                parse_cflags(&get(key).unwrap_or_default())
                    .map_err(|error| format!("{key}: {error}"))?,
            );
            linkers.extend(selected_linker(&effective));
        }
    }
    linkers.sort();
    linkers.dedup();
    Ok(linkers)
}

fn luajit_archiver_override(ar: Option<String>) -> Option<String> {
    // Make assigns TARGET_AR itself, so merely exporting AR does not override
    // it. Quote the program for both Make and the shell, retaining its options.
    ar.map(|program| format!("TARGET_AR={} rcus", make_cflags(&[program])))
}

fn deps_stamp(
    deps_sha: &str,
    builder_sha: &str,
    prefer_lua: bool,
    inputs: &[(String, Option<String>)],
    tools: &[String],
) -> String {
    // Debug formatting escapes strings and supplies delimiters, distinguishing
    // unset from empty without aliasing keys containing colons, newlines or spaces.
    let config = format!("{inputs:?}:{tools:?}");
    let config_sha = sha256_reader(config.as_bytes()).expect("hashing bytes cannot fail");
    format!(
        "v2:{deps_sha}:builder={builder_sha}:prefer_lua={prefer_lua}:os={}:arch={}:config={config_sha}",
        env::consts::OS,
        env::consts::ARCH
    )
}

fn stamp_matches(existing: Option<&str>, expected: &str) -> bool {
    existing.is_some_and(|stamp| stamp.trim() == expected)
}

#[derive(Clone, Default)]
struct CompilerEnv {
    vars: Vec<(String, String)>,
    flags: Vec<String>,
}

impl CompilerEnv {
    fn detect() -> Self {
        if !cfg!(target_os = "windows") {
            return Self::default();
        }
        if Command::new("cl.exe").arg("/?").output().is_ok() {
            return Self::default();
        }
        let pf86 =
            env::var("ProgramFiles(x86)").unwrap_or_else(|_| r"C:\Program Files (x86)".to_string());
        let vswhere = PathBuf::from(pf86)
            .join("Microsoft Visual Studio")
            .join("Installer")
            .join("vswhere.exe");
        if !vswhere.exists() {
            panic!(
                "cl.exe not in PATH and vswhere.exe not found at {}",
                vswhere.display()
            );
        }
        let out = Command::new(&vswhere)
            .args([
                "-latest",
                "-products",
                "*",
                "-requires",
                "Microsoft.VisualStudio.Component.VC.Tools.x86.x64",
                "-property",
                "installationPath",
            ])
            .output()
            .expect("failed to execute vswhere.exe");
        let install_dir = String::from_utf8_lossy(&out.stdout).trim().to_string();
        assert!(
            !install_dir.is_empty(),
            "vswhere did not find a Visual Studio C++ installation"
        );
        let vcvars_dir = PathBuf::from(install_dir)
            .join("VC")
            .join("Auxiliary")
            .join("Build");
        let vcvars = if cfg!(target_arch = "aarch64") {
            let native = vcvars_dir.join("vcvarsarm64.bat");
            if native.exists() {
                native
            } else {
                vcvars_dir.join("vcvarsx86_arm64.bat")
            }
        } else {
            vcvars_dir.join("vcvars64.bat")
        };
        assert!(
            vcvars.exists(),
            "vcvars script not found at {}",
            vcvars.display()
        );

        #[cfg(windows)]
        let env_out = {
            use std::os::windows::process::CommandExt;
            let raw_cmd = format!("\"call \"{}\" >nul && set\"", vcvars.display());
            Command::new("cmd.exe")
                .arg("/d")
                .arg("/s")
                .arg("/c")
                .raw_arg(&raw_cmd)
                .output()
                .expect("failed to run vcvars64.bat")
        };
        #[cfg(not(windows))]
        let env_out = {
            let cmd_str = format!("call \"{}\" >nul && set", vcvars.display());
            Command::new("cmd.exe")
                .args(["/d", "/c", &cmd_str])
                .output()
                .expect("failed to run vcvars64.bat")
        };
        assert!(
            env_out.status.success(),
            "vcvars64.bat failed: {}",
            String::from_utf8_lossy(&env_out.stderr)
        );
        let mut vars = Vec::new();
        for line in String::from_utf8_lossy(&env_out.stdout).lines() {
            if let Some((k, v)) = line.split_once('=') {
                vars.push((k.to_string(), v.to_string()));
            }
        }
        Self {
            vars,
            flags: Vec::new(),
        }
    }

    fn with_flags(&self, flags: &[String]) -> Self {
        Self {
            vars: self.vars.clone(),
            flags: flags.to_vec(),
        }
    }

    fn tool_identity(&self, program: &str) -> String {
        let path_var = self
            .vars
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case("PATH"))
            .map(|(_, value)| std::ffi::OsString::from(value))
            .unwrap_or_else(|| env::var_os("PATH").unwrap_or_default());
        let path = env::split_paths(&path_var)
            .map(|dir| dir.join(program))
            .find(|path| path.is_file())
            .or_else(|| Path::new(program).is_file().then(|| PathBuf::from(program)))
            .unwrap_or_else(|| panic!("cannot find native tool {program}"));
        let canonical = fs::canonicalize(&path).expect("failed to resolve native tool");
        // Cargo does not otherwise notice a compiler update at the same path.
        if env::var_os("OUT_DIR").is_some() {
            println!("cargo:rerun-if-changed={}", path.display());
            println!("cargo:rerun-if-changed={}", canonical.display());
        }
        let metadata = fs::metadata(&canonical).expect("failed to inspect native tool");
        let mut cmd = Command::new(program);
        self.apply(&mut cmd);
        cmd.arg(if program == "cl.exe" || program == "lib.exe" {
            "/?"
        } else {
            "--version"
        });
        let output = cmd
            .output()
            .unwrap_or_else(|e| panic!("cannot identify native tool {program}: {e}"));
        format!(
            "{canonical:?}:{}:{:?}:{:?}:{:?}:{:?}",
            metadata.len(),
            metadata.modified().ok(),
            output.status.code(),
            output.stdout,
            output.stderr
        )
    }

    fn native_target_identity(&self, program: &str, flags: &NativeFlags) -> Option<String> {
        let mut native: Vec<_> = flags
            .groups
            .values()
            .flatten()
            .filter(|flag| {
                matches!(
                    flag.as_str(),
                    "-march=native" | "-mtune=native" | "-mcpu=native"
                )
            })
            .cloned()
            .collect();
        native.sort();
        native.dedup();
        if native.is_empty() {
            return None;
        }
        // A cache copied between machines must not reuse another CPU's native
        // instructions. Both GCC and Clang expand these switches in -###.
        let mut cmd = Command::new(program);
        self.apply(&mut cmd);
        let output = cmd
            .args(&native)
            .args(["-###", "-E", "-x", "c", "-"])
            .stdin(std::process::Stdio::null())
            .output()
            .expect("failed to resolve native CPU flags");
        assert!(
            output.status.success(),
            "native CPU probe failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        Some(format!("native:{:?}:{:?}", output.stdout, output.stderr))
    }

    fn apply<'a>(&self, cmd: &'a mut Command) -> &'a mut Command {
        for (k, v) in &self.vars {
            cmd.env(k, v);
        }
        cmd.env_remove("NoDefaultCurrentDirectoryInExePath")
    }
}

fn run_cmd(cmd: &mut Command, desc: &str) {
    eprintln!(
        "[deps] {:?} {:?}",
        cmd.get_program(),
        cmd.get_args().collect::<Vec<_>>()
    );
    let status = cmd
        .status()
        .unwrap_or_else(|e| panic!("failed to start {desc}: {e}"));
    assert!(status.success(), "{desc} failed with status {status}");
}

fn download_and_extract(
    deps: &HashMap<String, String>,
    name: &str,
    downloads_dir: &Path,
    src_dir: &Path,
    is_zip: bool,
) {
    let key_upper = name.to_uppercase();
    let url = deps
        .get(&format!("{key_upper}_URL"))
        .unwrap_or_else(|| panic!("missing {key_upper}_URL in deps.txt"));
    let expected_sha = deps
        .get(&format!("{key_upper}_SHA256"))
        .unwrap_or_else(|| panic!("missing {key_upper}_SHA256 in deps.txt"));
    let ignore_sha = matches!(
        env::var("DEPS_IGNORE_SHA").as_deref(),
        Ok("1" | "TRUE" | "true" | "ON" | "on")
    );

    let dl_subdir = downloads_dir.join(name);
    fs::create_dir_all(&dl_subdir).expect("failed to create download dir");
    let filename = url.rsplit('/').next().unwrap_or("archive.tar.gz");
    let archive_path = dl_subdir.join(filename);

    let mut need_download = !archive_path.exists();
    if !need_download && !ignore_sha {
        match sha256_file(&archive_path) {
            Ok(actual) if actual.eq_ignore_ascii_case(expected_sha) => {}
            _ => {
                let _ = fs::remove_file(&archive_path);
                need_download = true;
            }
        }
    }

    if need_download {
        eprintln!("[deps] Downloading {name} from {url}");
        let mut cmd = Command::new("curl");
        cmd.args(["-sfL", "--retry", "3", "--retry-all-errors", url, "-o"])
            .arg(&archive_path);
        run_cmd(&mut cmd, &format!("curl download {name}"));
        if !ignore_sha {
            let actual = sha256_file(&archive_path)
                .unwrap_or_else(|e| panic!("failed to hash {}: {e}", archive_path.display()));
            assert!(
                actual.eq_ignore_ascii_case(expected_sha),
                "SHA256 mismatch for {name}: expected {expected_sha}, got {actual}"
            );
        }
    }

    let stamp_file = src_dir.join(".extracted-sha256");
    if stamp_file.exists()
        && fs::read_to_string(&stamp_file).ok().as_deref() == Some(expected_sha.as_str())
    {
        return;
    }

    if src_dir.exists() {
        fs::remove_dir_all(src_dir).expect("failed to clean existing src_dir");
    }
    fs::create_dir_all(src_dir).expect("failed to create src_dir");

    let mut tar_cmd = Command::new("tar");
    if is_zip {
        tar_cmd.arg("-xf").arg(&archive_path).arg("-C").arg(src_dir);
    } else {
        tar_cmd
            .arg("-xzf")
            .arg(&archive_path)
            .arg("-C")
            .arg(src_dir)
            .arg("--strip-components=1");
    }
    run_cmd(&mut tar_cmd, &format!("tar extract {name}"));
    fs::write(stamp_file, expected_sha).expect("failed to write .extracted-sha256");
}

pub fn copy_dir_all(src: &Path, dst: &Path) -> io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let dst_path = dst.join(entry.file_name());
        if file_type.is_dir() {
            copy_dir_all(&entry.path(), &dst_path)?;
        } else {
            let _ = fs::remove_file(&dst_path);
            fs::copy(entry.path(), dst_path)?;
        }
    }
    Ok(())
}

fn remove_file_if_exists(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

pub fn stage_lua_dll(src_bin: &Path, dst_bin: &Path) -> io::Result<()> {
    let src = src_bin.join("lua51.dll");
    let dst = dst_bin.join("lua51.dll");
    match fs::metadata(&src) {
        Ok(_) => fs::copy(src, dst).map(|_| ()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => remove_file_if_exists(&dst),
        Err(error) => Err(error),
    }
}

#[allow(dead_code, reason = "used by build.rs, not the xtask binary")]
pub fn stage_cargo_lua_dll(src_bin: &Path, out_dir: &Path) -> io::Result<()> {
    let profile_dir = out_dir
        .ancestors()
        .find(|path| path.file_name().is_some_and(|name| name == "build"))
        .and_then(Path::parent)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "unrecognized Cargo output directory",
            )
        })?;
    for dir in [out_dir, profile_dir] {
        stage_lua_dll(src_bin, dir)?;
    }
    let deps_dir = profile_dir.join("deps");
    if deps_dir.is_dir() {
        stage_lua_dll(src_bin, &deps_dir)?;
    }
    Ok(())
}

fn compile_c_static_lib(
    c_env: &CompilerEnv,
    sources: &[PathBuf],
    includes: &[PathBuf],
    defines: &[&str],
    obj_dir: &Path,
    out_lib: &Path,
) {
    fs::create_dir_all(obj_dir).expect("failed to create obj_dir");
    if let Some(parent) = out_lib.parent() {
        fs::create_dir_all(parent).expect("failed to create lib parent dir");
    }

    let mut obj_files = Vec::with_capacity(sources.len());
    for (idx, src) in sources.iter().enumerate() {
        let stem = src.file_stem().unwrap().to_string_lossy();
        let ext = if cfg!(target_os = "windows") {
            "obj"
        } else {
            "o"
        };
        obj_files.push((src.clone(), obj_dir.join(format!("{idx}_{stem}.{ext}"))));
    }

    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4);
    let chunk_size = obj_files.len().div_ceil(threads).max(1);

    std::thread::scope(|s| {
        for chunk in obj_files.chunks(chunk_size) {
            s.spawn(move || {
                for (src, obj) in chunk {
                    if cfg!(target_os = "windows") {
                        let mut cmd = Command::new("cl.exe");
                        c_env.apply(&mut cmd);
                        cmd.args(["/nologo", "/O2", "/MD", "/W0", "/utf-8", "/std:c11", "/c"]);
                        cmd.args(&c_env.flags);
                        for inc in includes {
                            cmd.arg(format!("/I{}", inc.display()));
                        }
                        for def in defines {
                            cmd.arg(format!("/D{def}"));
                        }
                        cmd.arg(src).arg(format!("/Fo{}", obj.display()));
                        run_cmd(&mut cmd, &format!("cl.exe {}", src.display()));
                    } else {
                        let cc = env::var("CC").unwrap_or_else(|_| "cc".to_string());
                        let mut cmd = Command::new(&cc);
                        cmd.args([
                            "-O2",
                            "-g",
                            "-fPIC",
                            "-w",
                            "-std=gnu11",
                            "-fvisibility=hidden",
                            "-c",
                        ]);
                        cmd.args(&c_env.flags);
                        for inc in includes {
                            cmd.arg("-I").arg(inc);
                        }
                        for def in defines {
                            cmd.arg(format!("-D{def}"));
                        }
                        cmd.arg(src).arg("-o").arg(obj);
                        run_cmd(&mut cmd, &format!("{cc} {}", src.display()));
                    }
                }
            });
        }
    });

    if out_lib.exists() {
        let _ = fs::remove_file(out_lib);
    }

    if cfg!(target_os = "windows") {
        let mut cmd = Command::new("lib.exe");
        c_env.apply(&mut cmd);
        cmd.arg("/nologo")
            .arg(format!("/OUT:{}", out_lib.display()));
        for (_, obj) in &obj_files {
            cmd.arg(obj);
        }
        run_cmd(&mut cmd, &format!("lib.exe {}", out_lib.display()));
    } else {
        let ar = env::var("AR").unwrap_or_else(|_| "ar".to_string());
        let mut cmd = Command::new(&ar);
        cmd.arg("crs").arg(out_lib);
        for (_, obj) in &obj_files {
            cmd.arg(obj);
        }
        run_cmd(&mut cmd, &format!("{ar} {}", out_lib.display()));
    }
}

fn compile_c_shared_module(
    c_env: &CompilerEnv,
    sources: &[PathBuf],
    includes: &[PathBuf],
    obj_dir: &Path,
    out_mod: &Path,
) {
    fs::create_dir_all(obj_dir).expect("failed to create obj_dir");
    if let Some(parent) = out_mod.parent() {
        fs::create_dir_all(parent).expect("failed to create parser dir");
    }

    if cfg!(target_os = "windows") {
        let stem = out_mod.file_stem().unwrap().to_string_lossy();
        let mut cmd = Command::new("cl.exe");
        c_env.apply(&mut cmd);
        cmd.args(["/nologo", "/O2", "/MD", "/W0", "/utf-8", "/std:c11"]);
        cmd.args(&c_env.flags);
        for inc in includes {
            cmd.arg(format!("/I{}", inc.display()));
        }
        for src in sources {
            cmd.arg(src);
        }
        let fo_dir = format!("{}\\", obj_dir.display());
        let implib = obj_dir.join(format!("{stem}.lib"));
        let pdb = obj_dir.join(format!("{stem}.pdb"));
        cmd.arg("/LD")
            .arg(format!("/Fe:{}", out_mod.display()))
            .arg(format!("/Fo:{fo_dir}"))
            .arg("/link")
            .arg(format!("/IMPLIB:{}", implib.display()))
            .arg(format!("/PDB:{}", pdb.display()));
        run_cmd(&mut cmd, &format!("cl.exe shared {}", out_mod.display()));
    } else {
        let cc = env::var("CC").unwrap_or_else(|_| "cc".to_string());
        let mut cmd = Command::new(&cc);
        cmd.args(["-O2", "-fPIC", "-w"]);
        cmd.args(&c_env.flags);
        if cfg!(target_os = "macos") {
            cmd.args(["-dynamiclib", "-Wl,-undefined,dynamic_lookup"]);
        } else {
            cmd.arg("-shared");
        }
        for inc in includes {
            cmd.arg("-I").arg(inc);
        }
        for src in sources {
            cmd.arg(src);
        }
        cmd.arg("-o").arg(out_mod);
        run_cmd(&mut cmd, &format!("{cc} shared {}", out_mod.display()));
    }
}

fn build_libuv(
    c_env: &CompilerEnv,
    deps: &HashMap<String, String>,
    downloads_dir: &Path,
    build_src_dir: &Path,
    deps_prefix: &Path,
) {
    let out_lib = if cfg!(target_os = "windows") {
        deps_prefix.join("lib").join("libuv.lib")
    } else {
        deps_prefix.join("lib").join("libuv.a")
    };
    let src_dir = build_src_dir.join("libuv");
    download_and_extract(deps, "libuv", downloads_dir, &src_dir, false);

    eprintln!("[deps] Building libuv...");
    let mut sources: Vec<PathBuf> = [
        "src/fs-poll.c",
        "src/idna.c",
        "src/inet.c",
        "src/random.c",
        "src/strscpy.c",
        "src/strtok.c",
        "src/thread-common.c",
        "src/threadpool.c",
        "src/timer.c",
        "src/uv-common.c",
        "src/uv-data-getter-setters.c",
        "src/version.c",
    ]
    .iter()
    .map(|p| src_dir.join(p))
    .collect();

    let mut defines: Vec<&str> = Vec::new();
    if cfg!(target_os = "windows") {
        defines.extend([
            "WIN32_LEAN_AND_MEAN",
            "_WIN32_WINNT=0x0A00",
            "_CRT_DECLARE_NONSTDC_NAMES=0",
        ]);
        for p in [
            "src/win/async.c",
            "src/win/core.c",
            "src/win/detect-wakeup.c",
            "src/win/dl.c",
            "src/win/error.c",
            "src/win/fs.c",
            "src/win/fs-event.c",
            "src/win/getaddrinfo.c",
            "src/win/getnameinfo.c",
            "src/win/handle.c",
            "src/win/loop-watcher.c",
            "src/win/pipe.c",
            "src/win/thread.c",
            "src/win/poll.c",
            "src/win/process.c",
            "src/win/process-stdio.c",
            "src/win/signal.c",
            "src/win/snprintf.c",
            "src/win/stream.c",
            "src/win/tcp.c",
            "src/win/tty.c",
            "src/win/udp.c",
            "src/win/util.c",
            "src/win/winapi.c",
            "src/win/winsock.c",
        ] {
            sources.push(src_dir.join(p));
        }
    } else {
        defines.extend(["_FILE_OFFSET_BITS=64", "_LARGEFILE_SOURCE"]);
        for p in [
            "src/unix/async.c",
            "src/unix/core.c",
            "src/unix/dl.c",
            "src/unix/fs.c",
            "src/unix/getaddrinfo.c",
            "src/unix/getnameinfo.c",
            "src/unix/loop-watcher.c",
            "src/unix/loop.c",
            "src/unix/pipe.c",
            "src/unix/poll.c",
            "src/unix/process.c",
            "src/unix/random-devurandom.c",
            "src/unix/signal.c",
            "src/unix/stream.c",
            "src/unix/tcp.c",
            "src/unix/thread.c",
            "src/unix/tty.c",
            "src/unix/udp.c",
        ] {
            sources.push(src_dir.join(p));
        }
        if cfg!(target_os = "linux") {
            defines.extend(["_GNU_SOURCE", "_POSIX_C_SOURCE=200112"]);
            for p in [
                "src/unix/proctitle.c",
                "src/unix/linux.c",
                "src/unix/procfs-exepath.c",
                "src/unix/random-getrandom.c",
                "src/unix/random-sysctl-linux.c",
            ] {
                sources.push(src_dir.join(p));
            }
        } else if cfg!(target_os = "macos") {
            defines.extend(["_DARWIN_UNLIMITED_SELECT=1", "_DARWIN_USE_64_BIT_INODE=1"]);
            for p in [
                "src/unix/proctitle.c",
                "src/unix/bsd-ifaddrs.c",
                "src/unix/kqueue.c",
                "src/unix/random-getentropy.c",
                "src/unix/darwin-proctitle.c",
                "src/unix/darwin.c",
                "src/unix/fsevents.c",
            ] {
                sources.push(src_dir.join(p));
            }
        } else if cfg!(any(
            target_os = "freebsd",
            target_os = "openbsd",
            target_os = "netbsd",
            target_os = "dragonfly"
        )) {
            for p in [
                "src/unix/posix-hrtime.c",
                "src/unix/bsd-proctitle.c",
                "src/unix/bsd-ifaddrs.c",
                "src/unix/kqueue.c",
            ] {
                sources.push(src_dir.join(p));
            }
            if cfg!(target_os = "freebsd") || cfg!(target_os = "dragonfly") {
                sources.push(src_dir.join("src/unix/freebsd.c"));
            }
            if cfg!(target_os = "freebsd") {
                sources.push(src_dir.join("src/unix/random-getrandom.c"));
            }
            if cfg!(target_os = "openbsd") {
                sources.push(src_dir.join("src/unix/random-getentropy.c"));
                sources.push(src_dir.join("src/unix/openbsd.c"));
            }
            if cfg!(target_os = "netbsd") {
                sources.push(src_dir.join("src/unix/netbsd.c"));
            }
        }
    }

    let includes = [src_dir.join("include"), src_dir.join("src")];
    let obj_dir = build_src_dir.join("libuv-obj");
    compile_c_static_lib(c_env, &sources, &includes, &defines, &obj_dir, &out_lib);
    copy_dir_all(&src_dir.join("include"), &deps_prefix.join("include"))
        .expect("failed to copy libuv headers");
}

fn find_make_prg() -> String {
    if cfg!(any(
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly"
    )) && Command::new("gmake").arg("--version").output().is_ok()
    {
        return "gmake".to_string();
    }
    "make".to_string()
}

fn build_luajit(
    c_env: &CompilerEnv,
    deps: &HashMap<String, String>,
    downloads_dir: &Path,
    build_src_dir: &Path,
    deps_prefix: &Path,
) {
    let src_dir = build_src_dir.join("luajit");
    download_and_extract(deps, "luajit", downloads_dir, &src_dir, false);

    eprintln!("[deps] Building luajit...");
    let lj_src = src_dir.join("src");
    if cfg!(target_os = "windows") {
        let mut cmd = Command::new("cmd.exe");
        c_env.apply(&mut cmd);
        cmd.current_dir(&lj_src).args(["/d", "/c", "msvcbuild.bat"]);
        if !c_env.flags.is_empty() {
            let inherited = c_env
                .vars
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case("_CL_"))
                .map(|(_, value)| value.clone())
                .unwrap_or_else(|| env::var("_CL_").unwrap_or_default());
            let flags = c_env
                .flags
                .iter()
                .map(|flag| format!("\"{}\"", flag.replace('"', "\\\"")))
                .collect::<Vec<_>>()
                .join(" ");
            cmd.env("_CL_", format!("{inherited} {flags}"));
        }
        run_cmd(&mut cmd, "luajit msvcbuild.bat");

        let bin_dir = deps_prefix.join("bin");
        let lib_dir = deps_prefix.join("lib");
        let inc_dir = deps_prefix.join("include").join("luajit-2.1");
        let jit_dir = deps_prefix.join("share").join("luajit-2.1").join("jit");
        fs::create_dir_all(&bin_dir).unwrap();
        fs::create_dir_all(&lib_dir).unwrap();
        fs::create_dir_all(&inc_dir).unwrap();
        fs::create_dir_all(&jit_dir).unwrap();

        fs::copy(lj_src.join("luajit.exe"), bin_dir.join("luajit.exe")).unwrap();
        fs::copy(lj_src.join("lua51.dll"), bin_dir.join("lua51.dll")).unwrap();
        fs::copy(lj_src.join("lua51.lib"), lib_dir.join("lua51.lib")).unwrap();
        fs::copy(lj_src.join("lua51.lib"), lib_dir.join("luajit.lib")).unwrap();
        for entry in fs::read_dir(&lj_src).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("h") {
                fs::copy(&path, inc_dir.join(entry.file_name())).unwrap();
            }
        }
        copy_dir_all(&lj_src.join("jit"), &jit_dir).unwrap();
    } else {
        let make = find_make_prg();
        let cc = env::var("CC").unwrap_or_else(|_| "cc".to_string());
        let jobs = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4);
        let mut clean = Command::new(&make);
        clean
            .current_dir(&src_dir)
            .arg("clean")
            .arg(format!("CC={cc}"));
        run_cmd(&mut clean, "luajit clean before rebuilding");
        let mut cmd = Command::new(&make);
        cmd.current_dir(&src_dir)
            .arg(format!("-j{jobs}"))
            .arg(format!("CC={cc}"))
            .arg(format!("PREFIX={}", deps_prefix.display()))
            .arg("CFLAGS=-fPIC")
            .arg("CFLAGS+=-DLUA_USE_APICHECK")
            .arg("CFLAGS+=-funwind-tables")
            .arg("CCDEBUG+=-g")
            .arg("Q=");
        if let Some(archiver) = luajit_archiver_override(env::var("AR").ok()) {
            cmd.arg(archiver);
        }
        if !c_env.flags.is_empty() {
            // Only tune target code, not minilua/buildvm host tools. Keep API
            // checks, PIC and external error-unwind support enabled.
            cmd.arg(format!(
                "TARGET_CFLAGS={} {} -DLUA_USE_APICHECK -funwind-tables -fPIC",
                env::var("TARGET_CFLAGS").unwrap_or_default(),
                make_cflags(&c_env.flags)
            ));
        }
        if cfg!(target_os = "macos") {
            cmd.arg("CFLAGS+=-fno-stack-check");
            if env::var("MACOSX_DEPLOYMENT_TARGET").is_err()
                && let Ok(out) = Command::new("sw_vers").arg("-productVersion").output()
            {
                let ver = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !ver.is_empty() {
                    cmd.arg(format!("MACOSX_DEPLOYMENT_TARGET={ver}"));
                }
            }
        }
        if cfg!(target_os = "openbsd") {
            cmd.arg("LDFLAGS=-lpthread -lc++abi");
        }
        cmd.arg("install");
        run_cmd(&mut cmd, "luajit make install");
    }
}

fn build_lua(
    c_env: &CompilerEnv,
    deps: &HashMap<String, String>,
    downloads_dir: &Path,
    build_src_dir: &Path,
    deps_prefix: &Path,
) {
    let src_dir = build_src_dir.join("lua");
    download_and_extract(deps, "lua", downloads_dir, &src_dir, false);

    eprintln!("[deps] Building PUC Lua 5.1...");
    let lua_src = src_dir.join("src");
    let luaconf_path = lua_src.join("luaconf.h");
    if let Ok(conf) = fs::read_to_string(&luaconf_path) {
        let patched = conf
            .lines()
            .filter(|l| !l.contains("#define LUA_USE_READLINE"))
            .collect::<Vec<_>>()
            .join("\n")
            .replace(
                "/usr/local",
                &deps_prefix.to_string_lossy().replace('\\', "/"),
            );
        fs::write(&luaconf_path, patched).unwrap();
    }

    let c_files = [
        "lapi.c",
        "lcode.c",
        "ldebug.c",
        "ldo.c",
        "ldump.c",
        "lfunc.c",
        "lgc.c",
        "llex.c",
        "lmem.c",
        "lobject.c",
        "lopcodes.c",
        "lparser.c",
        "lstate.c",
        "lstring.c",
        "ltable.c",
        "ltm.c",
        "lundump.c",
        "lvm.c",
        "lzio.c",
        "lauxlib.c",
        "lbaselib.c",
        "ldblib.c",
        "liolib.c",
        "lmathlib.c",
        "loslib.c",
        "ltablib.c",
        "lstrlib.c",
        "loadlib.c",
        "linit.c",
    ];
    let sources: Vec<PathBuf> = c_files.iter().map(|f| lua_src.join(f)).collect();
    let defines: Vec<&str> = if cfg!(target_os = "linux") {
        vec!["LUA_USE_LINUX"]
    } else if cfg!(target_os = "macos") {
        vec!["LUA_USE_MACOSX"]
    } else if cfg!(unix) {
        vec!["LUA_USE_POSIX", "LUA_USE_DLOPEN"]
    } else {
        vec![]
    };
    let out_lib = if cfg!(target_os = "windows") {
        deps_prefix.join("lib").join("lua51.lib")
    } else {
        deps_prefix.join("lib").join("liblua.a")
    };
    let obj_dir = build_src_dir.join("lua-obj");
    compile_c_static_lib(
        c_env,
        &sources,
        std::slice::from_ref(&lua_src),
        &defines,
        &obj_dir,
        &out_lib,
    );
    let inc_dir = deps_prefix.join("include");
    fs::create_dir_all(&inc_dir).unwrap();
    for h in ["lua.h", "luaconf.h", "lualib.h", "lauxlib.h", "lua.hpp"] {
        let p = lua_src.join(h);
        if p.exists() {
            fs::copy(&p, inc_dir.join(h)).unwrap();
        }
    }
    if cfg!(target_os = "windows") {
        // PUC Lua is static; do not retain a cached LuaJIT DLL beside it.
        remove_file_if_exists(&deps_prefix.join("bin").join("lua51.dll"))
            .expect("failed to remove the obsolete LuaJIT runtime");
    }
}

fn build_luv(
    c_env: &CompilerEnv,
    deps: &HashMap<String, String>,
    downloads_dir: &Path,
    build_src_dir: &Path,
    deps_prefix: &Path,
    prefer_lua: bool,
) {
    let compat_dir = build_src_dir.join("lua_compat53");
    let luv_dir = build_src_dir.join("luv");
    download_and_extract(deps, "lua_compat53", downloads_dir, &compat_dir, false);
    download_and_extract(deps, "luv", downloads_dir, &luv_dir, false);

    eprintln!("[deps] Building luv...");
    let out_lib = if cfg!(target_os = "windows") {
        deps_prefix.join("lib").join("luv.lib")
    } else {
        deps_prefix.join("lib").join("libluv.a")
    };
    let sources = [luv_dir.join("src").join("luv.c")];
    let lua_include = if prefer_lua {
        deps_prefix.join("include")
    } else {
        deps_prefix.join("include").join("luajit-2.1")
    };
    let includes = [
        lua_include,
        deps_prefix.join("include"),
        compat_dir.join("c-api"),
        luv_dir.join("src"),
    ];
    let defines: Vec<&str> = if cfg!(target_os = "windows") {
        vec!["LUA_BUILD_AS_DLL", "LUA_LIB"]
    } else {
        vec![]
    };
    let obj_dir = build_src_dir.join("luv-obj");
    compile_c_static_lib(c_env, &sources, &includes, &defines, &obj_dir, &out_lib);

    let inc_dir = deps_prefix.join("include").join("luv");
    fs::create_dir_all(&inc_dir).unwrap();
    for h in ["luv.h", "util.h", "lhandle.h", "lreq.h"] {
        fs::copy(luv_dir.join("src").join(h), inc_dir.join(h)).unwrap();
    }
}

fn build_treesitter(
    c_env: &CompilerEnv,
    deps: &HashMap<String, String>,
    downloads_dir: &Path,
    build_src_dir: &Path,
    deps_prefix: &Path,
) {
    let ts_dir = build_src_dir.join("treesitter");
    download_and_extract(deps, "treesitter", downloads_dir, &ts_dir, false);

    eprintln!("[deps] Building tree-sitter runtime...");
    let out_lib = if cfg!(target_os = "windows") {
        deps_prefix.join("lib").join("tree-sitter.lib")
    } else {
        deps_prefix.join("lib").join("libtree-sitter.a")
    };
    let sources = [ts_dir.join("lib").join("src").join("lib.c")];
    let includes = [
        ts_dir.join("lib").join("include"),
        ts_dir.join("lib").join("src"),
        ts_dir.join("lib").join("src").join("wasm"),
    ];
    let defines = [
        "_POSIX_C_SOURCE=200112L",
        "_DEFAULT_SOURCE",
        "_BSD_SOURCE",
        "_DARWIN_C_SOURCE",
    ];
    let obj_dir = build_src_dir.join("treesitter-obj");
    compile_c_static_lib(c_env, &sources, &includes, &defines, &obj_dir, &out_lib);

    let inc_dir = deps_prefix.join("include").join("tree_sitter");
    fs::create_dir_all(&inc_dir).unwrap();
    fs::copy(
        ts_dir
            .join("lib")
            .join("include")
            .join("tree_sitter")
            .join("api.h"),
        inc_dir.join("api.h"),
    )
    .unwrap();
}

fn build_treesitter_parsers(
    c_env: &CompilerEnv,
    deps: &HashMap<String, String>,
    downloads_dir: &Path,
    build_src_dir: &Path,
    deps_prefix: &Path,
) {
    let ext = if cfg!(target_os = "windows") {
        "dll"
    } else {
        "so"
    };
    let parser_out_dir = deps_prefix.join("lib").join("nvim").join("parser");
    fs::create_dir_all(&parser_out_dir).unwrap();

    for lang in ["c", "diff", "lua", "vim", "vimdoc", "query"] {
        let dep_name = format!("treesitter_{lang}");
        let src_dir = build_src_dir.join(&dep_name);
        download_and_extract(deps, &dep_name, downloads_dir, &src_dir, false);
        eprintln!("[deps] Building tree-sitter-{lang} parser...");
        let c_src_dir = src_dir.join("src");
        let mut sources = vec![c_src_dir.join("parser.c")];
        let scanner = c_src_dir.join("scanner.c");
        if scanner.exists() {
            sources.push(scanner);
        }
        let includes = [c_src_dir];
        let obj_dir = build_src_dir.join(format!("{dep_name}-obj"));
        let out_mod = parser_out_dir.join(format!("{lang}.{ext}"));
        compile_c_shared_module(c_env, &sources, &includes, &obj_dir, &out_mod);
    }

    let md_dir = build_src_dir.join("treesitter_markdown");
    download_and_extract(deps, "treesitter_markdown", downloads_dir, &md_dir, false);
    for (sub_dir, out_name) in [
        ("tree-sitter-markdown", "markdown"),
        ("tree-sitter-markdown-inline", "markdown_inline"),
    ] {
        eprintln!("[deps] Building {out_name} parser...");
        let c_src_dir = md_dir.join(sub_dir).join("src");
        let sources = [c_src_dir.join("parser.c"), c_src_dir.join("scanner.c")];
        let includes = [c_src_dir];
        let obj_dir = build_src_dir.join(format!("treesitter_{out_name}-obj"));
        let out_mod = parser_out_dir.join(format!("{out_name}.{ext}"));
        compile_c_shared_module(c_env, &sources, &includes, &obj_dir, &out_mod);
    }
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

fn detect_zig_017() -> Option<(PathBuf, String)> {
    let zig = env::var_os("ZIG")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("zig"));
    let output = Command::new(&zig).arg("version").output().ok()?;
    if !output.status.success() {
        return None;
    }
    let version = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    let mut parts = version.split(['.', '-', '+']);
    let major = parts.next().and_then(|s| s.parse::<u32>().ok());
    let minor = parts.next().and_then(|s| s.parse::<u32>().ok());
    matches!((major, minor), (Some(0), Some(17))).then_some((zig, version))
}

fn pkg_config_has_ghostty() -> bool {
    let pkg_config = env::var_os("PKG_CONFIG").unwrap_or_else(|| "pkg-config".into());
    Command::new(pkg_config)
        .args(["--exists", "libghostty-vt"])
        .status()
        .is_ok_and(|s| s.success())
}

fn ghostty_static_lib_file() -> &'static str {
    if cfg!(target_os = "windows") {
        "ghostty-vt-static.lib"
    } else {
        "libghostty-vt.a"
    }
}

fn ghostty_is_present(deps_prefix: &Path) -> bool {
    deps_prefix
        .join("lib")
        .join(ghostty_static_lib_file())
        .is_file()
        && deps_prefix
            .join("include")
            .join("ghostty")
            .join("vt.h")
            .is_file()
}

fn build_ghostty_vt(
    zig: &Path,
    zig_version: &str,
    deps: &HashMap<String, String>,
    downloads_dir: &Path,
    build_src_dir: &Path,
    deps_prefix: &Path,
) {
    let src_dir = build_src_dir.join("ghostty");
    download_and_extract(deps, "ghostty", downloads_dir, &src_dir, false);

    // Match upstream Neovim's BuildGhostty.cmake: always build optimized with
    // portable baseline CPU so cached .deps do not SIGILL across hosts, disable
    // macOS xcframework, and constrain parallelism on low-memory systems.
    let mut options = vec![
        "-Demit-lib-vt=true".to_owned(),
        "-Demit-exe=false".to_owned(),
        "-Doptimize=ReleaseFast".to_owned(),
        "-Dcpu=baseline".to_owned(),
        "-Dsimd=true".to_owned(),
        "-Dstrip=true".to_owned(),
    ];
    if cfg!(target_os = "macos") {
        options.push("-Demit-xcframework=false".to_owned());
    }
    if host_memory_mib().is_some_and(|mib| mib < 4096) {
        options.push("-j1".to_owned());
    }

    eprintln!(
        "[deps] Building libghostty-vt with Zig {zig_version} ({})",
        options.join(" ")
    );

    let zig_cache = build_src_dir.join("ghostty-zig-cache");
    fs::create_dir_all(&zig_cache).expect("failed to create ghostty-zig-cache");

    let mut cmd = Command::new(zig);
    cmd.current_dir(&src_dir)
        .env("ZIG_GLOBAL_CACHE_DIR", &zig_cache)
        .arg("build");
    let vendored_deps = src_dir.join("zig-pkg");
    if vendored_deps.is_dir() {
        cmd.arg("--system").arg(&vendored_deps);
    }
    cmd.args(&options).arg("--prefix").arg(deps_prefix);
    run_cmd(&mut cmd, "zig build libghostty-vt");

    let licenses = deps_prefix.join("share/licenses/libghostty-vt");
    fs::create_dir_all(&licenses).expect("failed to create libghostty-vt license dir");
    if src_dir.join("LICENSE").is_file() {
        let _ = fs::copy(src_dir.join("LICENSE"), licenses.join("LICENSE"));
    }
    if vendored_deps.is_dir()
        && let Ok(entries) = fs::read_dir(&vendored_deps)
    {
        for dep in entries.flatten() {
            if !dep.file_type().is_ok_and(|ft| ft.is_dir()) {
                continue;
            }
            if let Ok(files) = fs::read_dir(dep.path()) {
                for entry in files.flatten() {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    if entry.file_type().is_ok_and(|ft| ft.is_file())
                        && (name.starts_with("LICENSE")
                            || name.starts_with("COPYING")
                            || name.starts_with("NOTICE"))
                    {
                        let dest = licenses.join(dep.file_name());
                        let _ = fs::create_dir_all(&dest);
                        let _ = fs::copy(entry.path(), dest.join(name));
                    }
                }
            }
        }
    }
}

fn build_win32yank(
    deps: &HashMap<String, String>,
    downloads_dir: &Path,
    build_src_dir: &Path,
    deps_prefix: &Path,
) {
    if !cfg!(target_os = "windows") {
        return;
    }
    let src_dir = build_src_dir.join("win32yank");
    download_and_extract(deps, "win32yank_x86_64", downloads_dir, &src_dir, true);
    let bin_dir = deps_prefix.join("bin");
    fs::create_dir_all(&bin_dir).unwrap();
    fs::copy(src_dir.join("win32yank.exe"), bin_dir.join("win32yank.exe"))
        .expect("failed to copy win32yank.exe");
}

pub fn deps_are_present(deps_prefix: &Path, prefer_lua: bool) -> bool {
    let lib_dir = deps_prefix.join("lib");
    let parser_dir = lib_dir.join("nvim").join("parser");
    let ext = if cfg!(target_os = "windows") {
        "dll"
    } else {
        "so"
    };
    let required_libs: &[&str] = if cfg!(target_os = "windows") {
        &["libuv.lib", "lua51.lib", "luv.lib", "tree-sitter.lib"]
    } else if prefer_lua {
        &["libuv.a", "liblua.a", "libluv.a", "libtree-sitter.a"]
    } else {
        &["libuv.a", "libluajit-5.1.a", "libluv.a", "libtree-sitter.a"]
    };
    for lib in required_libs {
        if !lib_dir.join(lib).exists() {
            return false;
        }
    }
    for lang in [
        "c",
        "diff",
        "lua",
        "vim",
        "vimdoc",
        "query",
        "markdown",
        "markdown_inline",
    ] {
        if !parser_dir.join(format!("{lang}.{ext}")).exists() {
            return false;
        }
    }
    if cfg!(target_os = "windows") {
        let bin_dir = deps_prefix.join("bin");
        if (!prefer_lua && !bin_dir.join("lua51.dll").exists())
            || !bin_dir.join("win32yank.exe").exists()
        {
            return false;
        }
    }
    true
}

pub fn ensure_deps(manifest_dir: &Path, deps_prefix: &Path, prefer_lua: bool, force: bool) {
    if matches!(
        env::var("USE_BUNDLED").as_deref(),
        Ok("0" | "OFF" | "off" | "FALSE" | "false")
    ) {
        return;
    }

    let deps_txt_path = manifest_dir.join("deps.txt");
    if !deps_txt_path.exists() {
        return;
    }
    let flags = NativeFlags::from_env(|key| env::var(key).ok())
        .unwrap_or_else(|error| panic!("invalid bundled dependency flags: {error}"));
    let c_env = CompilerEnv::detect();
    let cc = if cfg!(target_os = "windows") {
        "cl.exe".to_string()
    } else {
        env::var("CC").unwrap_or_else(|_| "cc".to_string())
    };
    let ar = if cfg!(target_os = "windows") {
        "lib.exe".to_string()
    } else {
        env::var("AR").unwrap_or_else(|_| "ar".to_string())
    };
    let is_cross_build = match (env::var_os("HOST"), env::var_os("TARGET")) {
        (Some(host), Some(target)) => host != target,
        _ => false,
    };
    let explicit_ghostty = env::var_os("GHOSTTY_VT_LIB_DIR").is_some();
    let zig_tool = (!explicit_ghostty && !is_cross_build)
        .then(detect_zig_017)
        .flatten();
    let bundle_ghostty =
        !explicit_ghostty && !is_cross_build && (zig_tool.is_some() || !pkg_config_has_ghostty());

    let mut tools = vec![c_env.tool_identity(&cc), c_env.tool_identity(&ar)];
    if let Some((ref zig_path, ref zig_version)) = zig_tool {
        tools.push(format!("zig:{}:{zig_version}", zig_path.display()));
    } else if bundle_ghostty {
        tools.push("zig:missing".into());
    } else {
        tools.push("ghostty:external".into());
    }
    if !cfg!(target_os = "windows") {
        for linker in configured_linkers(&flags, prefer_lua, |key| env::var(key).ok())
            .unwrap_or_else(|error| panic!("invalid native linker flags: {error}"))
        {
            tools.push(c_env.tool_identity(&linker));
        }
    }
    if let Some(native) = c_env.native_target_identity(&cc, &flags) {
        tools.push(native);
    }
    let mut inputs: Vec<_> = BUILD_ENV_VARS
        .iter()
        // Cargo and xtask can have different PATHs. Hash the resolved tools,
        // not unrelated directories, so both callers share a valid cache.
        .filter(|&&key| key != "PATH" && key != "DEPS_PREFIX")
        .map(|key| {
            let value = c_env
                .vars
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case(key))
                .map(|(_, value)| value.clone())
                .or_else(|| env::var(key).ok());
            (key.to_string(), value)
        })
        .collect();
    // LuaJIT embeds PREFIX in its search paths. A copied cache must not retain
    // the previous installation's paths, even when the environment is unset.
    inputs.push((
        "DEPS_PREFIX".into(),
        Some(deps_prefix.to_string_lossy().into_owned()),
    ));
    let deps_sha = sha256_file(&deps_txt_path).expect("failed to hash deps.txt");
    let builder_sha = sha256_reader(include_bytes!("deps_build.rs").as_slice())
        .expect("hashing bytes cannot fail");
    let stamp_expected = deps_stamp(&deps_sha, &builder_sha, prefer_lua, &inputs, &tools);
    let stamp_path = deps_prefix.join(".deps-stamp");
    let existing = fs::read_to_string(&stamp_path).ok();

    let ghostty_ok = !bundle_ghostty || ghostty_is_present(deps_prefix);
    if !force
        && deps_are_present(deps_prefix, prefer_lua)
        && ghostty_ok
        && stamp_matches(existing.as_deref(), &stamp_expected)
    {
        return;
    }
    // A failed rebuild can partially replace libraries. Do not leave a stamp
    // that would accept this mixed set when flags are later reverted.
    match fs::remove_file(&stamp_path) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => panic!("failed to invalidate dependency stamp: {error}"),
    }

    let deps = parse_deps_txt(manifest_dir);
    let deps_root = deps_prefix
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| manifest_dir.join(".deps"));
    let build_dir = deps_root.join("build");
    let downloads_dir = build_dir.join("downloads");
    let build_src_dir = build_dir.join("src");
    fs::create_dir_all(&downloads_dir).expect("failed to create downloads_dir");
    fs::create_dir_all(&build_src_dir).expect("failed to create build_src_dir");
    fs::create_dir_all(deps_prefix).expect("failed to create deps_prefix");

    build_libuv(
        &c_env.with_flags(flags.for_group("LIBUV")),
        &deps,
        &downloads_dir,
        &build_src_dir,
        deps_prefix,
    );
    if prefer_lua {
        build_lua(
            &c_env.with_flags(flags.for_group("LUA")),
            &deps,
            &downloads_dir,
            &build_src_dir,
            deps_prefix,
        );
    } else {
        build_luajit(
            &c_env.with_flags(flags.for_group("LUAJIT")),
            &deps,
            &downloads_dir,
            &build_src_dir,
            deps_prefix,
        );
    }
    build_luv(
        &c_env.with_flags(flags.for_group("LUV")),
        &deps,
        &downloads_dir,
        &build_src_dir,
        deps_prefix,
        prefer_lua,
    );
    build_treesitter(
        &c_env.with_flags(flags.for_group("TREESITTER")),
        &deps,
        &downloads_dir,
        &build_src_dir,
        deps_prefix,
    );
    build_treesitter_parsers(
        &c_env.with_flags(flags.for_group("PARSERS")),
        &deps,
        &downloads_dir,
        &build_src_dir,
        deps_prefix,
    );
    build_win32yank(&deps, &downloads_dir, &build_src_dir, deps_prefix);
    if bundle_ghostty {
        let (zig_path, zig_version) = zig_tool.unwrap_or_else(|| {
            panic!(
                "Zig 0.17.x is required to build bundled libghostty-vt from deps.txt \
                 (install Zig 0.17.x, set ZIG=/path/to/zig, install system libghostty-vt >= 1.1.0, \
                 or set GHOSTTY_VT_LIB_DIR)"
            )
        });
        build_ghostty_vt(
            &zig_path,
            &zig_version,
            &deps,
            &downloads_dir,
            &build_src_dir,
            deps_prefix,
        );
    }

    fs::write(&stamp_path, &stamp_expected).expect("failed to write dependency stamp");
}

#[cfg(test)]
mod native_flags_tests {
    use super::*;

    #[test]
    fn default_flags_leave_every_dependency_unchanged() {
        let flags = NativeFlags::from_env(|_| None).unwrap();
        for group in FLAG_GROUPS {
            assert!(flags.for_group(group).is_empty());
        }
    }

    #[test]
    fn group_flags_follow_common_flags_without_affecting_other_groups() {
        let flags = NativeFlags::from_env(|key| match key {
            "NERO_DEPS_CFLAGS" => Some("-O3 -march=native".into()),
            "NERO_DEPS_LUAJIT_CFLAGS" => Some("-O2".into()),
            "NERO_DEPS_PARSERS_CFLAGS" => Some("-mtune=generic".into()),
            // Ambient CFLAGS must not silently change scoped native builds.
            "CFLAGS" => Some("-Ofast".into()),
            _ => None,
        })
        .unwrap();
        assert_eq!(flags.for_group("LUAJIT"), ["-O3", "-march=native", "-O2"]);
        assert_eq!(flags.for_group("LIBUV"), ["-O3", "-march=native"]);
        assert_eq!(
            flags.for_group("PARSERS"),
            ["-O3", "-march=native", "-mtune=generic"]
        );
    }

    #[test]
    fn compiler_flags_support_quoting_without_shell_expansion() {
        assert_eq!(
            parse_cflags(
                r#"-O3 '-DNAME="two words"' "-IC:\Program Files\SDK" escaped\ space '$HOME'"#
            )
            .unwrap(),
            [
                "-O3",
                "-DNAME=\"two words\"",
                "-IC:\\Program Files\\SDK",
                "escaped space",
                "$HOME"
            ]
        );
        assert_eq!(parse_cflags("'' \"\"").unwrap(), ["", ""]);
        assert!(parse_cflags("-O3 '").is_err());
        assert!(parse_cflags("-O3 \\").is_err());
        assert!(
            NativeFlags::from_env(|key| (key == "NERO_DEPS_LUV_CFLAGS").then(|| "'".into()))
                .unwrap_err()
                .contains("NERO_DEPS_LUV_CFLAGS")
        );
    }

    #[test]
    fn luajit_flags_are_quoted_for_make_and_shell() {
        assert_eq!(
            make_cflags(&["-O3".into(), "-DNAME=a'b $value".into()]),
            "'-O3' '-DNAME=a'\\''b $$value'"
        );
    }

    #[test]
    fn native_stamp_covers_every_rebuild_input() {
        let base: Vec<_> = BUILD_ENV_VARS
            .iter()
            .filter(|&&key| key != "PATH")
            .map(|key| (key.to_string(), None))
            .collect();
        let tools = vec!["cc:/usr/bin/gcc:version1".into(), "ar:version1".into()];
        let expected = deps_stamp("sources", "builder", false, &base, &tools);
        assert_ne!(
            expected,
            deps_stamp("new sources", "builder", false, &base, &tools)
        );
        assert_ne!(
            expected,
            deps_stamp("sources", "new builder", false, &base, &tools)
        );
        assert_ne!(
            expected,
            deps_stamp("sources", "builder", true, &base, &tools)
        );
        for key in BUILD_ENV_VARS.iter().filter(|&&key| key != "PATH") {
            let mut changed = base.clone();
            changed.iter_mut().find(|(name, _)| name == key).unwrap().1 = Some("changed".into());
            assert_ne!(
                expected,
                deps_stamp("sources", "builder", false, &changed, &tools)
            );
        }
        let new_tools = vec!["cc:/usr/bin/clang:version2".into(), "ar:version1".into()];
        assert_ne!(
            expected,
            deps_stamp("sources", "builder", false, &base, &new_tools)
        );
        let mut empty = base.clone();
        empty
            .iter_mut()
            .find(|(name, _)| name == "NERO_DEPS_CFLAGS")
            .unwrap()
            .1 = Some(String::new());
        assert_ne!(
            expected,
            deps_stamp("sources", "builder", false, &empty, &tools)
        );
        assert_eq!(
            expected,
            deps_stamp("sources", "builder", false, &base, &tools)
        );
    }

    #[test]
    fn missing_old_or_failed_build_stamps_are_never_adopted() {
        assert!(!stamp_matches(None, "v2:new"));
        assert!(!stamp_matches(
            Some("old:prefer_lua=false:os=linux"),
            "v2:new"
        ));
        assert!(!stamp_matches(Some("v2:previous-flags"), "v2:new"));
        assert!(stamp_matches(Some("v2:new\n"), "v2:new"));
    }

    #[test]
    fn luajit_archiver_is_explicit_only_when_configured() {
        assert_eq!(luajit_archiver_override(None), None);
        assert_eq!(
            luajit_archiver_override(Some("llvm-ar".into())),
            Some("TARGET_AR='llvm-ar' rcus".into())
        );
        assert_eq!(
            luajit_archiver_override(Some("/tools/LLVM SDK/llvm-ar".into())),
            Some("TARGET_AR='/tools/LLVM SDK/llvm-ar' rcus".into())
        );
    }

    #[test]
    fn native_linker_selection_honors_overrides_and_deduplicates_tools() {
        let flags = NativeFlags::from_env(|key| match key {
            "NERO_DEPS_CFLAGS" => Some("-O3 -flto=thin -fuse-ld=gold".into()),
            "NERO_DEPS_PARSERS_CFLAGS" => Some("-fuse-ld=lld".into()),
            _ => None,
        })
        .unwrap();
        let linkers = configured_linkers(&flags, false, |key| match key {
            "TARGET_FLAGS" => Some("-fuse-ld=gold".into()),
            "TARGET_LDFLAGS" | "TARGET_SHLDFLAGS" => Some("-flto=thin -fuse-ld=lld".into()),
            _ => None,
        })
        .unwrap();
        assert_eq!(linkers, ["ld.lld"]);
        assert_eq!(
            selected_linker(&["-fuse-ld=bfd".into()]),
            Some("ld.bfd".into())
        );
        assert_eq!(
            selected_linker(&["-fuse-ld=/tools/ld.lld".into()]),
            Some("/tools/ld.lld".into())
        );
    }

    #[test]
    fn unset_linkers_preserve_defaults_and_puc_lua_ignores_luajit_links() {
        let flags = NativeFlags::from_env(|_| None).unwrap();
        assert!(
            configured_linkers(&flags, false, |_| None)
                .unwrap()
                .is_empty()
        );
        assert!(
            configured_linkers(&flags, true, |_| Some("-fuse-ld=nonexistent".into()))
                .unwrap()
                .is_empty()
        );
        assert!(
            configured_linkers(&flags, false, |key| (key == "TARGET_LDFLAGS")
                .then(|| "'".into()))
            .unwrap_err()
            .contains("TARGET_LDFLAGS")
        );
    }

    #[test]
    fn cache_key_changes_when_selected_linker_changes() {
        let first = ["clang:23".into(), "llvm-ar:23".into(), "ld.lld:23.1".into()];
        let second = ["clang:23".into(), "llvm-ar:23".into(), "ld.lld:23.2".into()];
        assert_ne!(
            deps_stamp("deps", "builder", false, &[], &first),
            deps_stamp("deps", "builder", false, &[], &second)
        );
    }

    #[test]
    fn cache_keys_cannot_alias_delimiter_containing_inputs() {
        let first = vec![("CC".into(), Some("gcc:AR=clang".into()))];
        let second = vec![
            ("CC".into(), Some("gcc".into())),
            ("AR".into(), Some("clang".into())),
        ];
        assert_ne!(
            deps_stamp("deps", "build", false, &first, &[]),
            deps_stamp("deps", "build", false, &second, &[])
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = env::temp_dir().join(format!("nero-lua-{}-{nonce}", std::process::id()));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[test]
    fn staging_tracks_luajit_puc_luajit_transitions() {
        let temp = TempDir::new();
        let src = temp.0.join("source");
        let dst = temp.0.join("staged");
        fs::create_dir(&src).unwrap();
        fs::create_dir(&dst).unwrap();
        let source_dll = src.join("lua51.dll");
        let staged_dll = dst.join("lua51.dll");
        fs::write(&source_dll, b"LuaJIT").unwrap();
        stage_lua_dll(&src, &dst).unwrap();
        assert_eq!(fs::read(&staged_dll).unwrap(), b"LuaJIT");

        fs::remove_file(&source_dll).unwrap();
        stage_lua_dll(&src, &dst).unwrap();
        assert!(!staged_dll.exists());
        stage_lua_dll(&src, &dst).unwrap();

        fs::write(&source_dll, b"new LuaJIT").unwrap();
        stage_lua_dll(&src, &dst).unwrap();
        assert_eq!(fs::read(&staged_dll).unwrap(), b"new LuaJIT");

        fs::remove_file(&source_dll).unwrap();
        fs::create_dir(&source_dll).unwrap();
        assert!(stage_lua_dll(&src, &dst).is_err());
        assert_eq!(fs::read(&staged_dll).unwrap(), b"new LuaJIT");
    }

    #[test]
    fn staging_supports_both_cargo_output_layouts() {
        for modern in [false, true] {
            let temp = TempDir::new();
            let src = temp.0.join("source");
            let profile = temp.0.join("debug");
            let build = profile.join("build");
            let out = if modern {
                build.join("nero").join("hash").join("out")
            } else {
                build.join("nero-hash").join("out")
            };
            let deps = profile.join("deps");
            fs::create_dir(&src).unwrap();
            fs::create_dir_all(&out).unwrap();
            if !modern {
                fs::create_dir(&deps).unwrap();
            }
            let dll = src.join("lua51.dll");
            fs::write(&dll, b"LuaJIT").unwrap();
            stage_cargo_lua_dll(&src, &out).unwrap();
            for dir in [&profile, &out] {
                assert_eq!(fs::read(dir.join("lua51.dll")).unwrap(), b"LuaJIT");
            }
            assert_eq!(deps.join("lua51.dll").exists(), !modern);
            assert_eq!(deps.exists(), !modern);

            fs::remove_file(dll).unwrap();
            stage_cargo_lua_dll(&src, &out).unwrap();
            for dir in [&profile, &out, &deps] {
                assert!(!dir.join("lua51.dll").exists());
            }
        }
    }

    #[cfg(windows)]
    #[test]
    fn static_puc_dependencies_do_not_require_a_luajit_dll() {
        let temp = TempDir::new();
        let lib = temp.0.join("lib");
        let parsers = lib.join("nvim").join("parser");
        let bin = temp.0.join("bin");
        fs::create_dir_all(&parsers).unwrap();
        fs::create_dir(&bin).unwrap();
        for name in ["libuv.lib", "lua51.lib", "luv.lib", "tree-sitter.lib"] {
            fs::write(lib.join(name), b"").unwrap();
        }
        for name in [
            "c",
            "diff",
            "lua",
            "vim",
            "vimdoc",
            "query",
            "markdown",
            "markdown_inline",
        ] {
            fs::write(parsers.join(format!("{name}.dll")), b"").unwrap();
        }
        fs::write(bin.join("win32yank.exe"), b"").unwrap();
        assert!(deps_are_present(&temp.0, true));
        assert!(!deps_are_present(&temp.0, false));
        fs::write(bin.join("lua51.dll"), b"").unwrap();
        assert!(deps_are_present(&temp.0, false));
    }
}
