// Local "website" used for before/after measurements. Each page is served on
// its own loopback IP, so every tab is a distinct site and the browser has to
// give each one its own renderer process — exactly like a real multi-tab day.
import http from "node:http";

const COUNT = Number(process.env.LAB_COUNT || 12);
const PORT = 5100;
const hosts = Array.from({ length: COUNT }, (_, i) => `127.0.0.${i + 1}`);

const page = (n, host) => `<!doctype html>
<html lang="en"><head><meta charset="utf-8">
<title>Lab page ${n} — Browser-Hell bench</title>
<link rel="icon" href="data:image/svg+xml,${encodeURIComponent(
  `<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32"><rect width="32" height="32" rx="8" fill="#ff3b30"/><text x="16" y="22" font-size="17" font-family="sans-serif" font-weight="700" fill="#fff" text-anchor="middle">${n}</text></svg>`
)}">
<style>
  :root{color-scheme:dark}
  body{margin:0;font-family:Segoe UI,system-ui,sans-serif;background:#0b0d16;color:#eef0f7}
  header{display:flex;gap:12px;align-items:center;padding:18px 22px;border-bottom:1px solid #ffffff14}
  .dot{width:10px;height:10px;border-radius:50%;background:#ff9a1f}
  h1{font-size:16px;margin:0;font-weight:600}
  main{padding:22px;display:grid;grid-template-columns:repeat(3,1fr);gap:14px}
  .card{padding:16px;border-radius:12px;background:#ffffff08;border:1px solid #ffffff10}
  .card b{display:block;font-size:22px;margin-bottom:6px}
  .card span{color:#a3a9bf;font-size:12px}
  canvas{grid-column:1/-1;width:100%;height:220px;border-radius:12px;background:#ffffff06;border:1px solid #ffffff10}
</style></head>
<body>
<header><span class="dot"></span><h1>Lab page ${n}</h1><span style="color:#6a7188">${host}:${PORT}</span></header>
<main>
  ${Array.from({ length: 6 }, (_, i) => `<div class="card"><b>${(i + 1) * 17 * n}</b><span>sample metric ${i + 1}</span></div>`).join("")}
  <canvas id="c" width="900" height="220"></canvas>
</main>
<script>
  const c = document.getElementById("c");
  const x = c.getContext("2d");
  let t = 0;
  function draw() {
    t += 0.01;
    x.clearRect(0, 0, c.width, c.height);
    x.strokeStyle = "#ff9a1f";
    x.lineWidth = 2;
    x.beginPath();
    for (let i = 0; i < 900; i += 4) {
      const y = 110 + Math.sin(i / 90 + t) * 60 + Math.sin(i / 37 + t * 2) * 22;
      i === 0 ? x.moveTo(i, y) : x.lineTo(i, y);
    }
    x.stroke();
    requestAnimationFrame(draw);
  }
  draw();
</script>
</body></html>`;

hosts.forEach((host, index) => {
  const n = index + 1;
  http
    .createServer((req, res) => {
      res.writeHead(200, { "content-type": "text/html; charset=utf-8" });
      res.end(page(n, host));
    })
    .listen(PORT, host, () => console.log(`lab page ${n} on http://${host}:${PORT}/`));
});
