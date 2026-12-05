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
    /// Output format: "hpp" (C++ header), "json" (one document), or "web" (chunks).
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

/// A concrete game root, not a shared launcher folder containing several games.
pub fn is_install(dir: &Path) -> bool {
    dir.join("GameAssembly.dll").is_file()
        && cli::find_file(dir, "global-metadata.dat", 7).is_some()
        && (has_entry(dir, "AzurPromilia") || has_entry(dir, "AZUPRO"))
}

fn collect_installs(dir: &Path, depth: usize, found: &mut Vec<PathBuf>) {
    if is_install(dir) {
        let root = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
        if !found.contains(&root) { found.push(root); }
        return;
    }
    if depth == 0 { return; }
    if let Ok(entries) = std::fs::read_dir(dir) {
        let mut children: Vec<_> = entries.flatten().map(|entry| entry.path())
            .filter(|path| path.is_dir()).collect();
        children.sort();
        for child in children { collect_installs(&child, depth - 1, found); }
    }
}

/// Resolve an explicit folder without pairing files from different installations.
pub fn resolve_install(dir: &Path) -> Res<PathBuf> {
    if dir.join("GameAssembly.dll").is_file() {
        if cli::find_file(dir, "global-metadata.dat", 7).is_none() {
            return Err(format!("global-metadata.dat not found under {}; select the complete game folder", dir.display()));
        }
        return Ok(dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf()));
    }
    let mut found = Vec::new();
    collect_installs(dir, 5, &mut found);
    match found.len() {
        1 => Ok(found.remove(0)),
        0 => Err(format!("no complete game installation under {}; select the folder containing GameAssembly.dll and the game's data folder", dir.display())),
        _ => Err(format!("multiple installations under {}; select one game folder:\n{}", dir.display(),
            found.iter().map(|path| format!("  {}", path.display())).collect::<Vec<_>>().join("\n"))),
    }
}

/// Every distinct install found on this machine.
pub fn detect_installs() -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = Vec::new();
    for root in install_candidates() {
        collect_installs(&root, 5, &mut found);
    }
    found
}

/// Noninteractive runs must not silently choose between different game builds.
pub fn detect_install() -> Res<PathBuf> {
    let all = detect_installs();
    match all.len() {
        0 => Err("no Azur Promilia install found; run `azursdk detect` or pass --install <game-folder>".into()),
        1 => Ok(all.into_iter().next().unwrap()),
        _ => Err(format!("{} installations found; choose one with --install <game-folder>:\n{}", all.len(),
            all.iter().map(|path| format!("  {}", path.display())).collect::<Vec<_>>().join("\n"))),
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

fn manifest_path(a: &Args) -> PathBuf {
    if a.format == "web" { Path::new(&a.out).join("manifest.txt") }
    else { PathBuf::from(format!("{}.manifest", a.out)) }
}

fn read_manifest(a: &Args) -> Option<Vec<(String, String)>> {
    let s = std::fs::read_to_string(manifest_path(a)).ok()?;
    let mut v = Vec::new();
    for line in s.lines() {
        if let Some((k, val)) = line.split_once('=') {
            v.push((k.to_string(), val.to_string()));
        }
    }
    Some(v)
}

fn generation_key(a: &Args, version: &str) -> String {
    sha256::sha256_hex(format!("{version}\0{}\0{:?}\0{}", a.format, a.filter, a.include_helpers).as_bytes())
}

fn manifest_matches(a: &Args, fp: &Fingerprint, version: &str) -> bool {
    let Some(m) = read_manifest(a) else { return false };
    let get = |k: &str| m.iter().find(|(mk, _)| mk == k).map(|(_, v)| v.as_str());
    let exists = |path: &Path| path.metadata().is_ok_and(|m| m.is_file() && m.len() > 0);
    let complete = if a.format == "web" {
        exists(&Path::new(&a.out).join("index.json")) && get("chunks")
            .and_then(|v| v.parse::<usize>().ok())
            .is_some_and(|chunks| (0..chunks).all(|n| exists(&Path::new(&a.out).join(format!("types-{n:04}.json")))))
    } else { exists(Path::new(&a.out)) };
    complete && get("generation_sha256") == Some(generation_key(a, version).as_str())
        && get("build_id") == Some(fp.build_id.as_str())
        && get("metadata_sha256") == Some(fp.metadata_sha.as_str())
        && get("module_sha256") == Some(fp.module_sha.as_str())
}

fn write_manifest(a: &Args, fp: &Fingerprint, version: &str, chunks: usize) -> Res<()> {
    let body = format!(
        "build_id={}\nmetadata_sha256={}\nmodule_sha256={}\ngeneration_sha256={}\nchunks={}\n",
        fp.build_id, fp.metadata_sha, fp.module_sha, generation_key(a, version), chunks
    );
    let path = manifest_path(a);
    std::fs::write(&path, body).map_err(|e| format!("write {}: {e}", path.display()))
}

fn load_install(dir: &Path) -> Res<(Vec<u8>, Vec<u8>)> {
    let dll_p = dir.join("GameAssembly.dll");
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
    if !matches!(a.format.as_str(), "hpp" | "json" | "web") {
        return Err(format!("unknown format {:?}; choose hpp, json, or web", a.format));
    }
    let output = std::path::absolute(&a.out).map_err(|e| format!("resolve output path: {e}"))?;
    let output = output.display().to_string();

    // 1: locate the install
    let t = Instant::now();
    let requested = a.install.clone().or_else(|| std::env::var("AZUP_GAME_DIR").ok().filter(|s| !s.is_empty()));
    let dir = match requested {
        Some(d) => resolve_install(Path::new(&d))?,
        None => detect_install()?,
    };
    ui.stage(1, STAGES, "locate install", &ui.value(&dir.display().to_string()), t.elapsed());
    ui.info(&format!("output: {}", ui.value(&output)));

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
    if !a.force && manifest_matches(a, &fp, version) {
        ui.stage(3, STAGES, "check build", &format!("{} · {}", ui.value(&fp.label()), ui.ok("unchanged")), t.elapsed());
        ui.info(&format!(
            "{} is up to date; use {} to regenerate",
            ui.bold(&output),
            ui.value("--force")
        ));
        if ui.quiet { println!("{output}"); }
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
    // An old success marker must not survive a partially written replacement.
    let manifest = manifest_path(a);
    match std::fs::remove_file(&manifest) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(format!("cannot replace manifest {}: {error}; existing output has not been changed", manifest.display())),
    }
    let mut web_counts = None;
    let out = match a.format.as_str() {
        "json" => export::to_json(&md, &dll, &opts, &build)?,
        "web" => {
            let dir = std::path::Path::new(&a.out);
            let (types, chunks) = export::to_web(&md, &dll, &opts, &build, dir)?;
            web_counts = Some((types, chunks));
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
            "{}{}",
            match a.format.as_str() {
                "web" => format!("{} types in {} chunks", thousands(web_counts.unwrap().0), web_counts.unwrap().1),
                "json" => format!("{} JSON document", bytes(out.len())),
                _ => format!("{} structs", thousands(structs)),
            },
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
        write_manifest(a, &fp, version, web_counts.unwrap().1)?;
        ui.stage(7, STAGES, "write web data", &ui.value(&output), t.elapsed());
        ui.summary(t_all.elapsed(), &output, 0, 0);
        return Ok(true);
    }
    if let Some(parent) = Path::new(&a.out).parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|e| format!("create {}: {e}", parent.display()))?;
    }
    std::fs::write(&a.out, &out).map_err(|e| format!("write {}: {e}", a.out))?;
    write_manifest(a, &fp, version, 0)?;
    ui.stage(
        7,
        STAGES,
        if a.format == "json" { "write JSON" } else { "write header" },
        &format!("{} · {}", ui.value(&bytes(out.len())), ui.dim(&format!("{output}.manifest"))),
        t.elapsed(),
    );

    ui.summary(t_all.elapsed(), &output, out.len(), structs);
    Ok(true)
}

pub fn watch(a: &Args, ui: &Ui, version: &str) {
    loop {
        match run(a, ui, version) {
            Ok(_) => {}
            Err(e) => ui.error(&e),
        }
        if !ui.quiet {
            ui.info(&format!("watching · next check in {}s · Ctrl+C to stop", a.interval.max(1)));
            println!();
        }
        std::thread::sleep(Duration::from_secs(a.interval.max(1)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let id = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
            let path = std::env::temp_dir().join(format!("azursdk-test-{}-{id}", std::process::id()));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn args(&self, format: &str) -> Args {
            Args { install: None, out: self.0.join("output").display().to_string(), filter: None,
                force: false, watch: false, interval: 5, include_helpers: false, format: format.into() }
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
    }

    fn fingerprint() -> Fingerprint {
        Fingerprint { build_id: "build".into(), tag: "JP".into(), version: "1".into(),
            metadata_sha: "metadata".into(), module_sha: "module".into() }
    }

    #[test]
    fn cache_tracks_options_generator_and_game_build() {
        let temp = TempDir::new();
        let mut a = temp.args("hpp");
        let mut fp = fingerprint();
        std::fs::write(&a.out, "header").unwrap();
        write_manifest(&a, &fp, "1", 0).unwrap();
        assert!(manifest_matches(&a, &fp, "1"));
        a.watch = true;
        assert!(manifest_matches(&a, &fp, "1"));
        assert!(!manifest_matches(&a, &fp, "2"));
        a.filter = Some("Player\n=Other".into());
        assert!(!manifest_matches(&a, &fp, "1"));
        write_manifest(&a, &fp, "1", 0).unwrap();
        assert!(manifest_matches(&a, &fp, "1"));
        a.include_helpers = true;
        assert!(!manifest_matches(&a, &fp, "1"));
        write_manifest(&a, &fp, "1", 0).unwrap();
        a.format = "json".into();
        assert!(!manifest_matches(&a, &fp, "1"));
        write_manifest(&a, &fp, "1", 0).unwrap();
        fp.module_sha = "patched".into();
        assert!(!manifest_matches(&a, &fp, "1"));
    }

    #[test]
    fn cache_requires_existing_nonempty_output_and_current_manifest() {
        let temp = TempDir::new();
        let a = temp.args("hpp");
        let fp = fingerprint();
        write_manifest(&a, &fp, "1", 0).unwrap();
        assert!(!manifest_matches(&a, &fp, "1"));
        std::fs::write(&a.out, "").unwrap();
        assert!(!manifest_matches(&a, &fp, "1"));
        std::fs::write(&a.out, "header").unwrap();
        assert!(manifest_matches(&a, &fp, "1"));
        std::fs::write(manifest_path(&a), "build_id=build\nmetadata_sha256=metadata\nmodule_sha256=module\n").unwrap();
        assert!(!manifest_matches(&a, &fp, "1"));
    }

    #[test]
    fn cache_requires_every_web_chunk() {
        let temp = TempDir::new();
        let a = temp.args("web");
        let fp = fingerprint();
        std::fs::create_dir_all(&a.out).unwrap();
        std::fs::write(Path::new(&a.out).join("index.json"), "{}").unwrap();
        std::fs::write(Path::new(&a.out).join("types-0000.json"), "[]").unwrap();
        write_manifest(&a, &fp, "1", 2).unwrap();
        assert!(!manifest_matches(&a, &fp, "1"));
        std::fs::write(Path::new(&a.out).join("types-0001.json"), "[]").unwrap();
        assert!(manifest_matches(&a, &fp, "1"));
        std::fs::remove_file(Path::new(&a.out).join("index.json")).unwrap();
        assert!(!manifest_matches(&a, &fp, "1"));
    }

    #[test]
    fn detection_preserves_sibling_installs_and_pairs_their_files() {
        let temp = TempDir::new();
        let mut expected = Vec::new();
        for region in ["JP", "CN"] {
            let root = temp.0.join(region);
            let metadata = root.join("AzurPromilia_Data/il2cpp_data/Metadata");
            std::fs::create_dir_all(&metadata).unwrap();
            std::fs::write(root.join("GameAssembly.dll"), region).unwrap();
            std::fs::write(root.join("AzurPromilia.exe"), "marker").unwrap();
            std::fs::write(metadata.join("global-metadata.dat"), region).unwrap();
            expected.push(root.canonicalize().unwrap());
        }
        expected.sort();
        let mut found = Vec::new();
        collect_installs(&temp.0, 5, &mut found);
        collect_installs(&expected[0], 5, &mut found);
        assert_eq!(found, expected);
        assert!(!is_install(&temp.0));
        assert!(resolve_install(&temp.0).unwrap_err().contains("multiple installations"));
        for root in found {
            assert_eq!(resolve_install(&root).unwrap(), root);
            let (metadata, dll) = load_install(&root).unwrap();
            assert_eq!(metadata, dll);
        }
    }

    #[test]
    fn incomplete_or_unrelated_game_is_not_auto_detected() {
        let temp = TempDir::new();
        std::fs::write(temp.0.join("GameAssembly.dll"), "dll").unwrap();
        assert!(resolve_install(&temp.0).is_err());
        std::fs::write(temp.0.join("global-metadata.dat"), "metadata").unwrap();
        assert!(!is_install(&temp.0));
        assert!(resolve_install(&temp.0).is_ok());
    }
}
