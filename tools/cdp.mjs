// Tiny CDP helper for debugging the WebView2 chrome while developing.
// Usage:
//   node tools/cdp.mjs list
//   node tools/cdp.mjs eval "<js expression>" [targetIndex|titleSubstring]
//   node tools/cdp.mjs console [targetIndex|titleSubstring]   (dumps 2s of console)
const [cmd = "list", arg = "", who = ""] = process.argv.slice(2);

const targets = await (await fetch("http://127.0.0.1:9222/json/list")).json();

function pick() {
  if (!who) return targets.find((t) => t.type === "page") || targets[0];
  const n = Number(who);
  if (Number.isInteger(n) && targets[n]) return targets[n];
  return targets.find((t) => (t.title || "").includes(who) || (t.url || "").includes(who)) || targets[0];
}

if (cmd === "list") {
  for (const [i, t] of targets.entries()) {
    console.log(`${i}\t${t.type}\t${t.title}\t${(t.url || "").slice(0, 90)}`);
  }
  process.exit(0);
}

const target = pick();
if (!target) {
  console.error("no target");
  process.exit(1);
}

const ws = new WebSocket(target.webSocketDebuggerUrl);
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
  } else if (msg.method === "Runtime.consoleAPICalled") {
    const args = (msg.params.args || []).map((a) => a.value ?? a.description ?? a.type);
    console.log(`[console.${msg.params.type}]`, ...args);
  } else if (msg.method === "Runtime.exceptionThrown") {
    const d = msg.params.exceptionDetails;
    console.log("[exception]", d.text, d.exception?.description || "");
  } else if (msg.method === "Log.entryAdded") {
    console.log(`[log.${msg.params.entry.level}]`, msg.params.entry.text);
  }
});

await new Promise((r, j) => {
  ws.addEventListener("open", r);
  ws.addEventListener("error", j);
});

await send("Runtime.enable");
await send("Log.enable");

if (cmd === "eval") {
  const res = await send("Runtime.evaluate", {
    expression: arg,
    awaitPromise: true,
    returnByValue: true,
  });
  if (res?.exceptionDetails) console.log(res.exceptionDetails.exception?.description || JSON.stringify(res.exceptionDetails));
  else console.log(JSON.stringify(res?.result?.value, null, 2));
} else if (cmd === "console") {
  await new Promise((r) => setTimeout(r, 2000));
  await send("Runtime.evaluate", { expression: "location.reload()" }).catch(() => {});
  await new Promise((r) => setTimeout(r, 2500));
}

ws.close();
process.exit(0);
