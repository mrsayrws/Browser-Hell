import fs from "node:fs";
const [out='shot.png', who='Browser-Hell'] = process.argv.slice(2);
const targets = await (await fetch('http://127.0.0.1:9222/json/list')).json();
const target = targets.find(t => (t.title||'').includes(who)) || targets.find(t=>t.type==='page');
if(!target){ console.error('no target'); process.exit(1); }
const ws = new WebSocket(target.webSocketDebuggerUrl);
let id=0; const pending=new Map();
const send=(method,params={})=>new Promise((resolve)=>{const msg={id:++id,method,params}; pending.set(msg.id,resolve); ws.send(JSON.stringify(msg));});
ws.addEventListener('message', ev=>{const msg=JSON.parse(ev.data); if(msg.id && pending.has(msg.id)){ pending.get(msg.id)(msg.result??msg.error); pending.delete(msg.id);} });
await new Promise(r=>ws.addEventListener('open',r));
await send('Page.enable');
await new Promise(r=>setTimeout(r,300));
const r = await send('Page.captureScreenshot',{format:'png',captureBeyondViewport:true});
fs.mkdirSync('docs/assets',{recursive:true});
fs.writeFileSync(out, Buffer.from(r.data,'base64'));
console.log(out);
ws.close();
process.exit(0);
