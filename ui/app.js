// SMP Launcher: window. Data and launch are handled in Rust (src/main.rs) via invoke.
"use strict";

const tauri = window.__TAURI__ || browserMock();
const invoke = tauri.core.invoke;
const listen = tauri.event.listen;
const $ = (id) => document.getElementById(id);

const state = {
  tab: "hosted",
  // The Engines tab is open; tab keeps the server list that Connect uses.
  engines: false,
  engine: "vodka",
  engineOptions: [],
  engineValues: {},
  // The player's own flags per runtime that takes them (flags.rs): { text, count, skipped }.
  engineFlags: {},
  heap: null,
  catalog: null,
  favorites: [],
  selected: { hosted: null, favorites: null },
  // address -> { players, max }, or null when the server does not say.
  online: new Map(),
  loading: false,
  // Both launch paths share one lock, from invocation until the game exits.
  // Only a service acknowledgement changes starting to false.
  session: null,
  attempt: 0,
  prompts: [],
  prompt: null,
  launcherVersion: "",
  versions: null,
  versionBusy: false,
  removingVersion: null,
  // Launcher update: step is null, "available", "downloading", "ready" or "failed".
  update: { configured: false, step: null, version: "", notes: null, size: 0, file: "", percent: 0, error: "", checking: false },
};

// ---------- Data ----------
function rows() {
  const hosted = state.catalog ? state.catalog.hosted : [];
  if (state.tab === "hosted") return hosted;
  const known = new Map(hosted.map((r) => [r.address, r]));
  return state.favorites.map((f) => {
    const h = known.get(f.address);
    return { address: f.address, name: h ? h.name : f.name, smp: h ? h.smp : null };
  });
}

function access(address) {
  if (!state.catalog && (/^127(?:\.\d{1,3}){3}:\d+$/.test(address) || /^\[::1\]:\d+$/.test(address))) {
    return { text: t("access.local"), cls: "ok", sign: "LOCAL" };
  }
  if (!state.catalog) return { text: t("access.nocatalog"), cls: "unknown", sign: "NO LIST" };
  if (state.catalog.bans.includes(address)) return { text: t("access.banned"), cls: "banned", sign: "BANNED" };
  return { text: t("access.open"), cls: "ok", sign: "OPEN" };
}

function current() {
  const address = state.selected[state.tab];
  return rows().find((r) => r.address === address) || null;
}

function setStatus(text, error = false) {
  $("status").textContent = text || "";
  $("status").classList.toggle("error", !!error);
}

const message = (e) => (typeof e === "string" ? e : (e && e.message) || t("error.unknown"));

// "0.3" -> " · SMP 0.3": the SMP line the server requires, when the catalog says so.
const line = (r) => (r.smp ? " · SMP " + r.smp : "");

// The online of every listed server, each shown as its answer comes.
async function loadOnline() {
  const known = [...(state.catalog ? state.catalog.hosted : []), ...state.favorites];
  const addresses = [...new Set(known.map((r) => r.address))];
  for (const address of state.online.keys()) if (!addresses.includes(address)) state.online.delete(address);
  await Promise.all(addresses.map(async (address) => {
    const online = await invoke("online", { address }).catch(() => null);
    const old = state.online.get(address);
    state.online.set(address, online);
    if (JSON.stringify(old) !== JSON.stringify(online)) render();
  }));
}

// keepStatus: refresh the list without clearing the session result ("Session ended.").
async function refresh(keepStatus = false) {
  if (state.loading) return;
  const attempt = state.attempt;
  const canReport = () => !state.session && state.attempt === attempt;
  state.loading = true;
  $("refresh").disabled = true;
  if (!keepStatus && canReport()) setStatus(t("catalog.loading"));
  try {
    state.catalog = await invoke("listings");
    if (!keepStatus && canReport()) setStatus(state.catalog.hosted.length ? "" : t("catalog.empty"));
  } catch (e) {
    state.catalog = null;
    if (canReport()) setStatus(message(e), true);
  }
  state.loading = false;
  $("refresh").disabled = false;
  render();
  loadOnline();
}

async function reloadFavorites() {
  state.favorites = await invoke("favorites");
}

// ---------- Rendering ----------
function render() {
  const list = $("servers");
  const data = rows();
  if (!data.some((r) => r.address === state.selected[state.tab])) {
    state.selected[state.tab] = data.length ? data[0].address : null;
  }
  list.replaceChildren(
    ...data.map((r, i) => {
      const li = document.createElement("li");
      const a = access(r.address);
      li.id = "srv-" + i;
      li.setAttribute("role", "option");
      li.dataset.address = r.address;
      li.setAttribute("aria-selected", String(r.address === state.selected[state.tab]));
      const n = state.online.get(r.address);
      const online = n ? t("online.of", n) : t("online.unknown");
      li.setAttribute("aria-label", `${r.name}, ${r.address}${line(r)}, ${n ? t("online.aria", n) : t("online.aria.unknown")}, ${a.text}`);
      for (const [cls, text] of [["name", r.name], ["addr", r.address],
        ["online " + (n ? (n.players ? "" : "empty-server") : "unknown"), online], ["state " + a.cls, a.text]]) {
        const span = document.createElement("span");
        span.className = cls;
        span.textContent = text;
        if (cls === "addr" && r.smp) {
          const version = document.createElement("small");
          version.textContent = "SMP " + r.smp;
          span.append(version);
        }
        li.append(span);
      }
      return li;
    }),
  );
  const active = list.querySelector('[aria-selected="true"]');
  if (active) {
    list.setAttribute("aria-activedescendant", active.id);
    active.scrollIntoView({ block: "nearest" });
  } else list.removeAttribute("aria-activedescendant");

  const empty = $("empty");
  empty.hidden = data.length > 0;
  empty.textContent =
    state.tab === "favorites"
      ? t("empty.favorites")
      : state.catalog
        ? t("empty.hosted")
        : state.loading ? t("catalog.loading") : t("empty.nocatalog");

  for (const tab of document.querySelectorAll(".tabs [role=tab]")) {
    const on = tab.dataset.tab === openTab();
    tab.setAttribute("aria-selected", String(on));
    tab.tabIndex = on ? 0 : -1;
  }
  list.setAttribute("aria-labelledby", "tab-" + state.tab);
  $("server-panel").hidden = state.engines;
  $("engines").hidden = !state.engines;

  const sel = current();
  $("favorite").textContent = state.tab === "favorites" ? t("favorite.remove") : t("favorite.add");
  $("favorite").disabled = !sel;
  const sign = $("sel-state");
  const editor = state.session?.editor;
  if (editor) {
    $("sel-name").textContent = t("editor");
    $("sel-address").textContent = t("editor.scene");
    sign.textContent = "LOCAL";
    sign.className = "vacancy-sign open";
  } else if (sel) {
    const a = access(sel.address);
    $("sel-name").textContent = sel.name;
    $("sel-address").textContent = `${sel.address}${line(sel)} · ${a.text}`;
    const n = state.online.get(sel.address);
    if (n) {
      const online = document.createElement("span");
      online.className = "sel-online";
      online.textContent = t("online.sel", n);
      $("sel-address").append(online);
    }
    sign.textContent = a.sign;
    sign.className = "vacancy-sign " + (a.cls === "ok" ? "open" : a.cls);
  } else {
    $("sel-name").textContent = t("sel.none");
    $("sel-address").textContent = t("sel.hint");
    sign.textContent = "NO SIGNAL";
    sign.className = "vacancy-sign";
  }
  $("loader-note").hidden = !hasShaderCache($("project").value);
  $("connect").disabled = !!state.session || !sel;
  $("open-editor").disabled = !!state.session || !$("resolution").value;
  $("project").disabled = !!state.session;
  $("resolution").disabled = !!state.session;
  $("connect").textContent = t(!state.session || editor ? "connect" : state.session.starting ? "connecting" : "playing");
  $("open-editor").textContent = t(!editor ? "editor" : state.session.starting ? "editor.loading" : "editor.active");
  if ($("versions-dialog").open) renderVersions();
  renderUpdate();
}

function versionStatus(text, error = false) {
  $("versions-status").textContent = text;
  $("versions-status").classList.toggle("error", error);
}

function renderVersions() {
  const data = state.versions;
  const blocked = state.versionBusy || !!state.session;
  $("refresh-versions").disabled = state.versionBusy;
  $("close-versions").disabled = state.versionBusy === "change";
  const installed = data?.installed || [];
  $("no-versions").hidden = !data || installed.length > 0;
  $("installed-versions").replaceChildren(...installed.map(({ version, update }) => {
    const row = document.createElement("li");
    const label = document.createElement("span");
    label.textContent = "SMP " + version;
    row.append(label);
    const addButton = (icon, text, handler) => {
      const button = document.createElement("button");
      button.type = "button";
      button.className = "ghost icon-button";
      button.title = text;
      button.setAttribute("aria-label", text);
      const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
      const use = document.createElementNS(svg.namespaceURI, "use");
      use.setAttribute("href", "#icon-" + icon);
      svg.setAttribute("aria-hidden", "true");
      svg.append(use);
      button.append(svg);
      button.disabled = blocked;
      button.addEventListener("click", handler);
      row.append(button);
    };
    if (update) addButton("update", t("versions.update", { version, update }), () => changeVersion("update", version));
    addButton("remove", t("versions.remove", { version }), () => {
      state.removingVersion = version;
      $("remove-version-title").textContent = t("versions.remove.title", { version });
      $("remove-version-note").textContent = installed.length === 1
        ? t("versions.remove.last") : "";
      $("remove-version-dialog").returnValue = "";
      $("remove-version-dialog").showModal();
    });
    return row;
  }));
  const available = data?.available || [];
  const select = $("available-versions");
  const previous = select.value;
  select.replaceChildren(...available.map(v => new Option("SMP " + v, v)));
  if (available.includes(previous)) select.value = previous;
  select.disabled = blocked;
  $("version-download").hidden = !available.length;
  $("install-version").disabled = blocked;
  $("version-source").textContent = data?.catalog_error || (data && !available.length
    ? t("versions.catalog.empty") : "");
  const bundle = data?.bundled;
  $("restore-version").hidden = !bundle;
  $("restore-version").disabled = blocked;
  $("restore-version").textContent = bundle ? t("versions.restore", { version: bundle }) : "";
}

function setVersionFooter(installed) {
  $("version").textContent = "SMP Launcher " + state.launcherVersion + (installed.length ? " · SMP " + installed.join(", ") : "");
}

async function loadVersions() {
  state.versions = await invoke("version_inventory");
  setVersionFooter(state.versions.installed.map(v => v.version));
}

async function refreshVersions() {
  if (state.versionBusy) return;
  state.versionBusy = "refresh";
  versionStatus(t("versions.checking"));
  renderVersions();
  try {
    await loadVersions();
    versionStatus(state.session ? t("versions.after.game") : "");
  } catch (e) {
    state.versions = null;
    versionStatus(message(e), true);
  } finally {
    state.versionBusy = false;
    renderVersions();
  }
}

async function changeVersion(action, version) {
  if (state.session || state.versionBusy || !version) return;
  state.versionBusy = "change";
  versionStatus(t(action === "remove" ? "versions.removing" : "versions.preparing", { version }));
  renderVersions();
  try {
    const result = await invoke("change_version", { action, version });
    versionStatus(result);
    await loadVersions();
    refresh(true);
  } catch (e) {
    versionStatus(message(e), true);
    // The catalog or local files may have changed since the dialog opened.
    try { await loadVersions(); } catch { state.versions = null; }
  } finally {
    state.versionBusy = false;
    renderVersions();
  }
}

$("show-versions").addEventListener("click", () => {
  $("versions-dialog").showModal();
  refreshVersions();
});
$("refresh-versions").addEventListener("click", refreshVersions);
$("install-version").addEventListener("click", () => changeVersion("install", $("available-versions").value));
$("restore-version").addEventListener("click", () => changeVersion("restore", state.versions?.bundled));
$("close-versions").addEventListener("click", () => $("versions-dialog").close());
$("versions-dialog").addEventListener("cancel", e => { if (state.versionBusy === "change") e.preventDefault(); });
$("remove-version-dialog").addEventListener("close", () => {
  if ($("remove-version-dialog").returnValue === "remove") changeVersion("remove", state.removingVersion);
  state.removingVersion = null;
});

// ---------- Launcher updates and settings ----------
function renderUpdate() {
  const u = state.update;
  $("update-bar").hidden = !u.step;
  $("update-bar").classList.toggle("error", u.step === "failed");
  const vars = { version: u.version, size: Math.max(1, Math.round(u.size / 1048576)), percent: u.percent, error: u.error };
  const step = u.step === "downloading" && u.file ? "downloadFile" : u.step;
  $("update-text").textContent = step ? t("update." + step, { ...vars, file: u.file }) : "";
  if (u.step === "downloading" && $("settings-dialog").open) settingsStatus($("update-text").textContent);
  $("update-notes").textContent = u.step === "available" && u.notes ? u.notes[LANG] || "" : "";
  $("update-progress").hidden = u.step !== "downloading";
  $("update-progress").value = u.percent;
  const action = { available: "update.install", failed: "update.retry", ready: "update.restart" }[u.step];
  $("update-action").hidden = !action;
  $("update-action").textContent = action ? t(action) : "";
  // The restart closes the launcher, and with it the game session it watches.
  $("update-action").disabled = u.step === "ready" && (!!state.session || !!state.versionBusy);
  $("update-later").hidden = u.step === "downloading";
  $("check-update").disabled = !u.configured || u.checking || u.step === "downloading";
}

function settingsStatus(text, error = false) {
  $("settings-status").textContent = text;
  $("settings-status").classList.toggle("error", error);
}

// manual: the button in the settings. At start a failed check stays silent: playing matters more.
async function checkUpdate(mode, manual = false) {
  const u = state.update;
  if (!u.configured || u.checking || u.step === "downloading") return;
  u.checking = true;
  if (manual) settingsStatus(t("update.checking"));
  renderUpdate();
  try {
    const result = await invoke("check_update");
    if (result.available) {
      Object.assign(u, { step: "available", version: result.available.version, notes: result.available.notes, size: result.available.size });
      if (manual) settingsStatus(t("update.available", { version: u.version, size: Math.max(1, Math.round(u.size / 1048576)) }));
      if (mode === "auto" && !result.available.tried) installUpdate();
    } else if (result.installed) {
      Object.assign(u, { step: "ready", version: result.installed });
      if (manual) settingsStatus(t("update.ready", { version: u.version }));
    } else {
      u.step = null;
      if (manual) settingsStatus(t("update.latest"));
    }
  } catch (e) {
    if (manual) settingsStatus(message(e), true);
  }
  u.checking = false;
  renderUpdate();
}

async function installUpdate() {
  const u = state.update;
  if (u.step === "downloading") return;
  Object.assign(u, { step: "downloading", file: "", percent: 0 });
  renderUpdate();
  try {
    u.version = await invoke("install_update");
    u.step = "ready";
  } catch (e) {
    Object.assign(u, { step: "failed", error: message(e) });
  }
  settingsStatus("");
  renderUpdate();
}

$("update-action").addEventListener("click", () => {
  if (state.update.step === "ready") {
    invoke("restart_launcher").catch((e) => setStatus(message(e), true));
  } else installUpdate();
});
$("update-later").addEventListener("click", () => {
  state.update.step = null;
  renderUpdate();
});
$("show-settings").addEventListener("click", () => {
  settingsStatus(state.update.configured ? "" : t("update.unconfigured"));
  $("settings-version").textContent = t("update.current", { version: state.launcherVersion });
  $("settings-dialog").showModal();
  renderUpdate();
});
$("close-settings").addEventListener("click", () => $("settings-dialog").close());
$("check-update").addEventListener("click", () => checkUpdate("notify", true));
for (const radio of document.querySelectorAll("[name=update-mode]")) {
  radio.addEventListener("change", () => {
    settingsStatus("");
    invoke("save_update_mode", { mode: radio.value }).then(
      () => { if (radio.value !== "off") checkUpdate(radio.value); },
      (e) => settingsStatus(message(e), true));
  });
}
listen("update-file", (e) => {
  if (state.update.step !== "downloading") return;
  state.update.file = e.payload.text;
  renderUpdate();
});
listen("update-progress", (e) => {
  if (state.update.step !== "downloading") return;
  state.update.percent = e.payload;
  renderUpdate();
});

function select(address) {
  state.selected[state.tab] = address;
  render();
}

const openTab = () => (state.engines ? "engines" : state.tab);

function switchTab(tab, focus) {
  const opened = tab === "engines" && !state.engines;
  state.engines = tab === "engines";
  if (!state.engines) state.tab = tab;
  render();
  if (opened) {
    showEngine($("project").value);
    loadHeap();
  }
  if (focus) document.querySelector(`[data-tab="${tab}"]`).focus();
}

// ---------- Engines: options of the game runtimes ----------
// Rust owns the list of options and their values; here are only the labels.
// The option texts of the loader list are the engine names, marked when an own build replaces one.
const engineName = (engine) => engine === "vodka" ? "VODKA" : engine;
const hasShaderCache = (engine) => engine === "larp" || engine === "vodka";
// Engines a player may replace with an own build (OWN_BUILDS in engines.rs).
const OWN_BUILDS = ["larp", "vodka", "cool_fox"];

// Options whose values are "1" and "0".
const ON_OFF = ["fps", "diagnostics", "hdr", "invert_y", "keyboard_driving", "lmb_melee", "audio_lock"];
// The option that starts each group of the larp options, and the group's heading.
const OPTION_GROUPS = { streaming: "group.memory", frame_rate: "group.picture", controls: "group.controls", shader_threads: "group.performance" };

function optionLabel(option, value) {
  if (!value) return t(option === "diagnostics" ? "value.off" : "value.default");
  if (["memory", "streaming"].includes(option)) return t("value.mb", { value });
  if (option === "frame_rate") return t("value.fps", { value });
  if (ON_OFF.includes(option)) return t(value === "1" ? "value.on" : "value.off");
  if (option === "mouse_sens") return "× " + value;
  if (option === "sharpening" && value !== "off") return Math.round(Number(value) * 100) + "%";
  if (option === "frame_generation" && value !== "off") return value;
  return t(`value.${option}.${value.replace(/ /g, "_")}`);
}

function status(id, text, error = false) {
  $(id).textContent = text;
  $(id).classList.toggle("error", error);
}

function showEngine(engine) {
  state.engine = engine;
  status("engine-status", "");
  $("engine-list").replaceChildren(...state.engineOptions.map(([name]) => {
    const label = document.createElement("label");
    const radio = document.createElement("input");
    Object.assign(radio, { type: "radio", name: "engine", value: name, checked: name === engine });
    radio.addEventListener("change", () => {
      showEngine(name);
      document.querySelector(`[name=engine][value="${name}"]`).focus();
    });
    const text = document.createElement("span");
    text.textContent = engineName(name);
    label.append(radio, text);
    return label;
  }));
  const options = state.engineOptions.find(([name]) => name === engine)?.[1] || [];
  $("engine-options").replaceChildren(...options.flatMap(([option, values]) => {
    const heading = [];
    if (OPTION_GROUPS[option] && hasShaderCache(engine)) {
      heading.push(document.createElement("h3"));
      heading[0].className = "engine-group";
      heading[0].textContent = t(OPTION_GROUPS[option]);
    }
    const row = document.createElement("label");
    row.className = "engine-option";
    const text = document.createElement("span");
    const title = document.createElement("b");
    title.textContent = t(option === "fps" && hasShaderCache(engine) ? "option.panel" : "option." + option);
    const hint = document.createElement("small");
    hint.textContent = t(option === "fps" && hasShaderCache(engine) ? "option.panel.hint" : `option.${option}.hint`);
    text.append(title, hint);
    const select = document.createElement("select");
    for (const value of ["", ...values]) select.add(new Option(optionLabel(option, value), value));
    select.value = state.engineValues[engine]?.[option] || "";
    select.addEventListener("change", () => saveEngineOption(engine, option, select));
    row.append(text, select);
    return [...heading, row];
  }));
  $("engine-first").hidden = !hasShaderCache(engine);
  $("engine-own").hidden = !OWN_BUILDS.includes(engine);
  renderOwnBuild();
  renderFlags();
  $("engine-note").textContent = t(options.length ? "engines.note" : "engines.none", { engine: engineName(engine) });
}

// A player's own engine build: the launcher checks it carries SMP's patch and which runtime it is
// a build of before storing its path for that runtime.
function renderOwnBuild() {
  const engine = state.engine;
  const path = state.engineValues[engine]?.runtime || "";
  $("own-title").textContent = t("own.title", { engine: engineName(engine) });
  $("own-path").textContent = path ? t("own.path", { path }) : t("own.bundled." + engine);
  $("own-reset").disabled = !path;
  renderLoaders();
}

// The loader list says which engines start an own build.
function renderLoaders() {
  for (const option of $("project").options) {
    option.text = state.engineValues[option.value]?.runtime ? t("own.mark", { engine: option.value }) : option.value;
  }
}

async function chooseOwnBuild() {
  status("engine-status", "");
  const asked = state.engine;
  try {
    const own = await invoke("choose_own_build", { engine: asked });
    if (!own) return;
    (state.engineValues[own.engine] ||= {}).runtime = own.path;
    if (own.engine !== asked) showEngine(own.engine);
    else renderOwnBuild();
    const saved = t(state.session ? "engines.saved.playing" : "engines.saved");
    status("engine-status", own.engine === asked ? saved : t("own.moved", { engine: engineName(own.engine) }) + " " + saved);
  } catch (e) {
    status("engine-status", message(e), true);
  }
}

async function resetOwnBuild() {
  const engine = state.engine;
  try {
    await invoke("save_engine_option", { engine, option: "runtime", value: "" });
    if (state.engineValues[engine]) delete state.engineValues[engine].runtime;
    renderOwnBuild();
    status("engine-status", t(state.session ? "engines.saved.playing" : "engines.saved"));
  } catch (e) {
    status("engine-status", message(e), true);
  }
}

async function saveEngineOption(engine, option, select) {
  const value = select.value;
  try {
    await invoke("save_engine_option", { engine, option, value });
    (state.engineValues[engine] ||= {})[option] = value;
    if (state.engine === engine) status("engine-status", t(state.session ? "engines.saved.playing" : "engines.saved"));
  } catch (e) {
    select.value = state.engineValues[engine]?.[option] || "";
    status("engine-status", message(e), true);
  }
}

// The player's own flags of a runtime (flags.rs): typed here or copied from a file. The launcher
// keeps the variables it accepts; SMP's client applies them before the options above.
function renderFlags() {
  const flags = state.engineFlags[state.engine];
  $("engine-flags").hidden = !flags;
  if (!flags) return;
  $("flags-title").textContent = t("flags.title", { engine: engineName(state.engine) });
  $("flags-text").value = flags.text;
  status("flags-status", flags.count ? t("flags.count", { count: flags.count }) : "");
}

function flagsReport(flags) {
  let text = (flags.count ? t("flags.count", { count: flags.count }) : t("flags.none")) + " " +
    t(state.session ? "engines.saved.playing" : "engines.saved");
  if (flags.skipped.length) {
    const more = flags.skipped.length > 3 ? t("flags.more", { count: flags.skipped.length - 3 }) : "";
    text += " " + t("flags.skipped", { list: flags.skipped.slice(0, 3).join("; ") + more });
  }
  return text;
}

async function storeFlags(command, args) {
  const engine = state.engine;
  status("flags-status", "");
  try {
    const flags = await invoke(command, { engine, ...args });
    if (!flags) return;
    state.engineFlags[engine] = flags;
    if (state.engine !== engine) return;
    $("flags-text").value = flags.text;
    status("flags-status", flagsReport(flags), flags.skipped.length > 0 && !flags.count);
  } catch (e) {
    status("flags-status", message(e), true);
  }
}

function renderHeap() {
  const usable = !!state.heap?.available;
  $("heap").disabled = !usable;
  $("set-heap").disabled = !usable;
}

async function loadHeap() {
  if (state.heap) return renderHeap();
  renderHeap();
  status("heap-status", t("heap.checking"));
  try {
    state.heap = await invoke("shader_heap");
    if (state.heap.mb) $("heap").value = String(state.heap.mb);
    status("heap-status", heapText());
  } catch (e) {
    status("heap-status", message(e), true);
  }
  renderHeap();
}

function heapText() {
  if (!state.heap.available) return t("heap.unavailable");
  return state.heap.mb ? t("heap.now", { mb: state.heap.mb }) : t("heap.now.default");
}

$("own-choose").addEventListener("click", chooseOwnBuild);
$("own-reset").addEventListener("click", resetOwnBuild);
$("flags-import").addEventListener("click", () => storeFlags("import_engine_flags", {}));
$("flags-save").addEventListener("click", () => storeFlags("save_engine_flags", { text: $("flags-text").value }));
$("flags-clear").addEventListener("click", () => storeFlags("save_engine_flags", { text: "" }));
$("set-heap").addEventListener("click", async () => {
  $("set-heap").disabled = $("heap").disabled = true;
  status("heap-status", t("heap.waiting"));
  try {
    state.heap = await invoke("set_shader_heap", { mb: Number($("heap").value) });
    status("heap-status", `${heapText()} ${t("heap.restart")}`);
  } catch (e) {
    status("heap-status", message(e), true);
  }
  renderHeap();
});

// ---------- Actions ----------
function connect() {
  if (state.session) return;
  const sel = current();
  if (!sel) return setStatus(t("select.server"));
  return launch("connect", { address: sel.address, nickname: $("nickname").value });
}

function openEditor() {
  return launch("open_editor", {});
}

async function launch(command, args) {
  if (state.session || state.versionBusy === "change") return;
  const editor = command === "open_editor";
  const attempt = ++state.attempt;
  state.session = { editor, starting: true };
  setStatus(t(editor ? "editor.starting" : "connecting"));
  render();
  try {
    const result = await invoke(command, { ...args, resolution: $("resolution").value, project: $("project").value });
    if (attempt !== state.attempt || !state.session) return;
    state.session = result === null ? null : { editor, starting: false };
    setStatus(result);
  } catch (e) {
    if (attempt !== state.attempt || !state.session) return;
    state.session = null;
    setStatus(message(e), true);
  }
  render();
}

async function toggleFavorite() {
  const sel = current();
  if (!sel) return setStatus(t("select.server"));
  try {
    if (state.tab === "hosted") return await addFavorite(sel.address, sel.name);
    await invoke("remove_favorite", { address: sel.address });
    await reloadFavorites();
    setStatus(t("favorite.removed"));
  } catch (e) {
    setStatus(message(e), true);
  }
  render();
}

async function addFavorite(text, name) {
  const address = await invoke("add_favorite", { text, name });
  await reloadFavorites();
  loadOnline();
  state.selected.favorites = address;
  switchTab("favorites");
  setStatus(t("favorite.saved"));
}

function move(delta) {
  const data = rows();
  if (!data.length) return;
  let i = data.findIndex((r) => r.address === state.selected[state.tab]);
  if (delta === "first") i = 0;
  else if (delta === "last") i = data.length - 1;
  else i = Math.min(data.length - 1, Math.max(0, i + delta));
  select(data[i].address);
}

// ---------- Login form ----------
function nextPrompt() {
  if (state.prompt || !state.prompts.length) return;
  const p = (state.prompt = state.prompts.shift());
  $("login-title").textContent = p.enroll ? t("login.enroll") : t("login");
  $("login-who").textContent = t("login.who", { name: p.name });
  $("login-submit").textContent = p.enroll ? t("login.create") : t("login.submit");
  $("enroll-fields").hidden = !p.enroll;
  $("login-form").reset();
  $("login-error").textContent = "";
  $("login-dialog").showModal();
  $("password").focus();
}

async function answer(password, gender) {
  const p = state.prompt;
  state.prompt = null;
  $("login-form").reset(); // password is not left in the field
  if (p) {
    try {
      await invoke("answer_credentials", { id: p.id, password, gender });
    } catch (e) {
      setStatus(message(e), true);
    }
  }
  nextPrompt();
}

$("login-form").addEventListener("submit", (event) => {
  event.preventDefault();
  const p = state.prompt;
  const pw = $("password").value;
  const gender = Number((document.querySelector("input[name=gender]:checked") || {}).value || 0);
  if (p.enroll && (pw.length < 8 || pw !== $("confirm").value || !gender)) {
    $("login-error").textContent = t("login.enroll.error");
    return;
  }
  if (!p.enroll && !pw) {
    $("login-error").textContent = t("login.password.error");
    return;
  }
  $("login-dialog").close("ok");
  answer(pw, p.enroll ? gender : 0);
});
$("login-dialog").addEventListener("close", () => {
  if ($("login-dialog").returnValue !== "ok" && state.prompt) answer(null, 0);
  $("login-dialog").returnValue = "";
});

// ---------- "Add by IP" dialog ----------
$("add").addEventListener("click", () => {
  $("add-form").reset();
  $("add-error").textContent = "";
  $("add-dialog").showModal();
});
$("add-form").addEventListener("submit", async (event) => {
  event.preventDefault();
  try {
    await addFavorite($("add-address").value, null);
    $("add-dialog").close();
  } catch (e) {
    $("add-error").textContent = message(e);
  }
});

// "Cancel" is a regular button: Enter in the field submits the form, not cancel it.
for (const button of document.querySelectorAll("[data-cancel]")) {
  button.addEventListener("click", () => button.closest("dialog").close("cancel"));
}

$("show-notice").addEventListener("click", async () => {
  $("notice").textContent = await invoke("notice");
  $("notice-dialog").showModal();
});

// ---------- Keyboard and mouse ----------
const list = $("servers");
list.addEventListener("click", (e) => {
  const li = e.target.closest("li");
  if (li) select(li.dataset.address);
});
list.addEventListener("dblclick", (e) => {
  if (e.target.closest("li")) connect();
});
list.addEventListener("keydown", (e) => {
  const keys = { ArrowDown: 1, ArrowUp: -1, PageDown: 8, PageUp: -8, Home: "first", End: "last" };
  if (e.key in keys) move(keys[e.key]);
  else if (e.key === "Enter") connect();
  else if (e.key === "Delete" && state.tab === "favorites") toggleFavorite();
  else return;
  e.preventDefault();
});
for (const tab of document.querySelectorAll(".tabs [role=tab]")) {
  tab.addEventListener("click", () => switchTab(tab.dataset.tab));
  tab.addEventListener("keydown", (e) => {
    if (e.key === "ArrowRight" || e.key === "ArrowLeft") {
      const tabs = [...document.querySelectorAll(".tabs [role=tab]")].map((el) => el.dataset.tab);
      const next = tabs.indexOf(openTab()) + (e.key === "ArrowRight" ? 1 : -1);
      switchTab(tabs[(next + tabs.length) % tabs.length], true);
      e.preventDefault();
    }
  });
}
document.addEventListener("keydown", (e) => {
  if (e.key === "F5" || ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "r")) {
    e.preventDefault(); // refresh the catalog instead of reloading the page
    if ($("versions-dialog").open) refreshVersions();
    else refresh();
  }
});
document.addEventListener("contextmenu", (e) => {
  if (!e.target.closest("input, .status, .notice")) e.preventDefault();
});
$("connect").addEventListener("click", connect);
$("open-editor").addEventListener("click", openEditor);
$("favorite").addEventListener("click", toggleFavorite);
$("refresh").addEventListener("click", () => refresh());
$("project").addEventListener("change", () => {
  render();
  if (state.engines) showEngine($("project").value);
  invoke("save_project", { project: $("project").value }).catch(e => setStatus(message(e), true));
});
$("resolution").addEventListener("change", () => {
  invoke("save_resolution", { resolution: $("resolution").value }).catch(e => setStatus(message(e), true));
});
$("nickname").addEventListener("change", () => invoke("save_nickname", { nickname: $("nickname").value }).catch(() => {}));
$("nickname").addEventListener("keydown", (e) => {
  if (e.key === "Enter") connect();
});

// ---------- Start ----------
listen("credentials", (e) => {
  state.prompts.push(e.payload);
  nextPrompt();
});
// Version check and download before the game starts (several SMP versions).
listen("smp-progress", (e) => {
  if (state.session?.starting) setStatus(e.payload.text);
});
listen("version-progress", e => versionStatus(e.payload.text));
listen("game-exited", (e) => {
  const editor = state.session?.editor;
  state.session = null;
  setStatus(editor && e.payload.code === 0 ? t("editor.closed") : e.payload.message, e.payload.code !== 0);
  render();
  if (!editor && e.payload.code === 0) refresh(true);
  offerReport();
});

// Crash reports: nothing is sent without a click, unless the player chose "send without asking".
async function sendReport(note, show) {
  show(t("report.sending"));
  try {
    const id = await invoke("send_report", { note });
    show(t("report.sent", { id }));
    return true;
  } catch (e) {
    show(message(e), true);
    return false;
  }
}

async function offerReport() {
  let crash = null;
  try { crash = await invoke("crash_pending"); } catch { return; }
  if (!crash || $("crash-dialog").open) return;
  if (state.reportAlways) return sendReport("", setStatus);
  const when = new Date(crash.time * 1000).toLocaleString(LANG === "ru" ? "ru-RU" : "en-GB");
  $("crash-when").textContent = t("report.when", { engine: crash.engine, time: when });
  $("crash-note").value = "";
  $("crash-always").checked = false;
  $("crash-error").textContent = "";
  $("crash-send").disabled = false;
  $("crash-dialog").showModal();
}

$("crash-form").addEventListener("submit", async (e) => {
  e.preventDefault();
  $("crash-send").disabled = true;
  if ($("crash-always").checked) {
    state.reportAlways = true;
    $("report-always").checked = true;
    invoke("save_report_always", { always: true }).catch(() => {});
  }
  const show = (text, error) => {
    $("crash-error").textContent = error ? text : "";
    if (!error) setStatus(text);
  };
  if (await sendReport($("crash-note").value, show)) {
    $("crash-dialog").close();
  } else {
    $("crash-send").disabled = false;
  }
});
// Escape only closes the question: the crash is offered again at the next start.
$("crash-dismiss").addEventListener("click", () => {
  invoke("dismiss_crash").catch(() => {});
  $("crash-dialog").close();
});
$("report-always").addEventListener("change", () => {
  state.reportAlways = $("report-always").checked;
  invoke("save_report_always", { always: state.reportAlways }).catch((e) => settingsStatus(message(e), true));
});
$("send-logs").addEventListener("click", async () => {
  $("send-logs").disabled = true;
  await sendReport("", settingsStatus);
  $("send-logs").disabled = false;
});

(async () => {
  try {
    const init = await invoke("init");
    applyLanguage(init.lang || LANG);
    $("nickname").value = init.nickname;
    for (const mode of init.resolutions) {
      const size = mode.replace("x", " × ");
      const label = mode === "profile" ? t("resolution.profile") :
        ["640x360", "960x540"].includes(mode) ? t("resolution.output", { size }) : size;
      $("resolution").add(new Option(label, mode));
    }
    $("resolution").value = init.resolution;
    $("project").value = init.project;
    state.favorites = init.favorites;
    state.engineOptions = init.engine_options;
    state.engineValues = init.engines;
    state.engineFlags = init.engine_flags || {};
    renderLoaders();
    $("demo").hidden = !init.demo;
    state.launcherVersion = init.version;
    setVersionFooter(init.smp || []);
    state.update.configured = init.updates;
    const mode = document.querySelector(`[name=update-mode][value="${init.update_mode}"]`);
    if (mode) mode.checked = true;
    if (init.update_mode !== "off") checkUpdate(init.update_mode);
    state.reportAlways = !!init.report_always;
    $("report-always").checked = state.reportAlways;
    offerReport();
  } catch (e) {
    setStatus(message(e), true);
  }
  render();
  list.focus();
  refresh();
  // The online goes stale; ask again while the player can see the list.
  setInterval(() => { if (!document.hidden && !state.session && !state.loading) loadOnline(); }, 60000);
})();

// To view ui/ in a regular browser without Tauri: the same commands in memory.
function browserMock() {
  // Page parameters for screenshots and layout checks: ?lang=ru|en, ?nick=NAME, ?quiet hides the sample
  // update offer and crash prompt, ?open=tab-engines,show-settings clicks those controls after start.
  const params = new URLSearchParams(location.search);
  const L = (ru, en) => ((params.get("lang") || LANG) === "ru" ? ru : en);
  const handlers = {};
  const emit = (name, payload) => (handlers[name] || []).forEach((h) => h({ payload }));
  let favorites = [];
  let mockVersion = true;
  let mockRestore = false;
  let mockUpdated = false;
  let prompt = 0;
  let mockHeap = 0;
  const pending = {};
  const quiet = params.has("quiet");
  setTimeout(() => (params.get("open") || "").split(",").filter(Boolean)
    .forEach((id, i) => setTimeout(() => document.getElementById(id)?.click(), 300 * i)), 800);
  const memory = ["3072", "4096", "5120", "6144", "7168", "8192", "10240", "12288"];
  const shaderOptions = (extraUpscaler) => [["streaming", ["1200", "1500", "1800", "2000", "2500", "3000"]], ["textures", ["0", "1", "2"]], ["memory", memory],
        ["frame_rate", ["30", "40", "60"]], ["window", ["windowed", "borderless"]], ["upscaler", ["off", "dlss", "fsr", extraUpscaler]],
        ["upscaler_scale", ["native", "ultra quality", "quality", "balanced", "performance", "ultra performance"]],
        ["sharpening", ["off", "0.25", "0.5", "0.75", "1"]], ["frame_generation", ["off", "2x", "3x", "4x"]], ["reflex", ["off", "on", "boost"]],
        ["hdr", ["1", "0"]], ["controls", ["auto", "mnk", "pad"]], ["mouse_sens", ["0.5", "0.75", "1.25", "1.5", "2.0"]], ["invert_y", ["1", "0"]],
        ["prompts", ["auto", "keys", "xbox", "playstation"]], ["keyboard_driving", ["1", "0"]], ["lmb_melee", ["1", "0"]],
        ["vehicle_camera", ["1", "auto", "0"]], ["shader_threads", ["low", "medium", "high", "max"]], ["audio_lock", ["1", "0"]],
        ["fps", ["1", "0"]], ["diagnostics", ["1"]]];
  const commands = {
    init: () => ({ nickname: params.get("nick") || "", favorites, demo: true, project: "vodka", version: L("браузер", "browser"), smp: mockVersion ? ["0.9.0"] : [],
      lang: params.get("lang") || undefined,
      resolutions: ["profile", "640x360", "960x540", "1280x720", "1664x936", "1920x1080", "2560x1440", "3840x2160"],
      resolution: localStorage.getItem("smp-resolution") || "profile",
      engines: {},
      engine_options: [["vodka", shaderOptions("xess")], ["larp", shaderOptions("dittosr")],
        ["cool_fox", [["memory", memory]]]],
      engine_flags: { larp: { text: "", count: 0, skipped: [] }, vodka: { text: "", count: 0, skipped: [] } },
      updates: true, update_mode: localStorage.getItem("smp-update-mode") || "notify" }),
    save_engine_option: () => null,
    // The mock keeps lines that look like flags; the real rules are in flags.rs.
    save_engine_flags: ({ text }) => {
      const lines = text.split(/\r?\n/).map((line) => line.trim()).filter(Boolean);
      const kept = lines.filter((line) => /^LARP_[A-Z0-9_]+=/i.test(line) || line.startsWith("#"));
      return { text: kept.length ? kept.join("\n") + "\n" : "", count: kept.filter((line) => !line.startsWith("#")).length,
        skipped: lines.filter((line) => !kept.includes(line)).map((line) => L("строка: ", "line: ") + line) };
    },
    import_engine_flags: () => ({ text: "# larp-flags.cmd\nLARP_UPSCALER=dlss\nLARP_SKIP_INTRO=1\nLARP_DSP_REVERB=0\n", count: 3,
      skipped: [L("строка 1: не LARP_ИМЯ=значение", "line 1: not LARP_NAME=value"), L("LARP_TRAINER: в SMP не применяется", "LARP_TRAINER: not applied under SMP")] }),
    // The mock treats a pick under larp as a cool_fox fork, to show the move to the other engine.
    choose_own_build: ({ engine }) => (engine === "larp" ? { engine: "cool_fox", path: "D:\\Mods\\victory-fork\\victory.exe" }
      : { engine, path: "D:\\Mods\\victory-fork\\victory.exe" }),
    shader_heap: () => ({ available: true, mb: mockHeap }),
    set_shader_heap: ({ mb }) => ({ available: true, mb: (mockHeap = mb) }),
    save_update_mode: ({ mode }) => localStorage.setItem("smp-update-mode", mode),
    crash_pending: () => (quiet || sessionStorage.getItem("smp-crash-answered") ? null : { time: Math.floor(Date.now() / 1000) - 60, engine: "larp" }),
    dismiss_crash: () => sessionStorage.setItem("smp-crash-answered", "1"),
    save_report_always: () => null,
    send_report: async () => {
      await new Promise((ok) => setTimeout(ok, 400));
      sessionStorage.setItem("smp-crash-answered", "1");
      return "20261207-170000-abc123";
    },
    check_update: () => (quiet ? { available: null, installed: null } : mockUpdated ? { available: null, installed: "9.9.9" } : { installed: null, available: { version: "9.9.9", size: 90177536, tried: false,
      notes: { ru: "Установщик и обновления лаунчера.", en: "Installer and launcher updates." } } }),
    install_update: async () => {
      emit("update-file", { text: L("SMP-Launcher-9.9.9.exe · 86,0 МиБ", "SMP-Launcher-9.9.9.exe · 86.0 MiB") });
      for (let p = 0; p <= 100; p += 10) {
        emit("update-progress", p);
        await new Promise((ok) => setTimeout(ok, 120));
      }
      mockUpdated = true;
      return "9.9.9";
    },
    restart_launcher: () => location.reload(),
    save_resolution: ({ resolution }) => localStorage.setItem("smp-resolution", resolution),
    version_inventory: () => ({
      installed: mockVersion ? [{ version: "0.9.0", update: null }] : [],
      available: [], bundled: !mockVersion && !mockRestore ? "0.9.0" : null,
      catalog_error: L("В макете нет онлайн-каталога версий.", "The mockup has no online version catalog."),
    }),
    change_version: ({ action }) => {
      if (action === "remove") { mockVersion = false; return L("SMP 0.9.0 удалена из макета.", "SMP 0.9.0 removed from the mockup."); }
      if (action === "restore") { mockRestore = true; return L("При перезагрузке страницы SMP 0.9.0 вернётся в макет.", "SMP 0.9.0 returns to the mockup when the page reloads."); }
      throw L("В макете нет онлайн-каталога версий.", "The mockup has no online version catalog.");
    },
    listings: () =>
      new Promise((ok) =>
        setTimeout(() => ok({
          hosted: [
            { address: "127.0.0.1:7777", name: "Leonida RP", smp: "0.9" },
            { address: "127.0.0.1:7778", name: "Freeroam", smp: "0.9" },
            { address: "127.0.0.1:7779", name: L("Закрытый сервер", "Closed server") },
          ],
          bans: ["127.0.0.1:7779"],
        }), 250)),
    online: ({ address }) => ({ "127.0.0.1:7777": { players: 42, max: 150 }, "127.0.0.1:7778": { players: 7, max: 64 } })[address] || null,
    favorites: () => favorites,
    add_favorite: ({ text, name }) => {
      const m = /^\s*(\d{1,3}(?:\.\d{1,3}){3})(?::(\d{1,5}))?\s*$/.exec(text);
      const port = Number(m && (m[2] || 7777));
      if (!m || m[1].split(".").some((o) => Number(o) > 255) || port < 1 || port > 65535) {
        throw L("Введите IP и порт от 1 до 65535, например 127.0.0.1:7777", "Enter an IP and a port from 1 to 65535, for example 127.0.0.1:7777");
      }
      const address = `${m[1]}:${port}`;
      if (!favorites.some((f) => f.address === address)) favorites = [...favorites, { address, name: name || address }];
      return address;
    },
    remove_favorite: ({ address }) => { favorites = favorites.filter((f) => f.address !== address); },
    save_nickname: () => null,
    notice: () => L("Текст NOTICE-RU.md показывается в приложении.", "The app shows the text of NOTICE-RU.md."),
    answer_credentials: ({ id, password }) => {
      pending[id](password);
      delete pending[id];
    },
    open_editor: async () => {
      await new Promise(resolve => setTimeout(resolve, 1200));
      setTimeout(() => emit("game-exited", { code: 0, message: t("editor.closed") }), 3000);
      return L("Настройте персонажа в окне игры.", "Customize your character in the game window.");
    },
    connect: ({ address, nickname }) => {
      if (!/^[\p{L}\p{N} _]{3,24}$/u.test(nickname.trim())) throw L("Введите ник из 3–24 букв, цифр, пробелов или знаков подчёркивания.", "Enter a nickname of 3–24 letters, digits, spaces or underscores.");
      if (address === "127.0.0.1:7779") throw L("Сервер заблокирован или каталог недоступен.", "The server is banned or the catalog is unavailable.");
      const id = ++prompt;
      // A server on another SMP line: the mock shows the download steps first.
      const download = address === "127.0.0.1:7778";
      if (download) {
        [L("Проверка версии SMP…", "Checking the SMP version…"), ...[35, 100].map(p =>
          L("Загрузка SMP 0.10.0 · SMP-0.10.0.zip · 86,0 МиБ · ", "Downloading SMP 0.10.0 · SMP-0.10.0.zip · 86.0 MiB · ") + p + "%")]
          .forEach((text, i) => setTimeout(() => emit("smp-progress", { text }), 300 * i));
      }
      return new Promise((resolve, reject) => {
        pending[id] = (password) => {
          if (password === null) return reject(L("Вход отменён", "Sign-in cancelled"));
          resolve(address + " · " + (download ? L("Установлена SMP 0.10.0.", "Installed SMP 0.10.0.") : "SMP 0.9.0"));
          setTimeout(() => emit("game-exited", { code: 0, message: L("Сеанс завершён.", "Session ended.") }), 1500);
        };
        setTimeout(() => emit("credentials", { id, name: nickname.trim(), enroll: id % 2 === 0 }), download ? 1100 : 100);
      });
    },
  };
  return {
    core: { invoke: async (cmd, args) => commands[cmd](args || {}) },
    event: { listen: async (name, h) => { (handlers[name] ||= []).push(h); } },
  };
}
