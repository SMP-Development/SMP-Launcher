// Run with Node's built-ins. An inert document keeps this test independent
// of the platform WebView, Tauri and installed game files.
"use strict";
const vm = require("node:vm");
const fs = require("node:fs");
const path = require("node:path");
const assert = require("node:assert/strict");

async function exercise(language) {
  const element = () => ({
    value: "", dataset: {}, addEventListener() {}, setAttribute() {}, removeAttribute() {}, focus() {},
    replaceChildren() {}, querySelector() { return null; }, append() {}, classList: { toggle() {}, add() {}, remove() {} },
  });
  const elements = {}, handlers = {};
  const get = id => (elements[id] ??= element());
  let resolve, reject, attempts = 0, editorAttempts = 0, editorArgs;
  const invoke = (cmd, args) => new Promise((ok, no) => {
    // Keep startup suspended. This test supplies its own server list.
    if (cmd === "connect") { attempts++; resolve = ok; reject = no; }
    if (cmd === "open_editor") { editorAttempts++; editorArgs = args; resolve = ok; reject = no; }
    if (cmd === "install_update") { resolve = ok; reject = no; }
  });
  const document = { documentElement: {}, getElementById: get, querySelectorAll: () => [], addEventListener() {}, createElement: element };
  const tauri = { core: { invoke }, event: { listen: (name, fn) => { handlers[name] = fn; } } };
  const context = vm.createContext({ document, window: { __TAURI__: tauri }, navigator: { language } });
  for (const file of ["i18n.js", "app.js"]) {
    vm.runInContext(fs.readFileSync(path.join(__dirname, "../ui", file), "utf8"), context, { filename: file });
  }
  get("project").value = "vodka";
  get("resolution").value = "640x360";
  get("nickname").value = "QA_Player";
  vm.runInContext('state.catalog = {hosted:[{address:"127.0.0.1:7777", name:"QA"}], bans:[]}; render()', context);
  const connect = () => vm.runInContext("connect()", context);
  const openEditor = () => vm.runInContext("openEditor()", context);
  const editor = get("open-editor");
  get("settings-dialog").open = true;
  const update = vm.runInContext('state.update.version = "1.2.3"; installUpdate()', context);
  handlers["update-progress"]({ payload: 12 });
  assert.match(get("update-text").textContent, /1\.2\.3.*12%/);
  const file = language === "ru" ? "new.exe · 3,5 МиБ" : "new.exe · 3.5 MiB";
  handlers["update-file"]({ payload: { text: file } });
  handlers["update-progress"]({ payload: 53 });
  const label = (language === "ru" ? "Обновление лаунчера" : "Launcher update") + " · " + file + " · 53%";
  assert.equal(get("update-text").textContent, label);
  assert.equal(get("settings-status").textContent, label);
  assert.equal(get("update-progress").value, 53);
  resolve("1.2.3");
  await update;
  handlers["update-progress"]({ payload: 99 });
  assert(!get("update-text").textContent.includes(file));
  get("settings-dialog").open = false;
  const [idle, pending, active] = language === "ru"
    ? ["Подключиться", "Подключение…", "В игре…"] : ["Connect", "Connecting…", "In game…"];
  assert.equal(get("connect").textContent, idle);
  let request = connect();
  assert.equal(get("connect").textContent, pending);
  assert(get("connect").disabled);
  assert(editor.disabled);
  await openEditor();
  assert.equal(editorAttempts, 0);
  await connect();
  assert.equal(attempts, 1);
  handlers["smp-progress"]({ payload: { text: "60%" } });
  assert.equal(get("status").textContent, "60%");
  reject("Missing SMP 0.11");
  await request;
  assert.equal(get("connect").textContent, idle);
  handlers["smp-progress"]({ payload: { text: "late progress" } });
  assert.equal(get("status").textContent, "Missing SMP 0.11");

  request = connect();
  resolve("SMP 0.10");
  await request;
  assert.equal(get("connect").textContent, active);
  assert(editor.disabled);
  assert.equal(get("status").textContent, "SMP 0.10");
  handlers["game-exited"]({ payload: { code: 1, message: "early exit" } });
  assert.equal(get("connect").textContent, idle);

  request = connect();
  handlers["game-exited"]({ payload: { code: 1, message: "exited before reply" } });
  resolve("late launch");
  await request;
  assert.equal(get("status").textContent, "exited before reply");
  assert.equal(get("connect").textContent, idle);

  const [edit, loading, editing, scene, closed] = language === "ru"
    ? ["Редактор персонажа", "Загрузка…", "В редакторе", "Локальная сцена", "Редактор закрыт."]
    : ["Character editor", "Loading…", "Editing", "Local scene", "Editor closed."];
  assert.equal(editor.textContent, edit);
  request = openEditor();
  assert.deepEqual({ ...editorArgs }, { project: "vodka", resolution: "640x360" });
  assert.equal(editor.textContent, loading);
  assert.equal(get("sel-address").textContent, scene);
  assert.equal(get("connect").textContent, idle);
  for (const id of ["connect", "open-editor", "project", "resolution"]) assert(get(id).disabled);
  await openEditor();
  await connect();
  assert.equal(editorAttempts, 1);
  assert.equal(attempts, 3);
  handlers["smp-progress"]({ payload: { text: "70%" } });
  assert.equal(get("status").textContent, "70%");
  resolve("SMP editor");
  await request;
  assert.equal(editor.textContent, editing);
  assert(editor.disabled);
  await connect();
  assert.equal(attempts, 3);
  handlers["smp-progress"]({ payload: { text: "late" } });
  assert.equal(get("status").textContent, "SMP editor");
  handlers["game-exited"]({ payload: { code: 0, message: "done" } });
  assert.equal(get("status").textContent, closed);
  assert.equal(get("sel-name").textContent, "QA");
  for (const id of ["connect", "open-editor", "project", "resolution"]) assert(!get(id).disabled);

  // No server list or nickname is needed, even after a failed or cancelled launch.
  get("nickname").value = "";
  vm.runInContext("state.catalog = null; render()", context);
  assert(get("connect").disabled);
  assert(!editor.disabled);
  request = openEditor();
  reject("Unsupported client");
  await request;
  assert.equal(get("status").textContent, "Unsupported client");
  assert(!editor.disabled);
  request = openEditor();
  resolve(null);
  await request;
  assert.equal(editor.textContent, edit);
  assert(!editor.disabled);
  request = openEditor();
  handlers["game-exited"]({ payload: { code: 1, message: "early editor exit" } });
  resolve("late editor confirmation");
  await request;
  assert.equal(get("status").textContent, "early editor exit");
  assert(!editor.disabled);
  console.log("PASS", language, "connection and editor transitions, lock, cancellation, rejection and early exit");
}

Promise.all(["ru", "en"].map(exercise)).catch(error => {
  console.error(error);
  process.exitCode = 1;
});
