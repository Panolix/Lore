use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/lore.ico");
    println!("cargo:rerun-if-changed=assets/lore.rc");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }

    let Some(rc) = find_rc() else {
        println!(
            "cargo:warning=Windows SDK rc.exe not found; lore-app.exe will be built without an embedded icon"
        );
        return;
    };

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let rc_path = manifest_dir.join("assets").join("lore.rc");
    let res_path = out_dir.join("lore.res");

    let major = env::var("CARGO_PKG_VERSION_MAJOR").unwrap_or_else(|_| "0".into());
    let minor = env::var("CARGO_PKG_VERSION_MINOR").unwrap_or_else(|_| "0".into());
    let patch = env::var("CARGO_PKG_VERSION_PATCH").unwrap_or_else(|_| "0".into());
    let version = env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.0.0".into());

    let status = Command::new(&rc)
        .arg("/nologo")
        .arg(format!("/DLORE_VER_MAJOR={major}"))
        .arg(format!("/DLORE_VER_MINOR={minor}"))
        .arg(format!("/DLORE_VER_PATCH={patch}"))
        .arg(format!("/DLORE_VER_STR=\"{version}\""))
        .arg("/fo")
        .arg(&res_path)
        .arg(&rc_path)
        .status();

    match status {
        Ok(exit) if exit.success() => {
            println!("cargo:rustc-link-arg-bin=lore-app={}", res_path.display());
        }
        Ok(exit) => {
            panic!("rc.exe failed with exit status {exit} while compiling lore.rc");
        }
        Err(error) => {
            panic!("failed to run {}: {error}", rc.display());
        }
    }
}

fn find_rc() -> Option<PathBuf> {
    if let Some(paths) = env::var_os("PATH") {
        for dir in env::split_paths(&paths) {
            let candidate = dir.join("rc.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    if let Some(sdk_dir) = env::var_os("WindowsSdkDir")
        && let Some(ver) = env::var_os("WindowsSDKVersion")
    {
        let ver = ver.to_string_lossy();
        let ver = ver.trim_end_matches(['\\', '/']);
        let arch = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
            Ok("aarch64") => "arm64",
            Ok("x86") => "x86",
            _ => "x64",
        };
        let candidate = Path::new(&sdk_dir)
            .join("bin")
            .join(ver)
            .join(arch)
            .join("rc.exe");
        if candidate.is_file() {
            return Some(candidate);
        }
    }

    let kits_bin = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let entries = std::fs::read_dir(kits_bin).ok()?;
    let mut versions: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| path.is_dir())
        .collect();
    versions.sort();
    versions.reverse();

    let arch = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("aarch64") => "arm64",
        Ok("x86") => "x86",
        _ => "x64",
    };
    for dir in versions {
        let candidate = dir.join(arch).join("rc.exe");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}
