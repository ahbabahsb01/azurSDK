// Azur Promilia IL2CPP offset dumper / metadata workbench (library half of the CLI).

use crate::{il2cpp, meta, offsets, pe, runtime, sha256, vm};

use std::path::{Path, PathBuf};

pub type Res<T> = Result<T, String>;

pub fn usage() -> String {
    r#"azursdk <command> [args] -- IL2CPP SDK generator + metadata/offset workbench

Getting started (PowerShell: use .\azursdk.exe instead of azursdk):
  azursdk                              guided setup; writes sdk.hpp
  azursdk detect                       list detected game folders
  azursdk sdk.hpp                       generate a C++17 header
  azursdk --install "C:\Games\Azur Promilia" sdk.hpp

Generator (optional gen prefix; AZUP_GAME_DIR also sets the game folder):
  azursdk [gen] <output> [options]
  --install <dir> / --game-dir <dir>     choose one game installation
  --format hpp|json|web                 header (default), JSON, or web data folder
  --filter <text>                       include matching type/namespace names
  --helpers                            include generated helper types
  --force                              regenerate even when up to date
  --watch --interval <seconds>          check for updates; Ctrl+C to stop (default: 5s)
  --quiet                              print only the absolute output path on success
  -h / --help                          show this help without generating files

Output paths are relative to the current working folder. The final message shows
the full location. Unchanged output is reused only when its files and options match.

Workbench:
  info    --game-dir <dir>              build id, engine version, module hashes, ACE surface
  pe      <module.dll>                  PE sections, image base, export summary
  exports <module.dll> [substr]         list exports (default: il2cpp_*)
  meta    <global-metadata.dat>         classify + container/entropy report
  decode  <global-metadata.dat> <out>   strip the 0x150 container prefix -> stock blob
  decrypt <global-metadata.dat> <GameAssembly.dll> <out>  VM decrypt (native, no Python)
  types   <global-metadata.dat>         list type names (stock IL2CPP only)
  strings <global-metadata.dat> <pat>   search the string heap (stock/metadata)
  dump    <global-metadata.dat> [out]  type/field/method structural dump
  methods <meta> <GameAssembly.dll> [out] [--filter s]   method name -> RVA
  fields  <meta> <GameAssembly.dll> [out] [--filter s]   field name -> offset
  cs      <meta> <GameAssembly.dll> [out.cs] [--filter s]  combined C#-style dump
  crack   <game-dir> <out-dir> [--filter s] [--cs]  full pipeline (decrypt+dumps)
  find    <meta> <GameAssembly.dll> <query>          quick RVA/offset lookup
  rt      --exe <name.exe> [--module M] attach read-only, print module base+size

Exit codes: 0 ok, 2 usage, 3 not found, 4 unsupported/format, 1 io/other."#
        .to_string()
}

fn arg_after(args: &[String], key: &str) -> Option<String> {
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == key {
            return it.next().cloned();
        }
    }
    None
}

fn read_file(p: &Path) -> Res<Vec<u8>> {
    std::fs::read(p).map_err(|e| format!("read {}: {e}", p.display()))
}

fn write_file(p: &Path, data: impl AsRef<[u8]>) -> Res<()> {
    std::fs::write(p, data).map_err(|e| format!("write {}: {e}", p.display()))
}

#[test]
fn failed_output_write_reports_its_destination() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"));
    let error = write_file(path, "cannot overwrite a directory").unwrap_err();
    assert!(error.starts_with("write "));
    assert!(error.contains(&path.display().to_string()));
}

fn cmd_info(args: &[String]) -> Res<i32> {
    let dir = arg_after(args, "--game-dir").ok_or("missing --game-dir")?;
    let root = PathBuf::from(&dir);
    // The client sits under <root>/YostarGames/<tag>/. Find the manifest by bounded search.
    let cfg = find_file(&root, "game-launcher-config.json", 4)
        .ok_or_else(|| format!("game-launcher-config.json not found under {}", root.display()))?;
    let base = cfg.parent().unwrap_or(&root).to_path_buf();
    let _ = &root;

    println!("game dir : {}", base.display());
    if let Ok(s) = std::fs::read_to_string(&cfg) {
        for k in ["tag", "name", "version", "vc"] {
            if let Some(v) = json_str(&s, k) {
                println!("{k:<9}: {v}");
            }
        }
    }
    let boot = base.join("AzurPromiliaJP_Data").join("boot.config");
    if let Ok(s) = std::fs::read_to_string(&boot) {
        if let Some(g) = key_val(&s, "build-guid") {
            println!("build-guid: {g}");
        }
    }
    println!("engine   : Unity IL2CPP (x64)");
    println!();
    for name in ["GameAssembly.dll", "UnityPlayer.dll"] {
        let p = base.join(name);
        if p.exists() {
            let data = read_file(&p)?;
            println!(
                "{name:<18} {:>12} bytes  sha256 {}",
                data.len(),
                sha256::sha256_hex(&data)
            );
        }
    }
    let md = base
        .join("AzurPromiliaJP_Data")
        .join("il2cpp_data")
        .join("Metadata")
        .join("global-metadata.dat");
    if md.exists() {
        let data = read_file(&md)?;
        println!(
            "{:<18} {:>12} bytes  magic 0x{:08X}",
            "global-metadata",
            data.len(),
            meta::le32(&data, 0).unwrap_or(0)
        );
    }
    println!();
    let ace = base.join("AntiCheatExpert");
    let ace_sys = ace.join("ACE-BASE.sys");
    println!(
        "anti-cheat : {} ({})",
        if ace.exists() { "AntiCheatExpert (ACE) present" } else { "none found" },
        if ace_sys.exists() { "kernel driver ACE-BASE.sys" } else { "no kernel driver on disk" }
    );
    Ok(0)
}

fn cmd_pe(args: &[String]) -> Res<i32> {
    let path = args.iter().find(|a| !a.starts_with("--") && a.ends_with(".dll") || a.ends_with(".exe"))
        .cloned()
        .ok_or("missing module path")?;
    let pe = pe::Pe::open(&path)?;
    println!("module     : {path}");
    println!("machine    : 0x{:04X} ({})", pe.machine, if pe.is_64() { "x64" } else { "x86" });
    println!("subsystem  : {}", pe.subsystem);
    println!("image base : 0x{:X}", pe.image_base);
    println!("entry rva  : 0x{:X}", pe.entry_rva);
    println!("sections   : {}", pe.sections.len());
    for s in &pe.sections {
        println!(
            "  {:<10} VA=0x{:08X} VS=0x{:08X} RAW=0x{:08X} RS=0x{:08X}",
            s.name, s.va, s.vsize, s.raw, s.rsize
        );
    }
    println!("exports    : {} (il2cpp_*: {})", pe.exports.len(), pe.il2cpp_exports().len());
    Ok(0)
}

fn cmd_exports(args: &[String]) -> Res<i32> {
    let path = args.iter().find(|a| a.ends_with(".dll") || a.ends_with(".exe"))
        .cloned().ok_or("missing module path")?;
    let filt = arg_after(args, "--match").unwrap_or_else(|| "il2cpp_".to_string());
    let pe = pe::Pe::open(&path)?;
    for (name, rva) in &pe.exports {
        if name.contains(&filt) {
            println!("0x{rva:08X}  {name}");
        }
    }
    Ok(0)
}

fn cmd_decode(args: &[String]) -> Res<i32> {
    let pos: Vec<&String> = args.iter().filter(|a| !a.starts_with("--")).collect();
    if pos.len() < 2 {
        return Err("usage: decode <global-metadata.dat> <out.dat>".into());
    }
    let mut data = read_file(Path::new(pos[0]))?;
    let magic = meta::le32(&data, 0).unwrap_or(0);
    if magic != meta::MAGIC_OUTER {
        return Err(format!("not an Azur container (magic 0x{magic:08X})"));
    }
    data.drain(0..meta::INNER_OFF);
    data[0..4].copy_from_slice(&meta::MAGIC_STD.to_le_bytes());
    std::fs::write(pos[1], &data).map_err(|e| format!("write {}: {e}", pos[1]))?;
    println!(
        "stripped 0x{:X} prefix, patched magic -> {} ({} bytes)",
        meta::INNER_OFF,
        pos[1],
        data.len()
    );
    Ok(0)
}

fn cmd_decrypt(args: &[String]) -> Res<i32> {
    let pos: Vec<&String> = args.iter().filter(|a| !a.starts_with("--")).collect();
    if pos.len() < 3 {
        return Err("usage: decrypt <global-metadata.dat> <GameAssembly.dll> <out.dat>".into());
    }
    let data = read_file(Path::new(pos[0]))?;
    let dll = pe::Pe::open(pos[1])?;
    let out = vm::decrypt(&data, &dll)?;
    std::fs::write(pos[2].as_str(), &out).map_err(|e| format!("write {}: {e}", pos[2]))?;
    let magic = meta::le32(&out, 0).unwrap_or(0);
    println!(
        "decrypted {} bytes -> {}; IL2CPP magic 0x{magic:08X}{}",
        out.len(),
        pos[2],
        if magic == meta::MAGIC_STD { " (valid)" } else { "" }
    );
    Ok(0)
}

fn cmd_meta(args: &[String]) -> Res<i32> {
    let path = args.iter().find(|a| !a.starts_with("--")).ok_or("missing metadata path")?;
    let data = read_file(Path::new(path))?;
    print!("{}", meta::report(&data));
    Ok(0)
}

fn cmd_types(args: &[String]) -> Res<i32> {
    let path = args.iter().find(|a| !a.starts_with("--")).ok_or("missing metadata path")?;
    let data = read_file(Path::new(path))?;
    let md = il2cpp::Metadata::from_bytes(data)?;
    let mut out = String::new();
    md.dump_types(&mut out)?;
    print!("{out}");
    Ok(0)
}

fn cmd_strings(args: &[String]) -> Res<i32> {
    let pos: Vec<&String> = args.iter().filter(|a| !a.starts_with("--")).collect();
    if pos.len() < 2 {
        return Err("usage: strings <metadata> <pattern>".into());
    }
    let data = read_file(Path::new(pos[0]))?;
    let md = il2cpp::Metadata::from_bytes(data)?;
    let hits = md.search_strings(pos[1]);
    for s in &hits {
        println!("{s}");
    }
    eprintln!("{} match(es)", hits.len());
    Ok(0)
}

fn cmd_dump(args: &[String]) -> Res<i32> {
    let pos: Vec<&String> = args.iter().filter(|a| !a.starts_with("--")).collect();
    if pos.is_empty() {
        return Err("usage: dump <metadata> [out.txt]".into());
    }
    let data = read_file(Path::new(pos[0]))?;
    let md = il2cpp::Metadata::from_bytes(data)?;
    let mut out = String::new();
    md.dump_full(&mut out)?;
    match pos.get(1) {
        Some(p) => {
            std::fs::write(p.as_str(), &out).map_err(|e| format!("write {p}: {e}"))?;
            eprintln!("wrote {} ({} bytes)", p, out.len());
        }
        None => print!("{out}"),
    }
    Ok(0)
}

fn cmd_methods(args: &[String]) -> Res<i32> {
    let mut pos: Vec<&String> = Vec::new();
    let mut filter: Option<String> = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--filter" {
            filter = it.next().cloned();
        } else if a.starts_with("--") {
            // ignore other flags
        } else {
            pos.push(a);
        }
    }
    if pos.len() < 2 {
        return Err("usage: methods <metadata> <GameAssembly.dll> [out.tsv] [--filter s]".into());
    }
    let data = read_file(Path::new(pos[0]))?;
    let md = il2cpp::Metadata::from_bytes(data)?;
    let dll = pe::Pe::open(pos[1])?;
    let list = offsets::resolve_method_rvas(&md, &dll, filter.as_deref())?;
    let mut out = String::new();
    for m in &list {
        out.push_str(&format!(
            "0x{:08X}\t{}::{}({})\t-> {}\n",
            m.rva,
            m.type_name,
            m.method_name,
            m.params.join(", "),
            m.return_type
        ));
    }
    match pos.get(2) {
        Some(p) => {
            std::fs::write(p.as_str(), &out).map_err(|e| format!("write {p}: {e}"))?;
            eprintln!("wrote {} methods -> {p}", list.len());
        }
        None => print!("{out}"),
    }
    Ok(0)
}

fn cmd_fields(args: &[String]) -> Res<i32> {
    let mut pos: Vec<&String> = Vec::new();
    let mut filter: Option<String> = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--filter" {
            filter = it.next().cloned();
        } else if a.starts_with("--") {
        } else {
            pos.push(a);
        }
    }
    if pos.len() < 2 {
        return Err("usage: fields <metadata> <GameAssembly.dll> [out.tsv] [--filter s]".into());
    }
    let data = read_file(Path::new(pos[0]))?;
    let md = il2cpp::Metadata::from_bytes(data)?;
    let dll = pe::Pe::open(pos[1])?;
    let list = offsets::field_offsets(&md, &dll, filter.as_deref())?;
    let mut out = String::new();
    for f in &list {
        out.push_str(&format!(
            "0x{:04X}\t{}::{}\t{}\n",
            f.offset, f.type_name, f.field_name, f.field_type
        ));
    }
    match pos.get(2) {
        Some(p) => {
            std::fs::write(p.as_str(), &out).map_err(|e| format!("write {p}: {e}"))?;
            eprintln!("wrote {} fields -> {p}", list.len());
        }
        None => print!("{out}"),
    }
    Ok(0)
}

fn cmd_cs(args: &[String]) -> Res<i32> {
    let mut pos: Vec<&String> = Vec::new();
    let mut filter: Option<String> = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--filter" {
            filter = it.next().cloned();
        } else if a.starts_with("--") {
        } else {
            pos.push(a);
        }
    }
    if pos.len() < 2 {
        return Err("usage: cs <metadata> <GameAssembly.dll> [out.cs] [--filter s]".into());
    }
    let data = read_file(Path::new(pos[0]))?;
    let md = il2cpp::Metadata::from_bytes(data)?;
    let dll = pe::Pe::open(pos[1])?;

    let fields = offsets::field_offsets(&md, &dll, filter.as_deref())?;
    let methods = offsets::resolve_method_rvas(&md, &dll, filter.as_deref())?;
    let out = cs_string(&md, &dll, &fields, &methods)?;
    match pos.get(2) {
        Some(p) => {
            std::fs::write(p.as_str(), &out).map_err(|e| format!("write {p}: {e}"))?;
            eprintln!("wrote cs dump -> {p} ({} bytes)", out.len());
        }
        None => print!("{out}"),
    }
    Ok(0)
}

fn u32at(d: &[u8], o: usize) -> u32 {
    d.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).unwrap_or(0)
}

fn cmd_crack(args: &[String]) -> Res<i32> {
    let pos: Vec<&String> = args.iter().filter(|a| !a.starts_with("--")).collect();
    let game = arg_after(args, "--game-dir")
        .or_else(|| pos.first().map(|s| s.to_string()))
        .ok_or("usage: crack <game-dir> <out-dir> [--cs]")?;
    let out = arg_after(args, "--out")
        .or_else(|| pos.get(1).map(|s| s.to_string()))
        .ok_or("usage: crack <game-dir> <out-dir> [--cs]")?;
    let want_cs = args.iter().any(|a| a == "--cs");

    std::fs::create_dir_all(&out).map_err(|e| format!("mkdir {out}: {e}"))?;
    let dllpath = find_file(Path::new(&game), "GameAssembly.dll", 5)
        .ok_or("GameAssembly.dll not found under game-dir")?;
    let metapath = find_file(Path::new(&game), "global-metadata.dat", 7)
        .ok_or("global-metadata.dat not found under game-dir")?;
    println!("dll : {}", dllpath.display());
    println!("meta: {}", metapath.display());

    let dll = pe::Pe::open(dllpath.to_str().ok_or("bad path")?)?;
    let raw = read_file(&metapath)?;
    let dec = vm::decrypt(&raw, &dll)?;
    let out_meta = Path::new(&out).join("global-metadata.decrypted.dat");
    write_file(&out_meta, &dec)?;
    println!("decrypted -> {} ({} bytes)", out_meta.display(), dec.len());

    let md = il2cpp::Metadata::from_bytes(dec)?;
    let filter = arg_after(args, "--filter");

    let mut ty = String::new();
    md.dump_types(&mut ty)?;
    write_file(&Path::new(&out).join("types.txt"), &ty)?;
    println!("types: {} lines", ty.lines().count());

    let fields = offsets::field_offsets(&md, &dll, filter.as_deref())?;
    let mut ft = String::new();
    for f in &fields {
        ft.push_str(&format!("0x{:04X}\t{}::{}\t{}\n", f.offset, f.type_name, f.field_name, f.field_type));
    }
    write_file(&Path::new(&out).join("fields.tsv"), &ft)?;
    println!("fields: {}", fields.len());

    let methods = offsets::resolve_method_rvas(&md, &dll, filter.as_deref())?;
    let mut mt = String::new();
    for m in &methods {
        mt.push_str(&format!(
            "0x{:08X}\t{}::{}({})\t-> {}\n",
            m.rva, m.type_name, m.method_name, m.params.join(", "), m.return_type
        ));
    }
    write_file(&Path::new(&out).join("methods.tsv"), &mt)?;
    println!("methods: {}", methods.len());

    if want_cs {
        let cs = cs_string(&md, &dll, &fields, &methods)?;
        write_file(&Path::new(&out).join("dump.cs"), &cs)?;
        println!("cs: {} bytes", cs.len());
    }
    Ok(0)
}

fn cs_string(
    md: &il2cpp::Metadata,
    dll: &pe::Pe,
    fields: &[offsets::FieldOffset],
    methods: &[offsets::MethodRva],
) -> Res<String> {
    let mut fmap: std::collections::HashMap<usize, Vec<&offsets::FieldOffset>> = Default::default();
    for f in fields {
        fmap.entry(f.type_index).or_default().push(f);
    }
    let mut mmap: std::collections::HashMap<usize, Vec<&offsets::MethodRva>> = Default::default();
    for m in methods {
        mmap.entry(m.type_index).or_default().push(m);
    }
    let tstride = md.table_stride("typeDefinitions", true).ok_or("typedef stride")?;
    let tn = md.table_elems("typeDefinitions", tstride);
    let (toff, _) = md.table("typeDefinitions").ok_or("typedefs")?;
    let d = &md.data;
    let mut out = String::from("// azup-dumper — type/field/method dump (Offset / RVA)\n\n");
    for t in 0..tn {
        let te = toff as usize + t * tstride;
        let ns = md.str_at(u32at(d, te + 4));
        let nm = md.str_at(u32at(d, te));
        if nm.is_empty() {
            continue;
        }
        let fs = fmap.get(&t);
        let ms = mmap.get(&t);
        if fs.is_none() && ms.is_none() {
            continue;
        }
        let full = if ns.is_empty() { nm.clone() } else { format!("{ns}.{nm}") };
        let is_enum = offsets::typedef_parent_name(md, dll, tstride, toff, t) == "System.Enum";
        if is_enum {
            out.push_str(&format!("// {full}\npublic enum {nm} {{\n"));
            if let Some(fs) = fs {
                for f in fs {
                    out.push_str(&format!("    {}, // {}\n", f.field_name, f.offset));
                }
            }
            out.push_str("}\n\n");
            continue;
        }
        out.push_str(&format!("// {full}\npublic class {nm} {{\n"));
        if let Some(fs) = fs {
            for f in fs {
                let s = if f.is_static { "static " } else { "" };
                out.push_str(&format!(
                    "    public {s}{} {}; // 0x{:X}\n",
                    f.field_type, f.field_name, f.offset
                ));
            }
        }
        if let Some(ms) = ms {
            for m in ms {
                out.push_str(&format!(
                    "    public {} {}({}); // RVA: 0x{:X}\n",
                    m.return_type, m.method_name, m.params.join(", "), m.rva
                ));
            }
        }
        out.push_str("}\n\n");
    }
    Ok(out)
}

fn cmd_find(args: &[String]) -> Res<i32> {
    let pos: Vec<&String> = args.iter().filter(|a| !a.starts_with("--")).collect();
    if pos.len() < 3 {
        return Err("usage: find <metadata> <GameAssembly.dll> <Type.method | substring>".into());
    }
    let data = read_file(Path::new(pos[0]))?;
    let md = il2cpp::Metadata::from_bytes(data)?;
    let dll = pe::Pe::open(pos[1])?;
    let q = pos[2].as_str();
    let mut hits = 0;
    for m in offsets::resolve_method_rvas(&md, &dll, None)? {
        if format!("{}.{}", m.type_name, m.method_name).contains(q)
            || format!("{}::{}", m.type_name, m.method_name).contains(q) {
            println!(
                "0x{:08X}\t{}::{}({})\t-> {}",
                m.rva, m.type_name, m.method_name, m.params.join(", "), m.return_type
            );
            hits += 1;
        }
    }
    for f in offsets::field_offsets(&md, &dll, None)? {
        if format!("{}.{}", f.type_name, f.field_name).contains(q)
            || format!("{}::{}", f.type_name, f.field_name).contains(q) {
            println!("0x{:04X}\t{}::{} [{}]", f.offset, f.type_name, f.field_name, f.field_type);
            hits += 1;
        }
    }
    if hits == 0 {
        eprintln!("no matches for {q:?}");
    } else {
        eprintln!("{hits} match(es)");
    }
    Ok(0)
}


fn cmd_rt(args: &[String]) -> Res<i32> {    let exe = arg_after(args, "--exe").unwrap_or_else(|| "AzurPromiliaJP.exe".to_string());
    let module = arg_after(args, "--module").unwrap_or_else(|| "GameAssembly.dll".to_string());
    let proc = runtime::Process::open(&exe)?;
    println!("attached to {exe} (pid {})", proc.pid);
    if let Ok(m) = proc.module(&module) {
        println!("{} base=0x{:X} size=0x{:X}", m.name, m.base, m.size);
        // sanity: read the PE signature and the il2cpp magic at the expected global.
        if let Ok(hdr) = proc.read(m.base, 0x40) {
            if hdr.len() >= 2 && &hdr[0..2] == b"MZ" {
                println!("PE header readable");
            }
        }
    } else {
        println!("module {module} not loaded yet");
    }
    Ok(0)
}

pub fn find_file(dir: &Path, name: &str, depth: usize) -> Option<PathBuf> {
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
    if let Some(stripped) = rest.strip_prefix('"') {
        let end = stripped.find('"')?;
        Some(stripped[..end].to_string())
    } else {
        None
    }
}

pub fn key_val(s: &str, key: &str) -> Option<String> {
    for line in s.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix(&format!("{key}=")) {
            return Some(rest.trim().to_string());
        }
    }
    None
}

/// Dispatch a dumper/workbench command (`argv[0]` is the command name).
pub fn dispatch(args: &[String]) -> Res<i32> {
    let cmd = args[0].as_str();
    let rest = &args[1..];
    match cmd {
        "info" => cmd_info(rest),
        "pe" => cmd_pe(rest),
        "exports" => cmd_exports(rest),
        "meta" => cmd_meta(rest),
        "decode" => cmd_decode(rest),
        "decrypt" => cmd_decrypt(rest),
        "types" => cmd_types(rest),
        "strings" => cmd_strings(rest),
        "dump" => cmd_dump(rest),
        "methods" => cmd_methods(rest),
        "fields" => cmd_fields(rest),
        "cs" => cmd_cs(rest),
        "crack" => cmd_crack(rest),
        "find" => cmd_find(rest),
        "rt" => cmd_rt(rest),
        "help" => {
            println!("{}", usage());
            Ok(0)
        }
        other => Err(format!("unknown command: {other}")),
    }
}
