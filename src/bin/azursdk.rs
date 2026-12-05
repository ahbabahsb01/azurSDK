// azursdk -- generate an IL2CPP SDK header (C++17) for Azur Promilia, and detect
// game updates so the header is regenerated whenever the client patches.
//
//   azursdk <global-metadata.dat> <GameAssembly.dll> <out.hpp> [--filter substr]
//   azursdk <game-dir> <out.hpp> [--force] [--filter substr]
//   azursdk <game-dir> <out.hpp> --watch [--interval secs] [--filter substr]
//
// In game-dir mode the metadata is decrypted in-process (the VM transform is
// re-derived from GameAssembly.dll), so no external decrypt step is needed. The
// generated header records a manifest (metadata hash + module hash + build id);
// on the next run the manifest is compared and generation is skipped when the
// game has not changed, or redone automatically when it has.

use std::path::{Path, PathBuf};
use std::time::Duration;

use azup_dumper::{il2cpp, meta, pe, sdk, sha256, vm};

type Res<T> = Result<T, String>;

struct Args {
    input: String,
    out: String,
    filter: Option<String>,
    force: bool,
    watch: bool,
    interval: u64,
    include_helpers: bool,
}

fn parse_args() -> Res<Args> {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let mut pos: Vec<String> = Vec::new();
    let mut filter = None;
    let mut force = false;
    let mut watch = false;
    let mut interval = 5u64;
    let mut include_helpers = false;
    let mut it = argv.iter();
    while let Some(x) = it.next() {
        match x.as_str() {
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
    if pos.len() < 2 {
        return Err("usage: azursdk <metadata> <GameAssembly.dll> <out.hpp> | <game-dir> <out.hpp> [--force] [--watch] [--filter s]".into());
    }
    let input = if pos.len() >= 3 { format!("{}|{}", pos[0], pos[1]) } else { pos[0].clone() };
    let out = if pos.len() >= 3 { pos[2].clone() } else { pos[1].clone() };
    Ok(Args { input, out, filter, force, watch, interval, include_helpers })
}

fn find_file(dir: &Path, name: &str, depth: usize) -> Option<PathBuf> {
    let direct = dir.join(name);
    if direct.is_file() {
        return Some(direct);
    }
    if depth == 0 {
        return None;
    }
    let rd = std::fs::read_dir(dir).ok()?;
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            if let Some(f) = find_file(&p, name, depth - 1) {
                return Some(f);
            }
        }
    }
    None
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

/// Fingerprint the install: build id from the launcher config / boot.config plus
/// the hashes of the two files whose content actually drives the SDK.
struct Fingerprint {
    build_id: String,
    metadata_sha: String,
    module_sha: String,
}

fn fingerprint(game_dir: Option<&Path>, metadata: &[u8], dll: &[u8]) -> Fingerprint {
    let mut build_id = String::new();
    if let Some(root) = game_dir {
        if let Some(cfg) = find_file(root, "game-launcher-config.json", 4) {
            if let Ok(s) = std::fs::read_to_string(&cfg) {
                for k in ["tag", "version", "vc"] {
                    if let Some(v) = json_str(&s, k) {
                        build_id.push_str(&format!("{k}={v};"));
                    }
                }
            }
        }
        if let Some(boot) = find_file(root, "boot.config", 5) {
            if let Ok(s) = std::fs::read_to_string(&boot) {
                if let Some(g) = key_val(&s, "build-guid") {
                    build_id.push_str(&format!("guid={g};"));
                }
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

/// Resolve metadata + module from either an explicit pair or a game-dir tree.
fn load_inputs(input: &str) -> Res<(Option<PathBuf>, Vec<u8>, Vec<u8>)> {
    if let Some((meta_p, dll_p)) = input.split_once('|') {
        let metadata = std::fs::read(meta_p).map_err(|e| format!("read {meta_p}: {e}"))?;
        let dll = std::fs::read(dll_p).map_err(|e| format!("read {dll_p}: {e}"))?;
        return Ok((None, metadata, dll));
    }
    let root = Path::new(input);
    let dll_p = find_file(root, "GameAssembly.dll", 5).ok_or("GameAssembly.dll not found")?;
    let meta_p = find_file(root, "global-metadata.dat", 7).ok_or("global-metadata.dat not found")?;
    let metadata = std::fs::read(&meta_p).map_err(|e| format!("read {}: {e}", meta_p.display()))?;
    let dll = std::fs::read(&dll_p).map_err(|e| format!("read {}: {e}", dll_p.display()))?;
    Ok((Some(root.to_path_buf()), metadata, dll))
}

/// Decrypt the container when needed; stock blobs pass through untouched.
fn ensure_decrypted(metadata: Vec<u8>, dll: &pe::Pe) -> Res<Vec<u8>> {
    match meta::classify(&metadata) {
        meta::Kind::Stock { .. } => Ok(metadata),
        meta::Kind::AzurContainer { .. } => vm::decrypt(&metadata, dll)
            .map_err(|e| format!("decrypt metadata: {e} (is GameAssembly.dll the matching build?)")),
        meta::Kind::Unknown { magic } => Err(format!("unknown metadata magic 0x{magic:08X}")),
    }
}

fn run_once(a: &Args) -> Res<bool> {
    let (game_root, metadata_raw, dll_bytes) = load_inputs(&a.input)?;
    let dll = pe::Pe::from_bytes(dll_bytes.clone())?;
    let fp = fingerprint(game_root.as_deref(), &metadata_raw, &dll_bytes);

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
        "wrote {} ({} bytes, {} structs)  build {}",
        a.out,
        out.len(),
        out.matches("\nstruct ").count(),
        if fp.build_id.is_empty() { "unknown" } else { fp.build_id.trim_end_matches(';') }
    );
    Ok(true)
}

fn main() {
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
    println!("watching {} every {}s (Ctrl+C to stop)", a.input, a.interval);
    loop {
        match run_once(&a) {
            Ok(true) => {}
            Ok(false) => {}
            Err(e) => eprintln!("azursdk: {e}"),
        }
        std::thread::sleep(Duration::from_secs(a.interval.max(1)));
    }
}
