#!/usr/bin/env node
// Pixel Board: a local web canvas with the OpenWork palette.
const http = require("http");

const PORT = Number(process.env.PORT || 8137);

const PAGE = `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Pixel Board - OpenWork</title>
<style>
  :root { --paper:#FBF7F2; --clay:#B4553A; --honey:#D3913C; --olive:#5B7A52; --ink:#241C16; --line:#E7DCCF; }
  * { box-sizing: border-box; }
  body { margin:0; font-family: ui-sans-serif, system-ui, sans-serif; background: var(--paper); color: var(--ink); }
  header { display:flex; align-items:center; gap:12px; padding:18px 22px; border-bottom:1px solid var(--line); }
  h1 { font-size:20px; margin:0; }
  main { display:grid; grid-template-columns: 1fr 240px; gap:20px; padding:22px; }
  canvas { width:100%; aspect-ratio: 4 / 3; background:#fff; border-radius:16px; border:1px solid var(--line); touch-action:none; cursor:crosshair; }
  aside { display:flex; flex-direction:column; gap:12px; }
  .swatches { display:flex; gap:10px; }
  button { border:1px solid var(--line); background:#fff; border-radius:12px; padding:10px 12px; font:inherit; cursor:pointer; }
  button.primary { background: var(--clay); color:#fff; border-color: var(--clay); }
  .swatch { width:34px; height:34px; border-radius:50%; border:2px solid transparent; padding:0; }
  .swatch.active { border-color: var(--ink); }
  .hint { font-size:13px; color:#7A6A5C; line-height:1.5; }
</style>
</head>
<body>
<header><h1>Pixel Board</h1><span class="hint">OpenWork palette canvas</span></header>
<main>
  <canvas id="board" width="960" height="720"></canvas>
  <aside>
    <strong>Color</strong>
    <div class="swatches" id="swatches"></div>
    <strong>Brush</strong>
    <input id="size" type="range" min="2" max="36" value="10">
    <button id="undo">Undo</button>
    <button id="clear">Clear</button>
    <button id="save" class="primary">Save PNG</button>
    <p class="hint">Draw with the mouse, pen or touch. S save, Z undo, C clear.</p>
  </aside>
</main>
<script>
const colors = ["#B4553A", "#D3913C", "#5B7A52", "#241C16", "#FBF7F2"];
const canvas = document.getElementById("board");
const ctx = canvas.getContext("2d");
ctx.fillStyle = "#FFFFFF"; ctx.fillRect(0, 0, canvas.width, canvas.height);
let color = colors[0], size = 10, drawing = false, history = [];
function snapshot() { history.push(ctx.getImageData(0, 0, canvas.width, canvas.height)); if (history.length > 20) history.shift(); }
const swatches = document.getElementById("swatches");
colors.forEach((value, index) => {
  const b = document.createElement("button");
  b.className = "swatch" + (index === 0 ? " active" : "");
  b.style.background = value; b.title = value;
  b.onclick = () => { color = value; document.querySelectorAll(".swatch").forEach(s => s.classList.remove("active")); b.classList.add("active"); };
  swatches.appendChild(b);
});
document.getElementById("size").oninput = (e) => { size = Number(e.target.value); };
function pos(e) {
  const rect = canvas.getBoundingClientRect();
  return { x: (e.clientX - rect.left) * canvas.width / rect.width, y: (e.clientY - rect.top) * canvas.height / rect.height };
}
canvas.addEventListener("pointerdown", (e) => { snapshot(); drawing = true; canvas.setPointerCapture(e.pointerId); const p = pos(e); ctx.fillStyle = color; ctx.beginPath(); ctx.arc(p.x, p.y, size / 2, 0, Math.PI * 2); ctx.fill(); });
canvas.addEventListener("pointermove", (e) => { if (!drawing) return; const p = pos(e); ctx.fillStyle = color; ctx.beginPath(); ctx.arc(p.x, p.y, size / 2, 0, Math.PI * 2); ctx.fill(); });
canvas.addEventListener("pointerup", () => { drawing = false; });
function undo() { const img = history.pop(); if (img) ctx.putImageData(img, 0, 0); }
function clear() { snapshot(); ctx.fillStyle = "#FFFFFF"; ctx.fillRect(0, 0, canvas.width, canvas.height); }
function save() { const a = document.createElement("a"); a.download = "pixel-board.png"; a.href = canvas.toDataURL("image/png"); a.click(); }
document.getElementById("undo").onclick = undo;
document.getElementById("clear").onclick = clear;
document.getElementById("save").onclick = save;
window.addEventListener("keydown", (e) => { if (e.key === "z" || e.key === "Z") undo(); if (e.key === "c" || e.key === "C") clear(); if (e.key === "s" || e.key === "S") save(); });
</script>
</body>
</html>`;

const server = http.createServer((req, res) => {
  if (req.url === "/" || req.url === "/index.html") {
    res.writeHead(200, { "Content-Type": "text/html; charset=utf-8" });
    res.end(PAGE);
    return;
  }
  res.writeHead(404, { "Content-Type": "text/plain; charset=utf-8" });
  res.end("Not found");
});

server.listen(PORT, "127.0.0.1", () => {
  console.log("Pixel Board is ready: http://127.0.0.1:" + PORT);
  console.log("Open the URL in a browser. Press Ctrl+C to stop.");
});
