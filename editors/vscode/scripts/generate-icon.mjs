// Generates icon.png (128x128) from text source, with no dependencies.
//
// The Marketplace icon is a binary file, which does not travel well through
// every contribution path, so the repository keeps this generator instead of
// the PNG: `npm run generate-icon` recreates it, and `vscode:prepublish`
// runs it automatically before `vsce package`.
//
// Design (brand clay / honey / olive / paper, matching images/activity.svg):
// a rounded clay square with a diagonal gradient, a paper "C" arc, a honey
// four-point sparkle at the top right, and an olive dot at the bottom left.
// Rendering is supersampled 4x for antialiasing; the PNG is encoded by hand
// with Node's built-in zlib.

import { deflateSync } from "node:zlib";
import { writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const SIZE = 128;
const SS = 4; // supersampling factor per axis

const CLAY_LIGHT = [198, 104, 74];
const CLAY_DARK = [156, 69, 47];
const PAPER = [251, 247, 242];
const HONEY = [237, 178, 95];
const OLIVE = [111, 125, 79];

function lerp(a, b, t) {
  return a.map((v, i) => Math.round(v + (b[i] - v) * t));
}

// Rounded rectangle covering [2, 126] with corner radius 28.
function inRoundedSquare(x, y) {
  const lo = 2;
  const hi = SIZE - 2;
  const r = 28;
  if (x < lo || x > hi || y < lo || y > hi) return false;
  const cx = Math.min(Math.max(x, lo + r), hi - r);
  const cy = Math.min(Math.max(y, lo + r), hi - r);
  return (x - cx) ** 2 + (y - cy) ** 2 <= r * r;
}

// Paper "C": an arc stroke with round caps and a gap on the right.
function inArc(x, y) {
  const cx = 60;
  const cy = 66;
  const radius = 34;
  const halfStroke = 7.5;
  const gapHalfAngle = (40 * Math.PI) / 180;
  const dx = x - cx;
  const dy = y - cy;
  const dist = Math.hypot(dx, dy);
  const angle = Math.atan2(dy, dx);
  if (Math.abs(dist - radius) <= halfStroke && Math.abs(angle) >= gapHalfAngle) {
    return true;
  }
  // Round caps at the two arc ends.
  for (const sign of [-1, 1]) {
    const ex = cx + radius * Math.cos(sign * gapHalfAngle);
    const ey = cy + radius * Math.sin(sign * gapHalfAngle);
    if (Math.hypot(x - ex, y - ey) <= halfStroke) return true;
  }
  return false;
}

// Honey sparkle: a concave four-point star.
function inSparkle(x, y) {
  const cx = 102;
  const cy = 28;
  const r = 22;
  const dx = Math.abs(x - cx) / r;
  const dy = Math.abs(y - cy) / r;
  return dx ** 0.55 + dy ** 0.55 <= 1;
}

function inDot(x, y) {
  return Math.hypot(x - 36, y - 99) <= 10;
}

// Topmost shape wins; returns [r, g, b, a] or null for transparent.
function sample(x, y) {
  if (inSparkle(x, y)) return [...HONEY, 255];
  if (inDot(x, y)) return [...OLIVE, 255];
  if (inArc(x, y)) return [...PAPER, 255];
  if (inRoundedSquare(x, y)) {
    const t = (x + y) / (2 * SIZE);
    return [...lerp(CLAY_LIGHT, CLAY_DARK, t), 255];
  }
  return null;
}

function render() {
  const rgba = Buffer.alloc(SIZE * SIZE * 4);
  for (let y = 0; y < SIZE; y++) {
    for (let x = 0; x < SIZE; x++) {
      let r = 0;
      let g = 0;
      let b = 0;
      let a = 0;
      for (let sy = 0; sy < SS; sy++) {
        for (let sx = 0; sx < SS; sx++) {
          const px = x + (sx + 0.5) / SS;
          const py = y + (sy + 0.5) / SS;
          const color = sample(px, py);
          if (color) {
            // Premultiply by alpha so edges blend against transparency.
            const alpha = color[3] / 255;
            r += color[0] * alpha;
            g += color[1] * alpha;
            b += color[2] * alpha;
            a += color[3];
          }
        }
      }
      const n = SS * SS;
      const i = (y * SIZE + x) * 4;
      const alpha = a / n;
      if (alpha > 0) {
        const scale = 255 / alpha;
        rgba[i] = Math.min(255, Math.round((r / n) * scale));
        rgba[i + 1] = Math.min(255, Math.round((g / n) * scale));
        rgba[i + 2] = Math.min(255, Math.round((b / n) * scale));
        rgba[i + 3] = Math.round(alpha);
      }
    }
  }
  return rgba;
}

// Minimal PNG encoder (8-bit RGBA, filter 0 per scanline).
const CRC_TABLE = (() => {
  const table = new Int32Array(256);
  for (let n = 0; n < 256; n++) {
    let c = n;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    table[n] = c;
  }
  return table;
})();

function crc32(buffer) {
  let c = 0xffffffff;
  for (const byte of buffer) c = CRC_TABLE[(c ^ byte) & 0xff] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}

function chunk(type, data) {
  const length = Buffer.alloc(4);
  length.writeUInt32BE(data.length);
  const body = Buffer.concat([Buffer.from(type, "ascii"), data]);
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(crc32(body));
  return Buffer.concat([length, body, crc]);
}

function encodePng(rgba) {
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(SIZE, 0);
  ihdr.writeUInt32BE(SIZE, 4);
  ihdr[8] = 8; // bit depth
  ihdr[9] = 6; // color type RGBA
  const scanlines = Buffer.alloc(SIZE * (1 + SIZE * 4));
  for (let y = 0; y < SIZE; y++) {
    scanlines[y * (1 + SIZE * 4)] = 0; // filter: none
    rgba.copy(scanlines, y * (1 + SIZE * 4) + 1, y * SIZE * 4, (y + 1) * SIZE * 4);
  }
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk("IHDR", ihdr),
    chunk("IDAT", deflateSync(scanlines, { level: 9 })),
    chunk("IEND", Buffer.alloc(0)),
  ]);
}

const outPath = join(dirname(fileURLToPath(import.meta.url)), "..", "icon.png");
writeFileSync(outPath, encodePng(render()));
console.log(`Wrote ${outPath} (${SIZE}x${SIZE})`);
