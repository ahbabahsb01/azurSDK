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

#[derive(Default)]
pub struct Options<'a> {
    pub filter: Option<&'a str>,
    /// Keep compiler-generated types (<Module>, <>f__AnonymousType*, <PrivateImplementationDetails>).
    pub include_helpers: bool,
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
        if !self.seen.contains_key(&base) {
            self.seen.insert(base.clone(), 1);
            return base;
        }
        let mut n = self.seen[&base] + 1;
        let mut name = format!("{base}_{n}");
        while self.seen.contains_key(&name) {
            n += 1;
            name = format!("{base}_{n}");
        }
        self.seen.insert(base, n);
        self.seen.insert(name.clone(), 1);
        name
    }
}

impl Default for Namer {
    fn default() -> Self {
        Self::new()
    }
}

/// Generate a C++17 header: one struct per type (field offsets as `off_*`, method
/// RVAs as `fn_*`) plus the module's `il2cpp_*` export table.
pub fn generate(meta: &Metadata, dll: &Pe, filter: Option<&str>) -> Res<String> {
    generate_with(meta, dll, &Options { filter, include_helpers: false })
}

pub fn generate_with(meta: &Metadata, dll: &Pe, opts: &Options) -> Res<String> {
    let rendered = render(meta, dll, opts)?;
    let mut out = String::from(PREAMBLE);
    out.push_str("namespace sdk {\n");
    out.push_str(&rendered.common);
    for ty in &rendered.types {
        out.push_str(&ty.definition);
    }
    out.push_str(&rendered.api);
    out.push_str("\n} // namespace sdk\n");
    Ok(out)
}

pub(crate) const PREAMBLE: &str = "// azurSDK -- generated IL2CPP SDK for Azur Promilia (internal use).\n\
// Offsets are from the object base; RVA is relative to the module image base.\n\
// Regenerate after every game patch: azursdk <output> --install <game-dir> --force\n\
#pragma once\n#include <cstdint>\n\n";

pub(crate) struct RenderedType {
    pub name: String,
    pub namespace: String,
    pub cpp: String,
    pub fields: usize,
    pub methods: usize,
    pub definition: String,
}

pub(crate) struct RenderedSdk {
    pub common: String,
    pub api: String,
    pub api_exports: usize,
    pub types: Vec<RenderedType>,
}

/// Resolve once and assign names in metadata order, shared by both header layouts.
pub(crate) fn render(meta: &Metadata, dll: &Pe, opts: &Options) -> Res<RenderedSdk> {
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

    let common = format!(
        "constexpr uintptr_t kImageBase = 0x{:X};\n\nusing off_t = uint32_t;\nusing rva_t = uint32_t;\n\n",
        dll.image_base
    );
    let mut types = Vec::new();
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
        let mut out = format!("// {full}\nstruct {sname} {{\n");
        let mut namer = Namer::new();
        if let Some(fs) = fs {
            for f in fs {
                let name = namer.unique(format!("off_{}", sanitize(&f.field_name)));
                let st = if f.is_static { "static " } else { "" };
                out.push_str(&format!(
                    "    static constexpr ::sdk::off_t {name} = 0x{:X}; // {st}{} {}\n",
                    f.offset, f.field_type, f.field_name
                ));
            }
        }
        if let Some(ms) = ms {
            for m in ms {
                let name = namer.unique(format!("fn_{}", sanitize(&m.method_name)));
                out.push_str(&format!(
                    "    static constexpr ::sdk::rva_t {name} = 0x{:X}; // {} {}({})\n",
                    m.rva, m.return_type, m.method_name, m.params.join(", ")
                ));
            }
        }
        out.push_str("};\n\n");
        types.push(RenderedType {
            name: full,
            namespace: ns,
            cpp: sname,
            fields: fs.map_or(0, |fs| fs.len()),
            methods: ms.map_or(0, |ms| ms.len()),
            definition: out,
        });
    }

    let exports = dll.il2cpp_exports();
    let mut api = String::from("namespace il2cpp_api {\n");
    let mut namer = Namer::new();
    for (name, rva) in &exports {
        api.push_str(&format!("    constexpr ::sdk::rva_t {} = 0x{:X};\n", namer.unique(sanitize(name)), rva));
    }
    api.push_str("}\n");
    Ok(RenderedSdk { common, api, api_exports: exports.len(), types })
}

#[cfg(test)]
mod tests {
    use super::Namer;

    #[test]
    fn namer_skips_suffixes_already_used_as_names() {
        let mut namer = Namer::new();
        let names: Vec<_> = ["A", "A_2", "A", "A_3", "A_2", "A"]
            .into_iter().map(|s| namer.unique(s.into())).collect();
        assert_eq!(names, ["A", "A_2", "A_3", "A_3_2", "A_2_2", "A_4"]);
        assert_eq!(names.iter().collect::<std::collections::HashSet<_>>().len(), names.len());
    }
}
