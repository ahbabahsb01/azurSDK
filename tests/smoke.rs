// smoke.rs -- end-to-end tests over the metadata artifacts kept beside the repo.
//
// Skips quietly when the artifacts are absent (fresh clones), so the suite
// stays green everywhere but exercises the real parser where the data exists.
// Override the location with AZUP_ARTIFACTS.

use azup_dumper::{il2cpp, meta, pe, sdk, sha256, vm};

struct TempOutput(std::path::PathBuf);

impl TempOutput {
    fn new() -> Self {
        let id = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let path = std::env::temp_dir().join(format!("azursdk-cli-{}-{id}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempOutput {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}

fn generate(game: &str, out: &std::path::Path, args: &[&str]) -> std::process::Output {
    std::process::Command::new(env!("CARGO_BIN_EXE_azursdk"))
        .args(["--install", game]).arg(out).args(args).env("NO_COLOR", "1").output().unwrap()
}

fn successful(result: std::process::Output) -> String {
    assert!(result.status.success(), "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&result.stdout), String::from_utf8_lossy(&result.stderr));
    String::from_utf8(result.stdout).unwrap()
}

#[test]
#[ignore = "requires AZUP_TEST_GAME_DIR pointing to a complete local installation"]
fn installed_game_generation_cache_and_formats() {
    let game = std::env::var("AZUP_TEST_GAME_DIR").expect("set AZUP_TEST_GAME_DIR");
    let temp = TempOutput::new();
    let output = std::path::absolute(temp.0.join("nested/sdk.hpp")).unwrap();
    let options = ["--filter", "BasePlayerController"];
    let first = successful(generate(&game, &output, &options));
    assert!(first.contains(&output.display().to_string()));
    assert!(std::fs::read_to_string(&output).unwrap().contains("fn_Update"));
    assert!(successful(generate(&game, &output, &options)).contains("up to date"));
    assert_eq!(successful(generate(&game, &output, &["--filter", "BasePlayerController", "--quiet"])).trim(), output.display().to_string());

    std::fs::remove_file(&output).unwrap();
    assert!(successful(generate(&game, &output, &options)).contains("write header"));
    assert!(output.is_file());
    assert!(successful(generate(&game, &output, &["--filter", "CoolDown"])).contains("write header"));
    assert!(std::fs::read_to_string(&output).unwrap().contains("CoolDown"));
    assert!(successful(generate(&game, &output, &["--filter", "CoolDown", "--helpers"])).contains("write header"));

    let json = ["--filter", "CoolDown", "--format", "json"];
    #[cfg(windows)]
    {
        let manifest = std::path::PathBuf::from(format!("{}.manifest", output.display()));
        let before = std::fs::read(&output).unwrap();
        use std::os::windows::fs::OpenOptionsExt;
        let locked = std::fs::OpenOptions::new().read(true).share_mode(1).open(&manifest).unwrap();
        let result = generate(&game, &output, &json);
        drop(locked);
        assert_eq!(result.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&result.stderr).contains("cannot replace manifest"));
        assert_eq!(std::fs::read(&output).unwrap(), before, "failed manifest replacement must not overwrite the header");
        assert!(successful(generate(&game, &output, &["--filter", "CoolDown", "--helpers"])).contains("up to date"));
    }
    let result = successful(generate(&game, &output, &json));
    assert!(result.contains("write JSON"));
    assert!(!result.contains("0 structs"));
    assert!(std::fs::read_to_string(&output).unwrap().starts_with('{'));
    assert!(successful(generate(&game, &output, &json)).contains("up to date"));

    let web = temp.0.join("web");
    let options = ["--filter", "CoolDown", "--format", "web"];
    let result = successful(generate(&game, &web, &options));
    assert!(result.contains("write web data"));
    assert!(!result.contains("0 structs"));
    assert!(web.join("manifest.txt").is_file());
    assert!(successful(generate(&game, &web, &options)).contains("up to date"));
    std::fs::remove_file(web.join("types-0000.json")).unwrap();
    assert!(successful(generate(&game, &web, &options)).contains("write web data"));
    assert!(web.join("types-0000.json").is_file());
}

#[test]
#[ignore = "requires AZUP_TEST_GAME_DIR pointing to a complete local installation"]
fn installed_game_crack_reports_every_blocked_output() {
    let game = std::env::var("AZUP_TEST_GAME_DIR").expect("set AZUP_TEST_GAME_DIR");
    let temp = TempOutput::new();
    for name in ["types.txt", "fields.tsv", "methods.tsv", "dump.cs"] {
        let out = temp.0.join(name.replace('.', "-"));
        let blocked = out.join(name);
        std::fs::create_dir_all(&blocked).unwrap();
        let result = std::process::Command::new(env!("CARGO_BIN_EXE_azursdk"))
            .arg("crack").arg(&game).arg(&out).args(["--filter", "BasePlayerController", "--cs"])
            .env("NO_COLOR", "1").output().unwrap();
        assert_eq!(result.status.code(), Some(1), "blocked file: {name}");
        assert!(String::from_utf8_lossy(&result.stderr).contains(&blocked.display().to_string()),
            "blocked file {name}: {}", String::from_utf8_lossy(&result.stderr));
    }
}

#[test]
fn generator_rejects_bad_arguments_before_reading_game_files() {
    let cases: &[&[&str]] = &[
        &["sdk.hpp", "--install"], &["sdk.hpp", "--filter"],
        &["sdk.hpp", "--format"], &["sdk.hpp", "--interval"],
        &["sdk.hpp", "--filter", "--force"], &["sdk.hpp", "--quieet"],
        &["sdk.hpp", "-x"], &["first.hpp", "second.hpp"],
        &["sdk.hpp", "--format", "jsno"], &["sdk.hpp", "--interval", "0"],
        &["sdk.hpp", "--interval", "-1"], &["sdk.hpp", "--interval", "oops"],
    ];
    for args in cases {
        let result = std::process::Command::new(env!("CARGO_BIN_EXE_azursdk"))
            .args(*args).env("NO_COLOR", "1").output().unwrap();
        assert_eq!(result.status.code(), Some(2), "arguments: {args:?}");
        assert!(String::from_utf8_lossy(&result.stderr).contains("error"));
        assert!(result.stdout.is_empty(), "must not begin generation: {args:?}");
    }
}

#[test]
fn generator_help_is_safe_in_every_position() {
    for args in [vec!["--help"], vec!["gen", "--help"], vec!["sdk.hpp", "--help"],
        vec!["--install", "nonexistent-game", "sdk.hpp", "-h"]] {
        let result = std::process::Command::new(env!("CARGO_BIN_EXE_azursdk"))
            .args(&args).env("NO_COLOR", "1").output().unwrap();
        assert!(result.status.success(), "arguments: {args:?}");
        let stdout = String::from_utf8_lossy(&result.stdout);
        assert!(stdout.contains("Getting started"));
        assert!(stdout.contains("--format hpp|json|web"));
        assert!(!stdout.contains("[1/7]"));
        assert!(result.stderr.is_empty());
    }
}

fn artifact(name: &str) -> Option<Vec<u8>> {
    let root = std::env::var("AZUP_ARTIFACTS")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("artifacts"));
    std::fs::read(root.join(name)).ok()
}

#[test]
fn sha256_known_vectors() {
    assert_eq!(
        sha256::sha256_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        sha256::sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

#[test]
fn stock_metadata_parses_and_calibrates() {
    let Some(data) = artifact("global-metadata.dat") else { return };
    let md = il2cpp::Metadata::from_bytes(data).expect("parse stock metadata");
    assert_eq!(md.version, 31);
    // semantic calibration must agree with the tables it cross-validates
    let mstride = md.method_stride().expect("method stride");
    assert!(md.data.len().is_multiple_of(4));
    assert!((0x10..=0x40).contains(&mstride));
    let istride = md.image_stride().expect("image stride");
    assert!(istride >= 8);
}

#[test]
fn encrypted_metadata_classifies_as_container() {
    let Some(data) = artifact("crack-jp\\global-metadata.dat") else { return };
    match meta::classify(&data) {
        meta::Kind::AzurContainer { .. } => {}
        other => panic!("expected AzurContainer, got {other:?}"),
    }
}

#[test]
fn decrypted_metadata_lists_known_types() {
    let Some(data) = artifact("crack-jp\\global-metadata.decrypted.dat") else { return };
    let md = il2cpp::Metadata::from_bytes(data).expect("parse decrypted metadata");
    let mut dump = String::new();
    md.dump_types(&mut dump).expect("dump types");
    assert!(dump.contains("BasePlayerController"), "BasePlayerController missing");
    assert!(dump.lines().count() > 10_000, "suspiciously few types: {}", dump.lines().count());
}

#[test]
fn vm_decrypt_roundtrip_matches_checked_in_dump() {
    let (Some(enc), Some(expected)) = (artifact("crack-jp\\global-metadata.dat"), artifact("crack-jp\\global-metadata.decrypted.dat")) else {
        return;
    };
    // needs the matching GameAssembly.dll, which is not checked in
    let Some(dll_bytes) = artifact("GameAssembly.dll") else { return };
    let dll = pe::Pe::from_bytes(dll_bytes).expect("parse dll");
    let got = vm::decrypt(&enc, &dll).expect("decrypt");
    assert_eq!(got.len(), expected.len());
    assert_eq!(sha256::sha256_hex(&got), sha256::sha256_hex(&expected));
}

#[test]
fn sdk_generation_is_well_formed() {
    let (Some(meta_bytes), Some(dll_bytes)) = (artifact("global-metadata.dat"), artifact("GameAssembly.dll")) else {
        return;
    };
    let md = il2cpp::Metadata::from_bytes(meta_bytes).expect("parse metadata");
    let dll = pe::Pe::from_bytes(dll_bytes).expect("parse dll");
    let opts = sdk::Options { filter: Some("BasePlayerController"), include_helpers: false };
    let out = sdk::generate_with(&md, &dll, &opts).expect("generate");
    assert!(out.contains("#pragma once"));
    assert!(out.contains("namespace sdk"));
    assert!(out.contains("fn_Update"), "expected fn_Update in filtered output");
    // balanced braces
    assert_eq!(out.matches('{').count(), out.matches('}').count());
}
