use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

#[path = "src/branding.rs"]
mod branding;
use branding::{DISPLAY_NAME, EXECUTABLE_NAME};

#[path = "src/deps_build.rs"]
mod deps_build;

const BUILTIN_LUA_MODULES: [(&str, &str, &str); 35] = [
    (
        "vim._init_packages",
        "@vim/_init_packages",
        "runtime/lua/vim/_init_packages.lua",
    ),
    ("vim.inspect", "@vim/inspect", "runtime/lua/vim/inspect.lua"),
    (
        "vim.filetype",
        "@vim/filetype",
        "runtime/lua/vim/filetype.lua",
    ),
    ("vim.fs", "@vim/fs", "runtime/lua/vim/fs.lua"),
    ("vim.F", "@vim/F", "runtime/lua/vim/F.lua"),
    ("vim.keymap", "vim/keymap", "runtime/lua/vim/keymap.lua"),
    ("vim.loader", "@vim/loader", "runtime/lua/vim/loader.lua"),
    ("vim.text", "@vim/text", "runtime/lua/vim/text.lua"),
    ("vim.tty", "@vim/tty", "runtime/lua/vim/tty.lua"),
    ("vim.uri", "@vim/uri", "runtime/lua/vim/uri.lua"),
    (
        "vim._core.cmdwin",
        "@vim/_core/cmdwin",
        "runtime/lua/vim/_core/cmdwin.lua",
    ),
    (
        "vim._core.defaults",
        "@vim/_core/defaults",
        "runtime/lua/vim/_core/defaults.lua",
    ),
    (
        "vim._core.editor",
        "vim/_core/editor",
        "runtime/lua/vim/_core/editor.lua",
    ),
    (
        "vim._core.ex_cmd",
        "@vim/_core/ex_cmd",
        "runtime/lua/vim/_core/ex_cmd.lua",
    ),
    (
        "vim._core.exmode",
        "@vim/_core/exmode",
        "runtime/lua/vim/_core/exmode.lua",
    ),
    (
        "vim._core.exrc",
        "@vim/_core/exrc",
        "runtime/lua/vim/_core/exrc.lua",
    ),
    (
        "vim._core.help",
        "@vim/_core/help",
        "runtime/lua/vim/_core/help.lua",
    ),
    (
        "vim._core.log",
        "@vim/_core/log",
        "runtime/lua/vim/_core/log.lua",
    ),
    (
        "vim._core.marks",
        "@vim/_core/marks",
        "runtime/lua/vim/_core/marks.lua",
    ),
    (
        "vim._core.mcursor",
        "@vim/_core/mcursor",
        "runtime/lua/vim/_core/mcursor.lua",
    ),
    (
        "vim._core.options",
        "vim/_core/options",
        "runtime/lua/vim/_core/options.lua",
    ),
    (
        "vim._core.proc",
        "@vim/_core/proc",
        "runtime/lua/vim/_core/proc.lua",
    ),
    (
        "vim._core.server",
        "@vim/_core/server",
        "runtime/lua/vim/_core/server.lua",
    ),
    (
        "vim._core.shared",
        "@vim/_core/shared",
        "runtime/lua/vim/_core/shared.lua",
    ),
    (
        "vim._core.spell",
        "@vim/_core/spell",
        "runtime/lua/vim/_core/spell.lua",
    ),
    (
        "vim._core.stringbuffer",
        "@vim/_core/stringbuffer",
        "runtime/lua/vim/_core/stringbuffer.lua",
    ),
    (
        "vim._core.swapfile",
        "@vim/_core/swapfile",
        "runtime/lua/vim/_core/swapfile.lua",
    ),
    (
        "vim._core.system",
        "@vim/_core/system",
        "runtime/lua/vim/_core/system.lua",
    ),
    (
        "vim._core.table",
        "@vim/_core/table",
        "runtime/lua/vim/_core/table.lua",
    ),
    (
        "vim._core.tag",
        "@vim/_core/tag",
        "runtime/lua/vim/_core/tag.lua",
    ),
    (
        "vim._core.time",
        "@vim/_core/time",
        "runtime/lua/vim/_core/time.lua",
    ),
    (
        "vim._core.ui",
        "@vim/_core/ui",
        "runtime/lua/vim/_core/ui.lua",
    ),
    (
        "vim._core.ui2",
        "@vim/_core/ui2",
        "runtime/lua/vim/_core/ui2.lua",
    ),
    (
        "vim._core.util",
        "@vim/_core/util",
        "runtime/lua/vim/_core/util.lua",
    ),
    (
        "vim._core.vimfn",
        "@vim/_core/vimfn",
        "runtime/lua/vim/_core/vimfn.lua",
    ),
];

fn generate_builtin_lua_modules(
    manifest_dir: &std::path::Path,
    deps_prefix: &std::path::Path,
    target_os: &str,
    prefer_lua: bool,
) {
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR not set"));
    let blob_dir = out_dir.join("lua_blobs");
    std::fs::create_dir_all(&blob_dir).expect("failed to create lua_blobs dir");

    let mut normalized_sources = Vec::with_capacity(BUILTIN_LUA_MODULES.len());
    for (idx, (_, _, rel_path)) in BUILTIN_LUA_MODULES.iter().enumerate() {
        println!("cargo:rerun-if-changed={rel_path}");
        let src_path = manifest_dir.join(rel_path);
        let raw = std::fs::read(&src_path)
            .unwrap_or_else(|e| panic!("failed to read {}: {e}", src_path.display()));
        let mut norm = Vec::with_capacity(raw.len());
        for i in 0..raw.len() {
            if raw[i] == b'\r' && raw.get(i + 1) == Some(&b'\n') {
                continue;
            }
            norm.push(raw[i]);
        }
        let norm_path = blob_dir.join(format!("mod_{idx}.src.lua"));
        std::fs::write(&norm_path, &norm)
            .unwrap_or_else(|e| panic!("failed to write {}: {e}", norm_path.display()));
        normalized_sources.push((norm_path, norm));
    }

    let luajit_bin = deps_prefix.join("bin").join(if target_os == "windows" {
        "luajit.exe"
    } else {
        "luajit"
    });
    let compile_bytecode = !prefer_lua && luajit_bin.is_file();

    if compile_bytecode {
        let lua_script = concat!(
            "for i = 1, #arg, 3 do ",
            "local src_path, chunk_name, dst_path = arg[i], arg[i + 1], arg[i + 2]; ",
            "local f = assert(io.open(src_path, 'rb')); ",
            "local src = f:read('*a'); ",
            "f:close(); ",
            "local fn = assert((loadstring or load)(src, chunk_name)); ",
            "local bc = string.dump(fn, false); ",
            "local out = assert(io.open(dst_path, 'wb')); ",
            "out:write(bc); ",
            "out:close(); ",
            "end"
        );
        let compile_script_path = blob_dir.join("compile.lua");
        std::fs::write(&compile_script_path, lua_script)
            .unwrap_or_else(|e| panic!("failed to write {}: {e}", compile_script_path.display()));
        let mut cmd = Command::new(&luajit_bin);
        cmd.arg(&compile_script_path);
        for (idx, (_, chunk_name, _)) in BUILTIN_LUA_MODULES.iter().enumerate() {
            let (ref norm_path, _) = normalized_sources[idx];
            let dst_path = blob_dir.join(format!("mod_{idx}.bin"));
            cmd.arg(norm_path).arg(chunk_name).arg(dst_path);
        }
        let status = cmd
            .status()
            .unwrap_or_else(|e| panic!("failed to run {}: {e}", luajit_bin.display()));
        assert!(
            status.success(),
            "luajit bytecode precompilation failed: {status}"
        );

        for idx in 0..BUILTIN_LUA_MODULES.len() {
            let dst_path = blob_dir.join(format!("mod_{idx}.bin"));
            let bc = std::fs::read(&dst_path)
                .unwrap_or_else(|e| panic!("failed to read {}: {e}", dst_path.display()));
            assert!(
                bc.starts_with(b"\x1bLJ"),
                "expected LuaJIT bytecode header in {}",
                dst_path.display()
            );
        }
    } else {
        for (idx, (_, norm)) in normalized_sources.iter().enumerate() {
            let dst_path = blob_dir.join(format!("mod_{idx}.bin"));
            std::fs::write(&dst_path, norm)
                .unwrap_or_else(|e| panic!("failed to write {}: {e}", dst_path.display()));
        }
    }

    let mut rs = String::from(
        "// NB: vim._init_packages and vim.inspect must be first and second respectively,\n\
         // otherwise --luamod-dev won't work properly.\n\
         const BUILTIN_MODULES: [BuiltinModule; 35] = [\n",
    );
    for (idx, (name, chunk_name, _)) in BUILTIN_LUA_MODULES.iter().enumerate() {
        use std::fmt::Write;
        let _ = writeln!(
            rs,
            "    BuiltinModule {{\n        name: c\"{name}\",\n        chunk_name: c\"{chunk_name}\",\n        data: include_bytes!(concat!(env!(\"OUT_DIR\"), \"/lua_blobs/mod_{idx}.bin\")),\n    }},"
        );
    }
    rs.push_str("];\n");
    let rs_path = out_dir.join("builtin_modules.rs");
    std::fs::write(&rs_path, rs)
        .unwrap_or_else(|e| panic!("failed to write {}: {e}", rs_path.display()));
}

fn parse_nvim_metadata(cargo_toml: &str, key: &str) -> Option<String> {
    let mut in_meta = false;
    for line in cargo_toml.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_meta = trimmed == "[package.metadata.nvim]";
            continue;
        }
        if in_meta
            && let Some((k, v)) = trimmed.split_once('=')
            && k.trim() == key
        {
            return Some(v.trim().trim_matches('"').to_string());
        }
    }
    None
}

fn link_ghostty_vt(target_os: &str, deps_prefix: &Path) {
    for name in [
        "GHOSTTY_VT_LIB_DIR",
        "NERO_GHOSTTY_LINK_KIND",
        "PKG_CONFIG",
        "PKG_CONFIG_PATH",
        "PKG_CONFIG_LIBDIR",
        "PKG_CONFIG_SYSROOT_DIR",
    ] {
        println!("cargo:rerun-if-env-changed={name}");
    }

    let static_file = if target_os == "windows" {
        "ghostty-vt-static.lib"
    } else {
        "libghostty-vt.a"
    };
    let static_lib_name = if target_os == "windows" {
        "ghostty-vt-static"
    } else {
        "ghostty-vt"
    };
    let shared_file = match target_os {
        "windows" => "ghostty-vt.lib",
        "macos" => "libghostty-vt.dylib",
        _ => "libghostty-vt.so",
    };

    let requested_kind = env::var("NERO_GHOSTTY_LINK_KIND").ok();
    if let Some(ref kind) = requested_kind {
        assert!(
            matches!(kind.as_str(), "static" | "dynamic"),
            "NERO_GHOSTTY_LINK_KIND must be 'static' or 'dynamic', got {kind:?}"
        );
    }

    let (lib_dir, is_static) = if let Some(path) = env::var_os("GHOSTTY_VT_LIB_DIR") {
        let dir = PathBuf::from(path);
        let dir = dir.canonicalize().unwrap_or_else(|err| {
            panic!("invalid libghostty-vt directory {}: {err}", dir.display())
        });
        let has_static = dir.join(static_file).is_file();
        let has_shared = dir.join(shared_file).is_file();
        let is_ghostty_deps = dir
            .parent()
            .is_some_and(|p| p.join("ghostty-build.json").is_file());
        let use_static = match requested_kind.as_deref() {
            Some("static") => true,
            Some("dynamic") => false,
            _ => has_static && (is_ghostty_deps || !has_shared),
        };
        (dir, use_static)
    } else {
        assert_eq!(
            env::var_os("HOST"),
            env::var_os("TARGET"),
            "cross-compiling requires GHOSTTY_VT_LIB_DIR \
             pointing to the target's libghostty-vt library directory"
        );
        let bundled_lib = deps_prefix.join("lib");
        if requested_kind.as_deref() != Some("dynamic") && bundled_lib.join(static_file).is_file() {
            let dir = bundled_lib.canonicalize().unwrap_or(bundled_lib);
            (dir, true)
        } else {
            assert!(
                requested_kind.as_deref() != Some("static"),
                "NERO_GHOSTTY_LINK_KIND=static requested, but {} was not found in {}; \
                 run `cargo xtask deps` with Zig 0.17.x or set GHOSTTY_VT_LIB_DIR",
                static_file,
                bundled_lib.display()
            );
            let pkg_config = env::var_os("PKG_CONFIG").unwrap_or_else(|| "pkg-config".into());
            let output = Command::new(pkg_config)
                .args(["--variable=libdir", "libghostty-vt"])
                .output()
                .unwrap_or_else(|err| {
                    panic!(
                        "Nero requires bundled or external libghostty-vt (>= 1.1.0): \
                         {} not found in {} and pkg-config could not run ({err}); \
                         install Zig 0.17.x for bundled builds or set GHOSTTY_VT_LIB_DIR",
                        static_file,
                        bundled_lib.display()
                    )
                });
            assert!(
                output.status.success() && !output.stdout.is_empty(),
                "Nero requires bundled or external libghostty-vt (>= 1.1.0); \
                 install Zig 0.17.x for bundled static builds, install system libghostty-vt, \
                 or set GHOSTTY_VT_LIB_DIR. {}",
                String::from_utf8_lossy(&output.stderr).trim()
            );
            let dir = PathBuf::from(
                String::from_utf8(output.stdout)
                    .expect("pkg-config libdir is UTF-8")
                    .trim(),
            );
            let dir = dir.canonicalize().unwrap_or_else(|err| {
                panic!("invalid libghostty-vt directory {}: {err}", dir.display())
            });
            (dir, false)
        }
    };

    let library = if is_static { static_file } else { shared_file };
    assert!(
        lib_dir.join(library).is_file(),
        "Nero needs {} in {}; run `cargo xtask deps` with Zig 0.17.x, \
         install the libghostty-vt development package, or set GHOSTTY_VT_LIB_DIR",
        library,
        lib_dir.display()
    );
    let lib_dir_str = lib_dir
        .to_str()
        .expect("libghostty-vt directory must be UTF-8");
    assert!(
        !lib_dir_str.contains(['\r', '\n']),
        "invalid libghostty-vt directory"
    );
    let link_kind = if is_static { "static" } else { "dynamic" };
    println!("cargo:rustc-link-search=native={lib_dir_str}");
    if is_static {
        println!("cargo:rustc-link-lib=static={static_lib_name}");
    } else {
        println!("cargo:rustc-link-lib=dylib=ghostty-vt");
    }
    println!("cargo:rustc-env=NERO_GHOSTTY_LINK_KIND={link_kind}");
    println!("cargo:rustc-env=NERO_GHOSTTY_LINK_DIR={lib_dir_str}");
    println!("cargo:rerun-if-changed={lib_dir_str}/{library}");
    if !is_static && target_os != "windows" {
        // An installed private copy takes precedence over the build-time fallback.
        let relative = if target_os == "macos" {
            "@loader_path/../lib/nero"
        } else {
            "$ORIGIN/../lib/nero"
        };
        for arg in ["-Xlinker", "-rpath", "-Xlinker", relative] {
            println!("cargo:rustc-link-arg={arg}");
        }
        // Separate linker arguments preserve spaces and commas in a user-supplied path.
        for arg in ["-Xlinker", "-rpath", "-Xlinker", lib_dir_str] {
            println!("cargo:rustc-link-arg={arg}");
        }
    }
}

fn main() {
    println!("cargo:rerun-if-changed=Cargo.toml");
    println!("cargo:rerun-if-changed=deps.txt");
    println!("cargo:rerun-if-changed=src/deps_build.rs");
    for env_var in deps_build::BUILD_ENV_VARS {
        println!("cargo:rerun-if-env-changed={env_var}");
    }
    for env_var in [
        "DEPS_PREFIX",
        "NVIM_VERSION_MAJOR",
        "NVIM_VERSION_MINOR",
        "NVIM_VERSION_PATCH",
        "NVIM_VERSION_PRERELEASE",
        "NVIM_API_LEVEL",
        "NVIM_API_LEVEL_COMPAT",
        "NVIM_API_PRERELEASE",
        "NVIM_VERSION_LONG",
        "NVIM_VERSION_BUILD",
        "NVIM_BUILD_TYPE",
        "NVIM_VERSION_CFLAGS",
        "NVIM_DEFAULT_VIM_DIR",
        "NVIM_DEFAULT_VIMRUNTIME_DIR",
        "NVIM_DEFAULT_LIB_DIR",
        "NVIM_EXITFREE",
        "NVIM_HAVE_UNIBILIUM",
        "NVIM_HAVE_LIBINTL",
    ] {
        println!("cargo:rerun-if-env-changed={env_var}");
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    println!("cargo:rerun-if-changed=MAINTAIN.md");
    let maintain = std::fs::read_to_string(manifest_dir.join("MAINTAIN.md")).unwrap();
    let upstream = maintain
        .lines()
        .find(|line| line.contains("**Last synced upstream commit**:"))
        .and_then(|line| line.split('`').nth(1))
        .expect("MAINTAIN.md must record the Neovim baseline");
    println!("cargo:rustc-env=NERO_NEOVIM_BASELINE={upstream}");
    for key in ["PROFILE", "TARGET", "OPT_LEVEL"] {
        println!("cargo:rustc-env=NERO_{key}={}", env::var(key).unwrap());
    }
    let git_output = |args: &[&str]| {
        Command::new("git")
            .current_dir(&manifest_dir)
            .args(args)
            .output()
            .ok()
            .filter(|out| out.status.success())
            .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned())
    };
    println!(
        "cargo:rustc-env=NERO_COMMIT={}",
        git_output(&["rev-parse", "HEAD"]).unwrap_or_else(|| "unknown".into())
    );
    println!(
        "cargo:rustc-env=NERO_SOURCE_DIRTY={}",
        git_output(&["status", "--porcelain", "--untracked-files=normal"])
            .map(|s| (!s.is_empty()).to_string())
            .unwrap_or_else(|| "unknown".into())
    );
    for file in ["HEAD", "index", "packed-refs"] {
        if let Some(path) = git_output(&["rev-parse", "--git-path", file]) {
            println!("cargo:rerun-if-changed={path}");
        }
    }
    let rustc = Command::new(env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
        .arg("--version")
        .output()
        .expect("rustc version");
    println!(
        "cargo:rustc-env=NERO_RUSTC={}",
        String::from_utf8_lossy(&rustc.stdout).trim()
    );
    let git_dir = manifest_dir.join(".git");
    if git_dir.is_dir() {
        let head_path = git_dir.join("HEAD");
        if head_path.exists() {
            println!("cargo:rerun-if-changed=.git/HEAD");
            if let Ok(head) = std::fs::read_to_string(&head_path)
                && let Some(ref_rel) = head.trim().strip_prefix("ref: ")
                && git_dir.join(ref_rel).exists()
            {
                println!("cargo:rerun-if-changed=.git/{ref_rel}");
            }
        }
        if git_dir.join("packed-refs").exists() {
            println!("cargo:rerun-if-changed=.git/packed-refs");
        }
    }
    let cargo_toml = std::fs::read_to_string(manifest_dir.join("Cargo.toml"))
        .unwrap_or_else(|err| panic!("failed to read Cargo.toml: {err}"));

    let ver_major = env::var("NVIM_VERSION_MAJOR")
        .or_else(|_| env::var("CARGO_PKG_VERSION_MAJOR"))
        .expect("Cargo sets CARGO_PKG_VERSION_MAJOR");
    let ver_minor = env::var("NVIM_VERSION_MINOR")
        .or_else(|_| env::var("CARGO_PKG_VERSION_MINOR"))
        .expect("Cargo sets CARGO_PKG_VERSION_MINOR");
    let ver_patch = env::var("NVIM_VERSION_PATCH")
        .or_else(|_| env::var("CARGO_PKG_VERSION_PATCH"))
        .expect("Cargo sets CARGO_PKG_VERSION_PATCH");
    let pkg_pre = env::var("CARGO_PKG_VERSION_PRE").unwrap_or_default();
    let ver_prerelease = env::var("NVIM_VERSION_PRERELEASE").unwrap_or_else(|_| {
        if pkg_pre.is_empty() {
            String::new()
        } else {
            format!("-{pkg_pre}")
        }
    });
    let api_level = env::var("NVIM_API_LEVEL").unwrap_or_else(|_| {
        match parse_nvim_metadata(&cargo_toml, "api_level") {
            Some(level) if !level.is_empty() && level.bytes().all(|b| b.is_ascii_digit()) => level,
            other => panic!(
                "Cargo.toml [package.metadata.nvim] api_level must be a non-negative integer, got {other:?}"
            ),
        }
    });
    let api_compat = env::var("NVIM_API_LEVEL_COMPAT").unwrap_or_else(|_| "0".to_string());
    // Like upstream's NVIM_API_PRERELEASE, this is independent of the package version: a new
    // development cycle keeps the frozen API level stable until its first API change.
    let api_prerelease = env::var("NVIM_API_PRERELEASE").unwrap_or_else(|_| {
        match parse_nvim_metadata(&cargo_toml, "api_prerelease").as_deref() {
            Some(value @ ("true" | "false")) => value.to_string(),
            other => panic!(
                "Cargo.toml [package.metadata.nvim] api_prerelease must be true or false, got {other:?}"
            ),
        }
    });

    println!("cargo:rustc-env=NVIM_VERSION_MAJOR={ver_major}");
    println!("cargo:rustc-env=NVIM_VERSION_MINOR={ver_minor}");
    println!("cargo:rustc-env=NVIM_VERSION_PATCH={ver_patch}");
    println!("cargo:rustc-env=NVIM_VERSION_PRERELEASE={ver_prerelease}");
    println!("cargo:rustc-env=NVIM_API_LEVEL={api_level}");
    println!("cargo:rustc-env=NVIM_API_LEVEL_COMPAT={api_compat}");
    println!("cargo:rustc-env=NVIM_API_PRERELEASE={api_prerelease}");

    if env::var("NVIM_DEFAULT_VIM_DIR").is_err() {
        let default_vim_dir = if cfg!(windows) {
            "C:/Program Files/nvim/share/nvim"
        } else {
            "/usr/local/share/nvim"
        };
        println!("cargo:rustc-env=NVIM_DEFAULT_VIM_DIR={default_vim_dir}");
    }

    if env::var("NVIM_VERSION_LONG").is_err() {
        let base_ver = format!("v{ver_major}.{ver_minor}.{ver_patch}");
        let mut version = format!("{base_ver}{ver_prerelease}");
        let mut build = String::new();
        if let Ok(out) = Command::new("git")
            .args([
                "--git-dir",
                manifest_dir.join(".git").to_str().unwrap_or(".git"),
                "--work-tree",
                manifest_dir.to_str().unwrap_or("."),
                "describe",
                "--first-parent",
                "--dirty",
                "--always",
            ])
            .output()
            && out.status.success()
        {
            let tag = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !tag.is_empty() {
                if let Some(idx) = tag.rfind('-') {
                    build = tag[idx + 1..].to_string();
                } else {
                    build = tag.clone();
                }
                if !ver_prerelease.is_empty() {
                    let prefix = format!("{base_ver}-");
                    let rest = tag
                        .strip_prefix(&prefix)
                        .or_else(|| {
                            let first_dash = tag.find('-')?;
                            Some(&tag[first_dash + 1..])
                        })
                        .unwrap_or(&tag);
                    let formatted = if let Some((commits, hash)) = rest.split_once('-') {
                        format!("{commits}+{hash}")
                    } else {
                        rest.to_string()
                    };
                    version = format!("{base_ver}{ver_prerelease}-{formatted}");
                }
            }
        }
        println!("cargo:rustc-env=NVIM_VERSION_LONG={DISPLAY_NAME} {version}");
        println!("cargo:rustc-env=NVIM_VERSION_BUILD={build}");
    }

    let profile = env::var("PROFILE").unwrap_or_else(|_| "debug".to_string());
    if env::var("NVIM_BUILD_TYPE").is_err() {
        let bt = if profile == "release" {
            "Release"
        } else {
            "Debug"
        };
        println!("cargo:rustc-env=NVIM_BUILD_TYPE=Build type: {bt}");
    }
    let have_unibilium = !matches!(
        env::var("NVIM_HAVE_UNIBILIUM").as_deref(),
        Ok("0" | "false" | "FALSE" | "OFF" | "off")
    );
    println!("cargo::rustc-check-cfg=cfg(nvim_have_unibilium)");
    if have_unibilium {
        println!("cargo:rustc-cfg=nvim_have_unibilium");
    }
    if env::var("NVIM_VERSION_CFLAGS").is_err() && profile != "release" {
        // Like upstream, list the definition only when it is enabled.
        let defines = if have_unibilium {
            " -DHAVE_UNIBILIUM"
        } else {
            ""
        };
        println!("cargo:rustc-env=NVIM_VERSION_CFLAGS=Compilation: cargo{defines}");
    }

    let deps_prefix = env::var("DEPS_PREFIX")
        .map(PathBuf::from)
        .unwrap_or_else(|_| manifest_dir.join(".deps").join("usr"));
    let prefer_lua = env::var("CARGO_FEATURE_PUC_LUA").is_ok()
        || (env::var("CARGO_FEATURE_VENDOR_BIT").is_ok()
            && !deps_build::deps_are_present(&deps_prefix, false));
    deps_build::ensure_deps(&manifest_dir, &deps_prefix, prefer_lua, false);
    let deps_stamp = deps_prefix.join(".deps-stamp");
    if deps_stamp.is_file() {
        println!("cargo:rerun-if-changed={}", deps_stamp.display());
    }
    let deps_lib = deps_prefix.join("lib");

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    link_ghostty_vt(&target_os, &deps_prefix);
    generate_builtin_lua_modules(&manifest_dir, &deps_prefix, &target_os, prefer_lua);

    if target_os == "windows" && target_env == "msvc" {
        println!("cargo:rustc-link-search=native={}", deps_lib.display());
        for lib in [
            "luv",
            "tree-sitter",
            "lua51",
            "libuv",
            "netapi32",
            "bcrypt",
            "ntdll",
            "iphlpapi",
            "psapi",
            "synchronization",
            "ws2_32",
            "userenv",
            "dbghelp",
            "ole32",
            "shell32",
            "advapi32",
            "user32",
            "gdi32",
        ] {
            println!("cargo:rustc-link-lib={lib}");
        }
        println!("cargo:rustc-link-arg=/DEFAULTLIB:msvcrt");
        println!("cargo:rustc-link-arg=/DEFAULTLIB:ucrt");
        println!("cargo:rustc-link-arg=/NODEFAULTLIB:libcmt");
        println!("cargo:rustc-link-arg=/NODEFAULTLIB:libucrt");
        println!("cargo:rustc-link-arg-bin={EXECUTABLE_NAME}=/STACK:8388608");
        for sym in [
            "block_autocmds",
            "unblock_autocmds",
            "gc_first_list",
            "tv_list_alloc",
            "tv_list_free",
            "curwin",
            "starting",
            "display_tick",
            "test_disable_char_avail",
            "find_window_by_handle",
            "win_col_off",
            "build_stl_str_hl",
            "ui_call_set_title",
            "ui_call_chdir",
            "terminal_da_clipboard",
        ] {
            println!("cargo:rustc-link-arg-bin={EXECUTABLE_NAME}=/EXPORT:{sym}");
        }
        let manifest_path = manifest_dir
            .join("src")
            .join("nvim")
            .join("os")
            .join(concat!(branding::executable_name!(), ".manifest"));
        println!("cargo:rustc-link-arg-bin={EXECUTABLE_NAME}=/MANIFEST:EMBED,ID=1");
        println!(
            "cargo:rustc-link-arg-bin={EXECUTABLE_NAME}=/MANIFESTINPUT:{}",
            manifest_path.display()
        );
        let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR not set"));
        deps_build::stage_cargo_lua_dll(&deps_prefix.join("bin"), &out_dir)
            .expect("failed to stage the selected Lua runtime");
        println!("cargo:rustc-link-search=native={}", out_dir.display());
    } else if target_os != "windows" {
        println!("cargo:rustc-link-arg-bin={EXECUTABLE_NAME}=-rdynamic");
        println!("cargo:rustc-link-search=native={}", deps_lib.display());
        let lua_entry = if prefer_lua && deps_lib.join("liblua.a").exists() {
            ("liblua.a", "static=lua", "lua5.1")
        } else {
            ("libluajit-5.1.a", "static=luajit-5.1", "luajit-5.1")
        };
        for (archive, static_lib, sys_lib) in [
            ("libluv.a", "static=luv", "luv"),
            ("libtree-sitter.a", "static=tree-sitter", "tree-sitter"),
            lua_entry,
            ("libuv.a", "static=uv", "uv"),
        ] {
            if deps_lib.join(archive).exists() {
                println!("cargo:rustc-link-lib={static_lib}");
            } else {
                println!("cargo:rustc-link-lib={sys_lib}");
            }
        }
        for syslib in ["m", "dl", "pthread"] {
            println!("cargo:rustc-link-lib={syslib}");
        }
        if target_os == "linux" {
            println!("cargo:rustc-link-lib=util");
        } else if target_os == "macos" {
            println!("cargo:rustc-link-lib=iconv");
            println!("cargo:rustc-link-arg-bin={EXECUTABLE_NAME}=-Wl,-export_dynamic");
            println!("cargo:rustc-link-lib=framework=CoreServices");
        }
    }
}
