// offsets.rs — resolve method RVAs from GameAssembly.dll codegen modules.
//
// il2cpp registers, per codegen module (one per assembly image), an array of
// method pointers. The pointer for the k-th method of the m-th type of an image is
// module.methodPointers[running], where `running` is a per-module counter summed
// over the image's types in metadata order (validated: sum of type method counts
// equals the module's methodPointerCount).

use std::collections::HashMap;

use crate::il2cpp::Metadata;
use crate::pe::Pe;

pub type Res<T> = Result<T, String>;

/// Per-method data resolved from the metadata tables (strides are build-calibrated).
pub struct MethodInfo {
    pub method_index: usize,
    pub name_index: u32,
    pub return_type_index: u32,
    pub param_start: u32,
    pub param_count: u16,
    pub token: u32,
}

pub struct ParamInfo {
    pub name_index: u32,
    pub type_index: u32,
}

pub struct CodegenModule {
    pub name: String,
    pub count: u32,
    pub method_pointers_rva: u32,
}

pub struct MethodRva {
    pub type_index: usize,
    pub type_name: String,
    pub method_name: String,
    pub return_type: String,
    pub params: Vec<String>,
    pub param_count: u16,
    pub token: u32,
    pub rva: u32,
}

fn resolve_type(
    meta: &Metadata,
    dll: &Pe,
    types_rva: u64,
    tstride: usize,
    toff: u32,
    type_index: u32,
) -> String {
    if types_rva < dll.image_base {
        return "?".into();
    }
    let Some(tpfo) = dll.rva_to_off((types_rva - dll.image_base) as u32 + type_index * 8) else {
        return "?".into();
    };
    let tp = u64_at(&dll.data, tpfo);
    if tp >= dll.image_base {
        type_name(meta, dll, tstride, toff, (tp - dll.image_base) as u32, 0)
    } else {
        "?".into()
    }
}

fn find(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if needle.is_empty() || from >= hay.len() {
        return None;
    }
    hay[from..]
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|p| p + from)
}

pub fn find_modules(dll: &Pe) -> Vec<CodegenModule> {
    let data = &dll.data;
    // Pass 1: collect every ".dll" name and its VA (single forward scan).
    let mut name_by_va: HashMap<u64, String> = HashMap::new();
    let mut i = 0usize;
    while let Some(p) = find(data, b".dll\0", i) {
        let end = p;
        let mut s = end;
        while s > 0 && (32..127).contains(&data[s - 1]) {
            s -= 1;
        }
        if let Some(rva) = dll.off_to_rva(s) {
            name_by_va.insert(dll.va(rva), String::from_utf8_lossy(&data[s..end + 4]).to_string());
        }
        i = end + 4;
    }
    // Pass 2: single 8-byte-aligned scan for pointers to those names (moduleName @+0).
    let mut out = Vec::new();
    let mut j = 0usize;
    while j + 0x18 <= data.len() {
        let q = u64_at(data, j);
        if let Some(name) = name_by_va.get(&q) {
            let cnt = u32_at(data, j + 8);
            let mp = u64_at(data, j + 0x10);
            if mp >= dll.image_base {
                out.push(CodegenModule {
                    name: name.clone(),
                    count: cnt,
                    method_pointers_rva: (mp - dll.image_base) as u32,
                });
            }
        }
        j += 8;
    }
    out
}

pub fn resolve_method_rvas(meta: &Metadata, dll: &Pe, filter: Option<&str>) -> Res<Vec<MethodRva>> {
    let mods = find_modules(dll);
    if mods.is_empty() {
        return Err("no codegen modules found in DLL".into());
    }
    let by_name: HashMap<&str, &CodegenModule> =
        mods.iter().map(|m| (m.name.as_str(), m)).collect();

    let istride = meta.image_stride().ok_or("image stride")?;
    let in_ = meta.table_elems("images", istride);
    let tstride = meta.table_stride("typeDefinitions", true).ok_or("typedef stride")?;
    let tn = meta.table_elems("typeDefinitions", tstride);
    let mstride = meta.method_stride().ok_or("method stride")?;
    let (ioff, _) = meta.table("images").ok_or("no images")?;
    let (toff, _) = meta.table("typeDefinitions").ok_or("no typedefs")?;
    let (moff, _) = meta.table("methods").ok_or("no methods")?;

    let reg = find_registration(meta, dll);
    let types_rva = reg.map(|r| u64_at(&dll.data, r + 0x38)).unwrap_or(0);
    let (poff, _) = meta.table("parameters").unwrap_or((0, 0));
    let pstride = meta.table_stride("parameters", false).unwrap_or(12);

    let d = &meta.data;
    let mut running: HashMap<String, usize> = HashMap::new();
    let mut out = Vec::new();

    for i in 0..in_ {
        let ie = ioff as usize + i * istride;
        let image_name = meta.str_at(u32_at(d, ie));
        let type_start = u32_at(d, ie + 8) as usize;
        let type_count = u32_at(d, ie + 0xc) as usize;
        let Some(module) = by_name.get(image_name.as_str()) else { continue };
        let run = running.entry(image_name.clone()).or_insert(0);

        for t in type_start..(type_start + type_count).min(tn) {
            let te = toff as usize + t * tstride;
            let mut full = meta.str_at(u32_at(d, te + 4));
            let tnm = meta.str_at(u32_at(d, te));
            if !full.is_empty() {
                full.push('.');
            }
            full.push_str(&tnm);
            let type_ok = filter.map(|f| full.contains(f)).unwrap_or(true);
            let method_start = u32_at(d, te + 0x24) as usize;
            let method_count = u16_at(d, te + 0x40) as usize;
            for k in 0..method_count {
                let idx = *run;
                *run += 1;
                if idx as u32 >= module.count {
                    continue;
                }
                let ptr_rva = module.method_pointers_rva + (idx as u32) * 8;
                let Ok(v) = dll.u64_at_rva(ptr_rva) else { continue };
                if v < dll.image_base {
                    continue;
                }
                let rva = (v - dll.image_base) as u32;
                if !type_ok {
                    continue;
                }
                let me = moff as usize + (method_start + k) * mstride;
                let method_name = meta.str_at(u32_at(d, me));
                let token = u32_at(d, me + 0x20);
                let param_count = u16_at(d, me + 0x22);
                let return_type = resolve_type(meta, dll, types_rva, tstride, toff, u32_at(d, me + 8));
                let pstart = u32_at(d, me + 0x10) as usize;
                let mut params = Vec::new();
                for pi in 0..param_count as usize {
                    let pe = poff as usize + (pstart + pi) * pstride;
                    let pname = meta.str_at(u32_at(d, pe));
                    // v31 Il2CppParameterDefinition: nameIndex@0, token@4, typeIndex@8
                    let pt = resolve_type(meta, dll, types_rva, tstride, toff, u32_at(d, pe + 8));
                    params.push(format!("{pt} {pname}"));
                }
                out.push(MethodRva {
                    type_index: t,
                    type_name: full.clone(),
                    method_name,
                    return_type,
                    params,
                    param_count,
                    token,
                    rva,
                });
            }
        }
    }
    Ok(out)
}

/// Resolve one method record from the metadata tables (nameIndex@0, returnType@8,
/// paramStart@0x10, token@0x20, paramCount@0x22). The layout is the stock v29+
/// Il2CppMethodDefinition; the stride comes from `table_stride`.
pub fn method_info(meta: &Metadata, method_index: usize) -> Option<MethodInfo> {
    let mstride = meta.method_stride()?;
    let (moff, _) = meta.table("methods")?;
    let o = moff as usize + method_index * mstride;
    let d = &meta.data;
    Some(MethodInfo {
        method_index,
        name_index: u32_at(d, o),
        return_type_index: u32_at(d, o + 8),
        param_start: u32_at(d, o + 0x10),
        param_count: u16_at(d, o + 0x22),
        token: u32_at(d, o + 0x20),
    })
}

/// Resolve one parameter record (nameIndex@0, token@4, typeIndex@8).
pub fn param_info(meta: &Metadata, param_index: usize) -> Option<ParamInfo> {
    let pstride = meta.table_stride("parameters", false)?;
    let (poff, _) = meta.table("parameters")?;
    let o = poff as usize + param_index * pstride;
    let d = &meta.data;
    Some(ParamInfo { name_index: u32_at(d, o), type_index: u32_at(d, o + 8) })
}

pub fn typedef_parent_name(meta: &Metadata, dll: &Pe, tstride: usize, toff: u32, t: usize) -> String {
    let Some(reg) = find_registration(meta, dll) else { return String::new() };
    let types_rva = u64_at(&dll.data, reg + 0x38);
    let parent = u32_at(&meta.data, toff as usize + t * tstride + 0x10);
    resolve_type(meta, dll, types_rva, tstride, toff, parent)
}

fn u32_at(d: &[u8], o: usize) -> u32 {
    d.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).unwrap_or(0)
}
fn u16_at(d: &[u8], o: usize) -> u16 {
    d.get(o..o + 2).map(|b| u16::from_le_bytes([b[0], b[1]])).unwrap_or(0)
}
fn i32_at(d: &[u8], o: usize) -> i32 {
    d.get(o..o + 4).map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]])).unwrap_or(0)
}
fn u64_at(d: &[u8], o: usize) -> u64 {
    d.get(o..o + 8)
        .map(|b| u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]))
        .unwrap_or(0)
}

/// Locate Il2CppMetadataRegistration by validating candidate fieldOffsets pointer
/// arrays against per-type field counts. Returns the registration's file offset.
pub fn find_registration(meta: &Metadata, dll: &Pe) -> Option<usize> {
    let tstride = meta.table_stride("typeDefinitions", true)?;
    let tn = meta.table_elems("typeDefinitions", tstride);
    let (toff, _) = meta.table("typeDefinitions")?;
    let d = &meta.data;
    let mut fc = vec![0u16; tn];
    for (t, slot) in fc.iter_mut().enumerate() {
        *slot = u16_at(d, toff as usize + t * tstride + 0x44);
    }
    let sample: Vec<usize> = (0..tn.min(128)).filter(|&k| fc[k] > 0).collect();

    for s in &dll.sections {
        if s.name != ".data" && s.name != ".rdata" {
            continue;
        }
        let mut off = s.raw as usize;
        let end = (s.raw + s.rsize) as usize;
        while off + 8 <= end && off + 8 <= dll.data.len() {
            let a = u64_at(&dll.data, off);
            if a >= dll.image_base {
                let arva = (a - dll.image_base) as u32;
                if let Some(afo) = dll.rva_to_off(arva) {
                    let mut ok = 0usize;
                    let mut tot = 0usize;
                    for &k in &sample {
                        let e = u64_at(&dll.data, afo + k * 8);
                        if e < dll.image_base {
                            break;
                        }
                        let Some(eo) = dll.rva_to_off((e - dll.image_base) as u32) else { break };
                        let cnt = fc[k] as usize;
                        let mut good = true;
                        for j in 0..cnt {
                            let v = i32_at(&dll.data, eo + j * 4);
                            if !(0..0x40000).contains(&v) {
                                good = false;
                                break;
                            }
                        }
                        tot += 1;
                        if good {
                            ok += 1;
                        }
                    }
                    // This qword is registration+0x58 (the fieldOffsets field).
                    if tot >= 40 && ok * 100 >= tot * 85 && off >= 0x58 {
                        return Some(off - 0x58);
                    }
                }
            }
            off += 8;
        }
    }
    None
}

pub struct FieldOffset {
    pub type_index: usize,
    pub type_name: String,
    pub field_name: String,
    pub field_type: String,
    pub offset: i32,
    pub is_static: bool,
}

fn typedef_name(meta: &Metadata, tstride: usize, toff: u32, idx: u32) -> String {
    let d = &meta.data;
    let te = toff as usize + idx as usize * tstride;
    let ns = meta.str_at(u32_at(d, te + 4));
    let nm = meta.str_at(u32_at(d, te));
    if ns.is_empty() {
        nm
    } else {
        format!("{ns}.{nm}")
    }
}

/// Resolve an Il2CppType* (RVA in the DLL) to a C#-ish type name.
fn type_name(meta: &Metadata, dll: &Pe, tstride: usize, toff: u32, tptr_rva: u32, depth: u32) -> String {
    if depth > 6 {
        return "?".into();
    }
    let Some(tfo) = dll.rva_to_off(tptr_rva) else { return "?".into() };
    let kind = dll.data.get(tfo + 0xA).copied().unwrap_or(0);
    if std::env::var("AZUP_TYPE_DEBUG").is_ok() {
        eprintln!(
            "  type rva=0x{tptr_rva:x} kind=0x{kind:02X} data=0x{:016X}",
            u64_at(&dll.data, tfo)
        );
    }
    match kind {
        0x01 => "void".into(),
        0x02 => "bool".into(),
        0x03 => "char".into(),
        0x04 => "sbyte".into(),
        0x05 => "byte".into(),
        0x06 => "short".into(),
        0x07 => "ushort".into(),
        0x08 => "int".into(),
        0x09 => "uint".into(),
        0x0A => "long".into(),
        0x0B => "ulong".into(),
        0x0C => "float".into(),
        0x0D => "double".into(),
        0x0E => "string".into(),
        0x18 => "IntPtr".into(),
        0x19 => "UIntPtr".into(),
        0x1B => "method".into(),
        0x1C => "object".into(),
        0x11 | 0x12 => {
            // class / valuetype: data.klassIndex (low 31 bits)
            let idx = u32_at(&dll.data, tfo) & 0x7FFF_FFFF;
            typedef_name(meta, tstride, toff, idx)
        }
        0x0F | 0x10 | 0x1D => {
            // ptr / byref / szarray: data.type is an Il2CppType*
            let elem = u64_at(&dll.data, tfo);
            let base = if elem >= dll.image_base {
                type_name(meta, dll, tstride, toff, (elem - dll.image_base) as u32, depth + 1)
            } else {
                "?".into()
            };
            let suf = match kind {
                0x0F => "*",
                0x10 => "&",
                _ => "[]",
            };
            format!("{base}{suf}")
        }
        0x13 | 0x1E => "T".into(),
        0x15 => {
            // generic instance
            let gc = u64_at(&dll.data, tfo);
            if gc < dll.image_base {
                return "?".into();
            }
            let Some(gfo) = dll.rva_to_off((gc - dll.image_base) as u32) else { return "?".into() };
            // v27+: Il2CppGenericClass.type (+0) is an Il2CppType* for the open generic.
            let base_ptr = u64_at(&dll.data, gfo);
            let base = if base_ptr >= dll.image_base {
                type_name(meta, dll, tstride, toff, (base_ptr - dll.image_base) as u32, depth + 1)
            } else {
                typedef_name(meta, tstride, toff, u32_at(&dll.data, gfo))
            };
            let inst = u64_at(&dll.data, gfo + 8); // context.class_inst
            if inst < dll.image_base {
                return base;
            }
            let Some(ifo) = dll.rva_to_off((inst - dll.image_base) as u32) else { return base };
            let argc = u32_at(&dll.data, ifo) as usize;
            let argv = u64_at(&dll.data, ifo + 8);
            if argv < dll.image_base || argc == 0 || argc > 16 {
                return base;
            }
            let Some(avo) = dll.rva_to_off((argv - dll.image_base) as u32) else { return base };
            let mut args = Vec::new();
            for i in 0..argc {
                let tp = u64_at(&dll.data, avo + i * 8);
                if tp >= dll.image_base {
                    args.push(type_name(meta, dll, tstride, toff, (tp - dll.image_base) as u32, depth + 1));
                }
            }
            format!("{base}<{}>", args.join(", "))
        }
        _ => "?".into(),
    }
}

pub fn field_offsets(
    meta: &Metadata,
    dll: &Pe,
    filter: Option<&str>,
) -> Res<Vec<FieldOffset>> {
    let reg = find_registration(meta, dll).ok_or("metadata registration not found")?;
    let types_ptr_rva = u64_at(&dll.data, reg + 0x38);
    let fo_ptr_rva = u64_at(&dll.data, reg + 0x58);
    let tstride = meta.table_stride("typeDefinitions", true).ok_or("typedef stride")?;
    let tn = meta.table_elems("typeDefinitions", tstride);
    let (toff, _) = meta.table("typeDefinitions").ok_or("no typedefs")?;
    let (fldoff, _) = meta.table("fields").ok_or("no fields")?;
    let fstride = meta.table_stride("fields", false).ok_or("field stride")?;
    let d = &meta.data;
    let mut out = Vec::new();
    for t in 0..tn {
        let te = toff as usize + t * tstride;
        let fc = u16_at(d, te + 0x44) as usize;
        if fc == 0 {
            continue;
        }
        let mut full = meta.str_at(u32_at(d, te + 4));
        let tnm = meta.str_at(u32_at(d, te));
        if !full.is_empty() {
            full.push('.');
        }
        full.push_str(&tnm);
        let type_ok = filter.map(|f| full.contains(f)).unwrap_or(true);
        if !type_ok {
            continue;
        }
        let fstart = u32_at(d, te + 0x20) as usize;
        let Some(apo) = dll.rva_to_off((fo_ptr_rva - dll.image_base) as u32 + (t as u32) * 8) else {
            continue;
        };
        let ap = u64_at(&dll.data, apo);
        if ap < dll.image_base {
            continue;
        }
        let Some(afo) = dll.rva_to_off((ap - dll.image_base) as u32) else { continue };
        for k in 0..fc {
            let raw = i32_at(&dll.data, afo + k * 4);
            // static fields carry bit 31 in fieldOffsets; low bits are the static offset
            let is_static = (raw as u32) & 0x8000_0000 != 0;
            let offset = if is_static { raw & 0x7FFF_FFFF } else { raw };
            let fe = fldoff as usize + (fstart + k) * fstride;
            let field_name = meta.str_at(u32_at(d, fe));
            // Il2CppFieldDefinition: nameIndex@0, typeIndex@4
            let type_index = u32_at(d, fe + 4);
            let field_type = if types_ptr_rva >= dll.image_base {
                let Some(tpfo) = dll.rva_to_off((types_ptr_rva - dll.image_base) as u32 + type_index * 8)
                else {
                    continue;
                };
                let tp = u64_at(&dll.data, tpfo);
                if tp >= dll.image_base {
                    type_name(meta, dll, tstride, toff, (tp - dll.image_base) as u32, 0)
                } else {
                    "?".into()
                }
            } else {
                "?".into()
            };
            out.push(FieldOffset { type_index: t, type_name: full.clone(), field_name, field_type, offset, is_static });
        }
    }
    Ok(out)
}

