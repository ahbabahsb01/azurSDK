// smoke.rs -- end-to-end tests over the metadata artifacts kept beside the repo.
//
// Skips quietly when the artifacts are absent (fresh clones), so the suite
// stays green everywhere but exercises the real parser where the data exists.
// Override the location with AZUP_ARTIFACTS.

use azup_dumper::{il2cpp, meta, pe, sdk, sha256, vm};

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
