// export.rs -- machine-readable export of a resolved SDK (JSON), used by the
// azurSDK web viewer. Same data as the C++ header: one record per type with
// field offsets and method RVAs, plus the build info.
//
//   --format json   one file
//   --format web    <out>/index.json + <out>/types-NNNN.json chunks (lazy-loaded)

use std::collections::HashMap;

use crate::il2cpp::Metadata;
use crate::offsets;
use crate::pe::Pe;
use crate::sdk::{self, Namer, Options};

pub type Res<T> = Result<T, String>;

const WEB_CHUNK: usize = 500;

fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn str_list(items: &[String]) -> String {
    let mut s = String::from("[");
    for (i, it) in items.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        s.push('"');
        s.push_str(&esc(it));
        s.push('"');
    }
    s.push(']');
    s
}

/// One type serialized as JSON plus the summary fields the index needs.
pub struct TypeRecord {
    pub name: String,
    pub namespace: String,
    pub short: String,
    pub cpp: String,
    pub fields: usize,
    pub methods: usize,
    pub json: String,
}

/// Resolve the SDK and serialize every type to its own JSON record.
pub fn records(meta: &Metadata, dll: &Pe, opts: &Options) -> Res<Vec<TypeRecord>> {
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

    let mut out = Vec::new();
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
        if !opts.include_helpers && sdk::is_helper_type(&full) {
            continue;
        }
        let cpp = struct_namer.unique(sdk::sanitize(&full.replace('.', "_")));
        let mut json = format!(
            "{{\"name\":\"{}\",\"namespace\":\"{}\",\"short\":\"{}\",\"cpp\":\"{}\"",
            esc(&full),
            esc(&ns),
            esc(&nm),
            esc(&cpp)
        );
        let (mut nf, mut nmet) = (0usize, 0usize);
        if let Some(fs) = fs {
            let mut namer = Namer::new();
            nf = fs.len();
            json.push_str(",\"fields\":[");
            for (i, f) in fs.iter().enumerate() {
                if i > 0 {
                    json.push(',');
                }
                let uname = namer.unique(format!("off_{}", sdk::sanitize(&f.field_name)));
                json.push_str(&format!(
                    "{{\"name\":\"{}\",\"cpp\":\"{}\",\"offset\":{},\"type\":\"{}\",\"static\":{}}}",
                    esc(&f.field_name),
                    esc(&uname),
                    f.offset,
                    esc(&f.field_type),
                    f.is_static
                ));
            }
            json.push(']');
        }
        if let Some(ms) = ms {
            let mut namer = Namer::new();
            nmet = ms.len();
            json.push_str(",\"methods\":[");
            for (i, m) in ms.iter().enumerate() {
                if i > 0 {
                    json.push(',');
                }
                let uname = namer.unique(format!("fn_{}", sdk::sanitize(&m.method_name)));
                json.push_str(&format!(
                    "{{\"name\":\"{}\",\"cpp\":\"{}\",\"rva\":{},\"ret\":\"{}\",\"params\":{},\"count\":{},\"token\":{}}}",
                    esc(&m.method_name),
                    esc(&uname),
                    m.rva,
                    esc(&m.return_type),
                    str_list(&m.params),
                    m.param_count,
                    m.token
                ));
            }
            json.push(']');
        }
        json.push('}');
        out.push(TypeRecord { name: full, namespace: ns, short: nm, cpp, fields: nf, methods: nmet, json });
    }
    Ok(out)
}

fn build_object(build: &[(&str, String)]) -> String {
    let mut s = String::from("\"generator\":\"azurSDK\",");
    for (k, v) in build {
        s.push_str(&format!("\"{}\":\"{}\",", esc(k), esc(v)));
    }
    s
}

/// Export the resolved SDK as one compact JSON document.
pub fn to_json(meta: &Metadata, dll: &Pe, opts: &Options, build: &[(&str, String)]) -> Res<String> {
    let recs = records(meta, dll, opts)?;
    let mut out = String::with_capacity(1 << 20);
    out.push('{');
    out.push_str(&build_object(build));
    out.push_str(&format!("\"metadata_version\":{},", meta.version));
    out.push_str(&format!("\"image_base\":{},", dll.image_base));
    out.push_str("\"types\":[");
    for (i, r) in recs.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&r.json);
    }
    out.push_str("]}");
    Ok(out)
}

/// Export for the web viewer: `<dir>/index.json` (searchable type index) plus
/// `<dir>/types-0000.json` chunks lazy-loaded by the page.
pub fn to_web(
    meta: &Metadata,
    dll: &Pe,
    opts: &Options,
    build: &[(&str, String)],
    dir: &std::path::Path,
) -> Res<(usize, usize)> {
    let recs = records(meta, dll, opts)?;
    std::fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;

    let mut index = String::new();
    index.push('{');
    index.push_str(&build_object(build));
    index.push_str(&format!("\"metadata_version\":{},", meta.version));
    index.push_str(&format!("\"image_base\":{},", dll.image_base));
    index.push_str(&format!("\"chunk_size\":{WEB_CHUNK},"));
    index.push_str(&format!("\"total\":{},", recs.len()));
    index.push_str("\"types\":[");
    for (i, r) in recs.iter().enumerate() {
        if i > 0 {
            index.push(',');
        }
        index.push_str(&format!(
            "{{\"id\":{i},\"name\":\"{}\",\"ns\":\"{}\",\"short\":\"{}\",\"cpp\":\"{}\",\"f\":{},\"m\":{}}}",
            esc(&r.name),
            esc(&r.namespace),
            esc(&r.short),
            esc(&r.cpp),
            r.fields,
            r.methods
        ));
    }
    index.push_str("]}");
    std::fs::write(dir.join("index.json"), index).map_err(|e| format!("write index: {e}"))?;

    let mut chunks = 0usize;
    for (ci, chunk) in recs.chunks(WEB_CHUNK).enumerate() {
        let mut s = String::from("[");
        for (i, r) in chunk.iter().enumerate() {
            if i > 0 {
                s.push(',');
            }
            s.push_str(&r.json);
        }
        s.push(']');
        std::fs::write(dir.join(format!("types-{ci:04}.json")), s)
            .map_err(|e| format!("write chunk {ci}: {e}"))?;
        chunks += 1;
    }
    Ok((recs.len(), chunks))
}
