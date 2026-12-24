/**
 * Gemini Sidecar Icon Generator (Zero dependencies, pure Node.js)
 *
 * Design Concept:
 * - Outer Silhouette: Full Circle (R = 0.92, representing the Sidecar Ring / Dock)
 * - Inner Negative-Space Cutout (Alpha = 0): Exact C1-continuous geometric complement of
 *   Google Gemini's 2025/2026 4-pointed concave spark (tapered V-tips with rounded caps
 *   and deep concave arcs), interlocking 1:1 with the Gemini diamond.
 * - Directional Color Alignment (1:1 correspondence with official Google Gemini 4-color icon):
 *   - Top (12 o'clock):   Google Red    (#F23E34 / #EA4335)
 *   - Left (9 o'clock):   Google Yellow (#FFBC00 / #FBBC04)
 *   - Bottom (6 o'clock): Google Green  (#1CB054 / #34A853)
 *   - Right (3 o'clock, spanning TR & BR lobes): Google Gemini Blue (#2B80FF / #4285F4)
 */
import fs from "node:fs";
import path from "node:path";
import zlib from "node:zlib";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const ROOT_DIR = path.resolve(__dirname, "..");
const ICONS_DIR = path.join(ROOT_DIR, "src-tauri", "icons");
const PUBLIC_DIR = path.join(ROOT_DIR, "public");

fs.mkdirSync(ICONS_DIR, { recursive: true });
fs.mkdirSync(PUBLIC_DIR, { recursive: true });

// Angular color stops aligned 1:1 with official Google Gemini 2025/2026 4-color palette
const COLOR_STOPS = [
  { deg: -180, rgb: [255, 188, 0] },   // 9:00 Left: Google Yellow
  { deg: -138, rgb: [255, 114, 34] },  // 10:25 Top-Left Lobe: Warm Coral-Orange
  { deg: -94,  rgb: [242, 62, 52] },   // 11:52 Top: Google Red
  { deg: -68,  rgb: [130, 106, 248] }, // 12:44 Iris Bridge (clean Red <-> Blue transition)
  { deg: -42,  rgb: [49, 134, 255] },  // 1:35 Top-Right Lobe: Gemini Blue
  { deg: 0,    rgb: [43, 128, 255] },  // 3:00 Right: Gemini Blue
  { deg: 40,   rgb: [43, 138, 252] },  // 4:20 Bottom-Right Lobe: Gemini Blue
  { deg: 68,   rgb: [24, 174, 132] },  // 5:16 Aqua-Emerald Bridge
  { deg: 94,   rgb: [28, 176, 84] },   // 6:08 Bottom: Google Green
  { deg: 138,  rgb: [132, 202, 34] },  // 7:36 Bottom-Left Lobe: Spring Lime-Gold
  { deg: 180,  rgb: [255, 188, 0] },   // 9:00 Wrap to Left: Google Yellow
];

function sampleGeminiColor(x, y) {
  const deg = (Math.atan2(y, x) * 180) / Math.PI;
  for (let i = 0; i < COLOR_STOPS.length - 1; i++) {
    const a = COLOR_STOPS[i];
    const b = COLOR_STOPS[i + 1];
    if (deg >= a.deg && deg <= b.deg) {
      const tRaw = (deg - a.deg) / (b.deg - a.deg);
      const t = tRaw * tRaw * (3 - 2 * tRaw);
      return [
        a.rgb[0] + (b.rgb[0] - a.rgb[0]) * t,
        a.rgb[1] + (b.rgb[1] - a.rgb[1]) * t,
        a.rgb[2] + (b.rgb[2] - a.rgb[2]) * t,
      ];
    }
  }
  return [43, 128, 255];
}

function cubicPt(p0, p1, p2, p3, t) {
  const mt = 1 - t;
  return [
    mt * mt * mt * p0[0] + 3 * mt * mt * t * p1[0] + 3 * mt * t * t * p2[0] + t * t * t * p3[0],
    mt * mt * mt * p0[1] + 3 * mt * mt * t * p1[1] + 3 * mt * t * t * p2[1] + t * t * t * p3[1],
  ];
}

/**
 * Build C1-tangent-continuous cubic Bezier contour of the Google Gemini 4-point spark
 * in normalized [-1, 1]^2 coordinates.
 */
function buildSparkContour(stepsPerCurve = 56) {
  const rt = 0.76;
  const ts = 0.722;
  const tw = 0.021;
  const sidePull = 0.335;
  const slope = (0.65 * tw) / (rt - ts);
  const ctrlPrimary = ts - sidePull;
  const ctrlSecondary = tw + sidePull * slope;

  const curves = [
    // Top-Right concave side
    [[tw, -ts], [ctrlSecondary, -ctrlPrimary], [ctrlPrimary, -ctrlSecondary], [ts, -tw]],
    // Right rounded tip
    [[ts, -tw], [rt, -tw * 0.35], [rt, tw * 0.35], [ts, tw]],
    // Bottom-Right concave side
    [[ts, tw], [ctrlPrimary, ctrlSecondary], [ctrlSecondary, ctrlPrimary], [tw, ts]],
    // Bottom rounded tip
    [[tw, ts], [tw * 0.35, rt], [-tw * 0.35, rt], [-tw, ts]],
    // Bottom-Left concave side
    [[-tw, ts], [-ctrlSecondary, ctrlPrimary], [-ctrlPrimary, ctrlSecondary], [-ts, tw]],
    // Left rounded tip
    [[-ts, tw], [-rt, tw * 0.35], [-rt, -tw * 0.35], [-ts, -tw]],
    // Top-Left concave side
    [[-ts, -tw], [-ctrlPrimary, -ctrlSecondary], [-ctrlSecondary, -ctrlPrimary], [-tw, -ts]],
    // Top rounded tip
    [[-tw, -ts], [-tw * 0.35, -rt], [tw * 0.35, -rt], [tw, -ts]],
  ];

  const pts = [];
  for (const [p0, p1, p2, p3] of curves) {
    const n = Math.hypot(p3[0] - p0[0], p3[1] - p0[1]) < 0.2 ? 16 : stepsPerCurve;
    for (let i = 0; i < n; i++) {
      pts.push(cubicPt(p0, p1, p2, p3, i / n));
    }
  }
  return { pts, curves };
}

const { pts: SPARK_POLY, curves: SPARK_CURVES } = buildSparkContour(56);
const R_OUTER = 0.92;

function sparkSignedDistance(x, y) {
  let inside = false;
  let minD2 = Infinity;
  const n = SPARK_POLY.length;
  for (let i = 0, j = n - 1; i < n; j = i++) {
    const xi = SPARK_POLY[i][0];
    const yi = SPARK_POLY[i][1];
    const xj = SPARK_POLY[j][0];
    const yj = SPARK_POLY[j][1];
    if (yi > y !== yj > y && x < ((xj - xi) * (y - yi)) / (yj - yi) + xi) {
      inside = !inside;
    }
    const vx = xi - xj;
    const vy = yi - yj;
    const wx = x - xj;
    const wy = y - yj;
    const len2 = vx * vx + vy * vy;
    let t = len2 > 0 ? (wx * vx + wy * vy) / len2 : 0;
    t = Math.max(0, Math.min(1, t));
    const dx = x - (xj + t * vx);
    const dy = y - (yj + t * vy);
    const d2 = dx * dx + dy * dy;
    if (d2 < minD2) minD2 = d2;
  }
  const d = Math.sqrt(minD2);
  return inside ? -d : d;
}

/**
 * Render RGBA buffer using exact analytical Euclidean SDF anti-aliasing.
 */
function renderIconRgba(size) {
  const pxScale = 2.0 / size;
  const aa = pxScale * 0.72;
  const buf = Buffer.alloc(size * size * 4);

  for (let py = 0; py < size; py++) {
    const ny = ((py + 0.5) / size) * 2 - 1;
    for (let px = 0; px < size; px++) {
      const nx = ((px + 0.5) / size) * 2 - 1;
      const dCircle = Math.hypot(nx, ny) - R_OUTER;
      const dSpark = sparkSignedDistance(nx, ny);
      const sd = Math.max(dCircle, -dSpark);

      if (sd < aa) {
        const cov = Math.max(0, Math.min(1, 0.5 - sd / (2 * aa)));
        let [cr, cg, cb] = sampleGeminiColor(nx, ny);

        const radialT = Math.max(0, Math.min(1, (R_OUTER - Math.hypot(nx, ny)) / 0.55));
        const hl = radialT * 0.08;
        cr = cr + (255 - cr) * hl;
        cg = cg + (255 - cg) * hl;
        cb = cb + (255 - cb) * hl;

        const idx = (py * size + px) * 4;
        buf[idx] = Math.min(255, Math.round(cr));
        buf[idx + 1] = Math.min(255, Math.round(cg));
        buf[idx + 2] = Math.min(255, Math.round(cb));
        buf[idx + 3] = Math.round(cov * 255);
      }
    }
  }
  return buf;
}

// Minimal CRC32 + PNG + ICO encoders
const CRC_TABLE = new Uint32Array(256);
for (let n = 0; n < 256; n++) {
  let c = n;
  for (let k = 0; k < 8; k++) {
    c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
  }
  CRC_TABLE[n] = c >>> 0;
}

function crc32(buf) {
  let c = 0xffffffff;
  for (let i = 0; i < buf.length; i++) {
    c = CRC_TABLE[(c ^ buf[i]) & 0xff] ^ (c >>> 8);
  }
  return (c ^ 0xffffffff) >>> 0;
}

function pngChunk(type, data) {
  const typeBuf = Buffer.from(type, "ascii");
  const lenBuf = Buffer.alloc(4);
  lenBuf.writeUInt32BE(data.length, 0);
  const body = Buffer.concat([typeBuf, data]);
  const crcBuf = Buffer.alloc(4);
  crcBuf.writeUInt32BE(crc32(body), 0);
  return Buffer.concat([lenBuf, body, crcBuf]);
}

function encodePng(width, height, rgba) {
  const raw = Buffer.alloc(height * (1 + width * 4));
  for (let y = 0; y < height; y++) {
    const rowStart = y * (1 + width * 4);
    raw[rowStart] = 0;
    rgba.copy(raw, rowStart + 1, y * width * 4, (y + 1) * width * 4);
  }
  const compressed = zlib.deflateSync(raw, { level: 9 });

  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(width, 0);
  ihdr.writeUInt32BE(height, 4);
  ihdr[8] = 8;
  ihdr[9] = 6;

  return Buffer.concat([
    Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]),
    pngChunk("IHDR", ihdr),
    pngChunk("IDAT", compressed),
    pngChunk("IEND", Buffer.alloc(0)),
  ]);
}

function encodeIco(pngEntries) {
  const count = pngEntries.length;
  const header = Buffer.alloc(6);
  header.writeUInt16LE(0, 0);
  header.writeUInt16LE(1, 2);
  header.writeUInt16LE(count, 4);

  const dirEntries = [];
  let offset = 6 + count * 16;

  for (const item of pngEntries) {
    const dir = Buffer.alloc(16);
    dir[0] = item.size >= 256 ? 0 : item.size;
    dir[1] = item.size >= 256 ? 0 : item.size;
    dir[2] = 0;
    dir[3] = 0;
    dir.writeUInt16LE(1, 4);
    dir.writeUInt16LE(32, 6);
    dir.writeUInt32LE(item.png.length, 8);
    dir.writeUInt32LE(offset, 12);
    dirEntries.push(dir);
    offset += item.png.length;
  }

  return Buffer.concat([header, ...dirEntries, ...pngEntries.map((e) => e.png)]);
}

function toSvgCoord(normVal) {
  return Number((128 + normVal * 128).toFixed(2));
}

function buildHollowCompoundSvgPath() {
  const rSvg = Number((R_OUTER * 128).toFixed(2)); // 117.76
  const topY = Number((128 - rSvg).toFixed(2));    // 10.24
  const botY = Number((128 + rSvg).toFixed(2));    // 245.76
  const circlePath = `M 128 ${topY} A ${rSvg} ${rSvg} 0 1 1 128 ${botY} A ${rSvg} ${rSvg} 0 1 1 128 ${topY} Z`;

  const [firstCurve] = SPARK_CURVES;
  let sparkPath = `M ${toSvgCoord(firstCurve[0][0])} ${toSvgCoord(firstCurve[0][1])}`;
  for (const [, p1, p2, p3] of SPARK_CURVES) {
    sparkPath += ` C ${toSvgCoord(p1[0])} ${toSvgCoord(p1[1])}, ${toSvgCoord(p2[0])} ${toSvgCoord(p2[1])}, ${toSvgCoord(p3[0])} ${toSvgCoord(p3[1])}`;
  }
  sparkPath += " Z";

  return `${circlePath} ${sparkPath}`;
}

const sizes = [16, 32, 48, 128, 256, 512];
const generatedPngs = new Map();

for (const sz of sizes) {
  const rgba = renderIconRgba(sz);
  generatedPngs.set(sz, encodePng(sz, sz, rgba));
}

fs.writeFileSync(path.join(ICONS_DIR, "32x32.png"), generatedPngs.get(32));
fs.writeFileSync(path.join(ICONS_DIR, "128x128.png"), generatedPngs.get(128));
fs.writeFileSync(path.join(ICONS_DIR, "128x128@2x.png"), generatedPngs.get(256));
fs.writeFileSync(path.join(ICONS_DIR, "icon.png"), generatedPngs.get(512));

const icoBuf = encodeIco([
  { size: 16, png: generatedPngs.get(16) },
  { size: 32, png: generatedPngs.get(32) },
  { size: 48, png: generatedPngs.get(48) },
  { size: 256, png: generatedPngs.get(256) },
]);
fs.writeFileSync(path.join(ICONS_DIR, "icon.ico"), icoBuf);

const compoundPath = buildHollowCompoundSvgPath();
const svgContent = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256" width="256" height="256">
  <defs>
    <clipPath id="gsc-hollow-gemini">
      <path fill-rule="evenodd" clip-rule="evenodd" d="${compoundPath}" />
    </clipPath>
    <radialGradient id="gsc-yellow" cx="6%" cy="50%" r="54%">
      <stop offset="0%" stop-color="#FFBC00" />
      <stop offset="55%" stop-color="#FFBC00" stop-opacity="0.72" />
      <stop offset="100%" stop-color="#FFBC00" stop-opacity="0" />
    </radialGradient>
    <radialGradient id="gsc-orange" cx="18%" cy="20%" r="48%">
      <stop offset="0%" stop-color="#FF7222" />
      <stop offset="100%" stop-color="#FF7222" stop-opacity="0" />
    </radialGradient>
    <radialGradient id="gsc-red" cx="44%" cy="6%" r="52%">
      <stop offset="0%" stop-color="#F23E34" />
      <stop offset="52%" stop-color="#F23E34" stop-opacity="0.78" />
      <stop offset="100%" stop-color="#F23E34" stop-opacity="0" />
    </radialGradient>
    <radialGradient id="gsc-iris" cx="64%" cy="10%" r="36%">
      <stop offset="0%" stop-color="#826AF8" stop-opacity="0.88" />
      <stop offset="100%" stop-color="#826AF8" stop-opacity="0" />
    </radialGradient>
    <radialGradient id="gsc-lime" cx="18%" cy="80%" r="48%">
      <stop offset="0%" stop-color="#84CA22" />
      <stop offset="100%" stop-color="#84CA22" stop-opacity="0" />
    </radialGradient>
    <radialGradient id="gsc-green" cx="46%" cy="94%" r="54%">
      <stop offset="0%" stop-color="#1CB054" />
      <stop offset="54%" stop-color="#1CB054" stop-opacity="0.8" />
      <stop offset="100%" stop-color="#1CB054" stop-opacity="0" />
    </radialGradient>
    <radialGradient id="gsc-blue" cx="88%" cy="50%" r="68%">
      <stop offset="0%" stop-color="#2B80FF" />
      <stop offset="58%" stop-color="#3186FF" stop-opacity="0.92" />
      <stop offset="100%" stop-color="#3186FF" stop-opacity="0" />
    </radialGradient>
  </defs>
  <g clip-path="url(#gsc-hollow-gemini)">
    <rect width="256" height="256" fill="#3186FF" />
    <rect width="256" height="256" fill="url(#gsc-orange)" />
    <rect width="256" height="256" fill="url(#gsc-lime)" />
    <rect width="256" height="256" fill="url(#gsc-yellow)" />
    <rect width="256" height="256" fill="url(#gsc-green)" />
    <rect width="256" height="256" fill="url(#gsc-iris)" />
    <rect width="256" height="256" fill="url(#gsc-red)" />
    <rect width="256" height="256" fill="url(#gsc-blue)" />
  </g>
</svg>
`;

fs.writeFileSync(path.join(PUBLIC_DIR, "icon.svg"), svgContent, "utf8");
fs.writeFileSync(path.join(ICONS_DIR, "icon.svg"), svgContent, "utf8");

console.log("Generated C1 Gemini-complement icons:", fs.readdirSync(ICONS_DIR));
