// build.rs -- compile the Windows resource script (icon, version info, manifest)
// into a .lib that the linker embeds into azursdk.exe.
//
// rc.exe comes from the Windows SDK. It is probed on PATH first, then in the
// standard SDK locations; a few known installs are searched as a fallback. When
// no resource compiler is available the build still succeeds (no icon) with a
// warning.

use std::path::{Path, PathBuf};
use std::process::Command;

fn find_rc() -> Option<PathBuf> {
    if let Ok(out) = Command::new("where").arg("rc.exe").output() {
        if out.status.success() {
            let first = String::from_utf8_lossy(&out.stdout).lines().next()?.to_string();
            if !first.trim().is_empty() {
                return Some(PathBuf::from(first.trim()));
            }
        }
    }
    let mut roots: Vec<PathBuf> = Vec::new();
    for base in [
        r"C:\Program Files (x86)\Windows Kits",
        r"C:\Program Files\Windows Kits",
    ] {
        roots.push(PathBuf::from(base));
    }
    for letter in b'C'..=b'Z' {
        roots.push(PathBuf::from(format!("{}:\\Windows Kits", letter as char)));
    }
    for root in roots {
        let bin = root.join("10").join("bin");
        let Ok(rd) = std::fs::read_dir(&bin) else { continue };
        let mut versions: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
        versions.sort();
        versions.reverse(); // newest SDK first
        for v in versions {
            let rc = v.join("x64").join("rc.exe");
            if rc.is_file() {
                return Some(rc);
            }
        }
    }
    None
}

/// Include directories for the resource compiler: the SDK's um/shared headers
/// (winres.h lives in um).
fn sdk_includes(rc: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    // rc.exe is <kits>/10/bin/<ver>/x64/rc.exe -> include is <kits>/10/Include/<ver>
    if let Some(ver) = rc.ancestors().nth(2).and_then(|p| p.file_name()) {
        if let Some(kits10) = rc.ancestors().nth(4) {
            let inc = kits10.join("Include").join(ver);
            for sub in ["um", "shared", "winrt"] {
                let p = inc.join(sub);
                if p.is_dir() {
                    out.push(p);
                }
            }
        }
    }
    out
}

fn main() {
    println!("cargo:rerun-if-changed=assets/azursdk.rc");
    println!("cargo:rerun-if-changed=assets/azursdk.manifest");
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-env-changed=SOURCE_DATE_EPOCH");
    // Reproducible builds: /Brepro derives the PE timestamp from the content hash
    // instead of embedding the wall clock, so identical inputs give identical exes.
    println!("cargo:rustc-link-arg-bins=/Brepro");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let Some(rc) = find_rc() else {
        println!("cargo:warning=rc.exe not found; building without icon/version resources");
        return;
    };
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let manifest = Path::new("assets").canonicalize().unwrap_or_else(|_| PathBuf::from("assets"));
    let res = out.join("azursdk.res");
    let mut cmd = Command::new(&rc);
    cmd.arg("/nologo").arg("/fo").arg(&res);
    for inc in sdk_includes(&rc) {
        cmd.arg(format!("/i{}", inc.display()));
    }
    cmd.arg(format!("/i{}", manifest.display())).arg("assets/azursdk.rc");
    match cmd.status() {
        Ok(s) if s.success() => {
            println!("cargo:rustc-link-arg-bins={}", res.display());
        }
        other => {
            println!("cargo:warning=rc.exe failed ({other:?}); building without icon resources")
        }
    }
}
