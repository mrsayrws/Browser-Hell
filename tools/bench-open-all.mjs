// Drive the chrome UI over CDP: activate every tab once so that each tab has
// a live WebView, exactly like a user who has visited all their open tabs.
//   node tools/bench-open-all.mjs [port] [delayMs]
const port = Number(process.argv[2] || 9222);
const delay = Number(process.argv[3] || 900);

const targets = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
const chrome = targets.find((t) => t.type === "page" && t.title === "Browser-Hell");
if (!chrome) {
  console.error("chrome UI target not found:", targets.map((t) => t.title));
  process.exit(1);
}

const ws = new WebSocket(chrome.webSocketDebuggerUrl);
let id = 0;
const pending = new Map();
const send = (method, params = {}) =>
  new Promise((resolve, reject) => {
    const msg = { id: ++id, method, params };
    pending.set(msg.id, { resolve, reject });
    ws.send(JSON.stringify(msg));
  });
ws.addEventListener("message", (ev) => {
  const msg = JSON.parse(ev.data);
  if (msg.id && pending.has(msg.id)) {
    const { resolve } = pending.get(msg.id);
    pending.delete(msg.id);
    resolve(msg.result ?? msg.error);
  }
});
await new Promise((r, j) => {
  ws.addEventListener("open", r);
  ws.addEventListener("error", j);
});
await send("Runtime.enable");

const evalJs = async (expression) => {
  const res = await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
  return res?.result?.value;
};

const count = await evalJs("document.querySelectorAll('#tabs .tab').length");
for (let i = 0; i < count; i++) {
  await evalJs(`(() => {
    const t = document.querySelectorAll('#tabs .tab')[${i}];
    if (!t) return false;
    t.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, button: 0 }));
    return true;
  })()`);
  await new Promise((r) => setTimeout(r, delay));
}
await evalJs(`(() => {
  const t = document.querySelectorAll('#tabs .tab')[0];
  if (t) t.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, button: 0 }));
})()`);
await new Promise((r) => setTimeout(r, 600));
console.log(`activated ${count} tabs`);
ws.close();
process.exit(0);
