// calib.rs -- dev diagnostics: table strides, typedef layout probes, method record stats.
//
//   cargo run --release --bin calib -- <global-metadata.dat> [GameAssembly.dll]

use azup_dumper::{il2cpp, offsets, pe};

fn u16(d: &[u8], o: usize) -> u16 {
    d.get(o..o + 2).map(|b| u16::from_le_bytes([b[0], b[1]])).unwrap_or(0)
}
fn u32(d: &[u8], o: usize) -> u32 {
    d.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).unwrap_or(0)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let meta_path = args.first().expect("usage: calib <metadata> [dll]");
    let data = std::fs::read(meta_path).expect("read metadata");
    let md = il2cpp::Metadata::from_bytes(data).expect("parse metadata");
    println!("version {}  size {}", md.version, md.data.len());

    if let Some(out) = args.get(1).and_then(|a| a.strip_prefix("--dump-methods=")) {
        // metadata-only method signatures: Type::Name(params) using the calibrated strides
        let mstride = md.method_stride().expect("method stride");
        let (moff, msz) = md.table("methods").unwrap();
        let (poff, _) = md.table("parameters").unwrap();
        let pstride = md.table_stride("parameters", false).unwrap();
        let tstride = md.table_stride("typeDefinitions", true).unwrap();
        let tn = md.table_elems("typeDefinitions", tstride);
        let (toff, _) = md.table("typeDefinitions").unwrap();
        let mn = msz as usize / mstride;
        let mut lines = Vec::new();
        for t in 0..tn {
            let te = toff as usize + t * tstride;
            let ns = md.str_at(u32(&md.data, te + 4));
            let nm = md.str_at(u32(&md.data, te));
            if nm.is_empty() {
                continue;
            }
            let full = if ns.is_empty() { nm } else { format!("{ns}.{nm}") };
            let ms = u32(&md.data, te + 0x24) as usize;
            let mc = u16(&md.data, te + 0x40) as usize;
            for k in 0..mc {
                if ms == usize::MAX || ms + k >= mn {
                    continue;
                }
                let me = moff as usize + (ms + k) * mstride;
                let name = md.str_at(u32(&md.data, me));
                let pc = u16(&md.data, me + 0x22) as usize;
                let ps = u32(&md.data, me + 0x10) as usize;
                let mut params = Vec::new();
                for pi in 0..pc {
                    let pe = poff as usize + (ps + pi) * pstride;
                    params.push(format!("{} {}", md.str_at(u32(&md.data, pe + 8)), md.str_at(u32(&md.data, pe))));
                }
                lines.push(format!("{full}::{name}({})", params.join(", ")));
            }
        }
        std::fs::write(out, lines.join("\n")).unwrap();
        println!("wrote {} method signatures -> {}", lines.len(), out);
        return;
    }

    for t in ["typeDefinitions", "methods", "fields", "parameters", "images", "assemblies"] {
        if let Some((off, sz)) = md.table(t) {
            print!("{t:<16} off=0x{off:08X} size=0x{sz:08X}");
            for has_ns in [false, true] {
                if let Some(st) = md.table_stride(t, has_ns) {
                    print!("  stride(ns={has_ns})=0x{st:X} n={}", sz as usize / st.max(1));
                }
            }
            println!();
        }
    }

    let tstride = md.table_stride("typeDefinitions", true).unwrap();
    let tn = md.table_elems("typeDefinitions", tstride);
    let (toff, _) = md.table("typeDefinitions").unwrap();
    let mstride = md.table_stride("methods", false).unwrap();
    let (moff, msz) = md.table("methods").unwrap();
    let mn = msz as usize / mstride;

    let mut maxc = 0u16;
    for i in 0..mn {
        let pc = u16(&md.data, moff as usize + i * mstride + 0x22);
        if pc > maxc { maxc = pc }
    }
    println!("methods n={mn} stride=0x{mstride:X} max paramCount@0x22={maxc}");

    // images partition: typeStart/typeCount at +8/+0xC must tile the typedef table.
    let (ioff, isz) = md.table("images").unwrap();
    for st in (8..=0x40u32).step_by(4) {
        if isz as usize % st as usize != 0 { continue }
        let n = isz as usize / st as usize;
        let mut expect = 0u32;
        let mut ok = true;
        for i in 0..n {
            let e = ioff as usize + i * st as usize;
            let ts = u32(&md.data, e + 8);
            let tc = u32(&md.data, e + 0xC);
            if ts != expect { ok = false; break }
            expect += tc;
        }
        if ok { println!("images stride 0x{st:X}: PERFECT partition, {n} images, total types {expect}") }
    }

    // typedef layout: field/method counts at 0x44/0x40 must sum to their table sizes.
    let mut sf = 0u64;
    let mut sm = 0u64;
    let mut sf2 = 0u64;
    let mut sm2 = 0u64;
    for t in 0..tn {
        let te = toff as usize + t * tstride;
        sf += u16(&md.data, te + 0x44) as u64;
        sm += u16(&md.data, te + 0x40) as u64;
        sf2 += u16(&md.data, te + 0x42) as u64;
        sm2 += u16(&md.data, te + 0x46) as u64;
    }
    let (_, fsz) = md.table("fields").unwrap();
    let fstride = md.table_stride("fields", false).unwrap();
    println!(
        "typedef counts: sum@0x44={sf} fields={}  sum@0x40={sm} methods={}  sum@0x42={sf2} sum@0x46={sm2}",
        fsz as usize / fstride,
        msz as usize / mstride
    );

    for slot in [0x1Cu32, 0x20, 0x24, 0x28, 0x2C, 0x30, 0x34, 0x38, 0x3C, 0x40, 0x44] {
        let mut valid = 0usize;
        let mut mono = 0usize;
        let mut prev = 0u32;
        let mut first = true;
        let mut max = 0u32;
        for t in 0..tn {
            let v = u32(&md.data, toff as usize + t * tstride + slot as usize);
            if v == u32::MAX { continue }
            valid += 1;
            if v > max { max = v }
            if first || v >= prev { mono += 1 }
            prev = v;
            first = false;
        }
        println!("typedef +0x{slot:02X}: valid={valid} mono={mono} max={max}");
    }

    let Some(dll_path) = args.get(1) else { return };
    let dll = pe::Pe::open(dll_path).expect("open dll");
    println!("image base 0x{:X}  sections {}", dll.image_base, dll.sections.len());
    let reg = offsets::find_registration(&md, &dll);
    println!("registration: {reg:?}");
    let mods = offsets::find_modules(&dll);
    println!("codegen modules: {}", mods.len());

    let istride = md.image_stride().unwrap_or(0x28);
    let in_ = md.table_elems("images", istride);
    let (ioff, _) = md.table("images").unwrap();
    let by_name: std::collections::HashMap<&str, &offsets::CodegenModule> =
        mods.iter().map(|m| (m.name.as_str(), m)).collect();
    let mstride = md.method_stride().unwrap();

    // For each of the first images with a codegen module: check whether the module's
    // methodPointers array is indexed by method RID-1 (token & 0xFFFFFF) by looking at
    // every u32 slot in the method record for 0x06xxxxxx shapes and comparing maxRid
    // with the module's methodPointerCount.
    for i in 0..in_ {
        let ie = ioff as usize + i * istride;
        let image_name = md.str_at(u32(&md.data, ie));
        let Some(module) = by_name.get(image_name.as_str()) else { continue };
        let type_start = u32(&md.data, ie + 8) as usize;
        let type_count = u32(&md.data, ie + 0xC) as usize;
        let mut type_methods = 0usize;
        for t in type_start..(type_start + type_count).min(tn) {
            let te = toff as usize + t * tstride;
            type_methods += u16(&md.data, te + 0x40) as usize;
        }
        println!("\nimage {} module count={} typeMethodSum={}", image_name, module.count, type_methods);
        for slot in [0x14u32, 0x18, 0x1C, 0x20] {
            let mut shaped = 0usize;
            let mut max_rid = 0u32;
            let mut methods = 0usize;
            for t in type_start..(type_start + type_count).min(tn) {
                let te = toff as usize + t * tstride;
                let ms = u32(&md.data, te + 0x24) as usize;
                let mc = u16(&md.data, te + 0x40) as usize;
                for k in 0..mc {
                    if ms == usize::MAX || (ms + k) >= mn {
                        continue;
                    }
                    methods += 1;
                    let v = u32(&md.data, moff as usize + (ms + k) * mstride + slot as usize);
                    if v >> 24 == 6 {
                        shaped += 1;
                        let rid = v & 0xFFFFFF;
                        if rid > max_rid {
                            max_rid = rid;
                        }
                    }
                }
            }
            println!("  slot 0x{slot:02X}: methods={methods} tokenShaped={shaped} maxRid={max_rid}");
        }
        if i > 30 {
            break;
        }
    }
}
