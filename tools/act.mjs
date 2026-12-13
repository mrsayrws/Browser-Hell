// Click / key / screenshot helpers over CDP.
// node tools/act.mjs click <target> <x> <y>
// node tools/act.mjs key <target> <key> [ctrl|alt|shift+]
// node tools/act.mjs shot <target> <file>
const [cmd, who = "", a = "", b = "", c = ""] = process.argv.slice(2);
const targets = await (await fetch("http://127.0.0.1:9222/json/list")).json();
const n = Number(who);
const target = Number.isInteger(n) && targets[n] ? targets[n] : targets.find((t) => (t.title || "").includes(who) || (t.url || "").includes(who));
if (!target) { console.error("no target", who, targets.map(t => t.title)); process.exit(1); }

const ws = new WebSocket(target.webSocketDebuggerUrl);
let id = 0; const pending = new Map();
const send = (method, params = {}) => new Promise((res, rej) => { const m = { id: ++id, method, params }; pending.set(m.id, { res, rej }); ws.send(JSON.stringify(m)); });
ws.addEventListener("message", (ev) => { const m = JSON.parse(ev.data); if (m.id && pending.has(m.id)) { pending.get(m.id).res(m.result ?? m.error); pending.delete(m.id); } });
await new Promise((r, j) => { ws.addEventListener("open", r); ws.addEventListener("error", j); });
await send("Page.enable").catch(() => {});
const wait = (ms) => new Promise((r) => setTimeout(r, ms));

if (cmd === "click") {
  const x = Number(a), y = Number(b);
  await send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y, button: "none" });
  await send("Input.dispatchMouseEvent", { type: "mousePressed", x, y, button: "left", clickCount: 1 });
  await send("Input.dispatchMouseEvent", { type: "mouseReleased", x, y, button: "left", clickCount: 1 });
  console.log("clicked", x, y, "on", target.title);
} else if (cmd === "key") {
  const mods = a.split("+"); const key = mods.pop();
  let modifiers = 0;
  if (mods.includes("alt")) modifiers |= 1;
  if (mods.includes("ctrl")) modifiers |= 2;
  if (mods.includes("shift")) modifiers |= 8;
  const text = key.length === 1 ? key : undefined;
  const code = key.length === 1 ? `Key${key.toUpperCase()}` : key;
  const vk = key.length === 1 ? key.toUpperCase().charCodeAt(0) : ({ Enter: 13, Escape: 27, Tab: 9, F5: 116, F12: 123 }[key] || 0);
  await send("Input.dispatchKeyEvent", { type: "keyDown", modifiers, key, code, windowsVirtualKeyCode: vk, text });
  await send("Input.dispatchKeyEvent", { type: "keyUp", modifiers, key, code, windowsVirtualKeyCode: vk });
  console.log("key", a, "on", target.title);
} else if (cmd === "shot") {
  const res = await send("Page.captureScreenshot", { format: "png" });
  const fs = await import("node:fs/promises");
  await fs.writeFile(a, Buffer.from(res.data, "base64"));
  console.log("saved", a);
} else if (cmd === "type") {
  await send("Input.insertText", { text: a });
  console.log("typed", a);
} else if (cmd === "eval") {
  const res = await send("Runtime.evaluate", { expression: a, awaitPromise: true, returnByValue: true });
  console.log(res?.exceptionDetails ? JSON.stringify(res.exceptionDetails) : JSON.stringify(res?.result?.value, null, 2));
}
ws.close();
process.exit(0);

