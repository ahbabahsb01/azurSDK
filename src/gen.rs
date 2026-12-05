// gen.rs -- the SDK generation pipeline with staged progress reporting.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::ui::{bytes, thousands, Ui};
use crate::{cli, export, il2cpp, meta, pe, sdk, sha256, vm};

type Res<T> = Result<T, String>;

pub struct Args {
    pub install: Option<String>,
    pub out: String,
    pub filter: Option<String>,
    pub force: bool,
    pub watch: bool,
    pub interval: u64,
    pub include_helpers: bool,
    /// Output format: "hpp" (C++ header, default) or "json" (web viewer data).
    pub format: String,
}

const STAGES: usize = 7;

/// True when `dir` holds an entry (file or folder) whose name contains `needle`.
pub fn has_entry(dir: &Path, needle: &str) -> bool {
    std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten().any(|e| {
                let name = e.file_name().to_string_lossy().to_string();
                name.contains(needle)
            })
        })
        .unwrap_or(false)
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

/// A directory is an Azur Promilia install root when it (or a descendant) holds
/// the game's own markers next to the IL2CPP files. Matching only on
/// GameAssembly.dll would pick up any Unity game.
pub fn is_install(dir: &Path) -> bool {
    let Some(dll) = cli::find_file(dir, "GameAssembly.dll", 5) else {
        return false;
    };
    let Some(root) = dll.parent() else {
        return false;
    };
    cli::find_file(root, "global-metadata.dat", 7).is_some()
        && (has_entry(root, "AzurPromilia") || has_entry(root, "AZUPRO"))
}

/// Every distinct install found on this machine.
pub fn detect_installs() -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = Vec::new();
    let mut consider = |p: PathBuf| {
        let key = cli::find_file(&p, "GameAssembly.dll", 5)
            .and_then(|dll| dll.parent().map(|d| d.to_path_buf()));
        if !found.iter().any(|f| {
            cli::find_file(f, "GameAssembly.dll", 5).and_then(|d| d.parent().map(|x| x.to_path_buf()))
                == key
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
pub fn detect_install(ui: &Ui) -> Option<PathBuf> {
    let all = detect_installs();
    match all.len() {
        0 => None,
        1 => Some(all.into_iter().next().unwrap()),
        _ => {
            let first = all[0].clone();
            let rest: Vec<String> = all.iter().skip(1).map(|p| p.display().to_string()).collect();
            ui.error(&format!(
                "{} installs found; using {}\n         other: {}\n         pick one with --install <dir>",
                all.len(),
                first.display(),
                rest.join(", ")
            ));
            Some(first)
        }
    }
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

pub struct Fingerprint {
    pub build_id: String,
    pub tag: String,
    pub version: String,
    pub metadata_sha: String,
    pub module_sha: String,
}

fn fingerprint(game_dir: &Path, metadata: &[u8], dll: &[u8]) -> Fingerprint {
    let mut build_id = String::new();
    let mut tag = String::new();
    let mut version = String::new();
    if let Some(cfg) = cli::find_file(game_dir, "game-launcher-config.json", 4) {
        if let Ok(s) = std::fs::read_to_string(&cfg) {
            for k in ["tag", "version", "vc"] {
                if let Some(v) = json_str(&s, k) {
                    if k == "tag" {
                        tag = v.clone();
                    }
                    if k == "version" {
                        version = v.clone();
                    }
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
        tag,
        version,
        metadata_sha: sha256::sha256_hex(metadata),
        module_sha: sha256::sha256_hex(dll),
    }
}

impl Fingerprint {
    pub fn label(&self) -> String {
        match (self.tag.is_empty(), self.version.is_empty()) {
            (false, false) => format!("{} {}", self.tag, self.version),
            (false, true) => self.tag.clone(),
            _ => "unknown build".into(),
        }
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

fn load_install(dir: &Path) -> Res<(Vec<u8>, Vec<u8>)> {
    let dll_p = cli::find_file(dir, "GameAssembly.dll", 5)
        .ok_or_else(|| format!("GameAssembly.dll not found under {}", dir.display()))?;
    let meta_p = cli::find_file(dir, "global-metadata.dat", 7)
        .ok_or_else(|| format!("global-metadata.dat not found under {}", dir.display()))?;
    let metadata = std::fs::read(&meta_p).map_err(|e| format!("read {}: {e}", meta_p.display()))?;
    let dll = std::fs::read(&dll_p).map_err(|e| format!("read {}: {e}", dll_p.display()))?;
    Ok((metadata, dll))
}

fn ensure_decrypted(metadata: Vec<u8>, dll: &pe::Pe, ui: &Ui) -> Res<Vec<u8>> {
    match meta::classify(&metadata) {
        meta::Kind::Stock { .. } => {
            ui.info("metadata is already stock IL2CPP; no VM decrypt needed");
            Ok(metadata)
        }
        meta::Kind::AzurContainer { .. } => vm::decrypt_with(&metadata, dll, &mut |done, total| {
            ui.progress(done, total)
        })
        .map_err(|e| format!("decrypt metadata: {e} (is GameAssembly.dll the matching build?)")),
        meta::Kind::Unknown { magic } => Err(format!("unknown metadata magic 0x{magic:08X}")),
    }
}

/// Run the full pipeline once. `Ok(true)` = generated, `Ok(false)` = up to date.
pub fn run(a: &Args, ui: &Ui, version: &str) -> Res<bool> {
    let t_all = Instant::now();

    // 1: locate the install
    let t = Instant::now();
    let dir = match &a.install {
        Some(d) => PathBuf::from(d),
        None => detect_install(ui).ok_or(
            "no Azur Promilia install found (set AZUP_GAME_DIR or pass --install <dir>)",
        )?,
    };
    ui.stage(1, STAGES, "locate install", &ui.value(&dir.display().to_string()), t.elapsed());

    // 2: read the game files
    let t = Instant::now();
    let (metadata_raw, dll_bytes) = load_install(&dir)?;
    ui.stage(
        2,
        STAGES,
        "read game files",
        &format!(
            "metadata {} · GameAssembly {}",
            ui.value(&bytes(metadata_raw.len())),
            ui.value(&bytes(dll_bytes.len()))
        ),
        t.elapsed(),
    );

    // 3: fingerprint + manifest check
    let t = Instant::now();
    let dll = pe::Pe::from_bytes(dll_bytes.clone())?;
    let fp = fingerprint(&dir, &metadata_raw, &dll_bytes);
    if !a.force && !a.watch && manifest_matches(&a.out, &fp) {
        ui.stage(3, STAGES, "check build", &format!("{} · {}", ui.value(&fp.label()), ui.ok("unchanged")), t.elapsed());
        ui.info(&format!(
            "{} is up to date; use {} to regenerate",
            ui.bold(&a.out),
            ui.value("--force")
        ));
        return Ok(false);
    }
    ui.stage(3, STAGES, "check build", &format!("{} · {}", ui.value(&fp.label()), ui.warn("changed / new")), t.elapsed());

    // 4: decrypt
    ui.stage_head(4, STAGES, "decrypt metadata (VM)");
    let t = Instant::now();
    let was_encrypted = matches!(meta::classify(&metadata_raw), meta::Kind::AzurContainer { .. });
    let metadata = ensure_decrypted(metadata_raw, &dll, ui)?;
    if was_encrypted {
        ui.progress_end(&format!("{} decrypted", ui.value(&bytes(metadata.len()))), t.elapsed());
    } else {
        ui.progress_end(&format!("{} (stock)", ui.value(&bytes(metadata.len()))), t.elapsed());
    }

    // 5: parse metadata
    let t = Instant::now();
    let md = il2cpp::Metadata::from_bytes(metadata)?;
    let types = md
        .table("typeDefinitions")
        .and_then(|(_, sz)| md.table_stride("typeDefinitions", true).map(|st| sz as usize / st))
        .unwrap_or(0);
    let methods = md.table("methods").and_then(|(_, sz)| md.method_stride().map(|st| sz as usize / st)).unwrap_or(0);
    ui.stage(
        5,
        STAGES,
        "parse metadata",
        &format!("v{} · {} types · {} methods", ui.value(&md.version.to_string()), thousands(types), thousands(methods)),
        t.elapsed(),
    );

    // 6: resolve + generate
    let t = Instant::now();
    let opts = sdk::Options { filter: a.filter.as_deref(), include_helpers: a.include_helpers };
    let build = [
        ("build", fp.label()),
        ("tag", fp.tag.clone()),
        ("version", fp.version.clone()),
        ("metadata_sha256", fp.metadata_sha.clone()),
        ("module_sha256", fp.module_sha.clone()),
    ];
    let out = match a.format.as_str() {
        "json" => export::to_json(&md, &dll, &opts, &build)?,
        "web" => {
            let dir = std::path::Path::new(&a.out);
            let (types, chunks) = export::to_web(&md, &dll, &opts, &build, dir)?;
            ui.info(&format!("{} types in {} chunks -> {}", thousands(types), chunks, dir.display()));
            String::new()
        }
        _ => sdk::generate_with(&md, &dll, &opts)?,
    };
    let structs = out.matches("\nstruct ").count();
    ui.stage(
        6,
        STAGES,
        "resolve + generate",
        &format!(
            "{} structs{}",
            thousands(structs),
            match &a.filter {
                Some(f) => format!(" · filter {}", ui.value(f)),
                None => String::new(),
            }
        ),
        t.elapsed(),
    );

    // 7: write
    let t = Instant::now();
    if a.format == "web" {
        std::fs::write(std::path::Path::new(&a.out).join("manifest.txt"), format!("build_id={}\nmetadata_sha256={}\nmodule_sha256={}\n", fp.build_id, fp.metadata_sha, fp.module_sha)).map_err(|e| format!("write manifest: {e}"))?;
        ui.summary(t_all.elapsed(), &a.out, 0, 0);
        return Ok(true);
    }
    std::fs::write(&a.out, &out).map_err(|e| format!("write {}: {e}", a.out))?;
    write_manifest(&a.out, &fp)?;
    ui.stage(
        7,
        STAGES,
        "write header",
        &format!("{} · {}", ui.value(&bytes(out.len())), ui.dim(&format!("{}.manifest", a.out))),
        t.elapsed(),
    );

    ui.summary(t_all.elapsed(), &a.out, out.len(), structs);
    let _ = version;
    Ok(true)
}

pub fn watch(a: &Args, ui: &Ui, version: &str) {
    let mut last = String::new();
    loop {
        match run(a, ui, version) {
            Ok(_) => {}
            Err(e) => ui.error(&e),
        }
        let next = format!(
            "{}  {}",
            ui.dim(&format!("watching · next check in {}s · Ctrl+C to stop", a.interval.max(1))),
            last
        );
        last.clear();
        println!("  {next}");
        println!();
        std::thread::sleep(Duration::from_secs(a.interval.max(1)));
    }
}
