import { mkdirSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = resolve(fileURLToPath(new URL('..', import.meta.url)));
const outDir = resolve(root, 'src-tauri/installer-theme');
const S = 4;

const C = {
  bg: [238, 244, 255],
  white: [255, 255, 255],
  primary: [62, 139, 255],
  solid: [37, 99, 235],
};

class Canvas {
  constructor(width, height, bg) {
    this.w = width;
    this.h = height;
    this.data = new Uint8Array(width * height * 3);
    for (let i = 0; i < width * height; i++) {
      this.data[i * 3] = bg[0];
      this.data[i * 3 + 1] = bg[1];
      this.data[i * 3 + 2] = bg[2];
    }
  }

  blend(x, y, color, alpha) {
    if (x < 0 || y < 0 || x >= this.w || y >= this.h || alpha <= 0) return;
    const a = Math.min(1, alpha);
    const i = (y * this.w + x) * 3;
    this.data[i] = Math.round(this.data[i] * (1 - a) + color[0] * a);
    this.data[i + 1] = Math.round(this.data[i + 1] * (1 - a) + color[1] * a);
    this.data[i + 2] = Math.round(this.data[i + 2] * (1 - a) + color[2] * a);
  }

  rect(x, y, w, h, color, opacity = 1) {
    const x0 = Math.max(0, Math.round(x));
    const y0 = Math.max(0, Math.round(y));
    const x1 = Math.min(this.w, Math.round(x + w));
    const y1 = Math.min(this.h, Math.round(y + h));
    for (let py = y0; py < y1; py++) {
      for (let px = x0; px < x1; px++) this.blend(px, py, color, opacity);
    }
  }

  capsule(x1, y1, x2, y2, radius, color, opacity = 1) {
    const minX = Math.max(0, Math.floor(Math.min(x1, x2) - radius - 2));
    const maxX = Math.min(this.w - 1, Math.ceil(Math.max(x1, x2) + radius + 2));
    const minY = Math.max(0, Math.floor(Math.min(y1, y2) - radius - 2));
    const maxY = Math.min(this.h - 1, Math.ceil(Math.max(y1, y2) + radius + 2));
    const dx = x2 - x1;
    const dy = y2 - y1;
    const len2 = dx * dx + dy * dy;
    for (let py = minY; py <= maxY; py++) {
      for (let px = minX; px <= maxX; px++) {
        const t = len2 === 0 ? 0 : Math.max(0, Math.min(1, ((px - x1) * dx + (py - y1) * dy) / len2));
        const ex = px - (x1 + t * dx);
        const ey = py - (y1 + t * dy);
        const d = Math.hypot(ex, ey) - radius;
        const cover = Math.max(0, Math.min(1, 0.5 - d));
        if (cover > 0) this.blend(px, py, color, cover * opacity);
      }
    }
  }

  polyline(points, width, color, opacity = 1) {
    const r = width / 2;
    for (let i = 1; i < points.length; i++) {
      const [x1, y1] = points[i - 1];
      const [x2, y2] = points[i];
      this.capsule(x1, y1, x2, y2, r, color, opacity);
    }
  }

  roundRect(x, y, w, h, r, color, strokeWidth = 0, opacity = 1) {
    const minX = Math.max(0, Math.floor(x - 2));
    const maxX = Math.min(this.w - 1, Math.ceil(x + w + 2));
    const minY = Math.max(0, Math.floor(y - 2));
    const maxY = Math.min(this.h - 1, Math.ceil(y + h + 2));
    for (let py = minY; py <= maxY; py++) {
      for (let px = minX; px <= maxX; px++) {
        const cx = Math.max(x + r, Math.min(px + 0.5, x + w - r));
        const cy = Math.max(y + r, Math.min(py + 0.5, y + h - r));
        const corner = Math.hypot(Math.max(x + r - (px + 0.5), 0, (px + 0.5) - (x + w - r)),
          Math.max(y + r - (py + 0.5), 0, (py + 0.5) - (y + h - r)));
        const inside = Math.hypot(px + 0.5 - cx, py + 0.5 - cy);
        const d = (corner > 0 ? corner : inside) - r;
        const sdf = strokeWidth > 0 ? Math.abs(d) - strokeWidth / 2 : d;
        const cover = Math.max(0, Math.min(1, 0.5 - sdf));
        if (cover > 0) this.blend(px, py, color, cover * opacity);
      }
    }
  }

  toBmp() {
    const rowBytes = Math.ceil((this.w * 3) / 4) * 4;
    const imageSize = rowBytes * this.h;
    const buf = Buffer.alloc(54 + imageSize);
    buf.write('BM', 0, 'ascii');
    buf.writeUInt32LE(54 + imageSize, 2);
    buf.writeUInt32LE(54, 10);
    buf.writeUInt32LE(40, 14);
    buf.writeInt32LE(this.w, 18);
    buf.writeInt32LE(this.h, 22);
    buf.writeUInt16LE(1, 26);
    buf.writeUInt16LE(24, 28);
    buf.writeUInt32LE(0, 30);
    buf.writeUInt32LE(imageSize, 34);
    buf.writeInt32LE(2835, 38);
    buf.writeInt32LE(2835, 42);
    for (let py = 0; py < this.h; py++) {
      const srcRow = (this.h - 1 - py) * this.w * 3;
      const dstRow = 54 + py * rowBytes;
      for (let px = 0; px < this.w; px++) {
        const s = srcRow + px * 3;
        const d = dstRow + px * 3;
        buf[d] = this.data[s + 2];
        buf[d + 1] = this.data[s + 1];
        buf[d + 2] = this.data[s];
      }
    }
    return buf;
  }
}

function bezier(p0, p1, p2, p3, steps = 36) {
  const pts = [];
  for (let i = 0; i <= steps; i++) {
    const t = i / steps;
    const u = 1 - t;
    pts.push([
      u * u * u * p0[0] + 3 * u * u * t * p1[0] + 3 * u * t * t * p2[0] + t * t * t * p3[0],
      u * u * u * p0[1] + 3 * u * u * t * p1[1] + 3 * u * t * t * p2[1] + t * t * t * p3[1],
    ]);
  }
  return pts;
}

function drawReadFlowMark(canvas, ox, oy, size, color) {
  const u = size / 64;
  const arc1 = bezier([32, 14], [21, 14], [14, 23], [14, 32], 28);
  const arc2 = bezier([14, 32], [14, 41], [21, 50], [32, 50], 28);
  const arc = [...arc1, ...arc2].map(([x, y]) => [ox + x * u, oy + y * u]);
  canvas.polyline(arc, 6 * u, color);
  canvas.polyline([
    [ox + 40 * u, oy + 27 * u],
    [ox + 32 * u, oy + 34 * u],
    [ox + 40 * u, oy + 41 * u],
  ], 6 * u, color);
}

function buildSidebar() {
  const c = new Canvas(164 * S, 314 * S, C.bg);
  c.rect(0, 0, 3 * S, 314 * S, C.primary);
  drawReadFlowMark(c, 50 * S, 40 * S, 64 * S, C.primary);

  const lines = [
    [38, 148, 78, 0.28],
    [38, 164, 100, 0.42],
    [38, 180, 62, 0.28],
    [38, 196, 88, 0.72],
  ];
  for (const [x, y, w, a] of lines) {
    c.capsule(x * S, y * S, (x + w) * S, y * S, 1.5 * S, C.primary, a);
  }
  c.capsule(38 * S, 222 * S, 126 * S, 222 * S, 0.6 * S, C.primary, 0.22);
  c.roundRect(54 * S, 240 * S, 56 * S, 40 * S, 8 * S, C.primary, 2.4 * S, 0.55);
  c.polyline([
    [68 * S, 260 * S],
    [76 * S, 268 * S],
    [96 * S, 250 * S],
  ], 3.4 * S, C.solid);
  return c.toBmp();
}

function buildHeader() {
  const c = new Canvas(150 * S, 57 * S, C.white);
  c.rect(0, 0, 3 * S, 57 * S, C.primary);
  return c.toBmp();
}

mkdirSync(outDir, { recursive: true });
const sidebar = buildSidebar();
const header = buildHeader();
writeFileSync(resolve(outDir, 'sidebar.bmp'), sidebar);
writeFileSync(resolve(outDir, 'header.bmp'), header);
console.log(`sidebar.bmp ${sidebar.readUInt32LE(18)}x${sidebar.readUInt32LE(22)} 24bpp ${sidebar.length} bytes`);
console.log(`header.bmp  ${header.readUInt32LE(18)}x${header.readUInt32LE(22)} 24bpp ${header.length} bytes`);
