// app.js -- azurSDK web viewer: searchable IL2CPP dump.
//
// Loads data/index.json (type index + build info), then lazy-loads
// data/types-NNNN.json chunks on demand. No dependencies.

const $ = (id) => document.getElementById(id);
const state = {
  index: null,
  chunkSize: 500,
  chunks: new Map(), // chunk id -> Promise<types[]>
  selected: -1,
  filtered: [],
  limit: 400,
  q: "",
};

async function loadIndex() {
  const res = await fetch("data/index.json", { cache: "no-cache" });
  if (!res.ok) throw new Error(`index.json: ${res.status}`);
  state.index = await res.json();
  state.chunkSize = state.index.chunk_size || 500;

  const b = state.index;
  $("build").textContent = `${b.build || "unknown build"} · metadata v${b.metadata_version} · image base 0x${(b.image_base >>> 0).toString(16)}`;
  let fields = 0, methods = 0;
  for (const t of b.types) { fields += t.f; methods += t.m; }
  $("meta").textContent = `${fmt(b.total)} types · ${fmt(fields)} fields · ${fmt(methods)} methods`;
  $("stats").textContent = `build ${b.build || "?"} · ${fmt(b.total)} types`;
}

function fmt(n) { return n.toLocaleString("en-US"); }
function hex(n) { return "0x" + (n >>> 0).toString(16).toUpperCase().padStart(8, "0"); }
function esc(s) {
  return String(s).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" }[c]));
}
function mark(s, q) {
  s = esc(s);
  if (!q) return s;
  const i = s.toLowerCase().indexOf(q.toLowerCase());
  if (i < 0) return s;
  return s.slice(0, i) + "<mark>" + s.slice(i, i + q.length) + "</mark>" + s.slice(i + q.length);
}

function chunk(id) {
  if (!state.chunks.has(id)) {
    const p = fetch(`data/types-${String(id).padStart(4, "0")}.json`)
      .then((r) => { if (!r.ok) throw new Error(`chunk ${id}: ${r.status}`); return r.json(); });
    state.chunks.set(id, p);
  }
  return state.chunks.get(id);
}

function search(q) {
  state.q = q.trim();
  state.limit = 400;
  if (!state.q) {
    state.filtered = state.index.types.map((t) => t.id);
  } else {
    const needle = state.q.toLowerCase();
    state.filtered = [];
    for (const t of state.index.types) {
      if (t.name.toLowerCase().includes(needle)) state.filtered.push(t.id);
    }
  }
  renderList();
}

function renderList() {
  const list = $("list");
  const ids = state.filtered.slice(0, state.limit);
  const parts = [];
  for (const id of ids) {
    const t = state.index.types[id];
    parts.push(
      `<div class="row${id === state.selected ? " active" : ""}" data-id="${id}">` +
        `<div><div class="nm">${mark(t.short, state.q)}</div><div class="ns">${esc(t.ns || "(global)")}</div></div>` +
        `<div class="cnt">${t.f ? t.f + "f" : ""}${t.f && t.m ? " · " : ""}${t.m ? t.m + "m" : ""}</div>` +
      `</div>`
    );
  }
  if (state.filtered.length > ids.length) {
    parts.push(`<div class="hint">… ${fmt(state.filtered.length - ids.length)} more -- refine the search</div>`);
  }
  if (!ids.length) parts.push(`<div class="hint">no types match "${esc(state.q)}"</div>`);
  list.innerHTML = parts.join("");
  for (const el of list.querySelectorAll(".row")) {
    el.addEventListener("click", () => select(Number(el.dataset.id)));
  }
}

async function select(id) {
  state.selected = id;
  renderList();
  const detail = $("detail");
  detail.innerHTML = `<div class="empty">loading type…</div>`;
  const types = await chunk(Math.floor(id / state.chunkSize));
  const t = types.find((x) => x.name === state.index.types[id].name) || types[0];
  detail.innerHTML = renderType(t, state.q);
  detail.scrollTop = 0;
}

function renderType(t, q) {
  const out = [];
  out.push(`<div class="d-head"><h2>${mark(t.short, q)}</h2><span class="tag">${esc(t.namespace || "global")}</span><span class="d-cpp">struct ${esc(t.cpp)}</span></div>`);

  if (t.fields && t.fields.length) {
    out.push(`<h3>fields · ${t.fields.length}</h3><table><thead><tr><th>offset</th><th>name</th><th>type</th><th>cpp</th></tr></thead><tbody>`);
    for (const f of t.fields) {
      out.push(
        `<tr><td class="hex">${hex(f.offset)}</td><td class="name">${mark(f.name, q)}${f.static ? ' <span class="static">static</span>' : ""}</td>` +
        `<td class="ty">${esc(f.type)}</td><td class="cp">${esc(f.cpp)}</td></tr>`
      );
    }
    out.push(`</tbody></table>`);
  }

  if (t.methods && t.methods.length) {
    out.push(`<h3>methods · ${t.methods.length}</h3><table><thead><tr><th>rva</th><th>name</th><th>returns</th><th>params</th><th>cpp</th></tr></thead><tbody>`);
    for (const m of t.methods) {
      out.push(
        `<tr><td class="hex">${hex(m.rva)}</td><td class="name">${mark(m.name, q)}</td><td class="ty">${esc(m.ret)}</td>` +
        `<td class="params">(${esc(m.params.join(", "))})</td><td class="cp">${esc(m.cpp)}</td></tr>`
      );
    }
    out.push(`</tbody></table>`);
  }

  if (!t.fields?.length && !t.methods?.length) out.push(`<div class="hint">no members resolved for this type</div>`);
  return out.join("");
}

function more() {
  if (state.limit < state.filtered.length) {
    state.limit += 400;
    renderList();
  }
}

$("list").addEventListener("scroll", () => {
  const el = $("list");
  if (el.scrollTop + el.clientHeight >= el.scrollHeight - 80) more();
});

let tmr;
$("q").addEventListener("input", (e) => {
  clearTimeout(tmr);
  tmr = setTimeout(() => search(e.target.value), 90);
});

loadIndex().then(() => search("")).catch((e) => {
  $("meta").textContent = `failed to load data: ${e.message}`;
});
