// The LibreTune website: one small simulated engine, and the views that watch it.
const $ = id => document.getElementById(id);
const clamp = (v, a, b) => Math.min(b, Math.max(a, v));
const calm = matchMedia('(prefers-reduced-motion:reduce)');

// ---------- The engine ----------
const RPM = [800, 1200, 1700, 2200, 2800, 3400, 4000, 4600, 5200, 5800, 6400, 7000];
const KPA = [20, 28, 36, 44, 52, 60, 68, 76, 84, 90, 95, 100];
const N = 12, HZ = 20, KEEP = 30 * HZ, ENOUGH = 20;
// What the engine really breathes, and a tune that is a few percent off, as a first tune is.
const breathes = (r, l) => 34 + .33 * l + 24 * Math.exp(-(((r - 4700) / 2300) ** 2)) * (.4 + .6 * l / 100);
const REAL = KPA.map(l => RPM.map(r => breathes(r, l)));
const firstTune = () => KPA.map((l, j) => RPM.map((r, i) => +(REAL[j][i] * (1 + .05 * Math.sin(r / 950 + .6) + .035 * Math.cos(l / 13))).toFixed(1)));
let tune = firstTune(), tuneVersion = 0;

// Where a value falls between the bins, as a fraction of a cell index.
const place = (bins, v) => {
  if (v <= bins[0]) return 0;
  for (let i = 1; i < bins.length; i++) if (v <= bins[i]) return i - 1 + (v - bins[i - 1]) / (bins[i] - bins[i - 1]);
  return bins.length - 1;
};
const lookup = (t, x, y) => {
  const i = Math.min(N - 2, Math.floor(x)), j = Math.min(N - 2, Math.floor(y)), a = x - i, b = y - j;
  return (t[j][i] * (1 - a) + t[j][i + 1] * a) * (1 - b) + (t[j + 1][i] * (1 - a) + t[j + 1][i + 1] * a) * b;
};

const ROUTE = [[10, 3], [24, 4], [38, 4], [92, 4.5], [0, 2.2], [16, 3.5], [30, 4], [58, 5], [44, 4], [0, 2], [20, 4], [74, 4.5], [34, 4]];
const e = { tps: 8, want: 8, rpm: 1500, map: 36, afr: 14.7, target: 14.7, x: 2, y: 2, cut: false, moving: 0 };
let self = !calm.matches, leg = 0, legLeft = ROUTE[0][1];
const log = [], marks = [];
let count = 0;

const at = { hits: [], sum: [], used: 0, moving: 0, cut: 0, version: 0 };
function clearAutoTune() {
  at.hits = KPA.map(() => Array(N).fill(0)); at.sum = KPA.map(() => Array(N).fill(0));
  at.used = at.moving = at.cut = 0; at.version++;
}
clearAutoTune();

function step() {
  const dt = 1 / HZ, noise = calm.matches ? 0 : Math.random() - .5;
  if (self) { legLeft -= dt; if (legLeft <= 0) { leg = (leg + 1) % ROUTE.length; legLeft = ROUTE[leg][1]; } e.want = ROUTE[leg][0]; }
  const before = e.tps;
  e.tps += clamp(e.want - e.tps, -7, 6);
  e.moving = Math.abs(e.tps - before) > .8 ? 6 : Math.max(0, e.moving - 1);
  const aim = 850 + 6150 * (e.tps / 100) ** .75;
  e.rpm += (aim - e.rpm) * dt * (aim > e.rpm ? .5 : .75) + noise * 14;
  const load = 100 - 74 * Math.exp(-e.tps / (12 + e.rpm / 7000 * 26));
  e.map += (load - e.map) * .45 + noise * .9;
  e.x = place(RPM, e.rpm); e.y = place(KPA, e.map);
  e.cut = e.tps < 1.5 && e.rpm > 1700;
  e.target = e.map < 66 ? 14.7 : 14.7 - 2.1 * (e.map - 66) / 34;
  const mix = e.cut ? 20 : e.target * lookup(REAL, e.x, e.y) / lookup(tune, e.x, e.y);
  e.afr += (mix - e.afr) * .4 + noise * .07;

  // AutoTune: the same reasons for leaving a sample out as the app has.
  if (e.cut || e.afr > 18) at.cut++;
  else if (e.moving) at.moving++;
  else {
    const i = Math.round(e.x), j = Math.round(e.y);
    at.hits[j][i]++; at.sum[j][i] += mix / e.target; at.used++; at.version++;
  }
  log.push({ n: count++, tps: e.tps, rpm: e.rpm, map: e.map, afr: e.afr, target: e.target, x: e.x, y: e.y, cut: e.cut, moving: !!e.moving });
  if (log.length > KEEP) log.shift();
  while (marks.length && marks[0].n < log[0].n) marks.shift();
}
const proposed = (j, i) => at.hits[j][i] ? tune[j][i] * at.sum[j][i] / at.hits[j][i] : tune[j][i];

// ---------- Drawing ----------
const col = {}, rgb = {};
function readColours() {
  const probe = document.createElement('i'); document.body.append(probe);
  for (const k of ['bg', 'chrome', 'panel', 'raised', 'border', 'strong', 'text', 'muted', 'accent', 'cell', 'line', 'ring', 's1', 's2', 's3', 's6', 'ok',
    ...[0, 1, 2, 3, 4, 5, 6, 7].flatMap(n => ['h' + n, 'd' + n])]) {
    probe.style.color = `var(--${k})`; col[k] = getComputedStyle(probe).color; rgb[k] = (col[k].match(/[\d.]+/g) || [0, 0, 0]).map(Number);
  }
  probe.remove();
  for (const v of views) v.stale = true;
}
const alpha = (k, a) => `rgba(${rgb[k][0]},${rgb[k][1]},${rgb[k][2]},${a})`;
const font = (px, w = 500) => `${w} ${px}px "IBM Plex Mono",ui-monospace,monospace`;

const views = [];
function view(canvas, draw) {
  const v = { canvas, g: canvas.getContext('2d'), w: 0, h: 0, on: true, stale: true, draw };
  new ResizeObserver(() => {
    const d = Math.min(devicePixelRatio || 1, 2); v.w = canvas.clientWidth; v.h = canvas.clientHeight;
    canvas.width = Math.round(v.w * d); canvas.height = Math.round(v.h * d); v.g.setTransform(d, 0, 0, d, 0, 0); v.stale = true; paint(v);
  }).observe(canvas);
  new IntersectionObserver(s => { v.on = s.at(-1).isIntersecting; if (v.on) { v.stale = true; paint(v); } }).observe(canvas);
  views.push(v); return v;
}
const paint = v => { if (v.on && v.w && col.bg) { v.draw(v.g, v.w, v.h, v); v.stale = false; } };

const heat = v => clamp(Math.floor((v - 38) / 6.2), 0, 7);
// A table with its bins, the engine's trail and the cell it is in. `cellAt` gives a cell's text and colours.
function drawTable(g, w, h, v, { side, top, size, cellAt, version, corner }) {
  const cw = (w - side) / N, ch = (h - top) / N, key = version + '|' + w + '|' + h;
  if (v.stale || v.key !== key) {                       // the still part, kept as a picture
    v.key = key; v.still ||= document.createElement('canvas');
    v.still.width = v.canvas.width; v.still.height = v.canvas.height;
    const s = v.still.getContext('2d'), d = v.canvas.width / w; s.setTransform(d, 0, 0, d, 0, 0);
    s.fillStyle = col.chrome; s.fillRect(0, 0, w, h); s.textAlign = 'center'; s.textBaseline = 'middle';
    s.font = font(size - 1, 600); s.fillStyle = col.muted;
    for (let i = 0; i < N; i++) if (cw > 38 || i % 2 === 0) s.fillText(RPM[i], side + (i + .5) * cw, top / 2 + 1);
    for (let j = 0; j < N; j++) s.fillText(KPA[j], side / 2, top + (j + .5) * ch + 1);
    if (corner) { s.font = `400 12px Inter,sans-serif`; s.textAlign = 'right'; s.fillText('RPM', side - 5, 10); s.textAlign = 'left'; s.fillText('kPa', 5, top - 8); s.textAlign = 'center'; }
    for (let j = 0; j < N; j++) for (let i = 0; i < N; i++) {
      const c = cellAt(j, i), x = side + i * cw, y = top + j * ch;
      s.fillStyle = c.fill; s.fillRect(x, y, cw, ch);
      if (c.few) {
        s.save(); s.beginPath(); s.rect(x, y, cw, ch); s.clip(); s.strokeStyle = alpha('text', .17); s.lineWidth = 1; s.beginPath();
        for (let k = -ch; k < cw; k += 6) { s.moveTo(x + k, y + ch); s.lineTo(x + k + ch, y); } s.stroke(); s.restore();
      }
      s.strokeStyle = col.border; s.lineWidth = 1; s.globalAlpha = .75; s.strokeRect(x + .5, y + .5, cw, ch); s.globalAlpha = 1;
      if (cw >= 19) { s.font = font(size, c.strong ? 600 : 500); s.fillStyle = c.few ? col.muted : col.cell; s.fillText(cw > 46 ? c.v.toFixed(1) : Math.round(c.v), x + cw / 2, y + ch / 2 + 1); }
    }
  }
  g.clearRect(0, 0, w, h); g.drawImage(v.still, 0, 0, w, h);
  const px = p => side + (p.x + .5) * cw, py = p => top + (p.y + .5) * ch, tail = log.slice(-70);
  g.save(); g.beginPath(); g.rect(side, top, w - side, h - top); g.clip();
  g.strokeStyle = col.accent; g.lineCap = 'round'; g.lineWidth = Math.max(2.5, cw / 24);
  for (let k = 1; k < tail.length; k++) { g.globalAlpha = (k / tail.length) ** 1.6 * .85; g.beginPath(); g.moveTo(px(tail[k - 1]), py(tail[k - 1])); g.lineTo(px(tail[k]), py(tail[k])); g.stroke(); }
  g.globalAlpha = 1;
  const i = Math.round(e.x), j = Math.round(e.y), c = cellAt(j, i);
  g.strokeStyle = col.ring; g.lineWidth = 2.5; g.strokeRect(side + i * cw + 1, top + j * ch + 1, cw - 1, ch - 1);
  if (cw >= 19) { g.font = font(size, 600); g.textAlign = 'center'; g.textBaseline = 'middle'; g.fillStyle = col.cell; g.lineJoin = 'round'; g.strokeStyle = c.fill; g.lineWidth = 4;
    const t = cw > 46 ? c.v.toFixed(1) : String(Math.round(c.v)), X = side + (i + .5) * cw, Y = top + (j + .5) * ch + 1; g.strokeText(t, X, Y); g.fillText(t, X, Y); }
  g.fillStyle = alpha('accent', .28); g.beginPath(); g.arc(px(e), py(e), 10, 0, 7); g.fill();
  g.fillStyle = col.accent; g.beginPath(); g.arc(px(e), py(e), 5, 0, 7); g.fill();
  g.restore();
}
const plainCell = (j, i) => ({ v: tune[j][i], fill: col['h' + heat(tune[j][i])] });
let snapshot = null;
const freeze = $('freeze');
freeze.addEventListener('click', () => {
  snapshot = snapshot ? null : log.slice();
  freeze.classList.toggle('paused', !!snapshot);
  freeze.title = snapshot ? 'Resume fuel map' : 'Pause fuel map';
  freeze.setAttribute('aria-label', freeze.title);
});

// Each trace covers the same 30 seconds. Use fixed ranges so the scale
// doesn't jump when an extreme reading leaves the chart.
for (const [id, channel, min, max, colour] of [
  ['rpmTrace', 'rpm', 700, 7100, 'accent'],
  ['mapTrace', 'map', 20, 105, 's6'],
  ['afrTrace', 'afr', 11, 20, 's2']
]) {
  view($(id), (g, w, h) => {
    const samples = snapshot || log;
    g.clearRect(0, 0, w, h);
    g.strokeStyle = col[colour]; g.lineWidth = 1.5; g.lineJoin = 'round';
    g.beginPath();
    for (let i = 0; i < samples.length; i += 3) {
      const t = clamp((samples[i][channel] - min) / (max - min), 0, 1);
      g.lineTo(w * i / (samples.length - 1), h - 2 - t * (h - 4));
    }
    g.stroke();
  });
}

let probe = null;
const mapCanvas = $('hero');
mapCanvas.addEventListener('pointermove', ev => {
  if (ev.pointerType === 'mouse') probe = [ev.offsetX, ev.offsetY];
});
mapCanvas.addEventListener('pointerleave', () => { probe = null; });

// Project the demo tune onto an isometric mesh. Cache the surface between edits.
// Hues from GRAPHITE_DAY. The app's surface uses 62% saturation between stops.
const dayHues = [214, 189, 115, 66, 44, 35, 30, 27];
view($('hero'), (g, w, h, v) => {
  const dark = isDark();
  const sample = snapshot?.at(-1) || e;
  const project = (u, t, z) => [w * (.065 + .53 * u + .35 * t), h * (.62 + .275 * u - .185 * t - .48 * z)];
  const point = (u, t) => {
    const z = (lookup(tune, u * (N - 1), t * (N - 1)) - 37) / 54;
    return [...project(u, t, z), z];
  };
  if (v.stale || v.version !== tuneVersion) {
    v.version = tuneVersion;
    v.mesh ||= document.createElement('canvas');
    v.mesh.width = v.canvas.width; v.mesh.height = v.canvas.height;
    const s = v.mesh.getContext('2d'), d = v.mesh.width / w;
    s.scale(d, d);
    const line = (a, b) => {
      s.beginPath(); s.moveTo(a[0], a[1]); s.lineTo(b[0], b[1]); s.stroke();
    };
    s.font = font(w < 450 ? 9 : 11); s.textAlign = 'center'; s.fillStyle = col.muted;
    s.strokeStyle = alpha('muted', .23);
    for (let i = 0; i < N; i++) {
      const t = i / (N - 1);
      line(project(t, 0, 0), project(t, 1, 0));
      line(project(0, t, 0), project(1, t, 0));
      line(project(t, 0, 0), point(t, 0));
      line(project(1, t, 0), point(1, t));
      if (i % 3 === 0) s.fillText(RPM[i], ...project(t, -.065, -.04));
      if (i % 3 === 2) s.fillText(KPA[i], ...project(1.035, t, -.02));
    }
    s.fillText('RPM', ...project(.45, -.15, -.075));
    s.fillText('kPa', ...project(1.12, .5, -.06));
    const steps = w < 450 ? 33 : 44;
    const grid = Array.from({length: steps + 1}, (_, j) =>
      Array.from({length: steps + 1}, (_, i) => point(i / steps, j / steps)));
    for (let j = steps; j > 0; j--) for (let i = 0; i < steps; i++) {
      const corners = [grid[j][i], grid[j][i+1], grid[j-1][i+1], grid[j-1][i]];
      const z = corners.reduce((sum, p) => sum + p[2], 0) / 4;
      s.beginPath();
      for (const [x, y] of corners) s.lineTo(x, y);
      s.closePath();
      if (dark) {
        const hue = clamp(235 - z * 246, 12, 228);
        s.fillStyle = `hsl(${hue} 80% ${16 + 20 * z}%)`;
        s.strokeStyle = `hsl(${hue} 96% ${62 + 6 * z}%)`;
      } else {
        const at = clamp(z, 0, 1) * (dayHues.length - 1);
        const k = Math.floor(at);
        const hue = dayHues[k] + (dayHues[Math.ceil(at)] - dayHues[k]) * (at - k);
        const slope = (corners[1][2] - corners[0][2]) - (corners[3][2] - corners[0][2]);
        s.fillStyle = `hsl(${hue} 62% ${69 + clamp(slope * 150, -8, 8)}%)`;
        s.strokeStyle = alpha('panel', .8);
      }
      s.fill();
      s.lineWidth = w < 450 ? .48 : .8; s.stroke();
    }
    // Keep the vertex positions for picking, so inspecting the map costs
    // no extra projection work and the chart stays aligned at any size.
    v.vertices = grid.flatMap((row, j) => row.map(([x, y], i) => ({
      x, y, u: i / steps * (N - 1), t: j / steps * (N - 1)
    })));
  }
  g.clearRect(0, 0, w, h); g.drawImage(v.mesh, 0, 0, w, h);
  const [x,y] = point(sample.x / (N-1), sample.y / (N-1));
  g.save();
  g.strokeStyle = col.ring; g.fillStyle = dark ? col.ring : col.accent; g.lineWidth = 2;
  g.shadowColor = dark ? '#000' : '#fff'; g.shadowBlur = 5;
  const trail = (snapshot || log).slice(-75);
  for (let i = 1; i < trail.length; i++) {
    const a = trail[i-1], b = trail[i];
    g.globalAlpha = i / trail.length;
    g.beginPath();
    g.moveTo(...point(a.x / (N-1), a.y / (N-1)));
    g.lineTo(...point(b.x / (N-1), b.y / (N-1)));
    g.stroke();
  }
  g.globalAlpha = 1;
  g.beginPath(); g.arc(x, y, 9, 0, Math.PI * 2); g.stroke();
  g.beginPath(); g.arc(x, y, 4, 0, Math.PI * 2); g.fill();
  g.restore();
  // Label the current VE sample, or the nearest vertex under the pointer.
  let selected, distance = 16 ** 2;
  if (probe) for (const vertex of v.vertices) {
    const d = (probe[0] - vertex.x) ** 2 + (probe[1] - vertex.y) ** 2;
    if (d < distance) { distance = d; selected = vertex; }
  }
  const u = selected?.u ?? sample.x, t = selected?.t ?? sample.y;
  const px = selected?.x ?? x, py = selected?.y ?? y;
  const interpolate = (axis, k) => {
    const i = Math.floor(k);
    return Math.round(axis[i] + (axis[Math.ceil(k)] - axis[i]) * (k - i));
  };
  const label = lookup(tune, u, t).toFixed(1) + '% VE';
  const detail = selected ? interpolate(RPM, u) + ' RPM · ' + interpolate(KPA, t) + ' kPa' : '';
  const small = w < 460;
  const bw = selected ? 150 : small ? 76 : 90, bh = selected ? 46 : small ? 23 : 28;
  const bx = clamp(px + 18, 1, w - bw - 1);
  const by = Math.max(2, py - bh - (small ? 20 : 37));
  g.save();
  g.strokeStyle = col.ring; g.lineWidth = 1.25;
  g.beginPath(); g.moveTo(px, py); g.lineTo(px, by + bh / 2);
  g.lineTo(bx + bw / 2, by + bh / 2); g.stroke();
  if (selected) {
    g.beginPath(); g.arc(px, py, 5, 0, 7); g.fillStyle = col.panel; g.fill(); g.stroke();
  }
  g.beginPath(); g.roundRect(bx, by, bw, bh, 5);
  g.fillStyle = col.ring; g.fill();
  g.fillStyle = col.bg; g.font = font(small ? 11 : 13, 600);
  g.textAlign = 'center'; g.textBaseline = 'middle';
  g.fillText(label, bx + bw / 2, by + (selected ? 14 : bh / 2));
  if (detail) { g.font = font(11); g.fillText(detail, bx + bw / 2, by + 32); }
  g.restore();
});

const changeCell = (j, i) => {
  const n = at.hits[j][i]; if (!n) return { v: tune[j][i], fill: col.panel };
  const v = proposed(j, i), pct = (v / tune[j][i] - 1) * 100;
  return { v, few: n < ENOUGH, strong: n >= ENOUGH, fill: col['d' + clamp(Math.floor(pct / 2 + 4), 0, 7)] };
};
view($('auto'), (g, w, h, v) => drawTable(g, w, h, v, { side: w < 560 ? 38 : 52, top: 32, size: w < 560 ? 11 : 13.5, cellAt: changeCell, version: `${tuneVersion}:${at.version >> 2}`, corner: w >= 560 }));

// ---------- The surface ----------
const RAMP = [[79, 134, 207], [92, 198, 214], [96, 205, 110], [205, 205, 84], [222, 146, 72]];
const ramp = t => { const p = clamp(t, 0, .999) * 4, k = Math.floor(p), f = p - k; return RAMP[k].map((c, n) => c + (RAMP[k + 1][n] - c) * f); };
let yaw = Math.PI - .62, pitch = .62, flat = false;
const FINE = 34;
const surf = view($('surf'), (g, w, h, v) => {
  if (flat) return drawTable(g, w, h, v, { side: w < 560 ? 38 : 52, top: 32, size: w < 560 ? 11 : 13.5, cellAt: plainCell, version: 'g' + tuneVersion, corner: w >= 560 });
  v.key = '';
  g.clearRect(0, 0, w, h);
  let S = 1, mid = 0;
  const cy = Math.cos(yaw), sy = Math.sin(yaw), cp = Math.cos(pitch), sp = Math.sin(pitch);
  const spot = (x, y, z) => { // x and y in cells, z in percent
    const a = x / (N - 1) - .5, b = .5 - y / (N - 1), c = (z - 40) / 50 * .46 - .13, X = a * cy - b * sy, Y = a * sy + b * cy;
    const depth = Y * cp - c * sp, k = 2.9 / (2.9 + depth); return [w / 2 + X * S * k, mid - (c * cp + Y * sp) * S * k, depth];
  };
  // Fit the full surface and the live marker. The highest point can be
  // inside the table, so the four corners alone can clip the far ridge.
  let top = Infinity, bottom = -Infinity;
  for (let j = 0; j < N; j++) for (let i = 0; i < N; i++) {
    top = Math.min(top, spot(i, j, tune[j][i] + 13)[1]);
    bottom = Math.max(bottom, spot(i, j, Math.min(40, tune[j][i]))[1]);
  }
  S = Math.min(w * .58, (h - 52) / (bottom - top));
  mid = (h - S * (top + bottom)) / 2;
  const line = (pts, c, lw = 1) => { g.strokeStyle = c; g.lineWidth = lw; g.beginPath(); pts.forEach((p, k) => k ? g.lineTo(p[0], p[1]) : g.moveTo(p[0], p[1])); g.stroke(); };
  const floor = 40, M = N - 1;
  for (let k = 0; k <= M; k += M / 6) { line([spot(k, 0, floor), spot(k, M, floor)], col.border); line([spot(0, k, floor), spot(M, k, floor)], col.border); }
  const q = FINE / M, P = [];
  for (let j = 0; j <= FINE; j++) for (let i = 0; i <= FINE; i++) { const z = lookup(tune, Math.min(i / q, M - 1e-6), Math.min(j / q, M - 1e-6)); P.push([...spot(i / q, j / q, z), z]); }
  const tiles = [];
  for (let j = 0; j < FINE; j++) for (let i = 0; i < FINE; i++) { const a = P[j * (FINE + 1) + i], b = P[j * (FINE + 1) + i + 1], c = P[(j + 1) * (FINE + 1) + i + 1], d = P[(j + 1) * (FINE + 1) + i]; tiles.push([a[2] + c[2], a, b, c, d]); }
  tiles.sort((a, b) => b[0] - a[0]);
  g.lineWidth = .8; g.lineJoin = 'round'; g.strokeStyle = alpha('panel', .75);
  for (const [, a, b, c, d] of tiles) {
    const slope = clamp((b[3] - a[3]) * .035 + (d[3] - a[3]) * .02, -.16, .16), t = ramp((a[3] + c[3] - 82) / 88);
    g.fillStyle = `rgb(${t.map(n => clamp(n * (1 - slope), 0, 255) | 0)})`;
    g.beginPath(); g.moveTo(a[0], a[1]); g.lineTo(b[0], b[1]); g.lineTo(c[0], c[1]); g.lineTo(d[0], d[1]); g.closePath(); g.fill(); g.stroke();
  }
  const on = p => spot(p.x, p.y, lookup(tune, Math.min(p.x, M - 1e-6), Math.min(p.y, M - 1e-6)) + .5), tail = log.slice(-70);
  for (let k = 1; k < tail.length; k++) { g.globalAlpha = k / tail.length; line([on(tail[k - 1]), on(tail[k])], '#fff', 2.5); }
  g.globalAlpha = 1;
  const z = lookup(tune, Math.min(e.x, M - 1e-6), Math.min(e.y, M - 1e-6)), p = on(e), up = spot(e.x, e.y, z + 13);
  line([p, up], col.ring, 2); g.fillStyle = col.ring; g.beginPath(); g.arc(up[0], up[1], 8, 0, 7); g.fill(); g.fillStyle = col.accent; g.beginPath(); g.arc(up[0], up[1], 5, 0, 7); g.fill();
  const labelX = up[0] + 70 > w ? up[0] - 66 : up[0] + 14;
  g.font = font(14, 600); g.textAlign = 'left'; g.textBaseline = 'middle';
  g.fillStyle = col.panel; g.strokeStyle = col.strong; g.lineWidth = 1; g.beginPath(); g.roundRect(labelX, up[1] - 14, 52, 27, 5); g.fill(); g.stroke(); g.fillStyle = col.text; g.fillText(z.toFixed(1), labelX + 8, up[1] + 1);
  // the axes, on the edges nearest to the viewer
  g.font = font(13); g.fillStyle = col.muted; g.textAlign = 'center';
  const near = (a, b) => a[2] < b[2] ? a : b, row = near(spot(5.5, -.9, floor), spot(5.5, M + .9, floor)), sideP = near(spot(-.9, 5.5, floor), spot(M + .9, 5.5, floor));
  g.fillText('RPM', row[0], row[1] + 8); g.fillText('kPa', sideP[0], sideP[1] + 8);
  g.textAlign = 'left'; const read = [['RPM', Math.round(e.rpm)], ['Load', Math.round(e.map) + ' kPa'], ['Value', z.toFixed(1) + ' %']];
  read.forEach(([a, b], k) => { g.fillStyle = col.muted; g.fillText(a, 18, 26 + k * 22); g.fillStyle = col.text; g.fillText(b, 78, 26 + k * 22); });
});
let drag = null;
$('surf').addEventListener('pointerdown', ev => { if (flat) return; drag = [ev.clientX, ev.clientY, yaw, pitch]; $('surf').setPointerCapture(ev.pointerId); });
$('surf').addEventListener('pointermove', ev => { if (!drag) return; yaw = drag[2] + (ev.clientX - drag[0]) * .008; if (ev.pointerType === 'mouse') pitch = clamp(drag[3] + (ev.clientY - drag[1]) * .006, .12, 1.35); paint(surf); });
for (const n of ['pointerup', 'pointercancel']) $('surf').addEventListener(n, () => drag = null);
for (const b of document.querySelectorAll('[data-view]')) b.addEventListener('click', () => {
  flat = b.dataset.view === 'grid'; for (const o of document.querySelectorAll('[data-view]')) o.setAttribute('aria-pressed', o === b);
  b.closest('.wh').querySelector('.state').textContent = flat ? 'The same table' : 'Drag to turn it'; surf.stale = true; paint(surf);
});

// ---------- The log ----------
let hover = null;
const LANES = [
  { size: 1.35, of: [['rpm', 'RPM', 's1', 0, 7500, 0, 'RPM'], ['map', 'MAP', 's2', 0, 110, 0, 'kPa']] },
  { size: 1, of: [['afr', 'AFR', 's3', 11, 20, 1, ''], ['target', 'Target', 'muted', 11, 20, 1, '']] },
  { size: .8, of: [['tps', 'TPS', 's6', 0, 105, 0, '%']] }];
const lanes = view($('lanes'), (g, w, h) => {
  const left = w < 560 ? 42 : 58, foot = 28, W = w - left, all = LANES.reduce((s, l) => s + l.size, 0), first = log.at(-1).n - KEEP + 1, X = n => left + (n - first) / (KEEP - 1) * (W - 8);
  g.fillStyle = col.panel; g.fillRect(0, 0, w, h); g.fillStyle = col.chrome; g.fillRect(0, 0, left, h);
  g.font = font(13); g.textBaseline = 'middle';
  let y = 0; const H = h - foot, pick = hover === null ? log.at(-1) : log[clamp(Math.round((hover - left) / (W - 8) * (KEEP - 1)) + first - log[0].n, 0, log.length - 1)];
  g.lineWidth = 1; g.strokeStyle = col.border;
  for (let s = Math.ceil(first / HZ / 5) * 5; s * HZ <= log.at(-1).n; s += 5) { const x = Math.round(X(s * HZ)) + .5; g.beginPath(); g.moveTo(x, 0); g.lineTo(x, H); g.stroke(); if (s >= 0 && x > left + 16 && x < w - 24) { g.fillStyle = col.muted; g.textAlign = 'center'; g.fillText(`${String(s / 60 | 0).padStart(2, 0)}:${String(s % 60).padStart(2, 0)}`, x, h - foot / 2); } }
  for (const lane of LANES) {
    const lh = H * lane.size / all, [, , , lo, hi, d] = lane.of[0], Y = (v, a, b) => y + lh - 8 - (v - a) / (b - a) * (lh - 50);
    g.strokeStyle = col.border; g.lineWidth = 1; g.beginPath(); g.moveTo(0, Math.round(y + lh) + .5); g.lineTo(w, Math.round(y + lh) + .5); g.stroke();
    g.fillStyle = col.muted; g.textAlign = 'right'; g.fillText(hi === 7500 ? 7000 : hi === 105 ? 100 : hi, left - 8, Y(hi === 7500 ? 7000 : hi === 105 ? 100 : hi, lo, hi)); g.fillText(lo, left - 8, y + lh - 12);
    for (const [k, , c, a, b] of [...lane.of].reverse()) { g.strokeStyle = col[c]; g.lineWidth = 2; g.lineJoin = 'round'; g.setLineDash(k === 'target' ? [5, 4] : []); g.beginPath(); log.forEach((s, n) => { const x = X(s.n), yy = Y(clamp(s[k], a, b), a, b); n ? g.lineTo(x, yy) : g.moveTo(x, yy); }); g.stroke(); g.setLineDash([]); }
    let cx = left + 10; g.textAlign = 'left';
    for (const [k, name, c, , , dp, unit] of lane.of) {
      g.font = '500 14px Inter,sans-serif'; const val = pick[k].toFixed(dp), nameW = g.measureText(name).width, full = nameW + 54 + 34 + (unit ? unit.length * 8 + 10 : 0);
      g.fillStyle = col.raised; g.strokeStyle = col.strong; g.lineWidth = 1; g.beginPath(); g.roundRect(cx + .5, y + 8.5, full, 27, 6); g.fill(); g.stroke();
      g.fillStyle = col[c]; g.beginPath(); g.roundRect(cx + 10, y + 20.5, 14, 3, 1.5); g.fill();
      g.font = '500 14px Inter,sans-serif'; g.fillStyle = col.muted; g.fillText(name, cx + 32, y + 23); g.font = font(14, 600); g.fillStyle = col.text; g.fillText(val, cx + 32 + nameW + 10, y + 23);
      g.font = font(13); g.fillStyle = col.muted; if (unit) g.fillText(unit, cx + 32 + nameW + 10 + 34 + 8, y + 23); cx += full + 10;
    }
    y += lh;
  }
  for (const m of marks) { const x = X(m.n); g.strokeStyle = g.fillStyle = col.s3; g.lineWidth = 1.5; g.beginPath(); g.moveTo(x, 0); g.lineTo(x, H); g.stroke(); const t = `Marker ${m.k}`; g.font = '500 13px Inter,sans-serif'; const mw = g.measureText(t).width + 14, mx = Math.min(x, w - mw - 4); g.fillStyle = col.panel; g.beginPath(); g.roundRect(mx, H - 32, mw, 24, 5); g.fill(); g.stroke(); g.fillStyle = col.text; g.textAlign = 'left'; g.fillText(t, mx + 7, H - 19); }
  if (hover !== null) { g.strokeStyle = col.ring; g.lineWidth = 1; g.beginPath(); g.moveTo(X(pick.n), 0); g.lineTo(X(pick.n), H); g.stroke(); }
});
$('lanes').addEventListener('pointermove', ev => { hover = ev.offsetX; paint(lanes); });
$('lanes').addEventListener('pointerleave', () => { hover = null; paint(lanes); });
let marked = 0; $('mark').addEventListener('click', () => { marks.push({ n: log.at(-1).n, k: ++marked }); paint(lanes); });

// ---------- The engine's own controls ----------
const slider = $('throttle'), set = (id, t) => { const n = $(id); if (n.textContent !== t) n.textContent = t; };
function drivesItself(yes) { self = yes; $('drive').setAttribute('aria-pressed', yes); $('drive').lastElementChild.textContent = yes ? 'Drives itself' : 'Drive it for me'; legLeft = ROUTE[leg][1]; }
slider.addEventListener('input', () => { drivesItself(false); e.want = +slider.value; slider.style.setProperty('--v', slider.value + '%'); });
$('drive').addEventListener('click', () => { drivesItself(!self); if (!self) slider.value = e.want = Math.round(e.tps); });

let told = 0;
function tell() {
  set('tps', Math.round(e.tps) + ' %'); if (self) { slider.value = e.tps; slider.style.setProperty('--v', e.tps + '%'); }
  if (told++ % 3) return;
  const sample = snapshot?.at(-1) || e;
  set('rev', String(Math.round(sample.rpm))); set('load', String(Math.round(sample.map))); set('mix', sample.afr.toFixed(1));
  set('grpm', String(Math.round(e.rpm))); set('gmap', String(Math.round(e.map)));
  set('fnow', e.afr.toFixed(1)); set('ftgt', e.target.toFixed(1)); set('fused', String(at.used)); set('fmov', String(at.moving)); set('fcut', String(at.cut));
  const ready = at.hits.flat().filter(n => n >= ENOUGH).length;
  set('atn', ready ? `Accept ${ready} ${ready === 1 ? 'cell' : 'cells'}` : 'Accept'); $('ataccept').disabled = !ready;
}
let accepted = 0;
$('ataccept').addEventListener('click', () => {
  let n = 0; tune = tune.map((r, j) => r.map((v, i) => at.hits[j][i] >= ENOUGH ? (n++, +proposed(j, i).toFixed(1)) : v));
  accepted += n; tuneVersion++; clearAutoTune(); set('atstate', `${accepted} ${accepted === 1 ? 'cell' : 'cells'} corrected`); told = 0; tell(); views.forEach(paint);
});
$('atreset').addEventListener('click', () => { tune = firstTune(); tuneVersion++; accepted = 0; clearAutoTune(); set('atstate', 'Collecting samples'); told = 0; tell(); views.forEach(paint); });

// ---------- The assistant: answers worked out from the engine above ----------
const offer = { cells: new Map(), version: 0 };       // "row,column" to { v, on }
const spotOf = (j, i) => offer.cells.get(j + ',' + i);
const offered = (j, i) => { const c = spotOf(j, i); return c && c.on ? { v: c.v, fill: alpha('ok', .34), strong: true } : plainCell(j, i); };
view($('aitable'), (g, w, h, v) => drawTable(g, w, h, v, { side: w < 560 ? 38 : 52, top: 32, size: w < 560 ? 11 : 13.5, cellAt: offered, version: `a${tuneVersion}:${offer.version}`, corner: w >= 560 }));

const sum = (a, f) => a.reduce((n, x) => n + f(x), 0), signed = v => (v > 0 ? '+' : '\u2212') + Math.abs(v).toFixed(1) + ' %';
const ANSWERS = {
  fuel() {
    const cells = new Map();
    for (const p of log) if (!p.cut && !p.moving && p.afr < 18) { const k = Math.round(p.y) + ',' + Math.round(p.x); (cells.get(k) || cells.set(k, []).get(k)).push(p.afr / p.target); }
    const off = [...cells].filter(([, a]) => a.length >= 12).map(([k, a]) => { const [j, i] = k.split(',').map(Number); return { j, i, by: (sum(a, x => x) / a.length - 1) * 100 }; }).filter(c => Math.abs(c.by) >= 1).sort((a, b) => Math.abs(b.by) - Math.abs(a.by)).slice(0, 5);
    const read = ['Read VE Table', 'Read AFR Target Table', 'Looked at the log'];
    if (!off.length) return { read, say: 'No cell with enough samples deviated by 1% or more. Try a different throttle position to collect more samples.' };
    const worst = off[0], others = off.length - 1;
    return { read, say: `The largest deviation was at <b>${RPM[worst.i]} rpm and ${KPA[worst.j]} kPa</b>, where the mixture ran ${Math.abs(worst.by).toFixed(1)} % ${worst.by > 0 ? 'leaner' : 'richer'} than its target.${others ? ` ${others} more ${others === 1 ? 'cell is' : 'cells are'} off by over 1 %.` : ''}`, cells: off.map(c => ({ j: c.j, i: c.i, v: +(tune[c.j][c.i] * (1 + c.by / 100)).toFixed(1) })) };
  },
  log() {
    const top = log.reduce((a, b) => b.rpm > a.rpm ? b : a), cuts = log.filter((p, n) => p.cut && !log[n - 1]?.cut).length, load = log.filter(p => p.map > 85 && !p.moving && !p.cut), lean = load.length ? load.reduce((a, b) => b.afr / b.target > a.afr / a.target ? b : a) : null;
    return { read: ['Looked at the log', 'Read the live values'], say: `The engine reached <b>${Math.round(top.rpm)} rpm</b> at ${Math.round(top.map)} kPa. It spent ${(load.length / HZ).toFixed(0)} seconds above 85 kPa${lean ? `, and was at its leanest there at ${Math.round(lean.rpm)} rpm: AFR ${lean.afr.toFixed(1)} for a target of ${lean.target.toFixed(1)}` : ''}. ${cuts ? `The fuel was cut ${cuts === 1 ? 'once' : cuts + ' times'} as you lifted off, which is normal, so I leave those readings out.` : 'The fuel was never cut.'}` };
  },
  load() {
    const cells = []; for (const j of [10, 11]) for (let i = 4; i < N; i++) cells.push({ j, i, v: +(tune[j][i] * 1.02).toFixed(1) });
    return { read: ['Read VE Table'], say: 'I can raise the top two rows, <b>95 and 100 kPa</b>, by 2 % from 2800 rpm up. This adds fuel and may reduce power. Check the mixture on the next pull before going further.', cells, bulk: '+2.0 %', note: 'Caution' };
  }
};
const talk = $('talk'), wait = ms => new Promise(r => setTimeout(r, calm.matches ? 0 : ms));
const add = (tag, cls, inner) => { const n = document.createElement(tag); n.className = cls; n.innerHTML = inner; talk.append(n); talk.scrollTop = talk.scrollHeight; return n; };
const mark = n => `<svg class="i" aria-hidden="true"><use href="img/icons.svg#i-${n}"/></svg>`;
let turn = 0;
async function ask(kind, words) {
  const mine = ++turn; offer.cells.clear(); offer.version++; talk.replaceChildren(); set('aistate', 'Live');
  add('p', 'you', words); const a = ANSWERS[kind]();
  for (const t of a.read) { await wait(420); if (mine !== turn) return; add('p', 'did', mark('check') + t); }
  await wait(520); if (mine !== turn) return;
  add('p', 'says', a.say.replace(/(\d) (%|kPa|rpm)/g, '$1\u00a0$2')); if (!a.cells) return;
  for (const c of a.cells) offer.cells.set(c.j + ',' + c.i, { v: c.v, on: true });
  offer.version++; set('aistate', `${a.cells.length} proposed`);
  const box = add('div', 'props', ''), list = a.bulk ? [a.cells] : a.cells.map(c => [c]);
  for (const cells of list) {
    const c = cells[0], old = tune[c.j][c.i], row = document.createElement('label'); row.className = 'prop';
    row.innerHTML = a.bulk ? `<input type="checkbox" checked><span>${cells.length} cells, 95\u2013100 kPa</span><i>${a.bulk}</i><em>${a.note}</em>` : `<input type="checkbox" checked><span>${RPM[c.i]} \u00d7 ${KPA[c.j]}</span><i><s>${old.toFixed(1)}</s> ${c.v.toFixed(1)}</i><em>${signed((c.v / old - 1) * 100)}</em>`;
    row.firstChild.addEventListener('change', ev => { for (const k of cells) spotOf(k.j, k.i).on = ev.target.checked; offer.version++; row.classList.toggle('no', !ev.target.checked); count(); });
    box.append(row);
  }
  const foot = document.createElement('div'); foot.className = 'pfoot'; foot.innerHTML = `<button class="btn primary" type="button">${mark('check')}<span></span></button><span>It never burns.</span>`; box.append(foot);
  const apply = foot.firstChild, count = () => { const n = [...offer.cells.values()].filter(c => c.on).length; apply.lastChild.textContent = `Apply ${n} ${n === 1 ? 'cell' : 'cells'}`; apply.disabled = !n; }; count();
  apply.addEventListener('click', () => {
    const before = tune, n = [...offer.cells.values()].filter(c => c.on).length; tune = tune.map((r, j) => r.map((v, i) => spotOf(j, i)?.on ? spotOf(j, i).v : v));
    tuneVersion++; offer.cells.clear(); offer.version++; clearAutoTune(); set('aistate', 'Live');
    foot.innerHTML = `<span class="done">${mark('check')}Applied ${n} ${n === 1 ? 'cell' : 'cells'}, not burned</span><button class="btn" type="button">${mark('rotate-ccw')}Undo</button>`; for (const i of box.querySelectorAll('input')) i.disabled = true;
    foot.lastChild.addEventListener('click', ev => { tune = before; tuneVersion++; clearAutoTune(); ev.currentTarget.previousSibling.textContent = 'Undone'; ev.currentTarget.remove(); });
  });
  talk.scrollTop = talk.scrollHeight;
}
for (const b of document.querySelectorAll('[data-ask]')) b.addEventListener('click', () => ask(b.dataset.ask, b.textContent));
// the first question asks itself when the assistant comes into view
new IntersectionObserver((s, o) => { if (s.some(x => x.isIntersecting)) { o.disconnect(); if (!turn) ask('fuel', document.querySelector('[data-ask=fuel]').textContent); } }, { threshold: .4 }).observe($('talk'));

for (let k = 0; k < 26 * HZ; k++) step(); // start with a drive already behind it
readColours(); tell();
let last = 0, owed = 0;
function frame(now) {
  requestAnimationFrame(frame);
  owed = Math.min(owed + now - last, 250); last = now;
  if (owed < 1000 / HZ) return;
  while (owed >= 1000 / HZ) { step(); owed -= 1000 / HZ; }
  tell(); for (const v of views) paint(v);
}
requestAnimationFrame(t => { last = t; frame(t); });
document.fonts?.ready.then(() => { views.forEach(v => { v.stale = true; paint(v); }); });

// ---------- Dark and light; the manual follows the same choice ----------
const repaint = () => { readColours(); views.forEach(paint); };
matchMedia('(prefers-color-scheme:dark)').addEventListener('change', repaint);
const isDark = () => (document.documentElement.dataset.theme || (matchMedia('(prefers-color-scheme:dark)').matches ? 'dark' : 'light')) === 'dark';
function switchTheme() {
  const t = isDark() ? 'light' : 'dark'; document.documentElement.dataset.theme = t; repaint();
  try { localStorage.setItem('libretune-site-theme', t); localStorage.setItem('mdbook-theme', t === 'dark' ? 'navy' : 'light'); } catch { }
}
$('theme').addEventListener('click', switchTheme);

// ---------- The right download for this computer ----------
const NAMES = {
  win: ['Download for Windows', 'Also for <a href="#download">Mac and Linux</a>'],
  arm: ['Download for Mac', 'For Apple Silicon, M1 or newer. <a href="#download">Intel Mac, Windows or Linux?</a>'],
  intel: ['Download for Mac', 'For Intel Macs. <a href="#download">Apple Silicon, Windows or Linux?</a>'],
  linux: ['Download for Linux', 'AppImage · <a href="#download">.deb, Windows or Mac?</a>']
};
function use(os) {
  for (const r of document.querySelectorAll('.os')) r.classList.toggle('you', r.dataset.os === os);
  $('go').href = document.querySelector(`[data-os=${os}] .btn`).href; $('gotext').textContent = NAMES[os][0]; $('alt').innerHTML = NAMES[os][1];
}
const ua = navigator.userAgent, mac = /Mac/.test(ua), touch = /Android|iPhone|iPad|iPod/.test(ua) || (mac && navigator.maxTouchPoints > 1);
if (touch) $('alt').innerHTML = 'Available for <a href="#download">Windows, Mac or Linux</a>';
else if (/Windows/.test(ua)) use('win');
else if (mac) { use('arm'); navigator.userAgentData?.getHighEntropyValues?.(['architecture']).then(v => v.architecture === 'x86' && use('intel')).catch(() => { }); }
else if (/Linux/.test(ua)) use('linux');
if (mac) $('findkey').textContent = '⌘K';

// ---------- A closer look at a screenshot ----------
const shot = document.querySelector('.shot');
const overview = [...shot.children];
const strip = document.querySelector('.views');
const tabs = [...strip.querySelectorAll('button')];
let current = 0;
function positionIndicator() {
  const tab = tabs[current];
  strip.style.setProperty('--active-width', tab.offsetWidth + 'px');
  strip.style.setProperty('--active-x', tab.offsetLeft + 'px');
}
const tabSizes = new ResizeObserver(positionIndicator);
tabs.forEach(tab => tabSizes.observe(tab));
async function showScreenshot(index, direction) {
  if (index === current) return;
  current = index;
  for (const tab of tabs) tab.setAttribute('aria-pressed', tab === tabs[index]);
  positionIndicator();
  const name = tabs[index].dataset.image;
  const source = name ? document.querySelector(`.gal img[src$="/${name}-night.webp"]`).parentElement.children : overview;
  const images = Array.from(source, img => {
    const copy = img.cloneNode();
    copy.loading = 'eager';
    return copy;
  });
  // Leave the previous screenshot in place until the requested one is ready.
  const active = images[isDark() ? 0 : 1];
  await active.decode().catch(() => {});
  if (current !== index) return;
  shot.replaceChildren(...images);
  shot.setAttribute('aria-label', 'Enlarge screenshot: ' + tabs[index].textContent);
  if (!calm.matches) active.animate([
    { opacity: .35, transform: `translateX(${direction * 20}px)` },
    { opacity: 1, transform: 'none' }
  ], { duration: 320, easing: 'cubic-bezier(.2,.8,.2,1)' });
}
tabs.forEach((tab, i) => tab.addEventListener('click', () => showScreenshot(i, Math.sign(i - current))));
function advance(direction) {
  showScreenshot((current + direction + tabs.length) % tabs.length, direction);
}
document.querySelectorAll('.stepper button').forEach((button, i) => {
  button.addEventListener('click', () => advance(i ? 1 : -1));
});
strip.addEventListener('keydown', ev => {
  if (ev.key !== 'ArrowLeft' && ev.key !== 'ArrowRight') return;
  ev.preventDefault();
  advance(ev.key === 'ArrowLeft' ? -1 : 1);
  tabs[current].focus();
});
let swipe;
shot.addEventListener('touchstart', ev => {
  swipe = ev.touches.length === 1 ? ev.touches[0] : null;
}, { passive: true });
shot.addEventListener('touchend', ev => {
  if (!swipe) return;
  const dx = ev.changedTouches[0].clientX - swipe.clientX;
  const dy = ev.changedTouches[0].clientY - swipe.clientY;
  if (Math.abs(dx) > Math.max(45, 2 * Math.abs(dy))) advance(dx < 0 ? 1 : -1);
  swipe = null;
}, { passive: true });
const big = $('big');
const gallery = [overview, ...Array.from(document.querySelectorAll('.gal .pic'), b => [...b.children])];
let picture = 0;
function enlarge(index) {
  picture = (index + gallery.length) % gallery.length;
  const source = gallery[picture][isDark() ? 0 : 1];
  const image = source.cloneNode();
  image.className = '';
  image.loading = 'eager';
  $('photo').replaceChildren(image);
  const title = picture ? source.closest('li').querySelector('h3').textContent : 'Overview';
  $('photoTitle').textContent = title;
  $('photoCount').textContent = String(picture + 1).padStart(2, '0') + ' / ' + gallery.length;
}
for (const button of document.querySelectorAll('.pic, .shot')) {
  button.addEventListener('click', () => {
    enlarge(gallery.findIndex(pair => pair[0].src === button.querySelector('img').src));
    big.showModal();
  });
}
big.addEventListener('click', ev => {
  if (ev.target === big || ev.target.closest('#photo,#closePhoto')) big.close();
});
big.addEventListener('keydown', ev => {
  if (ev.key === 'ArrowLeft' || ev.key === 'ArrowRight') {
    ev.preventDefault();
    enlarge(picture + (ev.key === 'ArrowLeft' ? -1 : 1));
  }
});
$('prevPhoto').addEventListener('click', () => enlarge(picture - 1));
$('nextPhoto').addEventListener('click', () => enlarge(picture + 1));

// ---------- Search: this page and the manual ----------
const HERE = [['AI assistant', '#ai', 'sparkles'], ['MCP server and Lua scripts', '#mcp', 'plug'], ['AutoTune', '#autotune', 'wand-sparkles'], ['Speed and performance', '#speed', 'zap'], ['Firmware updates: OpenBLT and USB DFU', '#firmware', 'cpu'], ['Features', '#features', 'layers'], ['Tables', '#tables', 'move-3d'], ['Log', '#log', 'activity'], ['Supported ECUs', '#ecus', 'circuit-board'], ['Download', '#download', 'download'], ['Common questions', '#questions', 'circle-question-mark']]
  .map(([t, u, i]) => ({ t, u, i, s: 'This page' }));
HERE.push({ t: 'Switch between dark and light', run: switchTheme, i: 'sun', s: 'Command' }, { t: 'Discord', u: 'https://discord.gg/5X7tFUfqCr', i: 'external-link', s: 'Community' }, { t: 'GitHub', u: 'https://github.com/RallyPat/LibreTune', i: 'external-link', s: 'Community' });
let pages = null, hits = [], sel = 0;
const pal = $('palette'), q = $('q');
async function openSearch() {
  if (pal.open) return pal.close();
  q.value = ''; pal.showModal(); list();
  if (!pages) { try { pages = (await (await fetch('manual-pages.json')).json()).map(p => ({ ...p, i: p.h ? 'file-code' : 'book-open' })); } catch { pages = []; } list(); }
}
function list() {
  const words = q.value.toLowerCase().split(/\s+/).filter(Boolean), all = [...HERE, ...(pages || []).filter(p => words.length || !p.h)];
  hits = all.map((p, n) => { const t = p.t.toLowerCase(), full = t + ' ' + p.s.toLowerCase(); if (words.every(w => full.includes(w))) return [(words.length && t.startsWith(words[0]) ? 0 : 1) + (p.h ? .5 : 0) + n / 1e4, p];
    return p.x && words.every(w => p.x.includes(w)) ? [3 + n / 1e4, p] : null; }).filter(Boolean).sort((a, b) => a[0] - b[0]).slice(0, 40).map(h => h[1]);
  sel = 0; $('hits').replaceChildren(...hits.map((p, n) => {
    const li = document.createElement('li'), a = document.createElement('a'), s = document.createElement('span'); li.id = 'hit' + n; li.setAttribute('role', 'option');
    a.href = p.u || '#top'; a.tabIndex = -1; a.innerHTML = `<svg class="i" aria-hidden="true"><use href="img/icons.svg#i-${p.i}"/></svg>`; a.append(p.t); s.textContent = p.s; a.append(s); li.append(a);
    a.addEventListener('click', ev => { if (p.run) { ev.preventDefault(); p.run(); } pal.close(); }); li.addEventListener('pointermove', () => choose(n, false)); return li;
  }));
  if (!hits.length) { const li = document.createElement('li'); li.className = 'none'; li.textContent = 'Nothing by that name. Try one word, such as "wideband" or "base map".'; $('hits').append(li); }
  choose(0);
}
function choose(n, scroll = true) {
  sel = n; [...$('hits').children].forEach((li, k) => li.setAttribute('aria-selected', k === n)); q.setAttribute('aria-activedescendant', 'hit' + n);
  if (scroll) $('hits').children[n]?.scrollIntoView({ block: 'nearest' });
}
$('find').addEventListener('click', openSearch); q.addEventListener('input', list);
q.addEventListener('keydown', ev => {
  const by = { ArrowDown: 1, ArrowUp: -1 }[ev.key];
  if (by && hits.length) { ev.preventDefault(); choose((sel + by + hits.length) % hits.length); }
  if (ev.key === 'Enter') { ev.preventDefault(); $('hits').children[sel]?.querySelector('a')?.click(); }
});
pal.addEventListener('click', ev => { if (ev.target === pal) pal.close(); });
addEventListener('keydown', ev => { if ((ev.metaKey || ev.ctrlKey) && !ev.shiftKey && !ev.altKey && 'kp'.includes(ev.key.toLowerCase())) { ev.preventDefault(); openSearch(); } });

// Compact navigation
const menu = document.querySelector('.menu');
const menuOpen = () => menu.getAttribute('aria-expanded') === 'true';
menu.addEventListener('click', () => menu.setAttribute('aria-expanded', !menuOpen()));
document.addEventListener('click', event => {
  if (!menu.contains(event.target)) menu.setAttribute('aria-expanded', 'false');
});
document.addEventListener('keydown', event => {
  if (event.key === 'Escape' && menuOpen()) {
    menu.setAttribute('aria-expanded', 'false');
    menu.focus();
  }
});

// Animate once on entry. Content remains visible if observers or JS are unavailable.
const entrance = new IntersectionObserver(entries => {
  for (const entry of entries) {
    if (!entry.isIntersecting) continue;
    const element = entry.target;
    if (!calm.matches) element.classList.add('arrived');
    entrance.unobserve(element);
  }
}, { rootMargin: '0px 0px 96px 0px' });
document.querySelectorAll('section .label,.gal li,.metrics,.rows .os,.wide,.split .text,.four li')
  .forEach(element => entrance.observe(element));

const navLinks = [...document.querySelectorAll('#nav a[href^="#"]')];
const sectionIndex = new Map(navLinks.map(a => [document.querySelector(a.hash), a]));
const sectionObserver = new IntersectionObserver(entries => {
  for (const entry of entries) {
    const link = sectionIndex.get(entry.target);
    if (entry.isIntersecting) link.setAttribute('aria-current', 'location');
    else link.removeAttribute('aria-current');
  }
}, { rootMargin: '-15% 0px -55% 0px' });
sectionIndex.forEach((_, section) => sectionObserver.observe(section));
