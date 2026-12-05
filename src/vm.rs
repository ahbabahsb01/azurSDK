// vm.rs — native reimplementation of the Azur Promilia metadata transform.
//
// global-metadata.dat carries 64 bytes of bytecode (@0x108) and a 256-byte key
// (@0x08). A dispatcher ("DecryptChunk") in GameAssembly.dll interprets the
// bytecode as a program over each 64-byte chunk. Each op touches one or two byte
// positions p = CONST % size (size = chunk length) and uses key bytes:
//   XOR      : buf[p] ^= key[k] ; buf[p] ^= imm
//   SUB      : buf[p] -= key[k] ; buf[p] +/-= imm
//   ROT      : buf[p]  = ror8(buf[p], (key[k] +/- n) & 7)
//   SWAP     : swap(buf[p], buf[q])         q = (key[k] +/- imm) % size
//   SUBDEC   : r = (buf[q]-1); buf[p] -= r; buf[q] = r
//
// The op table and per-op parameters are read out of the DLL machine code, so the
// interpreter re-derives itself per build.

use crate::pe::Pe;

pub type Res<T> = Result<T, String>;

const MAGIC: u32 = 0x1357_FEDA;
const WRAPPER: &[u8] = b"CODEPHIL";
const BYTECODE_OFF: usize = 0x108;
const BYTECODE_LEN: usize = 64;
const KEY_OFF: usize = 8;
const KEY_LEN: usize = 256;
const CHUNK: usize = 64;

#[derive(Debug)]
enum Op {
    Xor { konst: u32, koff: usize, imm: u8 },
    Sub { konst: u32, koff: usize, imm: u8, add: bool },
    Rot { konst: u32, koff: usize, delta: i32 },
    Swap { konst: u32, koff: usize, imm: u32, sub: bool },
    SubDec { konst: u32, koff: usize, imm: u32, sub: bool },
}

fn u32le(d: &[u8], o: usize) -> u32 {
    d.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).unwrap_or(0)
}
fn i32le(d: &[u8], o: usize) -> i32 {
    d.get(o..o + 4).map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]])).unwrap_or(0)
}
fn find(d: &[u8], n: &[u8], from: usize) -> Option<usize> {
    if n.is_empty() || from >= d.len() {
        return None;
    }
    d[from..].windows(n.len()).position(|w| w == n).map(|p| p + from)
}

/// Find all dispatcher candidates: `0F B6 04 2E` (movzx eax,[rsi+rbp]) then
/// `41 8B 84 86 <disp32>` (mov eax,[r14+rax*4+disp]). Returns (table_rva, r14).
fn find_dispatches(dll: &Pe) -> Vec<(u32, i64)> {
    let data = &dll.data;
    let mut out = Vec::new();
    let mut i = 0usize;
    while let Some(p) = find(data, &[0x0F, 0xB6, 0x04, 0x2E, 0x41, 0x8B, 0x84, 0x86], i) {
        let disp = i32le(data, p + 8) as i64;
        let mut r14: i64 = 0;
        if p >= 8 {
            let lo = p.saturating_sub(0x20);
            if let Some(q) = find(&data[lo..p], &[0x4C, 0x8D, 0x35], 0) {
                let lea_fo = lo + q;
                let d32 = i32le(data, lea_fo + 3) as i64;
                if let Some(next) = dll.off_to_rva(lea_fo).map(|r| (r as i64) + 7) {
                    r14 = next + d32;
                }
            }
        }
        let table = (r14 + disp) as u32;
        if dll.rva_to_off(table).is_some() {
            out.push((table, r14));
        }
        i = p + 8;
    }
    out
}

fn parse_op(dll: &Pe, table_rva: u32, r14: i64, opcode: u8) -> Option<Op> {
    let entry = u32le(&dll.data, dll.rva_to_off(table_rva + (opcode as u32) * 4)?) as i64;
    let handler = (entry + r14) as u32;
    let hfo = dll.rva_to_off(handler)?;
    let raw = &dll.data[hfo..(hfo + 0x40).min(dll.data.len())];
    // Bound the handler at its terminating `jmp` (E9) so we don't read into the
    // neighbouring handler.
    let end = find(raw, &[0x41, 0xF7, 0xF3], 0)
        .and_then(|d| find(raw, &[0xE9], d))
        .map(|x| (x + 5).min(raw.len()))
        .unwrap_or(raw.len());
    let h = &raw[..end];
    if std::env::var("AZUP_VM_DEBUG").is_ok() {
        eprintln!(
            "op 0x{opcode:02X} table=0x{table_rva:X} r14=0x{r14:X} entry=0x{entry:X} handler=0x{handler:X} hfo=0x{hfo:X} h={}",
            h.iter().take(24).map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" ")
        );
    }

    // CONST from `33 D2 B8 <imm32>`
    let cd = find(h, &[0x33, 0xD2, 0xB8], 0)?;
    let konst = u32le(h, cd + 3);

    // rotate family: movzx r9d,[rbx+disp8|disp32]
    if let Some(r) = find(h, &[0x44, 0x0F, 0xB6], 0) {
        let modrm = *h.get(r + 3)?;
        let koff = match modrm {
            0x4B => *h.get(r + 4)? as usize,
            0x8B => u32le(h, r + 4) as usize,
            _ => return None,
        };
        let mut delta = 0i32;
        if let Some(x) = find(h, &[0x83, 0xE9], r + 5) {
            delta = -(*h.get(x + 2)? as i32);
        } else if find(h, &[0xFF, 0xC9], r + 5).is_some() {
            delta = -1;
        } else if let Some(x) = find(h, &[0x83, 0xC1], r + 5) {
            delta = *h.get(x + 2)? as i32;
        }
        return Some(Op::Rot { konst, koff, delta });
    }

    // compound family: movzx eax,[rbx+disp8|disp32]; add/sub imm32; jmp tail
    if let Some(r) = find(h, &[0x0F, 0xB6], 0) {
        let modrm = *h.get(r + 2)?;
        let (koff, ip) = if modrm & 0xC7 == 0x83 {
            (u32le(h, r + 3) as usize, r + 7)
        } else if modrm & 0xC7 == 0x43 {
            (*h.get(r + 3)? as usize, r + 4)
        } else {
            (usize::MAX, 0)
        };
        if koff != usize::MAX {
            let sub = *h.get(ip)? != 0x05;
            let imm = u32le(h, ip + 1);
            let jp = find(h, &[0xE9], ip + 5)?;
            let tgt = ((handler as i64) + (jp as i64) + 5 + i32le(h, jp + 1) as i64) as u32;
            let tfo = dll.rva_to_off(tgt)?;
            let tb = &dll.data[tfo..(tfo + 4).min(dll.data.len())];
            return Some(if tb.starts_with(&[0x8B, 0xCA]) {
                Op::Swap { konst, koff, imm, sub }
            } else {
                Op::SubDec { konst, koff, imm, sub }
            });
        }
    }

    // xor/sub family: movzx ecx,[rdx+r10]; {xor|sub} cl,[rbx+koff]; const op
    if let Some(r) = find(h, &[0x42, 0x0F, 0xB6, 0x0C, 0x12], 0) {
        let opbyte = *h.get(r + 5)?;
        let modrm = *h.get(r + 6)?;
        let (koff, nx) = if modrm & 0xC7 == 0x43 {
            (*h.get(r + 7)? as usize, r + 8)
        } else if modrm & 0xC7 == 0x83 {
            (u32le(h, r + 7) as usize, r + 11)
        } else {
            return None;
        };
        if opbyte == 0x32 {
            let mut imm = 0u8;
            if let Some(x) = find(h, &[0x80, 0xF1], nx) {
                imm = *h.get(x + 2)?;
            }
            return Some(Op::Xor { konst, koff, imm });
        }
        if opbyte == 0x2A {
            if let Some(x) = find(h, &[0x80, 0xE9], nx) {
                return Some(Op::Sub { konst, koff, imm: *h.get(x + 2)?, add: false });
            }
            if let Some(x) = find(h, &[0x80, 0xC1], nx) {
                return Some(Op::Sub { konst, koff, imm: *h.get(x + 2)?, add: true });
            }
            return Some(Op::Sub { konst, koff, imm: 0, add: true });
        }
        return None;
    }
    None
}

fn apply(buf: &mut [u8], op: &Op, key: &[u8]) {
    let size = buf.len() as u32;
    if size == 0 {
        return;
    }
    match op {
        Op::Xor { konst, koff, imm } => {
            let p = (*konst % size) as usize;
            buf[p] ^= key[*koff] ^ *imm;
        }
        Op::Sub { konst, koff, imm, add } => {
            let p = (*konst % size) as usize;
            let base = buf[p].wrapping_sub(key[*koff]);
            buf[p] = if *add { base.wrapping_add(*imm) } else { base.wrapping_sub(*imm) };
        }
        Op::Rot { konst, koff, delta } => {
            let p = (*konst % size) as usize;
            let a = ((key[*koff] as i32 + delta) & 7) as u32;
            buf[p] = buf[p].rotate_right(a);
        }
        Op::Swap { konst, koff, imm, sub } => {
            let p = (*konst % size) as usize;
            let e = if *sub {
                (key[*koff] as u32).wrapping_sub(*imm)
            } else {
                (key[*koff] as u32).wrapping_add(*imm)
            };
            let q = (e % size) as usize;
            buf.swap(p, q);
        }
        Op::SubDec { konst, koff, imm, sub } => {
            let p = (*konst % size) as usize;
            let e = if *sub {
                (key[*koff] as u32).wrapping_sub(*imm)
            } else {
                (key[*koff] as u32).wrapping_add(*imm)
            };
            let q = (e % size) as usize;
            let r = buf[q].wrapping_sub(1);
            buf[p] = buf[p].wrapping_sub(r);
            buf[q] = r;
        }
    }
}

pub fn decrypt(meta: &[u8], dll: &Pe) -> Res<Vec<u8>> {
    decrypt_with(meta, dll, &mut |_, _| {})
}

/// Same as [`decrypt`] but reports chunk progress through `on_progress(done, total)`.
pub fn decrypt_with(
    meta: &[u8],
    dll: &Pe,
    on_progress: &mut dyn FnMut(usize, usize),
) -> Res<Vec<u8>> {
    if meta.len() < KEY_OFF + KEY_LEN {
        return Err("metadata too small".into());
    }
    if u32le(meta, 0) != MAGIC {
        return Err(format!("not an Azur container (magic 0x{:08X})", u32le(meta, 0)));
    }
    let enc = u32le(meta, 4) as usize;
    if enc == 0 || enc > meta.len() {
        return Err("bad encrypted size".into());
    }
    let header = meta.len() - enc;
    let bytecode = meta[BYTECODE_OFF..BYTECODE_OFF + BYTECODE_LEN].to_vec();
    let key = meta[KEY_OFF..KEY_OFF + KEY_LEN].to_vec();

    let candidates = find_dispatches(dll);
    if candidates.is_empty() {
        return Err("dispatcher not found".into());
    }
    let mut last_err = String::new();
    let mut last_body: Option<Vec<u8>> = None;
    for (table_rva, r14) in candidates {
        let mut ops = Vec::with_capacity(bytecode.len());
        let mut ok = true;
        for &op in &bytecode {
            match parse_op(dll, table_rva, r14, op) {
                Some(o) => ops.push(o),
                None => {
                    last_err = format!("unparsed opcode 0x{op:02X} (table 0x{table_rva:X})");
                    ok = false;
                    break;
                }
            }
        }
        if !ok {
            continue;
        }
        if std::env::var("AZUP_VM_DEBUG").is_ok() {
            for (i, o) in ops.iter().enumerate() {
                eprintln!("op[{i:2}] bc=0x{:02X} {:?}", bytecode[i], o);
            }
        }
        let mut body = meta[header..header + enc].to_vec();
        let mut off = 0usize;
        let total_chunks = enc.div_ceil(CHUNK);
        let mut chunks = 0usize;
        while off < enc {
            let size = CHUNK.min(enc - off);
            for op in &ops {
                apply(&mut body[off..off + size], op, &key);
            }
            off += size;
            chunks += 1;
            if chunks.is_multiple_of(256) || chunks == total_chunks {
                on_progress(chunks, total_chunks);
            }
        }
        if body.len() >= 8 && &body[..8] == WRAPPER {
            return Ok(body[8..].to_vec());
        }
        last_body = Some(body);
    }
    if std::env::var("AZUP_VM_DEBUG").is_ok() {
        if let Some(b) = &last_body {
            let dbg = std::env::temp_dir().join("vm_body.bin");
            let _ = std::fs::write(&dbg, b);
            eprintln!(
                "debug body first16: {} (saved to {})",
                b.iter().take(16).map(|x| format!("{x:02X}")).collect::<Vec<_>>().join(" "),
                dbg.display()
            );
        }
    }
    Err(if last_err.is_empty() { "no candidate produced CODEPHIL".into() } else { last_err })
}
