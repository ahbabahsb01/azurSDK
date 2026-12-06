// Structured C++ SDK export and its self-contained, offline catalog.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use crate::il2cpp::Metadata;
use crate::pe::Pe;
use crate::{sdk, sha256};

pub type Res<T> = Result<T, String>;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Summary {
    pub types: usize,
    pub namespaces: usize,
    pub fields: usize,
    pub methods: usize,
    /// Total bytes written, including the catalog and build.json.
    pub bytes: usize,
}

/// Write into an empty staging directory. The caller owns publication and cleanup.
pub fn generate(
    meta: &Metadata,
    dll: &Pe,
    opts: &sdk::Options,
    build: &[(&str, String)],
    dir: &Path,
) -> Res<Summary> {
    let rendered = sdk::render(meta, dll, opts)?;
    let namespaces = group_namespaces(&rendered.types);
    let mut summary = Summary {
        types: rendered.types.len(),
        namespaces: namespaces.len(),
        fields: rendered.types.iter().map(|t| t.fields).sum(),
        methods: rendered.types.iter().map(|t| t.methods).sum(),
        bytes: 0,
    };
    let headers = dir.join("include/namespaces");
    std::fs::create_dir_all(&headers).map_err(|e| format!("create {}: {e}", headers.display()))?;

    let common = format!("{}namespace sdk {{\n{}}} // namespace sdk\n", sdk::PREAMBLE, rendered.common);
    write_file(dir, "include/common.hpp", &common, &mut summary.bytes)?;
    let api = format!(
        "// azurSDK -- IL2CPP export RVAs.\n#pragma once\n#include \"common.hpp\"\n\nnamespace sdk {{\n{}}} // namespace sdk\n",
        rendered.api
    );
    write_file(dir, "include/il2cpp_api.hpp", &api, &mut summary.bytes)?;

    let mut umbrella = String::from(
        "// azurSDK -- include this header for the complete SDK (C++17).\n#pragma once\n\
#include \"include/common.hpp\"\n#include \"include/il2cpp_api.hpp\"\n"
    );
    for ns in &namespaces {
        let mut header = String::from(
            "// azurSDK -- standalone namespace header (C++17).\n#pragma once\n#include \"../common.hpp\"\n\nnamespace sdk {\n"
        );
        for ty in &ns.types {
            header.push_str(&ty.definition);
        }
        header.push_str("} // namespace sdk\n");
        write_file(dir, &ns.header, &header, &mut summary.bytes)?;
        umbrella.push_str(&format!("#include \"{}\"\n", ns.header));
    }
    write_file(dir, "sdk.hpp", &umbrella, &mut summary.bytes)?;

    let mut info = format!(
        "{{\"schema_version\":1,\"generator\":\"azurSDK\",\"generator_version\":\"{}\",\"format\":\"sdk\",\"metadata_version\":{},\"image_base\":\"0x{:X}\",\"build\":{{",
        env!("CARGO_PKG_VERSION"), meta.version, dll.image_base
    );
    for (i, (key, value)) in build.iter().enumerate() {
        if i != 0 { info.push(','); }
        json_string(&mut info, key);
        info.push(':');
        json_string(&mut info, value);
    }
    info.push_str("},\"options\":{\"filter\":");
    match opts.filter {
        Some(filter) => json_string(&mut info, filter),
        None => info.push_str("null"),
    }
    info.push_str(&format!(
        ",\"include_helpers\":{}}},\"counts\":{{\"types\":{},\"namespaces\":{},\"fields\":{},\"methods\":{},\"api_exports\":{}}},\"namespace_headers\":[",
        opts.include_helpers, summary.types, summary.namespaces, summary.fields, summary.methods, rendered.api_exports
    ));
    for (i, ns) in namespaces.iter().enumerate() {
        if i != 0 { info.push(','); }
        info.push_str("{\"namespace\":");
        json_string(&mut info, ns.name);
        info.push_str(",\"header\":");
        json_string(&mut info, &ns.header);
        info.push_str(&format!(",\"types\":{},\"fields\":{},\"methods\":{}}}", ns.types.len(), ns.fields, ns.methods));
    }
    info.push_str("]}\n");
    write_file(dir, "build.json", &info, &mut summary.bytes)?;

    let mut catalog = String::from(CATALOG_HEAD);
    catalog.push_str("{\"build\":");
    json_string(&mut catalog, build.iter().find(|(key, _)| *key == "build").map_or("", |(_, value)| value));
    catalog.push_str(",\"filter\":");
    match opts.filter {
        Some(filter) => json_string(&mut catalog, filter),
        None => catalog.push_str("null"),
    }
    catalog.push_str(&format!(
        ",\"include_helpers\":{},\"fields\":{},\"methods\":{},\"namespaces\":[",
        opts.include_helpers, summary.fields, summary.methods
    ));
    for (i, ns) in namespaces.iter().enumerate() {
        if i != 0 { catalog.push(','); }
        catalog.push_str("{\"name\":");
        json_string(&mut catalog, ns.name);
        catalog.push_str(",\"header\":");
        json_string(&mut catalog, &ns.header);
        catalog.push_str(&format!(",\"types\":{},\"fields\":{},\"methods\":{}}}", ns.types.len(), ns.fields, ns.methods));
    }
    catalog.push_str("],\"types\":[");
    let mut first = true;
    for (ns_index, ns) in namespaces.iter().enumerate() {
        for ty in &ns.types {
            if !first { catalog.push(','); }
            first = false;
            catalog.push_str("{\"name\":");
            json_string(&mut catalog, &ty.name);
            catalog.push_str(",\"cpp\":");
            json_string(&mut catalog, &ty.cpp);
            catalog.push_str(&format!(",\"ns\":{ns_index},\"fields\":{},\"methods\":{}}}", ty.fields, ty.methods));
        }
    }
    catalog.push_str("]}");
    catalog.push_str(CATALOG_TAIL);
    write_file(dir, "START.html", &catalog, &mut summary.bytes)?;
    Ok(summary)
}

fn write_file(dir: &Path, name: &str, contents: &str, bytes: &mut usize) -> Res<()> {
    let path = dir.join(name);
    std::fs::write(&path, contents).map_err(|e| format!("write {}: {e}", path.display()))?;
    *bytes += contents.len();
    Ok(())
}

struct Namespace<'a> {
    name: &'a str,
    header: String,
    types: Vec<&'a sdk::RenderedType>,
    fields: usize,
    methods: usize,
}

fn group_namespaces(types: &[sdk::RenderedType]) -> Vec<Namespace<'_>> {
    let mut groups: BTreeMap<&str, Vec<&sdk::RenderedType>> = BTreeMap::new();
    for ty in types {
        groups.entry(&ty.namespace).or_default().push(ty);
    }
    let names: Vec<_> = groups.keys().copied().collect();
    let paths = namespace_paths(&names);
    groups.into_iter().zip(paths).map(|((name, types), header)| Namespace {
        name,
        header,
        fields: types.iter().map(|t| t.fields).sum(),
        methods: types.iter().map(|t| t.methods).sum(),
        types,
    }).collect()
}

const MAX_STEM: usize = 80;

fn namespace_paths(names: &[&str]) -> Vec<String> {
    let bases: Vec<_> = names.iter().map(|name| {
        if name.is_empty() { "global".to_owned() } else { sdk::sanitize(name) }
    }).collect();
    let mut counts = HashMap::new();
    for base in &bases {
        *counts.entry(base.to_ascii_lowercase()).or_insert(0usize) += 1;
    }
    let mut used = HashSet::new();
    names.iter().zip(&bases).map(|(name, base)| {
        let digest = sha256::sha256_hex(name.as_bytes());
        let mut attempt = 0usize;
        let mut stem = base.clone();
        if base.len() > MAX_STEM || reserved_name(base) || counts[&base.to_ascii_lowercase()] > 1 {
            stem = digest_stem(base, &digest, attempt);
        }
        while !used.insert(stem.to_ascii_lowercase()) {
            attempt += 1;
            stem = digest_stem(base, &digest, attempt);
        }
        format!("include/namespaces/{stem}.hpp")
    }).collect()
}

fn digest_stem(base: &str, digest: &str, attempt: usize) -> String {
    let suffix = if attempt == 0 { format!("_{}", &digest[..12]) }
        else { format!("_{}_{attempt}", &digest[..12]) };
    format!("{}{}", &base[..base.len().min(MAX_STEM.saturating_sub(suffix.len()))], suffix)
}

fn reserved_name(stem: &str) -> bool {
    let upper = stem.to_ascii_uppercase();
    matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (upper.len() == 4 && (upper.starts_with("COM") || upper.starts_with("LPT"))
            && matches!(upper.as_bytes()[3], b'1'..=b'9'))
}

// Also escape HTML delimiters so the same JSON is safe inside a script element.
fn json_string(out: &mut String, value: &str) {
    out.push('"');
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '<' => out.push_str("\\u003c"),
            '>' => out.push_str("\\u003e"),
            '&' => out.push_str("\\u0026"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            c if c < '\u{20}' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

const CATALOG_HEAD: &str = r##"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<meta name="color-scheme" content="dark">
<title>azurSDK | Local SDK catalog</title>
<style>
:root{color-scheme:dark;--bg:#111210;--panel:#1b1d18;--text:#f3efe7;--muted:#b9b9ad;--line:#41443a;--accent:#ff8052;font:16px/1.55 "Segoe UI",Arial,sans-serif}
*{box-sizing:border-box}body{margin:0;background:var(--bg);color:var(--text)}a{color:inherit;text-underline-offset:4px}a:hover{color:var(--accent)}button,input{font:inherit}button{cursor:pointer}button:disabled{cursor:default;opacity:.48}a:focus-visible,button:focus-visible,input:focus-visible,[tabindex]:focus-visible{outline:3px solid var(--accent);outline-offset:4px}::selection{background:var(--accent);color:var(--bg)}[hidden]{display:none!important}.skip{position:absolute;top:12px;left:12px;transform:translateY(-160%);padding:12px;background:var(--text);color:var(--bg);z-index:3}.skip:focus{transform:none}.wrap{max-width:1200px;margin:auto;padding:0 40px}.mast{display:flex;justify-content:space-between;align-items:center;gap:16px;padding:26px 0;border-bottom:1px solid var(--line)}.brand{font-weight:700;font-size:1.2rem;letter-spacing:-.04em;text-decoration:none}.brand span{color:var(--accent)}.local{font:12px/1.4 Consolas,monospace;color:var(--muted);text-align:right}.hero{padding:56px 0 34px;max-width:820px}.eyebrow{font-size:.75rem;letter-spacing:.14em;text-transform:uppercase;color:var(--accent);margin:0 0 15px}h1{font:normal clamp(2.5rem,5.5vw,4.5rem)/1.08 Georgia,serif;letter-spacing:-.045em;margin:0 0 22px;text-wrap:balance}.lede{max-width:650px;color:var(--muted);font-size:1.08rem;margin:0}h2{font-size:1.4rem;line-height:1.25;margin:0 0 16px;letter-spacing:-.025em}h3{font-size:1rem;margin:0 0 8px}p{margin:0 0 12px}.stats{display:grid;grid-template-columns:repeat(4,1fr);border-top:1px solid var(--line);border-bottom:1px solid var(--line);margin-bottom:32px}.stat{padding:20px 18px 20px 0}.stat strong{display:block;font-size:clamp(1.45rem,3vw,2rem);line-height:1.2;letter-spacing:-.04em;font-weight:500;font-variant-numeric:tabular-nums}.stat span{font-size:.8rem;color:var(--muted)}.guide{display:grid;grid-template-columns:1fr 1fr;gap:32px;padding:24px;background:var(--panel);margin-bottom:48px;border:1px solid var(--line)}.guide p,.guide-links,.build-note{font-size:.875rem;color:var(--muted)}code{font-family:Consolas,"Courier New",monospace}pre{margin:12px 0;padding:16px;background:var(--bg);border-left:2px solid var(--accent);overflow-x:auto;font-size:.9rem}.guide-links{display:flex;flex-wrap:wrap;gap:12px 22px}.guide-links a{display:inline-flex;align-items:center;min-height:44px}.catalog-head{display:flex;justify-content:space-between;gap:20px;align-items:start}.catalog-head p{color:var(--muted);font-size:.875rem}.modes{display:flex;gap:4px;padding:4px;background:var(--panel);border:1px solid var(--line)}.modes button{min-height:44px;padding:8px 18px;border:0;background:transparent;color:var(--muted)}.modes button[aria-pressed="true"]{background:var(--text);color:var(--bg)}.search{margin:18px 0 14px}.search label{display:block;font-size:.85rem;font-weight:600;margin-bottom:8px}.search input{width:100%;min-height:52px;background:var(--panel);border:1px solid var(--line);border-radius:0;padding:12px 16px;color:var(--text)}.search input::placeholder{color:#a5a99b}.scope{display:flex;align-items:center;flex-wrap:wrap;gap:10px;margin:12px 0;color:var(--muted);font-size:.875rem}.scope span{overflow-wrap:anywhere}.quiet-btn{min-height:44px;padding:8px 14px;border:1px solid var(--line);background:transparent;color:var(--text)}.quiet-btn:hover:not(:disabled){border-color:var(--accent);color:var(--accent)}.paging{display:flex;align-items:center;justify-content:space-between;gap:12px;padding:15px 0;border-bottom:1px solid var(--line)}.paging p{margin:0;font-size:.85rem;color:var(--muted);font-variant-numeric:tabular-nums}.page-actions{display:flex;gap:8px;flex-shrink:0}.entries{list-style:none;margin:0;padding:0}.entry{display:grid;grid-template-columns:minmax(0,1fr) minmax(240px,.8fr);gap:20px;padding:22px 0;border-bottom:1px solid var(--line)}.entry-title{display:inline-block;font-size:1rem;font-weight:600;overflow-wrap:anywhere}.cpp,.namespace{display:block;color:var(--muted);font-size:.8rem;overflow-wrap:anywhere;margin-top:5px}.entry-meta{display:flex;flex-direction:column;align-items:flex-start;gap:9px}.counts{font-size:.8rem;color:var(--muted);font-variant-numeric:tabular-nums}.include{font-size:.75rem;overflow-wrap:anywhere;white-space:normal;color:#d5d7c9}.browse{min-height:44px;font-size:.8rem;padding:8px 12px}.empty{padding:38px 0;color:var(--muted);max-width:650px}.empty strong{display:block;color:var(--text);margin-bottom:8px}.bottom{display:flex;justify-content:space-between;align-items:center;gap:20px;border-top:1px solid var(--line);padding:28px 0;margin-top:40px;color:var(--muted);font-size:.8rem}.bottom a{min-height:44px;display:inline-flex;align-items:center}.build-note{overflow-wrap:anywhere;margin-top:12px}noscript p{border:1px solid var(--accent);padding:16px}
@media(max-width:760px){.wrap{padding:0 24px}.hero{padding-top:38px}.guide{grid-template-columns:1fr;gap:22px;padding:20px}.guide>div+div{border-top:1px solid var(--line);padding-top:22px}.entry{grid-template-columns:1fr;gap:10px}.catalog-head{flex-direction:column;gap:4px}.stats{grid-template-columns:1fr 1fr}.stat{padding:16px 0}.catalog-head p{margin-bottom:8px}.guide{margin-bottom:34px}}
@media(max-width:420px){.wrap{padding:0 18px}.mast{padding:20px 0}.local{max-width:125px}.paging{align-items:flex-start;flex-direction:column}.page-actions{width:100%}.page-actions button{flex:1}.bottom{align-items:flex-start;flex-direction:column;gap:4px}.hero{padding-bottom:26px}}
@media(prefers-reduced-motion:reduce){*,*::before,*::after{scroll-behavior:auto!important;animation:none!important;transition:none!important}}
</style>
</head>
<body>
<a class="skip" href="#catalog">Skip to SDK catalog</a>
<div class="wrap">
<header class="mast"><a class="brand" href="START.html">azur<span>SDK</span></a><span class="local">LOCAL PACKAGE<br>Works offline</span></header>
<main>
<section class="hero" aria-labelledby="title"><p class="eyebrow">Generated SDK / C++17</p><h1 id="title">A header for every namespace.</h1><p class="lede">Find a type, open its namespace header, and include only what you need. Every header in this package works on its own.</p><p class="build-note" id="build-note"></p></section>
<div class="stats" aria-label="SDK totals"><div class="stat"><strong id="total-types">0</strong><span>Types</span></div><div class="stat"><strong id="total-namespaces">0</strong><span>Namespace headers</span></div><div class="stat"><strong id="total-fields">0</strong><span>Field offsets</span></div><div class="stat"><strong id="total-methods">0</strong><span>Method RVAs</span></div></div>
<section class="guide" aria-label="Using this SDK"><div><h2>Include the whole SDK</h2><p>Add this package folder to your C++ include path. Use the umbrella header for all types and the IL2CPP API constants.</p><pre><code>#include "sdk.hpp"</code></pre></div><div><h2>Or use one namespace</h2><p>Copy the exact <code>#include</code> beside a catalog result. Namespace headers include <code>common.hpp</code> automatically. Names stay in the C++ <code>sdk::</code> namespace.</p><p>Field offsets are relative to the object base. Method RVAs are relative to the module base. Regenerate after each game update.</p><nav class="guide-links" aria-label="Package files"><a href="sdk.hpp">Umbrella header</a><a href="include/il2cpp_api.hpp">IL2CPP API header</a><a href="build.json">Build fingerprints</a></nav></div></section>
<section aria-labelledby="catalog"><div class="catalog-head"><div><h2 id="catalog" tabindex="-1">SDK catalog</h2><p>Search names, namespaces, or C++ struct names. Up to 80 results per page.</p></div><div class="modes" role="group" aria-label="Catalog view"><button id="view-types" type="button" aria-pressed="true">Types</button><button id="view-namespaces" type="button" aria-pressed="false">Namespaces</button></div></div>
<div class="search"><label for="query">Search the SDK</label><input id="query" type="search" placeholder="Type or namespace name" autocomplete="off" spellcheck="false" aria-controls="results" aria-describedby="search-help"><p id="search-help" class="build-note">Search stays on this device. This catalog needs no server or internet connection.</p></div>
<div class="scope" id="scope" hidden><span id="scope-label"></span><button class="quiet-btn" type="button" id="clear-scope">All namespaces</button></div>
<nav class="paging" aria-label="Catalog pages"><p id="result-count" role="status" aria-live="polite" aria-atomic="true"></p><div class="page-actions"><button class="quiet-btn" id="previous" type="button" disabled>Previous</button><button class="quiet-btn" id="next" type="button" disabled>Next</button></div></nav>
<ul class="entries" id="results" aria-label="Catalog results"></ul><p class="empty" id="empty" hidden></p>
<noscript><p>Enable JavaScript to search this offline catalog. You can still use <a href="sdk.hpp">sdk.hpp</a> directly, or open <a href="build.json">build.json</a> for the namespace header list.</p></noscript>
</section>
</main><footer class="bottom"><span>azurSDK / Local reference package</span><a href="#catalog">Back to catalog search</a></footer>
</div>
<script id="sdk-data" type="application/json">"##;

const CATALOG_TAIL: &str = r##"</script>
<script>
"use strict";
(() => {
  const data = JSON.parse(document.getElementById("sdk-data").textContent);
  const $ = id => document.getElementById(id);
  const number = value => value.toLocaleString();
  const namespaceName = ns => ns.name || "(global namespace)";
  const make = (tag, className, text) => {
    const node = document.createElement(tag);
    if (className) node.className = className;
    if (text !== undefined) node.textContent = text;
    return node;
  };
  const types = data.types;
  const namespaces = data.namespaces;
  const typeSearch = types.map(type => (type.name + " " + type.cpp + " " + namespaceName(namespaces[type.ns])).toLowerCase());
  const nsSearch = namespaces.map(ns => namespaceName(ns).toLowerCase());
  $("total-types").textContent = number(types.length);
  $("total-namespaces").textContent = number(namespaces.length);
  $("total-fields").textContent = number(data.fields);
  $("total-methods").textContent = number(data.methods);
  const buildNote = [];
  if (data.build) buildNote.push("Build: " + data.build);
  if (data.filter !== null) buildNote.push("Generated with filter: " + (data.filter || "(empty)"));
  buildNote.push(data.include_helpers ? "Compiler helpers included" : "Compiler helpers hidden");
  $("build-note").textContent = buildNote.join(" / ");
  let view = "types", scope = null, page = 0, matches = [];
  const pageSize = 80;
  function findMatches() {
    const words = $("query").value.trim().toLowerCase().split(/\s+/).filter(Boolean);
    const source = view === "types" ? types : namespaces;
    const search = view === "types" ? typeSearch : nsSearch;
    matches = [];
    source.forEach((item, index) => {
      if (view === "types" && scope !== null && item.ns !== scope) return;
      if (words.every(word => search[index].includes(word))) matches.push(index);
    });
    page = 0;
    render();
  }
  function render() {
    const start = page * pageSize;
    const end = Math.min(start + pageSize, matches.length);
    const fragment = document.createDocumentFragment();
    for (let i = start; i < end; i++) {
      const index = matches[i];
      const isType = view === "types";
      const item = isType ? types[index] : namespaces[index];
      const ns = isType ? namespaces[item.ns] : item;
      const entry = make("li", "entry");
      const text = make("div");
      const link = make("a", "entry-title", isType ? item.name : namespaceName(ns));
      link.href = ns.header;
      text.append(link);
      if (isType) {
        text.append(make("code", "cpp", "sdk::" + item.cpp));
        text.append(make("span", "namespace", namespaceName(ns)));
      }
      const meta = make("div", "entry-meta");
      const counts = (isType ? "" : number(item.types) + " types / ") + number(item.fields) + " fields / " + number(item.methods) + " methods";
      meta.append(make("span", "counts", counts));
      meta.append(make("code", "include", '#include "' + ns.header + '"'));
      if (!isType) {
        const browse = make("button", "quiet-btn browse", "Browse types");
        browse.type = "button";
        browse.setAttribute("aria-label", "Browse types in " + namespaceName(ns));
        browse.addEventListener("click", () => {
          scope = index;
          $("query").value = "";
          setView("types");
          $("query").focus();
        });
        meta.append(browse);
      }
      entry.append(text, meta);
      fragment.append(entry);
    }
    $("results").replaceChildren(fragment);
    $("previous").disabled = page === 0;
    $("next").disabled = end >= matches.length;
    $("result-count").textContent = matches.length ? number(start + 1) + "-" + number(end) + " of " + number(matches.length) + " " + view : "0 matching " + view;
    $("scope").hidden = scope === null || view !== "types";
    $("scope-label").textContent = scope === null ? "" : "Namespace: " + namespaceName(namespaces[scope]);
    $("empty").hidden = matches.length !== 0;
    if (!matches.length) {
      const title = make("strong", "", types.length ? "No matches in this view." : "This export contains no resolved types.");
      const explanation = types.length ? "Try a shorter name, clear the search, or return to all namespaces." : "The generation filter or helper setting may exclude every type. Generate again with a broader filter. The common and IL2CPP API headers are still available above.";
      $("empty").replaceChildren(title, document.createTextNode(explanation));
    }
  }
  function setView(nextView) {
    view = nextView;
    $("view-types").setAttribute("aria-pressed", String(view === "types"));
    $("view-namespaces").setAttribute("aria-pressed", String(view === "namespaces"));
    findMatches();
  }
  $("view-types").addEventListener("click", () => setView("types"));
  $("view-namespaces").addEventListener("click", () => setView("namespaces"));
  $("query").addEventListener("input", findMatches);
  $("clear-scope").addEventListener("click", () => {
    scope = null;
    findMatches();
    $("query").focus();
  });
  $("previous").addEventListener("click", () => { if (page > 0) { page--; render(); } });
  $("next").addEventListener("click", () => { if ((page + 1) * pageSize < matches.length) { page++; render(); } });
  findMatches();
})();
</script>
</body>
</html>
"##;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn namespace_paths_are_flat_bounded_and_unique_on_windows() {
        let long = "Long.Namespace.".repeat(30);
        let long_other = format!("{long}Other");
        let names = ["", "global", "CON", "con", "NUL", "COM1", "LPT9", "A.B", "A_B", "Case", "case", "../../x", "\u{96ea}", "?", &long, &long_other];
        let paths = namespace_paths(&names);
        assert_eq!(paths, namespace_paths(&names));
        assert_eq!(paths.iter().map(|p| p.to_ascii_lowercase()).collect::<HashSet<_>>().len(), names.len());
        for path in paths {
            let stem = path.strip_prefix("include/namespaces/").unwrap().strip_suffix(".hpp").unwrap();
            assert!(stem.len() <= MAX_STEM);
            assert!(!reserved_name(stem));
            assert!(stem.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_'));
        }
    }

    #[test]
    fn json_strings_cannot_end_the_embedded_script() {
        let mut out = String::new();
        json_string(&mut out, "\"\\\n\r\t\0</script><script>&\u{2028}\u{2029}");
        assert_eq!(out, "\"\\\"\\\\\\n\\r\\t\\u0000\\u003c/script\\u003e\\u003cscript\\u003e\\u0026\\u2028\\u2029\"");
        assert!(!out.contains('<'));
    }
}
