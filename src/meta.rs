// meta.rs — metadata classification + workbench for the Azur Promilia container.
//
// Observed on build AZUPRO_JP 1.0.2 (build-guid 6310abcfe75841bcac713c29234fe986):
//   global-metadata.dat is NOT a stock IL2CPP blob.
//     file[0x000] = 0x1357FEDA            (custom outer magic)
//     file[0x004] = 0x0350014C            (N = filesize - 0x148, integrity-checked length)
//     file[0x008..0x148)                  (hashed body head; 0x40-byte records, mixed)
//     file[0x148..0x150)                  (8-byte integrity tag slot)
//     file[0x150] = 0xFA2044AF            (inner marker where the runtime header begins)
//   The loader in GameAssembly.dll is MetadataCache::Initialize @RVA 0x1122DD0 -> the
//   file-load helper 0x11FB540, validated by 0x119A9F0 (cmp dword[P],0x1357FEDA; returns P+0x150).

pub type Res<T> = Result<T, String>;

pub const MAGIC_OUTER: u32 = 0x1357_FEDA;
pub const MAGIC_INNER: u32 = 0xFA20_44AF;
pub const MAGIC_STD: u32 = 0xFAB1_1BAF;
pub const INNER_OFF: usize = 0x150;

#[derive(Debug, PartialEq)]
pub enum Kind {
    Stock { version: u32 },
    AzurContainer { inner_magic: u32 },
    Unknown { magic: u32 },
}

pub fn classify(data: &[u8]) -> Kind {
    let m = le32(data, 0).unwrap_or(0);
    if m == MAGIC_STD {
        return Kind::Stock { version: le32(data, 4).unwrap_or(0) };
    }
    if m == MAGIC_OUTER {
        let inner = le32(data, INNER_OFF).unwrap_or(0);
        return Kind::AzurContainer { inner_magic: inner };
    }
    Kind::Unknown { magic: m }
}

pub fn le32(d: &[u8], o: usize) -> Option<u32> {
    d.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// Shannon entropy (bits/byte, 0..8) over a slice — used to spot cipher vs plaintext regions.
pub fn entropy(d: &[u8]) -> f64 {
    if d.is_empty() {
        return 0.0;
    }
    let mut hist = [0u64; 256];
    for &b in d {
        hist[b as usize] += 1;
    }
    let n = d.len() as f64;
    let mut e = 0.0;
    for &c in hist.iter() {
        if c > 0 {
            let p = c as f64 / n;
            e -= p * p.log2();
        }
    }
    e
}

pub fn scan_u32(data: &[u8], needle: u32) -> Vec<usize> {
    let nb = needle.to_le_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i + 4 <= data.len() {
        if data[i..i + 4] == nb {
            out.push(i);
        }
        i += 1;
    }
    out
}

pub fn report(data: &[u8]) -> String {
    let mut s = String::new();
    s.push_str(&format!("size           : {} bytes (0x{:X})\n", data.len(), data.len()));
    s.push_str(&format!(
        "magic[0x000]   : 0x{:08X}\n",
        le32(data, 0).unwrap_or(0)
    ));
    s.push_str(&format!(
        "word[0x004]    : 0x{:08X} ({} ; filesize-0x148 = {})\n",
        le32(data, 4).unwrap_or(0),
        le32(data, 4).unwrap_or(0),
        data.len().saturating_sub(0x148)
    ));

    match classify(data) {
        Kind::Stock { version } => {
            s.push_str(&format!("class          : stock IL2CPP metadata, version {version}\n"));
        }
        Kind::AzurContainer { inner_magic } => {
            s.push_str(&format!(
                "class          : AZUR CONTAINER — custom IL2CPP (not stock). inner marker @0x{INNER_OFF:X} = 0x{inner_magic:08X}\n"
            ));
        }
        Kind::Unknown { magic } => {
            s.push_str(&format!("class          : unknown magic 0x{magic:08X}\n"));
        }
    }

    s.push_str("\ninner header @0x150 (28 dwords):\n");
    for i in 0..28 {
        let o = INNER_OFF + i * 4;
        if let Some(v) = le32(data, o) {
            s.push_str(&format!("  0x{:03X}: {:>10}  0x{:08X}\n", o, v, v));
        }
    }

    s.push_str("\nentropy by 4 MiB block (cipher≈8.0, plaintext/strings lower):\n");
    let step = 4 * 1024 * 1024;
    let mut off = 0;
    while off < data.len() {
        let end = (off + step).min(data.len());
        s.push_str(&format!(
            "  @0x{:08X}  {:5.2} bits/byte\n",
            off,
            entropy(&data[off..end])
        ));
        off = end;
    }

    let inner = scan_u32(data, MAGIC_INNER);
    s.push_str(&format!("\noccurrences of inner marker 0x{MAGIC_INNER:08X}: {:?}\n", inner));
    s
}
