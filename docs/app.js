// Static SDK explorer. Index first; type data is fetched in cached chunks.
const $ = (id) => document.getElementById(id);
const savedKey = "azursdk:saved-types";
// Failed writes remain usable for this visit until a later write succeeds.
const savedEdits = new Map();
const gameSystems = [
  {
    id: "movement", title: "Movement & travel", icon: "route",
    description: "Explore movement speed, gravity, and character traversal modes.",
    ideas: ["Speed & gravity", "Traversal modes"],
    types: [
      { name: "Lens.Gameplay.Modules.BigWorld.MoveProperty", member: "SetCurMoveSpeed", note: "Inspect the current-move-speed setter and nearby gravity properties as movement-tuning candidates." },
      { name: "Lens.Gameplay.Modules.BigWorld.CharacterMovement.CharacterMovement", member: "get_speed", note: "Follow measured speed and movement state in the character controller." },
      { name: "Lens.Gameplay.World.MovementData", member: "ChangeMoveMode", note: "Explore movement-mode changes and the surrounding gravity-speed calculations." },
    ],
  },
  {
    id: "combat", title: "Combat & skills", icon: "swords",
    description: "Trace damage-immunity flags, skill timers, and damage records.",
    ideas: ["Damage immunity", "Skill cooldowns"],
    types: [
      { name: "Lens.Gameplay.Modules.BigWorld.EntityManager", member: "IsHeroIgnoreHurt", note: "Inspect the hero-ignore-hurt accessors as a candidate damage-immunity path; actual behavior is unverified." },
      { name: "Lens.Gameplay.Modules.BigWorld.CoolDown", member: "SetCoolDown", note: "Explore cooldown assignment, charge counts, and the timing state around skill reuse." },
      { name: "Lens.Gameplay.Modules.BigWorld.DamageRecord", member: "damage", note: "Inspect recorded damage and its accessors to understand the damage-data path." },
    ],
  },
  {
    id: "loot", title: "Loot & interaction", icon: "loot",
    description: "Follow item pickup, gathering actions, and interaction dispatch.",
    ideas: ["Auto-pickup candidates", "Gathering actions"],
    types: [
      { name: "Azur.Gameplay.World.DropItems.DropItemManager", member: "OnWorldObjInteract", note: "Trace dropped-item interaction handling as a starting point for pickup-flow research." },
      { name: "Azur.Gameplay.World.WorldInteract.HitCollectionAction", member: "OnTriggerInteract", note: "Follow the gathering trigger and collection lifecycle; automation is not implemented here." },
      { name: "Azur.Gameplay.World.WorldInteract.PickupAstraxiomAction", member: "Pickup", note: "Inspect the pickup and completion path for this specific collectible type." },
    ],
  },
];
const state = {
  index: null, types: new Map(), chunks: new Map(), chunkSize: 500,
  selected: null, focusedResult: null, currentType: null, filtered: [], limit: 100,
  q: "", filter: "all", namespace: "*", view: "explorer",
  memberTab: "all", memberQuery: "", saved: readSaved(), request: 0,
  feature: "movement", names: new Map(),
};
const reducedMotion = window.matchMedia("(prefers-reduced-motion: reduce)");
const mobile = window.matchMedia("(max-width: 800px)");
const fmt = (n) => Number(n).toLocaleString("en-US");
const hex = (n, width = 8) => `0x${Math.trunc(Number(n)).toString(16).toUpperCase().padStart(width, "0")}`;
const esc = (s) => String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
const icon = (name, extra = "") => `<svg class="icon ${extra}" aria-hidden="true"><use href="#i-${name}"/></svg>`;

function readSaved(fallback = new Set()) {
  let names;
  try {
    const saved = JSON.parse(localStorage.getItem(savedKey) || "[]");
    names = new Set(Array.isArray(saved) ? saved.filter((name) => typeof name === "string") : []);
  } catch { names = new Set(fallback); }
  for (const [name, saved] of savedEdits) {
    if (saved) names.add(name);
    else names.delete(name);
  }
  return names;
}

function mark(text, query = state.q) {
  const value = String(text ?? "");
  const position = query ? value.toLowerCase().indexOf(query.toLowerCase()) : -1;
  if (position < 0) return esc(value);
  return esc(value.slice(0, position)) + `<mark>${esc(value.slice(position, position + query.length))}</mark>` + esc(value.slice(position + query.length));
}

function animateNumber(el, total) {
  if (reducedMotion.matches) { el.textContent = fmt(total); return; }
  const start = performance.now();
  function tick(now) {
    const progress = Math.min(1, (now - start) / 650);
    el.textContent = fmt(Math.round(total * (1 - Math.pow(1 - progress, 4))));
    if (progress < 1) requestAnimationFrame(tick);
  }
  requestAnimationFrame(tick);
}

function reveal(element, delay = 0) {
  if (reducedMotion.matches) return;
  element.animate(
    [{ opacity: .25, transform: "translateY(5px)" }, { opacity: 1, transform: "translateY(0)" }],
    { duration: 260, delay, easing: "cubic-bezier(.22, 1, .36, 1)", fill: "backwards" },
  );
}

async function loadIndex() {
  $("index-status").classList.add("loading");
  const response = await fetch("data/index.json", { cache: "no-cache" });
  if (!response.ok) throw new Error(`Index returned HTTP ${response.status}`);
  const data = await response.json();
  if (!Array.isArray(data.types)) throw new Error("The type index is invalid");
  state.index = data;
  state.chunkSize = data.chunk_size || 500;
  state.types = new Map(data.types.map((type) => [type.id, type]));
  state.names = new Map(data.types.map((type) => [type.name, type]));
  let fields = 0, methods = 0;
  const namespaces = new Set();
  for (const type of data.types) {
    fields += type.f || 0;
    methods += type.m || 0;
    namespaces.add(type.ns || "");
  }
  animateNumber($("total-types"), data.types.length);
  animateNumber($("total-fields"), fields);
  animateNumber($("total-methods"), methods);
  $("dataset-build").textContent = data.build || "Unknown build";
  $("dataset-meta").textContent = `IL2CPP / metadata v${data.metadata_version}`;
  $("image-base").textContent = hex(data.image_base);
  $("build").textContent = `${data.build || "Unknown build"} / metadata v${data.metadata_version}`;
  $("stats").textContent = `${fmt(data.types.length)} types indexed / IL2CPP`;
  $("status-text").textContent = "Index ready";
  $("index-status").classList.remove("loading", "error");
  $("namespace").innerHTML = '<option value="*">All namespaces</option>' + [...namespaces].sort().map((ns) => `<option value="${esc(ns)}">${esc(ns || "Global namespace")}</option>`).join("");
  $("namespace").disabled = false;
  $("q").disabled = false;
  for (const button of document.querySelectorAll('[data-view="features"]')) button.disabled = false;
  renderFeatures();
  $("workbench").setAttribute("aria-busy", "false");
  updateSavedCount();
  search();
  // A useful first record makes the workspace explorable without an extra click.
  const first = data.types.find((type) => type.f > 0 && type.m > 0) || data.types[0];
  if (first && !mobile.matches) select(first.id, { openMobile: false });
}

function chunk(id) {
  if (!state.chunks.has(id)) {
    const promise = fetch(`data/types-${String(id).padStart(4, "0")}.json`)
      .then((response) => {
        if (!response.ok) throw new Error(`Type data returned HTTP ${response.status}`);
        return response.json();
      })
      .catch((error) => { state.chunks.delete(id); throw error; });
    state.chunks.set(id, promise);
  }
  return state.chunks.get(id);
}

function search({ revealResults = false, preserveList = false } = {}) {
  if (!state.index) return;
  if (revealResults && mobile.matches) closeDetail({ restoreFocus: false });
  const query = state.q.toLowerCase();
  const featureNames = state.view === "features" ? new Set(gameSystems.find((system) => system.id === state.feature).types.map((type) => type.name)) : null;
  state.filtered = state.index.types.filter((type) =>
    (!query || type.name.toLowerCase().includes(query) || (type.ns || "").toLowerCase().includes(query)) &&
    (state.filter !== "fields" || type.f > 0) &&
    (state.filter !== "methods" || type.m > 0) &&
    (state.namespace === "*" || (type.ns || "") === state.namespace) &&
    (!featureNames || featureNames.has(type.name)) &&
    (state.view !== "saved" || state.saved.has(type.name))
  ).map((type) => type.id);
  if (!preserveList) {
    state.limit = 100;
    $("list").scrollTop = 0;
  }
  $("clear-search").hidden = !state.q;
  $("meta").textContent = `${fmt(state.filtered.length)} ${state.filtered.length === 1 ? "result" : "results"}${state.q ? ` for "${state.q}"` : " in this view"}`;
  $("list-total").textContent = fmt(state.filtered.length);
  renderList({ animate: !preserveList });
}

function renderList({ animate = false } = {}) {
  const ids = state.filtered.slice(0, state.limit);
  if (!ids.includes(state.focusedResult)) state.focusedResult = ids.includes(state.selected) ? state.selected : ids[0] ?? null;
  $("list").innerHTML = ids.map((id) => {
    const type = state.types.get(id);
    const selected = state.selected === id;
    return `<button class="row${selected ? " active" : ""}" data-id="${id}" tabindex="${id === state.focusedResult ? 0 : -1}"${selected ? ' aria-current="true"' : ""} title="${esc(type.name)}"><span class="type-icon">${icon("box")}</span><span class="row-copy"><span class="nm">${mark(type.short)}</span><span class="ns">${mark(type.ns || "Global namespace")}</span></span><span class="row-count" aria-label="${type.f} fields, ${type.m} methods">${fmt(type.f)}f &middot; ${fmt(type.m)}m</span>${icon("arrow", "row-arrow")}</button>`;
  }).join("");
  if (state.filtered.length > ids.length) {
    $("list").insertAdjacentHTML("beforeend", `<button class="load-more" data-more>Show more <span>(${fmt(state.filtered.length - ids.length)} remaining)</span></button>`);
  }
  if (!ids.length) {
    const savedEmpty = state.view === "saved" && !state.saved.size;
    $("list").innerHTML = `<div class="hint"><strong>${savedEmpty ? "Keep the useful ones close." : "Nothing here. Yet."}</strong>${savedEmpty ? "Bookmark a type to find it here next time." : "Try a different name or reset your filters."}<button class="text-button" data-reset>${savedEmpty ? "Explore types" : "Reset filters"}</button></div>`;
  }
  if (animate) [...$("list").querySelectorAll(".row")].slice(0, 10).forEach((row, index) => reveal(row, index * 15));
}

function updateSelection() {
  for (const row of $("list").querySelectorAll(".row")) {
    const active = Number(row.dataset.id) === state.selected;
    row.classList.toggle("active", active);
    row.tabIndex = Number(row.dataset.id) === state.focusedResult ? 0 : -1;
    if (active) row.setAttribute("aria-current", "true");
    else row.removeAttribute("aria-current");
  }
}

// Loading a detail must not undo a later focus, navigation, or scroll action.
let userIntent = 0;
for (const eventName of ["keydown", "pointerdown", "focusin", "wheel"]) {
  document.addEventListener(eventName, (event) => { if (event.isTrusted) userIntent++; }, { capture: true, passive: true });
}
window.addEventListener("blur", () => userIntent++);

function focusVisible(element) {
  element.focus({ preventScroll: true });
  element.scrollIntoView({ block: "nearest", inline: "nearest" });
}

async function select(id, { openMobile = true, focusDetail = openMobile && mobile.matches } = {}) {
  const indexed = state.types.get(id);
  if (!indexed) return;
  const request = ++state.request;
  state.selected = id;
  state.focusedResult = id;
  state.currentType = null;
  state.memberTab = "all";
  state.memberQuery = "";
  updateSelection();
  if (openMobile) $("split").classList.add("detail-open");
  $("detail").setAttribute("aria-busy", "true");
  $("detail").innerHTML = '<div class="detail-loading" aria-hidden="true"><div class="loading-line"></div><div class="loading-line"></div><div class="loading-line"></div><div class="loading-line"></div></div>';
  $("detail-status").textContent = `Loading ${indexed.short} details.`;
  const focusIntent = userIntent;
  let heading;
  try {
    const types = await chunk(Math.floor(id / state.chunkSize));
    if (request !== state.request) return;
    const type = types.find((entry) => entry.name === indexed.name);
    if (!type) throw new Error("This type was not found in its data chunk");
    state.currentType = type;
    $("detail").innerHTML = renderType(type);
    $("detail").scrollTop = 0;
    heading = $("type-title");
    $("detail-status").textContent = `${type.short} loaded. ${$("member-status").textContent}`;
  } catch (error) {
    if (request !== state.request) return;
    $("detail").innerHTML = `<div class="detail-empty"><div class="empty-symbol">${icon("box")}</div><h2 id="detail-error-title" tabindex="-1">That didn't load.</h2><p>${esc(error.message)}. Your place is saved; give it another try.</p><button class="text-button" data-retry="${id}">Retry loading</button><button class="text-button" data-back>Back to types</button></div>`;
    heading = $("detail-error-title");
    $("detail-status").textContent = `Could not load ${indexed.short}. ${error.message}. Retry loading is available.`;
  } finally {
    if (request === state.request) {
      $("detail").setAttribute("aria-busy", "false");
      if (heading && focusDetail && focusIntent === userIntent && !$("shortcuts-dialog").open && (!mobile.matches || $("split").classList.contains("detail-open"))) focusVisible(heading);
    }
  }
}

function renderType(type) {
  const fields = type.fields || [];
  const methods = type.methods || [];
  const isSaved = state.saved.has(type.name);
  const system = state.view === "features" ? gameSystems.find((entry) => entry.id === state.feature) : null;
  const feature = system?.types.find((entry) => entry.name === type.name);
  const members = renderMembers(type);
  return `<div class="detail-content"><div class="detail-topline"><div class="detail-breadcrumb">${icon("box")}<span>${esc(type.namespace || "Global namespace")}</span><span>/</span><span>Type definition</span></div><button class="detail-back" data-back>${icon("back")}Back to types</button><div class="detail-actions"><button class="icon-button" data-copy-type aria-label="Copy C++ type name" title="Copy C++ type name">${icon("copy")}</button><button class="icon-button${isSaved ? " is-saved" : ""}" id="save-type" data-save aria-pressed="${isSaved}" aria-label="${isSaved ? "Unsave" : "Save"} type" title="${isSaved ? "Unsave" : "Save"} type">${icon("bookmark")}</button></div></div>
    <div class="detail-title-row"><div class="detail-title-icon">${icon("box")}</div><div><h2 id="type-title" tabindex="-1">${mark(type.short)}</h2><code class="d-cpp">struct ${esc(type.cpp)}</code></div></div>
    <div class="type-summary"><span class="summary-chip"><b>${fmt(fields.length)}</b> fields</span><span class="summary-chip"><b>${fmt(methods.length)}</b> methods</span><span class="summary-divider"></span><span>IL2CPP type</span></div>
    ${feature ? `<aside class="feature-context" aria-label="Feature exploration hint"><div><span class="eyebrow">${esc(system.title)} / START HERE</span><p>${esc(feature.note)}</p></div><button data-member-focus="${esc(feature.member)}">Find ${esc(feature.member)}${icon("search")}</button></aside>` : ""}
    <div class="member-toolbar"><div class="member-tabs" role="group" aria-label="Member view"><button class="member-tab active" data-tab="all" aria-pressed="true">Overview</button><button class="member-tab" data-tab="fields" aria-pressed="false">Fields <span>${fields.length}</span></button><button class="member-tab" data-tab="methods" aria-pressed="false">Methods <span>${methods.length}</span></button></div><label class="sr-only" for="member-q">Filter members</label><input class="member-filter" id="member-q" type="search" placeholder="Filter members..." autocomplete="off" spellcheck="false" aria-controls="members" aria-describedby="member-status" /></div>
    <p class="sr-only" id="member-status" role="status" aria-live="polite" aria-atomic="true">${esc(members.status)}</p><div id="members">${members.html}</div><p class="detail-note">${icon("code")}Dataset snapshot, not a live game connection. Click an address to copy.</p></div>`;
}

function renderMembers(type) {
  const needle = state.memberQuery.toLowerCase();
  const fieldMatch = (field) => `${field.name} ${field.type} ${field.cpp} ${hex(field.offset)}`.toLowerCase().includes(needle);
  const methodMatch = (method) => `${method.name} ${method.ret} ${(method.params || []).join(" ")} ${method.cpp} ${hex(method.rva)}`.toLowerCase().includes(needle);
  const fields = (type.fields || []).filter(fieldMatch);
  const methods = (type.methods || []).filter(methodMatch);
  const out = [];
  const query = state.memberQuery || state.q;
  if (state.memberTab !== "methods" && fields.length) {
    out.push(`<section class="member-section" aria-labelledby="fields-heading"><div class="section-heading"><h3 id="fields-heading">Fields</h3><span class="count">${fields.length}</span><span>MEMORY LAYOUT</span></div><div class="table-scroll" role="region" aria-label="Field memory layout" tabindex="0"><table><thead><tr><th scope="col">Offset</th><th scope="col">Name</th><th scope="col">Type</th><th scope="col">C++ identifier</th></tr></thead><tbody>`);
    for (const field of fields) {
      const address = hex(field.offset);
      out.push(`<tr><td class="hex"><button class="copy-value" data-copy="${address}" aria-label="Copy offset ${address}">${address}</button></td><td class="name">${mark(field.name, query)}${field.static ? '<span class="static">static</span>' : ""}</td><td class="ty">${mark(field.type, query)}</td><td class="cp">${mark(field.cpp, query)}</td></tr>`);
    }
    out.push("</tbody></table></div></section>");
  }
  if (state.memberTab !== "fields" && methods.length) {
    out.push(`<section class="member-section" aria-labelledby="methods-heading"><div class="section-heading"><h3 id="methods-heading">Methods</h3><span class="count">${methods.length}</span><span>FUNCTION MAP</span></div><div class="table-scroll" role="region" aria-label="Method addresses and signatures" tabindex="0"><table><thead><tr><th scope="col">RVA</th><th scope="col">Name</th><th scope="col">Returns</th><th scope="col">Parameters</th><th scope="col">C++ identifier</th></tr></thead><tbody>`);
    for (const method of methods) {
      const address = hex(method.rva);
      out.push(`<tr><td class="hex"><button class="copy-value" data-copy="${address}" aria-label="Copy RVA ${address}">${address}</button></td><td class="name">${mark(method.name, query)}</td><td class="ty">${mark(method.ret, query)}</td><td class="params">(${mark((method.params || []).join(", "), query)})</td><td class="cp">${mark(method.cpp, query)}</td></tr>`);
    }
    out.push("</tbody></table></div></section>");
  }
  if (!out.length) out.push(`<div class="hint"><strong>${needle ? "No matching members." : "A quiet corner of the SDK."}</strong>${needle ? "Try another name, type, or address." : `No ${state.memberTab === "all" ? "members" : state.memberTab} resolved for this type.`}</div>`);
  const fieldCount = state.memberTab === "methods" ? 0 : fields.length;
  const methodCount = state.memberTab === "fields" ? 0 : methods.length;
  const count = fieldCount + methodCount;
  const view = { all: "Overview", fields: "Fields", methods: "Methods" }[state.memberTab];
  const summary = count ? `${fmt(count)} ${needle ? "matching " : ""}${count === 1 ? "member" : "members"} (${fmt(fieldCount)} ${fieldCount === 1 ? "field" : "fields"}, ${fmt(methodCount)} ${methodCount === 1 ? "method" : "methods"})` : "No matching members";
  return { html: out.join(""), status: `${view}: ${summary}${needle ? ` for "${state.memberQuery}"` : ""}.` };
}

function updateMembers() {
  const members = renderMembers(state.currentType);
  $("members").innerHTML = members.html;
  $("member-status").textContent = members.status;
}

function renderFeatures() {
  $("feature-map").innerHTML = `<div class="feature-map-heading"><span class="eyebrow">MOVEMENT, COMBAT & LOOT</span><span>03 FEATURE PATHS</span></div><div class="feature-grid" role="group" aria-label="Choose a feature path">${gameSystems.map((system, index) => {
    const count = system.types.filter((type) => state.names.has(type.name)).length;
    return `<button class="feature-card${state.feature === system.id ? " active" : ""}" data-feature="${system.id}" aria-pressed="${state.feature === system.id}"><span class="feature-card-top">${icon(system.icon)}<span>0${index + 1}</span></span><h2>${esc(system.title)}</h2><p>${esc(system.description)}</p><span class="feature-ideas">${system.ideas.map((idea) => `<span>${esc(idea)}</span>`).join("")}</span><span class="feature-card-footer">${count} SDK entry points${icon("arrow")}</span></button>`;
  }).join("")}</div><p class="feature-map-note">${icon("code")}SDK references for gameplay feature research. These are not live controls; in-game behavior is unverified.</p>`;
}

function activateFeature(id) {
  if (!gameSystems.some((system) => system.id === id)) return;
  state.feature = id;
  clearTypeFilters();
  for (const button of document.querySelectorAll("[data-feature]")) {
    button.classList.toggle("active", button.dataset.feature === id);
    button.setAttribute("aria-pressed", String(button.dataset.feature === id));
  }
  closeDetail({ restoreFocus: false });
  search();
  if (!mobile.matches && state.filtered.length) select(state.filtered[0], { openMobile: false });
}

function setView(view) {
  state.view = view;
  for (const button of document.querySelectorAll("[data-view]")) {
    button.classList.toggle("active", button.dataset.view === view);
    button.setAttribute("aria-pressed", String(button.dataset.view === view));
  }
  $("view-crumb").textContent = view === "saved" ? "Saved types" : view === "features" ? "Feature lab" : "Explorer";
  $("page-title").innerHTML = view === "saved" ? 'Good finds, kept close<span>.</span>' : view === "features" ? 'Gameplay, decoded<span>.</span>' : 'Under the hood<span>.</span>';
  $("page-description").textContent = view === "saved" ? "Your personal shortlist. Stored in this browser, ready when you are." : view === "features" ? "Movement, combat, and looting. Focused SDK starting points." : "Every type. Every offset. Nothing in your way.";
  $("feature-map").hidden = view !== "features";
  $("namespace").hidden = view === "features";
  reveal(document.querySelector(".intro-copy"));
  closeDetail({ restoreFocus: false });
  if (view === "features") activateFeature(state.feature);
  else {
    $("detail").querySelector(".feature-context")?.remove();
    search();
  }
}

function updateSavedCount() {
  const available = [...state.saved].filter((name) => !state.index || state.index.types.some((type) => type.name === name));
  $("saved-count").textContent = fmt(available.length);
}

function refreshSaved() {
  const saved = state.currentType && state.saved.has(state.currentType.name);
  const button = $("save-type");
  if (button) {
    button.classList.toggle("is-saved", saved);
    button.setAttribute("aria-pressed", String(saved));
    button.setAttribute("aria-label", `${saved ? "Unsave" : "Save"} type`);
    button.title = `${saved ? "Unsave" : "Save"} type`;
  }
  updateSavedCount();
  if (state.view !== "saved") return;
  const focused = document.activeElement;
  const inList = $("list").contains(focused);
  const focusedId = Number(focused.closest(".row")?.dataset.id);
  const position = state.filtered.indexOf(focusedId);
  search({ preserveList: true });
  if (!saved && mobile.matches) closeDetail({ restoreFocus: $("detail").contains(focused) });
  if (inList) {
    const id = state.filtered.includes(focusedId) ? focusedId : state.filtered[Math.max(0, Math.min(position, state.filtered.length - 1))];
    const target = $("list").querySelector(`[data-id="${id}"]`) || $("list").querySelector("button");
    if (target) focusVisible(target);
  }
}

function toggleSaved() {
  const type = state.currentType;
  if (!type) return;
  state.saved = readSaved(state.saved);
  const saved = !state.saved.has(type.name);
  savedEdits.set(type.name, saved);
  if (saved) state.saved.add(type.name);
  else state.saved.delete(type.name);
  let persisted = true;
  try {
    localStorage.setItem(savedKey, JSON.stringify([...state.saved]));
    savedEdits.clear();
  }
  catch { persisted = false; }
  refreshSaved();
  toast(persisted ? (saved ? "Added to your saved types" : "Removed from saved types") : "Updated for this visit. Browser storage is unavailable.");
}

window.addEventListener("storage", (event) => {
  if (event.key !== savedKey && event.key !== null) return;
  state.saved = readSaved(state.saved);
  refreshSaved();
});

let toastTimer;
function toast(message) {
  clearTimeout(toastTimer);
  $("toast").innerHTML = `${icon("check")}<span>${esc(message)}</span>`;
  $("toast").classList.add("visible");
  toastTimer = setTimeout(() => $("toast").classList.remove("visible"), 2600);
}

async function copy(value) {
  try {
    await navigator.clipboard.writeText(value);
    toast("Copied to clipboard");
  } catch { toast("Clipboard unavailable. Select the text to copy it."); }
}

function closeDetail({ restoreFocus = true } = {}) {
  const wasOpen = $("split").classList.contains("detail-open");
  $("split").classList.remove("detail-open");
  if (restoreFocus && wasOpen && mobile.matches) {
    const selected = $("list").querySelector(`[data-id="${state.selected}"]`);
    focusVisible(selected || $("q"));
  }
}

function clearTypeFilters() {
  clearTimeout(searchTimer);
  state.q = "";
  state.filter = "all";
  state.namespace = "*";
  $("q").value = "";
  $("namespace").value = "*";
  for (const button of document.querySelectorAll("[data-filter]")) {
    button.classList.toggle("active", button.dataset.filter === "all");
    button.setAttribute("aria-pressed", String(button.dataset.filter === "all"));
  }
}

function resetFilters() {
  clearTypeFilters();
  if (state.view === "saved" && !state.saved.size) setView("explorer");
  else search();
  $("q").focus();
}

function more() {
  if (state.limit >= state.filtered.length) return;
  const scroll = $("list").scrollTop;
  const focusedId = document.activeElement.closest(".row")?.dataset.id;
  const focusedMore = document.activeElement.hasAttribute("data-more");
  const firstNewId = state.filtered[state.limit];
  state.limit += 100;
  renderList();
  $("list").scrollTop = scroll;
  const restoreId = focusedMore ? firstNewId : focusedId;
  if (restoreId !== undefined) {
    const row = $("list").querySelector(`[data-id="${restoreId}"]`);
    row?.focus({ preventScroll: true });
    if (focusedMore) row?.scrollIntoView({ block: "nearest" });
  }
}

document.addEventListener("click", (event) => {
  const target = event.target.closest("button");
  if (!target) return;
  if (target.dataset.view) setView(target.dataset.view);
  else if (target.dataset.feature) activateFeature(target.dataset.feature);
  else if (target.dataset.memberFocus && state.currentType) {
    state.memberTab = "all";
    for (const button of document.querySelectorAll("[data-tab]")) {
      const active = button.dataset.tab === "all";
      button.classList.toggle("active", active);
      button.setAttribute("aria-pressed", String(active));
    }
    state.memberQuery = target.dataset.memberFocus;
    $("member-q").value = state.memberQuery;
    updateMembers();
    $("member-q").focus({ preventScroll: true });
    $("member-q").scrollIntoView({ block: "nearest", behavior: reducedMotion.matches ? "auto" : "smooth" });
    reveal($("members"));
  }
  else if (target.dataset.id !== undefined) select(Number(target.dataset.id), { focusDetail: mobile.matches || event.detail === 0 });
  else if (target.dataset.filter) {
    state.filter = target.dataset.filter;
    for (const button of document.querySelectorAll("[data-filter]")) {
      button.classList.toggle("active", button === target);
      button.setAttribute("aria-pressed", String(button === target));
    }
    search({ revealResults: true });
  } else if (target.dataset.tab) {
    state.memberTab = target.dataset.tab;
    for (const button of document.querySelectorAll("[data-tab]")) {
      button.classList.toggle("active", button === target);
      button.setAttribute("aria-pressed", String(button === target));
    }
    updateMembers();
    reveal($("members"));
  } else if (target.hasAttribute("data-save")) toggleSaved();
  else if (target.hasAttribute("data-copy-type")) copy(state.currentType.cpp);
  else if (target.dataset.copy) copy(target.dataset.copy);
  else if (target.hasAttribute("data-back")) closeDetail();
  else if (target.hasAttribute("data-reset")) resetFilters();
  else if (target.hasAttribute("data-more")) more();
  else if (target.dataset.retry !== undefined) select(Number(target.dataset.retry), { focusDetail: true });
  else if (target.hasAttribute("data-shortcuts")) $("shortcuts-dialog").showModal();
});

let searchTimer;
$("q").addEventListener("input", () => {
  clearTimeout(searchTimer);
  state.q = $("q").value.trim();
  searchTimer = setTimeout(() => search({ revealResults: true }), 70);
});
$("clear-search").addEventListener("click", () => {
  clearTimeout(searchTimer);
  $("q").value = state.q = "";
  search({ revealResults: true });
  $("q").focus();
});
$("namespace").addEventListener("change", () => { state.namespace = $("namespace").value; search({ revealResults: true }); });
$("detail").addEventListener("input", (event) => {
  if (event.target.id !== "member-q" || !state.currentType) return;
  state.memberQuery = event.target.value.trim();
  updateMembers();
});
$("list").addEventListener("focusin", (event) => {
  const row = event.target.closest(".row");
  if (!row) return;
  state.focusedResult = Number(row.dataset.id);
  updateSelection();
});
$("list").addEventListener("scroll", () => {
  const list = $("list");
  if (!document.activeElement.hasAttribute("data-more") && list.scrollTop + list.clientHeight >= list.scrollHeight - 70) more();
}, { passive: true });
$("close-shortcuts").addEventListener("click", () => $("shortcuts-dialog").close());
$("shortcuts-dialog").addEventListener("click", (event) => {
  if (event.target !== $("shortcuts-dialog")) return;
  const bounds = event.target.getBoundingClientRect();
  if (event.clientX < bounds.left || event.clientX > bounds.right || event.clientY < bounds.top || event.clientY > bounds.bottom) event.target.close();
});

document.addEventListener("keydown", (event) => {
  const dialogOpen = $("shortcuts-dialog").open;
  const editing = event.target.matches("input, textarea, select, [contenteditable=true]");
  if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "k" && !dialogOpen) {
    event.preventDefault(); $("q").focus(); $("q").select(); return;
  }
  if (dialogOpen) return;
  if ((event.ctrlKey || event.metaKey) && event.key === "/") { event.preventDefault(); $("shortcuts-dialog").showModal(); return; }
  if (event.key === "Escape") {
    clearTimeout(searchTimer);
    if (event.target.id === "member-q") {
      event.target.value = state.memberQuery = "";
      updateMembers();
    } else if (state.q) {
      $("q").value = state.q = ""; search(); $("q").focus();
    } else if (mobile.matches) closeDetail();
    else if (editing) event.target.blur();
    return;
  }
  const inResults = $("list").contains(event.target);
  if (state.index && event.target === $("q") && ["ArrowDown", "ArrowUp", "Enter"].includes(event.key)) {
    clearTimeout(searchTimer);
    search({ revealResults: true });
  }
  if (!state.index || (event.target !== $("q") && !inResults)) return;
  if (["ArrowDown", "ArrowUp"].includes(event.key) && state.filtered.length) {
    event.preventDefault();
    const focused = event.target.closest(".row");
    const current = focused ? state.filtered.indexOf(Number(focused.dataset.id)) : -1;
    const next = Math.max(0, Math.min(state.filtered.length - 1, current + (event.key === "ArrowDown" ? 1 : -1)));
    if (next >= state.limit) { state.limit = next + 100; renderList(); }
    const row = $("list").querySelector(`[data-id="${state.filtered[next]}"]`);
    row?.focus({ preventScroll: true });
    row?.scrollIntoView({ block: "nearest" });
  } else if (event.key === "Enter" && event.target === $("q") && state.filtered.length) {
    event.preventDefault(); select(state.filtered[0], { focusDetail: true });
  }
});

loadIndex().catch((error) => {
  $("workbench").setAttribute("aria-busy", "false");
  $("index-status").classList.remove("loading");
  $("index-status").classList.add("error");
  $("status-text").textContent = "Index unavailable";
  $("meta").textContent = "Could not load SDK data";
  $("dataset-build").textContent = "Connection unavailable";
  $("dataset-meta").textContent = "Check the dataset and try again";
  $("list").innerHTML = `<div class="hint"><strong>The index couldn't load.</strong>${esc(error.message)}. Serve this page over HTTP and check that data/index.json is available.<button class="text-button" id="reload-index">Try again</button></div>`;
  $("reload-index").addEventListener("click", () => location.reload());
});
