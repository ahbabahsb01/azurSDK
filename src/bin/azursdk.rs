// azursdk -- IL2CPP SDK generator for Azur Promilia, and the metadata/offset
// workbench behind it. One binary:
//
//   azursdk [--install <dir>] <out.hpp> [--force] [--watch] [--filter s]
//   azursdk gen  [--install <dir>] <out.hpp> [--force] [--watch] [--filter s]
//   azursdk <command> ...                 dumper/workbench commands (see `azursdk help`)
//
// The install directory is auto-detected when --install is omitted: common
// YostarGames locations on every fixed drive are probed for
// GameAssembly.dll + global-metadata.dat.

use std::path::{Path, PathBuf};
use std::time::Duration;

use azup_dumper::cli;
use azup_dumper::{il2cpp, meta, pe, sdk, sha256, vm};

type Res<T> = Result<T, String>;

struct Args {
    install: Option<String>,
    out: String,
    filter: Option<String>,
    force: bool,
    watch: bool,
    interval: u64,
    include_helpers: bool,
}

/// Candidate roots for an Azur Promilia install, in priority order.
fn install_candidates() -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    let mut push = |p: PathBuf| {
        if !roots.contains(&p) {
            roots.push(p);
        }
    };
    if let Ok(dir) = std::env::var("AZUP_GAME_DIR") {
        if !dir.is_empty() {
            push(PathBuf::from(dir));
        }
    }
    #[cfg(windows)]
    for letter in b'C'..=b'Z' {
        let drive = format!("{}:\\", letter as char);
        if !Path::new(&drive).exists() {
            continue;
        }
        for sub in [
            "YostarGames",
            "Program Files\\YostarGames",
            "Program Files (x86)\\YostarGames",
            "Games\\YostarGames",
            "SteamLibrary\\steamapps\\common",
        ] {
            push(Path::new(&drive).join(sub));
        }
    }
    let home = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")).ok();
    if let Some(h) = home {
        push(PathBuf::from(&h).join("AppData/Local/YostarGames"));
        push(PathBuf::from(&h).join("YostarGames"));
    }
    roots
}

/// True when `dir` holds an entry (file or folder) whose name contains `needle`.
fn has_entry(dir: &Path, needle: &str) -> bool {
    std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten().any(|e| {
                let name = e.file_name().to_string_lossy().to_string();
                name.contains(needle)
            })
        })
        .unwrap_or(false)
}

/// A directory is an Azur Promilia install root when it (or a descendant) holds
/// the game's own markers: AzurPromilia*.exe / AzurPromilia*_Data next to the
/// IL2CPP files. Matching only on GameAssembly.dll would pick up any Unity game.
fn is_install(dir: &Path) -> bool {
    let Some(dll) = cli::find_file(dir, "GameAssembly.dll", 5) else {
        return false;
    };
    let Some(root) = dll.parent() else {
        return false;
    };
    cli::find_file(root, "global-metadata.dat", 7).is_some()
        && (has_entry(root, "AzurPromilia") || has_entry(root, "AZUPRO"))
}

/// Every distinct install found on this machine, de-duplicated by the directory
/// holding GameAssembly.dll (users can have several clients / regions installed).
pub fn detect_installs() -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = Vec::new();
    let mut consider = |p: PathBuf| {
        let key = cli::find_file(&p, "GameAssembly.dll", 5)
            .map(|dll| dll.parent().map(|d| d.to_path_buf()).unwrap_or_else(|| p.clone()))
            .unwrap_or_else(|| p.clone());
        if !found.iter().any(|f| {
            cli::find_file(f, "GameAssembly.dll", 5)
                .and_then(|d| d.parent().map(|x| x.to_path_buf()))
                == Some(key.clone())
        }) {
            found.push(p);
        }
    };
    for root in install_candidates() {
        if !root.exists() {
            continue;
        }
        if is_install(&root) {
            consider(root);
            continue;
        }
        if let Ok(rd) = std::fs::read_dir(&root) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() && is_install(&p) {
                    consider(p);
                }
            }
        }
    }
    found
}

/// Pick one install: the only one, the first when several exist, or None.
pub fn detect_install() -> Option<PathBuf> {
    let all = detect_installs();
    match all.len() {
        0 => None,
        1 => Some(all.into_iter().next().unwrap()),
        _ => {
            let first = all[0].clone();
            let rest: Vec<String> = all.iter().skip(1).map(|p| p.display().to_string()).collect();
            eprintln!(
                "warning: {} installs found; using {}\n  other: {}\n  pick one with --install <dir>",
                all.len(),
                first.display(),
                rest.join(", ")
            );
            Some(first)
        }
    }
}

fn parse_args() -> Res<Args> {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let mut pos: Vec<String> = Vec::new();
    let mut install = None;
    let mut filter = None;
    let mut force = false;
    let mut watch = false;
    let mut interval = 5u64;
    let mut include_helpers = false;
    let mut it = argv.iter();
    while let Some(x) = it.next() {
        match x.as_str() {
            "--install" | "--game-dir" => install = it.next().cloned(),
            "--filter" => filter = it.next().cloned(),
            "--force" => force = true,
            "--watch" => watch = true,
            "--helpers" => include_helpers = true,
            "--interval" => {
                interval = it.next().and_then(|v| v.parse().ok()).ok_or("--interval needs seconds")?
            }
            other if other.starts_with("--") => {}
            other => pos.push(other.to_string()),
        }
    }
    if pos.first().map(|p| p == "gen").unwrap_or(false) {
        pos.remove(0);
    }
    let out = pos.first().cloned().ok_or(
        "usage: azursdk [--install <dir>] <out.hpp> [--force] [--watch] [--filter s] | azursdk <command> ...",
    )?;
    Ok(Args { install, out, filter, force, watch, interval, include_helpers })
}

fn json_str(s: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let i = s.find(&needle)?;
    let rest = &s[i + needle.len()..];
    let colon = rest.find(':')?;
    let rest = rest[colon + 1..].trim_start();
    let stripped = rest.strip_prefix('"')?;
    let end = stripped.find('"')?;
    Some(stripped[..end].to_string())
}

fn key_val(s: &str, key: &str) -> Option<String> {
    for line in s.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix(&format!("{key}=")) {
            return Some(rest.trim().to_string());
        }
    }
    None
}

struct Fingerprint {
    build_id: String,
    metadata_sha: String,
    module_sha: String,
}

fn fingerprint(game_dir: &Path, metadata: &[u8], dll: &[u8]) -> Fingerprint {
    let mut build_id = String::new();
    if let Some(cfg) = cli::find_file(game_dir, "game-launcher-config.json", 4) {
        if let Ok(s) = std::fs::read_to_string(&cfg) {
            for k in ["tag", "version", "vc"] {
                if let Some(v) = json_str(&s, k) {
                    build_id.push_str(&format!("{k}={v};"));
                }
            }
        }
    }
    if let Some(boot) = cli::find_file(game_dir, "boot.config", 5) {
        if let Ok(s) = std::fs::read_to_string(&boot) {
            if let Some(g) = key_val(&s, "build-guid") {
                build_id.push_str(&format!("guid={g};"));
            }
        }
    }
    Fingerprint {
        build_id,
        metadata_sha: sha256::sha256_hex(metadata),
        module_sha: sha256::sha256_hex(dll),
    }
}

fn manifest_path(out: &str) -> PathBuf {
    PathBuf::from(format!("{out}.manifest"))
}

fn read_manifest(out: &str) -> Option<Vec<(String, String)>> {
    let s = std::fs::read_to_string(manifest_path(out)).ok()?;
    let mut v = Vec::new();
    for line in s.lines() {
        if let Some((k, val)) = line.split_once('=') {
            v.push((k.to_string(), val.to_string()));
        }
    }
    Some(v)
}

fn manifest_matches(out: &str, fp: &Fingerprint) -> bool {
    let Some(m) = read_manifest(out) else { return false };
    let get = |k: &str| m.iter().find(|(mk, _)| mk == k).map(|(_, v)| v.as_str());
    get("build_id") == Some(fp.build_id.as_str())
        && get("metadata_sha256") == Some(fp.metadata_sha.as_str())
        && get("module_sha256") == Some(fp.module_sha.as_str())
}

fn write_manifest(out: &str, fp: &Fingerprint) -> Res<()> {
    let body = format!(
        "build_id={}\nmetadata_sha256={}\nmodule_sha256={}\n",
        fp.build_id, fp.metadata_sha, fp.module_sha
    );
    std::fs::write(manifest_path(out), body).map_err(|e| format!("write manifest: {e}"))
}

fn load_install(dir: &str) -> Res<(PathBuf, Vec<u8>, Vec<u8>)> {
    let root = PathBuf::from(dir);
    let dll_p = cli::find_file(&root, "GameAssembly.dll", 5)
        .ok_or_else(|| format!("GameAssembly.dll not found under {dir}"))?;
    let meta_p = cli::find_file(&root, "global-metadata.dat", 7)
        .ok_or_else(|| format!("global-metadata.dat not found under {dir}"))?;
    let metadata = std::fs::read(&meta_p).map_err(|e| format!("read {}: {e}", meta_p.display()))?;
    let dll = std::fs::read(&dll_p).map_err(|e| format!("read {}: {e}", dll_p.display()))?;
    Ok((root, metadata, dll))
}

fn ensure_decrypted(metadata: Vec<u8>, dll: &pe::Pe) -> Res<Vec<u8>> {
    match meta::classify(&metadata) {
        meta::Kind::Stock { .. } => Ok(metadata),
        meta::Kind::AzurContainer { .. } => vm::decrypt(&metadata, dll)
            .map_err(|e| format!("decrypt metadata: {e} (is GameAssembly.dll the matching build?)")),
        meta::Kind::Unknown { magic } => Err(format!("unknown metadata magic 0x{magic:08X}")),
    }
}

fn run_once(a: &Args) -> Res<bool> {
    let dir = match &a.install {
        Some(d) => PathBuf::from(d),
        None => detect_install().ok_or(
            "no Azur Promilia install found (set AZUP_GAME_DIR or pass --install <dir>)",
        )?,
    };
    let (root, metadata_raw, dll_bytes) = load_install(&dir.to_string_lossy())?;
    let dll = pe::Pe::from_bytes(dll_bytes.clone())?;
    let fp = fingerprint(&root, &metadata_raw, &dll_bytes);

    if !a.force && !a.watch && manifest_matches(&a.out, &fp) {
        println!(
            "up to date (build {}); use --force to regenerate",
            if fp.build_id.is_empty() { "unknown" } else { fp.build_id.trim_end_matches(';') }
        );
        return Ok(false);
    }

    let metadata = ensure_decrypted(metadata_raw, &dll)?;
    let md = il2cpp::Metadata::from_bytes(metadata)?;
    let opts = sdk::Options { filter: a.filter.as_deref(), include_helpers: a.include_helpers };
    let out = sdk::generate_with(&md, &dll, &opts)?;
    std::fs::write(&a.out, &out).map_err(|e| format!("write {}: {e}", a.out))?;
    write_manifest(&a.out, &fp)?;
    println!(
        "wrote {} ({} bytes, {} structs)  from {}  build {}",
        a.out,
        out.len(),
        out.matches("\nstruct ").count(),
        root.display(),
        if fp.build_id.is_empty() { "unknown" } else { fp.build_id.trim_end_matches(';') }
    );
    Ok(true)
}

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    // Dumper/workbench commands are dispatched first; anything else is generation.
    const DUMPER: &[&str] = &[
        "info", "pe", "exports", "meta", "decode", "decrypt", "types", "strings", "dump",
        "methods", "fields", "cs", "crack", "find", "rt", "help",
    ];
    if argv.is_empty() || argv[0] == "-h" || argv[0] == "--help" || argv[0] == "help" {
        println!("{}", cli::usage());
        if argv.is_empty() {
            std::process::exit(2);
        }
        return;
    }
    if DUMPER.contains(&argv[0].as_str()) {
        match cli::dispatch(&argv) {
            Ok(code) => std::process::exit(code),
            Err(e) => {
                eprintln!("error: {e}");
                std::process::exit(1);
            }
        }
    }
    if argv[0] == "detect" {
        let all = detect_installs();
        if all.is_empty() {
            println!("no Azur Promilia install found (set AZUP_GAME_DIR or pass --install <dir>)");
            std::process::exit(3);
        }
        for p in &all {
            println!("{}", p.display());
        }
        return;
    }
    let a = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    };
    if !a.watch {
        match run_once(&a) {
            Ok(_) => return,
            Err(e) => {
                eprintln!("azursdk: {e}");
                std::process::exit(1);
            }
        }
    }
    println!("watching every {}s (Ctrl+C to stop)", a.interval);
    loop {
        if let Err(e) = run_once(&a) {
            eprintln!("azursdk: {e}");
        }
        std::thread::sleep(Duration::from_secs(a.interval.max(1)));
    }
}
