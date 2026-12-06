// Stage complete exports beside their destination and roll back failed publication.

use std::path::{Component, Path, PathBuf};

type Res<T> = Result<T, String>;

pub fn display(path: &Path) -> String {
    let value = path.display().to_string();
    if let Some(rest) = value.strip_prefix(r"\\?\UNC\") { format!(r"\\{rest}") }
    else { value.strip_prefix(r"\\?\").unwrap_or(&value).to_owned() }
}

pub fn manifest_path(path: &Path, directory: bool) -> PathBuf {
    if directory { path.join("manifest.txt") }
    else {
        let mut name = path.as_os_str().to_owned();
        name.push(".manifest");
        PathBuf::from(name)
    }
}

// Resolve existing ancestors as well as a destination that has not been created yet.
pub fn resolve(path: &Path) -> Res<PathBuf> {
    let absolute = std::path::absolute(path).map_err(|e| format!("resolve {}: {e}", display(path)))?;
    let mut resolved = PathBuf::new();
    for part in absolute.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => { resolved.pop(); }
            Component::Prefix(_) => { resolved.push(part.as_os_str()); }
            _ => {
                resolved.push(part.as_os_str());
                match std::fs::symlink_metadata(&resolved) {
                    Ok(_) => resolved = resolved.canonicalize().map_err(|e| format!("resolve {}: {e}", display(&resolved)))?,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => return Err(format!("inspect {}: {e}", display(&resolved))),
                }
            }
        }
    }
    Ok(resolved)
}

fn contains(parent: &Path, child: &Path) -> bool {
    #[cfg(windows)]
    { Path::new(&parent.to_string_lossy().to_lowercase()).components()
        .zip(Path::new(&child.to_string_lossy().to_lowercase()).components()).all(|(a, b)| a == b)
        && parent.components().count() <= child.components().count() }
    #[cfg(not(windows))]
    { child.starts_with(parent) }
}

#[cfg(windows)]
fn same_file(a: &Path, b: &Path) -> bool {
    use std::os::windows::io::AsRawHandle;
    #[repr(C)]
    #[derive(Default)]
    struct Info { attributes: u32, creation: [u32; 2], access: [u32; 2], write: [u32; 2], volume: u32,
        size_high: u32, size_low: u32, links: u32, index_high: u32, index_low: u32 }
    #[link(name = "kernel32")]
    unsafe extern "system" { fn GetFileInformationByHandle(file: *mut std::ffi::c_void, info: *mut Info) -> i32; }
    let identity = |path| -> Option<(u32, u32, u32)> {
        let file = std::fs::File::open(path).ok()?;
        let mut info = Info::default();
        if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 { return None; }
        Some((info.volume, info.index_high, info.index_low))
    };
    match (identity(a), identity(b)) { (Some(a), Some(b)) => a == b, _ => false }
}

#[cfg(unix)]
fn same_file(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (a.metadata(), b.metadata()) {
        (Ok(a), Ok(b)) => (a.dev(), a.ino()) == (b.dev(), b.ino()),
        _ => false,
    }
}

#[cfg(not(any(windows, unix)))]
fn same_file(_a: &Path, _b: &Path) -> bool { false }

pub fn validate(path: &Path, directory: bool, game: &Path, inputs: &[PathBuf]) -> Res<PathBuf> {
    if std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(format!("output {} is a link; choose a dedicated export location", display(path)));
    }
    let output = resolve(path)?;
    let game = resolve(game)?;
    let manifest = resolve(&manifest_path(&output, directory))?;
    for destination in [&output, &manifest] {
        if contains(&game, destination) || (directory && contains(destination, &game))
            || inputs.iter().any(|input| same_file(input, destination)) {
            return Err(format!("output {} overlaps the game installation or an input file; choose a folder outside {}",
                display(destination), display(&game)));
        }
    }
    check_destination(&output, directory)?;
    Ok(output)
}

fn entries(path: &Path) -> Res<Vec<std::fs::DirEntry>> {
    let mut entries = std::fs::read_dir(path).map_err(|e| format!("read {}: {e}", display(path)))?
        .collect::<Result<Vec<_>, _>>().map_err(|e| format!("read {}: {e}", display(path)))?;
    entries.sort_by_key(|e| e.file_name());
    Ok(entries)
}

fn files(root: &Path, dir: &Path, found: &mut Vec<String>) -> Res<()> {
    for entry in entries(dir)? {
        let path = entry.path();
        let kind = entry.file_type().map_err(|e| format!("inspect {}: {e}", display(&path)))?;
        if kind.is_symlink() { return Err(format!("export contains a link: {}; choose a dedicated folder", display(&path))); }
        if kind.is_dir() { files(root, &path, found)?; }
        else if kind.is_file() {
            let name = path.strip_prefix(root).unwrap().to_str().ok_or("export contains a non-Unicode filename")?.replace('\\', "/");
            if name != "manifest.txt" { found.push(name); }
        } else { return Err(format!("unsupported export entry {}", display(&path))); }
    }
    Ok(())
}

fn safe_relative(name: &str) -> bool {
    !name.is_empty() && !name.contains(['\\', ':', '\t', '\r', '\n'])
        && Path::new(name).components().all(|c| matches!(c, Component::Normal(_)))
}

pub fn records(manifest: &str) -> Option<Vec<(&str, &str)>> {
    if !manifest.lines().any(|line| line == "azursdk_manifest=2") { return None; }
    let count = manifest.lines().find_map(|line| line.strip_prefix("artifacts="))?.parse::<usize>().ok()?;
    let mut result = Vec::new();
    let mut names = std::collections::HashSet::new();
    for line in manifest.lines().filter_map(|line| line.strip_prefix("artifact=")) {
        let (digest, name) = line.split_once('\t')?;
        if digest.len() != 64 || !digest.bytes().all(|c| c.is_ascii_hexdigit())
            || !(name == "." || safe_relative(name)) || !names.insert(name) { return None; }
        result.push((name, digest));
    }
    if result.len() != count || result.is_empty() { return None; }
    Some(result)
}

fn check_destination(path: &Path, directory: bool) -> Res<()> {
    if !directory {
        let manifest = manifest_path(path, false);
        match std::fs::symlink_metadata(&manifest) {
            Ok(metadata) if !metadata.is_file() => return Err(format!(
                "manifest path {} must be a regular file; choose a different export destination to keep its contents safe", display(&manifest))),
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("inspect manifest {}: {error}", display(&manifest))),
        }
    }
    if !path.try_exists().map_err(|e| format!("inspect {}: {e}", display(path)))? { return Ok(()); }
    if directory != path.is_dir() {
        return Err(format!("output {} must be a {}; choose a different destination", display(path), if directory { "folder" } else { "file" }));
    }
    if !directory { return Ok(()); }
    let mut names = Vec::new();
    files(path, path, &mut names)?;
    let manifest = path.join("manifest.txt");
    if entries(path)?.is_empty() { return Ok(()); }
    let body = std::fs::read_to_string(&manifest).unwrap_or_default();
    let owned = records(&body);
    let legacy_web = ["build_id=", "metadata_sha256=", "module_sha256=", "generation_sha256=", "chunks="]
        .iter().all(|key| body.lines().any(|line| line.starts_with(key)));
    let legacy_name = |name: &str| name == "index.json" || name.strip_prefix("types-").and_then(|s| s.strip_suffix(".json"))
        .is_some_and(|digits| digits.len() >= 4 && digits.bytes().all(|b| b.is_ascii_digit()));
    if owned.is_none() && !legacy_web {
        return Err(format!("output folder {} is not an azurSDK export; choose an empty folder to keep its files safe", display(path)));
    }
    if let Some(name) = names.iter().find(|name| !owned.as_ref().is_some_and(|items| items.iter().any(|(owned, _)| owned == name))
        && !(legacy_web && owned.is_none() && legacy_name(name))) {
        return Err(format!("output folder contains an unrelated file ({name}); choose an empty folder or move that file before regenerating"));
    }
    fn check_folders(root: &Path, dir: &Path, owned: &[(&str, &str)]) -> Res<()> {
        for entry in entries(dir)? {
            if !entry.file_type().map_err(|e| e.to_string())?.is_dir() { continue; }
            let path = entry.path();
            let relative = path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
            let prefix = format!("{relative}/");
            if !owned.iter().any(|(name, _)| name.starts_with(&prefix)) {
                return Err(format!("output folder contains an unrelated folder ({relative}); choose an empty folder or move that folder before regenerating"));
            }
            check_folders(root, &path, owned)?;
        }
        Ok(())
    }
    check_folders(path, path, owned.as_deref().unwrap_or_default())?;
    Ok(())
}

pub fn digests(path: &Path, directory: bool) -> Res<Vec<(String, String)>> {
    let mut names = Vec::new();
    if directory { files(path, path, &mut names)?; } else { names.push(".".into()); }
    names.sort();
    names.into_iter().map(|name| {
        let artifact = if directory { path.join(&name) } else { path.to_owned() };
        let data = std::fs::read(&artifact).map_err(|e| format!("read {}: {e}", display(&artifact)))?;
        Ok((name, crate::sha256::sha256_hex(&data)))
    }).collect()
}

pub fn intact(path: &Path, directory: bool, manifest: &str) -> bool {
    let Some(records) = records(manifest) else { return false };
    if directory && records.iter().any(|(name, _)| *name == ".") { return false; }
    if !directory && (records.len() != 1 || records[0].0 != ".") { return false; }
    records.iter().all(|(name, digest)| {
        let artifact = if directory { path.join(name) } else { path.to_owned() };
        artifact.is_file() && std::fs::read(artifact).is_ok_and(|bytes| crate::sha256::sha256_hex(&bytes) == *digest)
    })
}

pub struct Transaction {
    pub data: PathBuf,
    stage: PathBuf,
    destination: PathBuf,
    directory: bool,
    preserve: bool,
}

impl Transaction {
    pub fn new(destination: &Path, directory: bool) -> Res<Self> {
        check_destination(destination, directory)?;
        let parent = destination.parent().ok_or("output needs a parent folder")?;
        std::fs::create_dir_all(parent).map_err(|e| format!("create {}: {e}", display(parent)))?;
        let mut reserved = None;
        for attempt in 0..100 {
            let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
            let stage = parent.join(format!(".azursdk-{}-{stamp}-{attempt}", std::process::id()));
            match std::fs::create_dir(&stage) {
                Ok(()) => { reserved = Some(stage); break; }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(format!("create staging folder {}: {e}", display(&stage))),
            }
        }
        let stage = reserved.ok_or("could not reserve an export staging folder")?;
        let tx = Self { data: stage.join("data"), stage, destination: destination.to_owned(), directory, preserve: false };
        if directory {
            std::fs::create_dir(&tx.data).map_err(|e| format!("create staging output: {e}"))?;
        }
        Ok(tx)
    }

    pub fn write_manifest(&self, body: &str) -> Res<()> {
        let path = manifest_path(&self.data, self.directory);
        std::fs::write(&path, body).map_err(|e| format!("write {}: {e}", display(&path)))
    }

    pub fn publish(mut self) -> Res<Option<PathBuf>> {
        check_destination(&self.destination, self.directory)?;
        let old = self.stage.join("previous");
        let old_manifest = self.stage.join("previous.manifest");
        let target_manifest = manifest_path(&self.destination, self.directory);
        let mut moves: Vec<(PathBuf, PathBuf)> = Vec::new();
        let mut move_path = |from: &Path, to: &Path| -> Res<()> {
            std::fs::rename(from, to).map_err(|e| format!("cannot replace {}: {e}", display(from)))?;
            moves.push((from.to_owned(), to.to_owned()));
            Ok(())
        };
        let result: Res<()> = (|| {
            if !self.directory && target_manifest.exists() {
                move_path(&target_manifest, &old_manifest).map_err(|e| format!("cannot replace manifest: {e}; existing output has not been changed"))?;
            }
            if self.destination.exists() { move_path(&self.destination, &old)?; }
            move_path(&self.data, &self.destination)?;
            if !self.directory { move_path(&manifest_path(&self.data, false), &target_manifest)?; }
            Ok(())
        })();
        if let Err(error) = result {
            for (from, to) in moves.iter().rev() {
                if let Err(rollback) = std::fs::rename(to, from) {
                    self.preserve = true;
                    return Err(format!("{error}; rollback failed: {rollback}. Previous files are retained at {}", display(&self.stage)));
                }
            }
            return Err(format!("{error}; previous export was preserved"));
        }
        if std::fs::remove_dir_all(&self.stage).is_err() {
            self.preserve = true;
            return Ok(Some(self.stage.clone()));
        }
        Ok(None)
    }
}

impl Drop for Transaction {
    fn drop(&mut self) { if !self.preserve { let _ = std::fs::remove_dir_all(&self.stage); } }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
            let dir = std::env::temp_dir().join(format!("azursdk-output-{}-{stamp}", std::process::id()));
            std::fs::create_dir(&dir).unwrap(); Self(dir)
        }
    }
    impl Drop for Temp { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

    fn marker(path: &Path, directory: bool) -> String {
        let items = digests(path, directory).unwrap();
        format!("azursdk_manifest=2\nartifacts={}\n{}", items.len(), items.iter()
            .map(|(name, hash)| format!("artifact={hash}\t{name}\n")).collect::<String>())
    }

    #[test]
    fn rejects_game_paths_ancestors_and_hard_link_aliases_before_writes() {
        let temp = Temp::new();
        let game = temp.0.join("game"); std::fs::create_dir(&game).unwrap();
        let input = game.join("GameAssembly.dll"); std::fs::write(&input, "original").unwrap();
        let alias = temp.0.join("alias"); std::fs::hard_link(&input, &alias).unwrap();
        for (path, directory) in [(game.join("new/SDK"), true), (input.clone(), false), (alias, false), (temp.0.clone(), true)] {
            assert!(validate(&path, directory, &game, &[input.clone()]).is_err(), "{}", path.display());
        }
        assert!(!game.join("new").exists());
        assert_eq!(std::fs::read_to_string(&input).unwrap(), "original");
    }

    #[test]
    fn resolves_roots_before_inspecting_drive_prefixes() {
        let temp = Temp::new();
        assert_eq!(resolve(&temp.0).unwrap(), temp.0.canonicalize().unwrap());
        let child = temp.0.join("new/../SDK");
        assert_eq!(resolve(&child).unwrap(), temp.0.canonicalize().unwrap().join("SDK"));
        #[cfg(windows)]
        if let Ok(drive) = std::env::var("SystemDrive") {
            let root = PathBuf::from(format!("{drive}\\"));
            assert_eq!(resolve(&root).unwrap(), root.canonicalize().unwrap());
        }
    }

    #[test]
    fn verifies_content_and_replaces_whole_owned_directory_without_stale_files() {
        let temp = Temp::new(); let out = temp.0.join("SDK");
        let tx = Transaction::new(&out, true).unwrap();
        std::fs::write(tx.data.join("old.hpp"), "old").unwrap();
        let old = marker(&tx.data, true); tx.write_manifest(&old).unwrap(); tx.publish().unwrap();
        assert!(intact(&out, true, &old));
        std::fs::write(out.join("old.hpp"), "{").unwrap();
        assert!(!intact(&out, true, &old));
        let tx = Transaction::new(&out, true).unwrap();
        std::fs::write(tx.data.join("new.hpp"), "new").unwrap();
        tx.write_manifest(&marker(&tx.data, true)).unwrap(); tx.publish().unwrap();
        assert!(!out.join("old.hpp").exists());
        std::fs::write(out.join("user.txt"), "keep").unwrap();
        assert!(Transaction::new(&out, true).err().unwrap().contains("unrelated file"));
        assert_eq!(std::fs::read_to_string(out.join("user.txt")).unwrap(), "keep");
        let unrelated = temp.0.join("unrelated");
        std::fs::create_dir_all(unrelated.join("user-empty-folder")).unwrap();
        assert!(Transaction::new(&unrelated, true).is_err());
    }

    #[test]
    fn interrupted_staging_keeps_previous_output_and_marker() {
        let temp = Temp::new(); let out = temp.0.join("sdk.hpp");
        std::fs::write(&out, "old").unwrap(); std::fs::write(manifest_path(&out, false), "old marker").unwrap();
        {
            let tx = Transaction::new(&out, false).unwrap();
            std::fs::write(&tx.data, "partial").unwrap();
        }
        assert_eq!(std::fs::read_to_string(&out).unwrap(), "old");
        let tx = Transaction::new(&out, false).unwrap();
        std::fs::write(&tx.data, "new").unwrap();
        // The missing staged marker forces rollback after replacing the data file.
        assert!(tx.publish().unwrap_err().contains("previous export was preserved"));
        assert_eq!(std::fs::read_to_string(&out).unwrap(), "old");
        assert_eq!(std::fs::read_to_string(manifest_path(&out, false)).unwrap(), "old marker");
    }

    #[test]
    fn manifest_sidecar_directories_are_preserved_before_staging_and_publication() {
        let temp = Temp::new();
        for exists in [false, true] {
            let out = temp.0.join(if exists { "existing.hpp" } else { "new.json" });
            if exists { std::fs::write(&out, "old output").unwrap(); }
            let sidecar = manifest_path(&out, false);
            let game = sidecar.join("game");
            std::fs::create_dir_all(&game).unwrap();
            let input = game.join("GameAssembly.dll");
            std::fs::write(&input, "original input").unwrap();
            let error = validate(&out, false, &game, &[input.clone()]).unwrap_err();
            assert!(error.contains("manifest path") && error.contains("regular file"), "{error}");
            assert!(Transaction::new(&out, false).err().unwrap().contains("regular file"));
            assert_eq!(std::fs::read_to_string(&input).unwrap(), "original input");
            assert_eq!(out.exists(), exists);
            if exists { assert_eq!(std::fs::read_to_string(&out).unwrap(), "old output"); }
        }

        let out = temp.0.join("late.hpp");
        std::fs::write(&out, "previous output").unwrap();
        let tx = Transaction::new(&out, false).unwrap();
        std::fs::write(&tx.data, "new output").unwrap();
        tx.write_manifest(&marker(&tx.data, false)).unwrap();
        let sidecar = manifest_path(&out, false);
        std::fs::create_dir(&sidecar).unwrap();
        std::fs::write(sidecar.join("notes.txt"), "keep these notes").unwrap();
        assert!(tx.publish().unwrap_err().contains("regular file"));
        assert_eq!(std::fs::read_to_string(&out).unwrap(), "previous output");
        assert_eq!(std::fs::read_to_string(sidecar.join("notes.txt")).unwrap(), "keep these notes");
    }

    #[cfg(windows)]
    #[test]
    fn locked_export_directory_keeps_its_index_and_chunks_together() {
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn CreateFileW(path: *const u16, access: u32, share: u32, security: *const std::ffi::c_void,
                disposition: u32, flags: u32, template: isize) -> isize;
            fn CloseHandle(handle: isize) -> i32;
        }
        let temp = Temp::new(); let out = temp.0.join("web");
        let tx = Transaction::new(&out, true).unwrap();
        std::fs::write(tx.data.join("index.json"), "old index").unwrap();
        std::fs::write(tx.data.join("types-0000.json"), "old chunk").unwrap();
        tx.write_manifest(&marker(&tx.data, true)).unwrap(); tx.publish().unwrap();
        let tx = Transaction::new(&out, true).unwrap();
        std::fs::write(tx.data.join("index.json"), "new index").unwrap();
        std::fs::write(tx.data.join("types-0000.json"), "new chunk").unwrap();
        tx.write_manifest(&marker(&tx.data, true)).unwrap();
        let path: Vec<_> = out.as_os_str().encode_wide().chain(Some(0)).collect();
        let handle = unsafe { CreateFileW(path.as_ptr(), 0x8000_0000, 3, std::ptr::null(), 3, 0x0200_0000, 0) };
        assert_ne!(handle, -1, "{}", std::io::Error::last_os_error());
        let result = tx.publish();
        unsafe { CloseHandle(handle); }
        assert!(result.unwrap_err().contains("previous export was preserved"));
        assert_eq!(std::fs::read_to_string(out.join("index.json")).unwrap(), "old index");
        assert_eq!(std::fs::read_to_string(out.join("types-0000.json")).unwrap(), "old chunk");
        assert!(intact(&out, true, &std::fs::read_to_string(out.join("manifest.txt")).unwrap()));
    }
}
