// SMP Launcher: window. Data and launch are handled in Rust (src/main.rs) via invoke.
"use strict";

const tauri = window.__TAURI__ || browserMock();
const invoke = tauri.core.invoke;
const listen = tauri.event.listen;
const $ = (id) => document.getElementById(id);

const state = {
  tab: "hosted",
  catalog: null,
  favorites: [],
  selected: { hosted: null, favorites: null },
  loading: false,
  playing: false,
  prompts: [],
  prompt: null,
  launcherVersion: "",
  versions: null,
  versionBusy: false,
  removingVersion: null,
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
    return { text: "Локальный сервер", cls: "ok", sign: "LOCAL" };
  }
  if (!state.catalog) return { text: "Нет каталога", cls: "unknown", sign: "NO LIST" };
  if (state.catalog.bans.includes(address)) return { text: "Бан SMP", cls: "banned", sign: "BANNED" };
  return { text: "Разрешён", cls: "ok", sign: "OPEN" };
}

function current() {
  const address = state.selected[state.tab];
  return rows().find((r) => r.address === address) || null;
}

function setStatus(text, error = false) {
  $("status").textContent = text || "";
  $("status").classList.toggle("error", !!error);
}

const message = (e) => (typeof e === "string" ? e : (e && e.message) || "Неизвестная ошибка");

// "0.3" -> " · SMP 0.3": the SMP line the server requires, when the catalog says so.
const line = (r) => (r.smp ? " · SMP " + r.smp : "");

// keepStatus: refresh the list without clearing the session result ("Session ended.").
async function refresh(keepStatus = false) {
  if (state.loading) return;
  state.loading = true;
  $("refresh").disabled = true;
  if (!keepStatus) setStatus("Загрузка каталога…");
  try {
    state.catalog = await invoke("listings");
    if (!keepStatus) setStatus(state.catalog.hosted.length ? "" : "Платных размещений пока нет.");
  } catch (e) {
    state.catalog = null;
    setStatus(message(e), true);
  }
  state.loading = false;
  $("refresh").disabled = false;
  render();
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
      li.setAttribute("aria-label", `${r.name}, ${r.address}${line(r)}, ${a.text}`);
      for (const [cls, text] of [["name", r.name], ["addr", r.address], ["state " + a.cls, a.text]]) {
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
      ? "Избранное пусто. Выберите сервер в Hosted и нажмите «В избранное» или добавьте его по IP."
      : state.catalog
        ? "Платных размещений пока нет. Сервер можно добавить по IP — он появится в «Избранном»."
        : state.loading ? "Загрузка каталога…" : "Каталог недоступен. Нажмите «Обновить».";

  for (const tab of document.querySelectorAll(".tabs [role=tab]")) {
    const on = tab.dataset.tab === state.tab;
    tab.setAttribute("aria-selected", String(on));
    tab.tabIndex = on ? 0 : -1;
  }
  list.setAttribute("aria-labelledby", "tab-" + state.tab);

  const sel = current();
  $("favorite").textContent = state.tab === "favorites" ? "Убрать" : "В избранное";
  $("favorite").disabled = !sel;
  const sign = $("sel-state");
  if (sel) {
    const a = access(sel.address);
    $("sel-name").textContent = sel.name;
    $("sel-address").textContent = `${sel.address}${line(sel)} · ${a.text}`;
    sign.textContent = a.sign;
    sign.className = "vacancy-sign " + (a.cls === "ok" ? "open" : a.cls);
  } else {
    $("sel-name").textContent = "Сервер не выбран";
    $("sel-address").textContent = "Выберите сервер в списке справа.";
    sign.textContent = "NO SIGNAL";
    sign.className = "vacancy-sign";
  }
  $("connect").disabled = state.playing || !sel;
  $("project").disabled = state.playing;
  $("resolution").disabled = state.playing;
  $("connect").textContent = state.playing ? "В игре…" : "Подключиться";
  if ($("versions-dialog").open) renderVersions();
}

function versionStatus(text, error = false) {
  $("versions-status").textContent = text;
  $("versions-status").classList.toggle("error", error);
}

function renderVersions() {
  const data = state.versions;
  const blocked = state.versionBusy || state.playing;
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
    if (update) addButton("update", "Обновить SMP " + version + " до " + update, () => changeVersion("update", version));
    addButton("remove", "Удалить SMP " + version, () => {
      state.removingVersion = version;
      $("remove-version-title").textContent = "Удалить SMP " + version + "?";
      $("remove-version-note").textContent = installed.length === 1
        ? "Это последняя установленная версия. Чтобы снова играть, понадобится установить SMP." : "";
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
    ? "В каталоге нет дополнительных версий." : "");
  const bundle = data?.bundled;
  $("restore-version").hidden = !bundle;
  $("restore-version").disabled = blocked;
  $("restore-version").textContent = bundle ? "Вернуть SMP " + bundle + " из комплекта при перезапуске" : "";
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
  versionStatus("Проверка каталога версий…");
  renderVersions();
  try {
    await loadVersions();
    versionStatus(state.playing ? "Изменить версии можно после завершения игры." : "");
  } catch (e) {
    state.versions = null;
    versionStatus(message(e), true);
  } finally {
    state.versionBusy = false;
    renderVersions();
  }
}

async function changeVersion(action, version) {
  if (state.playing || state.versionBusy || !version) return;
  state.versionBusy = "change";
  versionStatus(action === "remove" ? "Удаление SMP " + version + "…" : "Подготовка SMP " + version + "…");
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

function select(address) {
  state.selected[state.tab] = address;
  render();
}

function switchTab(tab, focus) {
  state.tab = tab;
  render();
  if (focus) document.querySelector(`[data-tab="${tab}"]`).focus();
}

// ---------- Actions ----------
// Forum links for the notice before connecting. Empty url: the link is not published yet.
const COMMUNITY_LINKS = [
  { name: "Форум SMP", url: "" },
  { name: "Форум Leonida RP", url: "" },
];

// A Russian server takes a Cyrillic first name and surname (src/main.rs, cyrillic_nickname);
// a catalog entry with "nicks":"any" lifts the rule. The launcher core checks it again.
function cyrillicNickname(nick) {
  const word = /^[А-ЯЁ][а-яё]+$/;
  const parts = nick.split(" ");
  return [...nick].length <= 24 && parts.length === 2 && parts.every((w) => word.test(w));
}

function nickRule(address) {
  const listing = state.catalog && state.catalog.hosted.find((r) => r.address === address);
  return !listing || listing.nicks !== "any";
}

// Shows a dialog and resolves true when it was closed with the main button.
function ask(id) {
  return new Promise((resolve) => {
    const dialog = $(id);
    dialog.returnValue = "";
    dialog.addEventListener("close", () => resolve(dialog.returnValue === "ok"), { once: true });
    dialog.showModal();
  });
}

function renderLinks() {
  $("community-links").replaceChildren(...COMMUNITY_LINKS.map((l) => {
    const li = document.createElement("li");
    const name = document.createElement("strong");
    name.textContent = l.name;
    const value = document.createElement("span");
    value.className = l.url ? "url" : "soon";
    value.textContent = l.url || "ссылка появится позже";
    li.append(name, value);
    return li;
  }));
}

async function connect() {
  if (state.playing) return;
  const sel = current();
  if (!sel) return setStatus("Выберите сервер в списке.");
  const nickname = $("nickname").value.trim();
  if (nickRule(sel.address) && !cyrillicNickname(nickname)) {
    await ask("nick-dialog");
    $("nickname").focus();
    return setStatus("Ник — имя и фамилия кириллицей, например «Мэтью Болл».", true);
  }
  renderLinks();
  if (!(await ask("fps-dialog")) || !(await ask("creators-dialog"))) return setStatus("Подключение отменено.");
  state.playing = true;
  render();
  try {
    const result = await invoke("connect", { address: sel.address, nickname: $("nickname").value, resolution: $("resolution").value, project: $("project").value });
    if (result === null) {
      state.playing = false;
      setStatus("");
    } else if (state.playing) setStatus(result);
  } catch (e) {
    state.playing = false;
    setStatus(message(e), true);
  }
  render();
}

async function toggleFavorite() {
  const sel = current();
  if (!sel) return setStatus("Выберите сервер в списке.");
  try {
    if (state.tab === "hosted") return await addFavorite(sel.address, sel.name);
    await invoke("remove_favorite", { address: sel.address });
    await reloadFavorites();
    setStatus("Сервер удалён из избранного.");
  } catch (e) {
    setStatus(message(e), true);
  }
  render();
}

async function addFavorite(text, name) {
  const address = await invoke("add_favorite", { text, name });
  await reloadFavorites();
  state.selected.favorites = address;
  switchTab("favorites");
  setStatus("Сервер сохранён в избранном.");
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
  $("login-title").textContent = p.enroll ? "Регистрация" : "Вход";
  $("login-who").textContent = "Персонаж: " + p.name;
  $("login-submit").textContent = p.enroll ? "Создать персонажа" : "Войти";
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
    $("login-error").textContent = "Выберите пол и дважды введите пароль длиной от 8 символов.";
    return;
  }
  if (!p.enroll && !pw) {
    $("login-error").textContent = "Введите пароль.";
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
      switchTab(state.tab === "hosted" ? "favorites" : "hosted", true);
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
$("favorite").addEventListener("click", toggleFavorite);
$("refresh").addEventListener("click", () => refresh());
$("project").addEventListener("change", () => invoke("save_project", { project: $("project").value }).catch(e => setStatus(message(e), true)));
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
  if (state.playing) setStatus(e.payload.text);
});
listen("version-progress", e => versionStatus(e.payload.text));
listen("game-exited", (e) => {
  state.playing = false;
  setStatus(e.payload.message, e.payload.code !== 0);
  render();
  if (e.payload.code === 0) refresh(true);
});

(async () => {
  try {
    const init = await invoke("init");
    $("nickname").value = init.nickname;
    for (const mode of init.resolutions) {
      const size = mode.replace("x", " × ");
      const label = mode === "profile" ? "Из профиля игры" :
        ["640x360", "960x540"].includes(mode) ? size + " · вывод 720p" : size;
      $("resolution").add(new Option(label, mode));
    }
    $("resolution").value = init.resolution;
    $("project").value = init.project;
    state.favorites = init.favorites;
    $("demo").hidden = !init.demo;
    state.launcherVersion = init.version;
    setVersionFooter(init.smp || []);
  } catch (e) {
    setStatus(message(e), true);
  }
  render();
  list.focus();
  refresh();
})();

// To view ui/ in a regular browser without Tauri: the same commands in memory.
function browserMock() {
  const handlers = {};
  const emit = (name, payload) => (handlers[name] || []).forEach((h) => h({ payload }));
  let favorites = [];
  let mockVersion = true;
  let mockRestore = false;
  let prompt = 0;
  const pending = {};
  const commands = {
    init: () => ({ nickname: "", favorites, demo: true, version: "браузер", smp: mockVersion ? ["0.3.1"] : [],
      resolutions: ["profile", "640x360", "960x540", "1280x720", "1664x936", "1920x1080", "2560x1440", "3840x2160"],
      resolution: localStorage.getItem("smp-resolution") || "profile" }),
    save_resolution: ({ resolution }) => localStorage.setItem("smp-resolution", resolution),
    version_inventory: () => ({
      installed: mockVersion ? [{ version: "0.3.1", update: null }] : [],
      available: [], bundled: !mockVersion && !mockRestore ? "0.3.1" : null,
      catalog_error: "В макете нет онлайн-каталога версий.",
    }),
    change_version: ({ action }) => {
      if (action === "remove") { mockVersion = false; return "SMP 0.3.1 удалена из макета."; }
      if (action === "restore") { mockRestore = true; return "При перезагрузке страницы SMP 0.3.1 вернётся в макет."; }
      throw "В макете нет онлайн-каталога версий.";
    },
    listings: () =>
      new Promise((ok) =>
        setTimeout(() => ok({
          hosted: [
            { address: "127.0.0.1:7777", name: "Leonida RP · макет", smp: "0.3" },
            { address: "127.0.0.1:7778", name: "Тестовый сервер · макет", smp: "0.4", nicks: "any" },
            { address: "127.0.0.1:7779", name: "Закрытый сервер · макет" },
          ],
          bans: ["127.0.0.1:7779"],
        }), 250)),
    favorites: () => favorites,
    add_favorite: ({ text, name }) => {
      const m = /^\s*(\d{1,3}(?:\.\d{1,3}){3})(?::(\d{1,5}))?\s*$/.exec(text);
      const port = Number(m && (m[2] || 7777));
      if (!m || m[1].split(".").some((o) => Number(o) > 255) || port < 1 || port > 65535) {
        throw "Введите IP и порт от 1 до 65535, например 127.0.0.1:7777";
      }
      const address = `${m[1]}:${port}`;
      if (!favorites.some((f) => f.address === address)) favorites = [...favorites, { address, name: name || address }];
      return address;
    },
    remove_favorite: ({ address }) => { favorites = favorites.filter((f) => f.address !== address); },
    save_nickname: () => null,
    notice: () => "Текст NOTICE-RU.md показывается в приложении.",
    answer_credentials: ({ id, password }) => {
      pending[id](password);
      delete pending[id];
    },
    connect: ({ address, nickname }) => {
      if (!/^[\p{L}\p{N} _]{3,24}$/u.test(nickname.trim())) throw "Введите ник из 3–24 букв, цифр, пробелов или знаков подчёркивания.";
      if (address === "127.0.0.1:7779") throw "Сервер заблокирован или каталог недоступен.";
      const id = ++prompt;
      // A server on another SMP line: the mock shows the download steps first.
      const download = address === "127.0.0.1:7778";
      if (download) {
        ["Проверка версии SMP…", "Загрузка SMP 0.4.0… 35%", "Загрузка SMP 0.4.0… 100%"]
          .forEach((text, i) => setTimeout(() => emit("smp-progress", { text }), 300 * i));
      }
      pending[id] = (password) =>
        setTimeout(() => emit("game-exited", password === null
          ? { code: 1, message: "Вход отменён" }
          : { code: 0, message: "Сеанс завершён." }), password === null ? 0 : 1500);
      setTimeout(() => emit("credentials", { id, name: nickname.trim(), enroll: id % 2 === 0 }), download ? 1100 : 100);
      return download ? `Подключение к ${address} · Установлена SMP 0.4.0.` : `Подключение к ${address} · SMP 0.3.1`;
    },
  };
  return {
    core: { invoke: async (cmd, args) => commands[cmd](args || {}) },
    event: { listen: async (name, h) => { (handlers[name] ||= []).push(h); } },
  };
}
