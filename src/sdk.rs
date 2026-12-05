// sdk.rs -- C++ SDK header generator (standalone; used by the azurSDK app).
//
// Output is one struct per type: field offsets as `off_*`, method RVAs as `fn_*`,
// plus the module's il2cpp_* export table. Duplicate member names get a short
// numeric suffix (`fn_Update`, `fn_Update_2`, ...) so a type with many overloads
// stays linear in size. Compiler-generated helpers are pruned by default.

use std::collections::HashMap;

use crate::il2cpp::Metadata;
use crate::offsets;
use crate::pe::Pe;

pub type Res<T> = Result<T, String>;

pub struct Options<'a> {
    pub filter: Option<&'a str>,
    /// Keep compiler-generated types (<Module>, <>f__AnonymousType*, <PrivateImplementationDetails>).
    pub include_helpers: bool,
}

impl<'a> Default for Options<'a> {
    fn default() -> Self {
        Options { filter: None, include_helpers: false }
    }
}

pub fn sanitize(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if c.is_ascii_alphanumeric() || c == '_' {
            out.push(c);
        } else {
            out.push('_');
        }
    }
    if out.is_empty() || out.as_bytes()[0].is_ascii_digit() {
        out.insert(0, '_');
    }
    out
}

/// Compiler-generated / runtime plumbing types that carry no gameplay surface.
pub fn is_helper_type(full_name: &str) -> bool {
    let name = full_name.rsplit('.').next().unwrap_or(full_name);
    if name == "<Module>" || name.starts_with("<>") || name.starts_with('<') {
        return true;
    }
    if name.starts_with("__f__AnonymousType") {
        return true;
    }
    let ns = full_name.rsplit_once('.').map(|(ns, _)| ns).unwrap_or("");
    ns.starts_with("Microsoft.CodeAnalysis")
        || ns.starts_with("System.Runtime.CompilerServices")
        || ns.starts_with("System.Diagnostics")
}

/// Assign a unique, short name: first occurrence keeps the base, later ones get _2.._N.
pub struct Namer {
    seen: HashMap<String, u32>,
}

impl Namer {
    pub fn new() -> Self {
        Namer { seen: HashMap::new() }
    }

    pub fn unique(&mut self, base: String) -> String {
        match self.seen.get_mut(&base) {
            None => {
                self.seen.insert(base.clone(), 1);
                base
            }
            Some(n) => {
                *n += 1;
                let name = format!("{base}_{n}");
                self.seen.insert(name.clone(), 1);
                name
            }
        }
    }
}

/// Generate a C++17 header: one struct per type (field offsets as `off_*`, method
/// RVAs as `fn_*`) plus the module's `il2cpp_*` export table.
pub fn generate(meta: &Metadata, dll: &Pe, filter: Option<&str>) -> Res<String> {
    generate_with(meta, dll, &Options { filter, include_helpers: false })
}

pub fn generate_with(meta: &Metadata, dll: &Pe, opts: &Options) -> Res<String> {
    let fields = offsets::field_offsets(meta, dll, opts.filter)?;
    let methods = offsets::resolve_method_rvas(meta, dll, opts.filter)?;

    let mut fmap: HashMap<usize, Vec<&offsets::FieldOffset>> = HashMap::new();
    for f in &fields {
        fmap.entry(f.type_index).or_default().push(f);
    }
    let mut mmap: HashMap<usize, Vec<&offsets::MethodRva>> = HashMap::new();
    for m in &methods {
        mmap.entry(m.type_index).or_default().push(m);
    }

    let tstride = meta.table_stride("typeDefinitions", true).ok_or("typedef stride")?;
    let tn = meta.table_elems("typeDefinitions", tstride);
    let (toff, _) = meta.table("typeDefinitions").ok_or("typedefs")?;
    let d = &meta.data;
    let u32d = |o: usize| d.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).unwrap_or(0);

    let mut out = String::new();
    out.push_str("// azurSDK -- generated IL2CPP SDK for Azur Promilia (internal use).\n");
    out.push_str("// Offsets are from the object base; RVA is relative to the module image base.\n");
    out.push_str("// Regenerate after every game patch: azursdk <game-dir> --force\n");
    out.push_str("#pragma once\n#include <cstdint>\n\n");
    out.push_str(&format!("namespace sdk {{\nconstexpr uintptr_t kImageBase = 0x{:X};\n\n", dll.image_base));
    out.push_str("using off_t = uint32_t;\nusing rva_t = uint32_t;\n\n");


    let mut struct_namer = Namer::new();
    for t in 0..tn {
        let te = toff as usize + t * tstride;
        let ns = meta.str_at(u32d(te + 4));
        let nm = meta.str_at(u32d(te));
        if nm.is_empty() {
            continue;
        }
        let fs = fmap.get(&t);
        let ms = mmap.get(&t);
        if fs.is_none() && ms.is_none() {
            continue;
        }
        let full = if ns.is_empty() { nm.clone() } else { format!("{ns}.{nm}") };
        if !opts.include_helpers && is_helper_type(&full) {
            continue;
        }
        let sname = struct_namer.unique(sanitize(&full.replace('.', "_")));
        out.push_str(&format!("// {full}\nstruct {sname} {{\n"));
        let mut namer = Namer::new();
        if let Some(fs) = fs {
            for f in fs {
                let name = namer.unique(format!("off_{}", sanitize(&f.field_name)));
                let st = if f.is_static { "static " } else { "" };
                out.push_str(&format!(
                    "    static constexpr off_t {name} = 0x{:X}; // {st}{} {}\n",
                    f.offset, f.field_type, f.field_name
                ));
            }
        }
        if let Some(ms) = ms {
            for m in ms {
                let name = namer.unique(format!("fn_{}", sanitize(&m.method_name)));
                out.push_str(&format!(
                    "    static constexpr rva_t {name} = 0x{:X}; // {} {}({})\n",
                    m.rva, m.return_type, m.method_name, m.params.join(", ")
                ));
            }
        }
        out.push_str("};\n\n");

    }

    out.push_str("namespace il2cpp_api {\n");
    for (name, rva) in dll.il2cpp_exports() {
        out.push_str(&format!("    constexpr rva_t {} = 0x{:X};\n", sanitize(&name), rva));
    }
    out.push_str("}\n\n} // namespace sdk\n");
    Ok(out)
}
