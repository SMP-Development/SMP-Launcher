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
  let resolve, reject, attempts = 0;
  const invoke = cmd => new Promise((ok, no) => {
    // Keep startup suspended. This test supplies its own server list.
    if (cmd === "connect") { attempts++; resolve = ok; reject = no; }
  });
  const document = { documentElement: {}, getElementById: get, querySelectorAll: () => [], addEventListener() {}, createElement: element };
  const tauri = { core: { invoke }, event: { listen: (name, fn) => { handlers[name] = fn; } } };
  const context = vm.createContext({ document, window: { __TAURI__: tauri }, navigator: { language } });
  for (const file of ["i18n.js", "app.js"]) {
    vm.runInContext(fs.readFileSync(path.join(__dirname, "../ui", file), "utf8"), context, { filename: file });
  }
  vm.runInContext('state.catalog = {hosted:[{address:"127.0.0.1:7777", name:"QA"}], bans:[]}; render()', context);
  const connect = () => vm.runInContext("connect()", context);
  const [idle, pending, active] = language === "ru"
    ? ["Подключиться", "Подключение…", "В игре…"] : ["Connect", "Connecting…", "In game…"];
  assert.equal(get("connect").textContent, idle);
  let request = connect();
  assert.equal(get("connect").textContent, pending);
  assert(get("connect").disabled);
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
  assert.equal(get("status").textContent, "SMP 0.10");
  handlers["game-exited"]({ payload: { code: 1, message: "early exit" } });
  assert.equal(get("connect").textContent, idle);

  request = connect();
  handlers["game-exited"]({ payload: { code: 1, message: "exited before reply" } });
  resolve("late launch");
  await request;
  assert.equal(get("status").textContent, "exited before reply");
  assert.equal(get("connect").textContent, idle);
  console.log("PASS", language, "connection transitions, rejection, early exit and late progress");
}

Promise.all(["ru", "en"].map(exercise)).catch(error => {
  console.error(error);
  process.exitCode = 1;
});
