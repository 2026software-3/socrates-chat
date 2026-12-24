import { outline, tone } from './bust.js'

// 廣場的立面，全部用同一條線畫完：一個點接一個點，中間不提筆。y 往下為正，地面是 0。
class Pen {
  x = []; y = []; len = [0]
  constructor(x, y) { this.x.push(x); this.y.push(y) }
  get cx() { return this.x[this.x.length - 1] } get cy() { return this.y[this.y.length - 1] } get L() { return this.len[this.len.length - 1] }
  put(x, y) { const d = Math.hypot(x - this.cx, y - this.cy); if (d < 0.01) return; this.x.push(x); this.y.push(y); this.len.push(this.L + d) }
  to(x, y) { const x0 = this.cx, y0 = this.cy, d = Math.hypot(x - x0, y - y0), n = Math.max(1, Math.ceil(d / 7)), nx = -(y - y0) / (d || 1), ny = (x - x0) / (d || 1), a = Math.min(1.1, d * 0.006), s = this.L * 0.05
    for (let i = 1; i <= n; i++) { const t = i / n, w = Math.sin(t * Math.PI) * Math.sin(t * 5 + s) * a; this.put(x0 + (x - x0) * t + nx * w, y0 + (y - y0) * t + ny * w) } return this } // 徒手的微微起伏
  by(dx, dy) { return this.to(this.cx + dx, this.cy + dy) }
  arc(cx, cy, r, a0, a1, ry = r) { const n = Math.max(6, Math.ceil(Math.abs(a1 - a0) * r / 5)); for (let i = 0; i <= n; i++) { const a = a0 + (a1 - a0) * i / n; this.put(cx + Math.cos(a) * r, cy + Math.sin(a) * ry) } return this }
  spline(P) { const p = [[this.cx, this.cy], ...P], q = (i) => p[Math.max(0, Math.min(p.length - 1, i))]
    for (let i = 0; i < p.length - 1; i++) { const [a, b, c, d] = [q(i - 1), q(i), q(i + 1), q(i + 2)], n = Math.max(3, Math.ceil(Math.hypot(c[0] - b[0], c[1] - b[1]) / 4))
      for (let k = 1; k <= n; k++) { const t = k / n, f = (j) => 0.5 * (2 * b[j] + (c[j] - a[j]) * t + (2 * a[j] - 5 * b[j] + 4 * c[j] - d[j]) * t * t + (3 * b[j] - a[j] - 3 * c[j] + d[j]) * t * t * t); this.put(f(0), f(1)) } } return this }
}

// 胸像的排線：順著頭形彎，越暗越粗；先畫在離屏畫布，再一行一行露出來
export function paintBust(S, gap, dpr) {
  const gw = 144, gh = 180, raw = atob(tone), at = (i, j) => { if (i < 0 || j < 0 || i >= gw || j >= gh) return 0; const k = j * gw + i, b = raw.charCodeAt(k >> 1); return k & 1 ? b & 15 : b >> 4 }
  const w = S * 0.84, h = S * 1.05, c = document.createElement('canvas'); c.width = Math.ceil(w * dpr); c.height = Math.ceil(h * dpr); const x = c.getContext('2d'); x.scale(dpr, dpr); x.fillStyle = '#1F1A16'
  const smp = (u, v) => { const a = u * gw - 0.5, b = v * gh - 0.5, i = Math.floor(a), j = Math.floor(b), f = a - i, g = b - j, P = [at(i, j), at(i + 1, j), at(i, j + 1), at(i + 1, j + 1)]; if (!P.every(Boolean)) return 0; return (P[0] * (1 - f) + P[1] * f) * (1 - g) + (P[2] * (1 - f) + P[3] * f) * g }
  const pass = (deg, lo, hi, max, g) => { const a = deg * Math.PI / 180, R = Math.hypot(w, h) / 2, bend = deg ? 0 : S * 0.05
    for (let o = -R; o < R; o += g) { let run = []; const flush = () => { if (run.length > 2) { x.beginPath(); for (const [px, py, t] of run) x.lineTo(px, py - t); for (const [px, py, t] of run.reverse()) x.lineTo(px, py + t); x.fill() } run = [] }
      for (let s = -R; s <= R; s += 1.6) { const px = w / 2 + s * Math.cos(a) - o * Math.sin(a), py = h / 2 + s * Math.sin(a) + o * Math.cos(a) + bend * ((s / (w * 0.4)) ** 2 - 0.5), t = smp(px / w, py / h), k = Math.max(0, Math.min(1, (t - lo) / (hi - lo))); t && k > 0.02 ? run.push([px, py, 0.12 + k * max / 2]) : flush() } flush() } }
  pass(0, 2.6, 14, gap * 0.74, gap); pass(48, 8, 15, gap * 0.6, gap * 1.15)
  return { c, w, h }
}

export function buildDrawing(U, portal) {
  const pen = new Pen(-6 * U, 0), hatch = [], wash = [], M = {}
  // 排線：剪在多邊形裡，線畫過之後才慢慢補上
  const fill = (poly, deg, gap, lw, at = pen.L, dur = U * 0.55, col) => {
    at -= dur * 0.7
    const a = deg * Math.PI / 180, c = Math.cos(a), s = Math.sin(a), R = poly.map(([x, y]) => [x * c + y * s, -x * s + y * c]), ys = R.map((p) => p[1]), lo = Math.min(...ys), hi = Math.max(...ys)
    for (let y = lo + gap * 0.5, i = 0; y < hi; y += gap, i++) { const X = []; for (let k = 0; k < R.length; k++) { const p = R[k], q = R[(k + 1) % R.length]; if ((p[1] <= y) !== (q[1] <= y)) X.push(p[0] + (y - p[1]) / (q[1] - p[1]) * (q[0] - p[0])) } X.sort((m, n) => m - n)
      for (let k = 0; k + 1 < X.length; k += 2) { const e = Math.sin(i * 12.9898) * 0.5 + 0.5, x0 = X[k] + 1, x1 = X[k + 1] - 1 - e * Math.min(6, (X[k + 1] - X[k]) * 0.18); if (x1 > x0) hatch.push([x0 * c - y * s, x0 * s + y * c, x1 * c - y * s, x1 * s + y * c, lw, at + e * dur * 0.7, dur * 0.4]) } }
    if (col) wash.push([poly, col])
  }
  // 一棟畫完時，它的排線也要剛好補完
  let from = 0; const seal = () => { for (; from < hatch.length; from++) { const h = hatch[from]; h[5] = Math.min(h[5], pen.L - h[6] - 1) } return pen.L }
  const box = (x0, y0, x1, y1) => [[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
  const G = Math.max(3.4, U * 0.011) // 線距
  const OCH = '#F0D9A4', RED = '#E9B9A2', GRN = '#BBD3C6'
  // 一根柱子：左邊上去，柱頭捲一圈，右邊下來。open=true 時停在柱頭右上，等楣樑畫完再下來
  const column = (x, y0, w, h, open) => {
    const b = w * 0.32, cap = w * 0.75, r = w * 0.17, top = y0 - h, t = w * 0.42
    pen.to(x - w * 0.72, y0).by(0, -b * 0.6).to(x - w * 0.5, y0 - b).to(x - t, top + cap)
    pen.to(x - t - r * 0.3, top + cap * 0.7).arc(x - w * 0.56, top + cap * 0.42, r, 0.9, 0.9 + Math.PI * 2.2).to(x - w * 0.72, top + cap * 0.14).to(x - w * 0.72, top).to(x + w * 0.72, top)
    const down = () => { pen.to(x + w * 0.72, top).to(x + w * 0.72, top + cap * 0.14).arc(x + w * 0.56, top + cap * 0.42, r, Math.PI - 0.9 - Math.PI * 2.2 + Math.PI * 2, Math.PI - 0.9 - Math.PI * 2.2 + Math.PI * 4.2).to(x + t, top + cap).to(x + w * 0.5, y0 - b).to(x + w * 0.72, y0 - b * 0.6).to(x + w * 0.72, y0)
      const at = pen.L; for (const [f, lw] of [[-0.24, 0.7], [-0.04, 0.8], [0.12, 1.1], [0.24, 1.5], [0.35, 2]]) hatch.push([x + w * f, top + cap * 1.05, x + w * f * 1.16, y0 - b * 1.1, lw, at + (f - 0.2) * U * 0.25, U * 0.2])
      wash.push([[[x - t, top + cap], [x + t, top + cap], [x + w * 0.5, y0 - b], [x - w * 0.5, y0 - b]], OCH]) }
    if (open) return down; down()
  }
  const stairs = (n, dx, dy) => { for (let i = 0; i < n; i++) pen.by(0, -dy).by(dx, 0) }
  const stairsDown = (n, dx, dy) => { for (let i = 0; i < n; i++) pen.by(dx, 0).by(0, dy) }

  // I 檔案館的拱廊：兩層，下層往右、上層往左，屋簷再往右
  M.start = 0
  { const n = 5, a = 0.38 * U, p = 0.13 * U, x0 = -1.32 * U, h1 = 0.34 * U, r = a / 2, W = n * a + (n + 1) * p; pen.to(x0, 0)
    pen.by(p, 0); for (let i = 0; i < n; i++) { const l = pen.cx; pen.to(l, -h1).arc(l + r, -h1, r, Math.PI, Math.PI * 2).to(l + a, 0).by(p, 0)
      const arch = [[l, 0], [l, -h1]]; for (let k = 1; k < 12; k++) arch.push([l + r - Math.cos(k / 12 * Math.PI) * r, -h1 - Math.sin(k / 12 * Math.PI) * r]); arch.push([l + a, -h1], [l + a, 0]); fill(arch, 0, G * 0.8, 1.9); fill(arch, 38, G * 0.95, 1.5) }
    const x1 = x0 + W, t1 = -h1 - r - 0.09 * U; pen.to(x1, t1).to(x1 + 0.03 * U, t1).by(0, -0.035 * U).to(x0 - 0.03 * U, t1 - 0.035 * U); const y2 = pen.cy - 0.02 * U; pen.to(x0, y2)
    const h2 = 0.2 * U; fill(box(x0, t1, x1, 0), 0, G * 2.4, 0.6, pen.L, U * 0.8, OCH)
    // 上層：往左畫完會回頭，所以由右往左
    pen.to(x1, y2); for (let i = n - 1; i >= 0; i--) { const l = x0 + p + i * (a + p) + a * 0.12, w = a * 0.76, rr = w / 2; pen.to(l + w, y2).to(l + w, y2 - h2).arc(l + rr, y2 - h2, rr, 0, -Math.PI).to(l, y2)
      const arch = [[l, y2], [l, y2 - h2]]; for (let k = 1; k < 10; k++) arch.push([l + rr - Math.cos(k / 10 * Math.PI) * rr, y2 - h2 - Math.sin(k / 10 * Math.PI) * rr]); arch.push([l + w, y2 - h2], [l + w, y2]); fill(arch, 0, G * 0.8, 1.9); fill(arch, 38, G * 0.95, 1.4) }
    const t2 = y2 - h2 - 0.27 * U; pen.to(x0, y2).to(x0, t2).to(x0 - 0.04 * U, t2).by(0, -0.03 * U).to(x0 + 0.05 * U, t2 - 0.13 * U).to(x1 - 0.05 * U, t2 - 0.13 * U).to(x1 + 0.04 * U, t2 - 0.03 * U).by(0, 0.03 * U).to(x1, t2)
    fill([[x0 - 0.04 * U, t2 - 0.03 * U], [x0 + 0.05 * U, t2 - 0.13 * U], [x1 - 0.05 * U, t2 - 0.13 * U], [x1 + 0.04 * U, t2 - 0.03 * U]], 90, G * 1.7, 1, pen.L, U * 0.55, RED); wash.push([box(x0, t2, x1, y2), OCH]); fill(box(x0, t2 + 2, x1, t2 + 0.05 * U), 0, G * 0.8, 1.2)
    pen.to(x1, 0) }
  M.hero = seal()

  // II 第一句話：兩根柱、一條樑，還很單薄
  pen.to(2.35 * U, 0); { const w = 0.12 * U, h = 0.52 * U; column(2.5 * U, 0, w, h); const d = column(3.1 * U, 0, w, h, true); pen.by(0.04 * U, 0).by(0, -0.08 * U).to(2.37 * U, -h - 0.08 * U).by(0, 0.08 * U).to(3.1 * U, -h); d(); fill(box(2.37 * U, -h - 0.08 * U, 3.23 * U, -h), 0, G, 1) }
  M.one = seal(); M.gap1 = pen.cx
  // III 第二句話：雙子神廟的三根高柱
  pen.to(4.55 * U, 0); { const x = 4.6 * U, w = 0.17 * U, h = 0.86 * U, s = 0.11 * U; stairs(2, 0.06 * U, s / 2); const y = pen.cy, c = [x + 0.32 * U, x + 0.76 * U, x + 1.2 * U]; column(c[0], y, w, h); column(c[1], y, w, h); const d = column(c[2], y, w, h, true), l = c[0] - w, r = c[2] + w, t = y - h
    pen.to(r, t).by(0, -0.07 * U).to(l, t - 0.07 * U).by(0, -0.1 * U).to(l - 0.04 * U, t - 0.19 * U).by(0, -0.035 * U).to(r - 0.3 * U, t - 0.225 * U).by(0.05 * U, 0.04 * U).by(0.06 * U, -0.02 * U).to(r + 0.03 * U, t - 0.16 * U).to(r, t - 0.07 * U).to(r, t).to(c[2] + w * 0.72, t); d()
    fill(box(l, t - 0.17 * U, r - 0.05 * U, t - 0.07 * U), 0, G * 1.3, 0.9, pen.L, U * 0.55, OCH); fill(box(l, t - 0.07 * U, r, t - 0.045 * U), 0, G * 0.7, 1.6); pen.to(x + 1.42 * U, y); stairsDown(2, 0.06 * U, s / 2); fill(box(x + 0.1 * U, -s, x + 1.5 * U, -0.01 * U), 0, G * 1.4, 0.9) }
  M.two = seal(); M.gap2 = pen.cx
  // IV 第三句話：農神殿，柱、楣、山牆都齊了
  pen.to(7.6 * U, 0); { const x = 7.65 * U, w = 0.15 * U, h = 0.62 * U, n = 6, st = 0.42 * U; stairs(5, 0.055 * U, 0.042 * U); const y = pen.cy, X = (i) => x + 0.44 * U + i * st, back = pen.L; for (let i = 0; i < n - 1; i++) column(X(i), y, w, h); const d = column(X(n - 1), y, w, h, true)
    const l = X(0) - w * 0.9, r = X(n - 1) + w * 0.9, t = y - h, e = t - 0.13 * U, m = (l + r) / 2, P = 0.34 * U; M.temple = m
    pen.to(r, t).by(0, -0.05 * U).to(l, t - 0.05 * U).to(l, e).to(l - 0.05 * U, e).by(0, -0.035 * U).to(m, e - 0.035 * U - P).to(r + 0.05 * U, e - 0.035 * U).by(0, 0.035 * U).to(l + 0.16 * U, e).to(m, e - P + 0.06 * U).to(r - 0.16 * U, e).to(r, e).to(r, t).to(X(n - 1) + w * 0.72, t); d()
    fill([[l + 0.16 * U, e], [m, e - P + 0.06 * U], [r - 0.16 * U, e]], 0, G, 1.4, pen.L, U * 0.55, OCH); fill([[m, e - P + 0.06 * U], [m + 0.1 * U, e - P + 0.1 * U], [r - 0.16 * U, e], [m + 0.3 * U, e]], 40, G, 1.3); fill(box(l, t - 0.05 * U, r, t - 0.02 * U), 0, G * 0.7, 1.7); wash.push([box(l, e, r, t), OCH], [[[l - 0.05 * U, e - 0.035 * U], [m, e - 0.035 * U - P], [r + 0.05 * U, e - 0.035 * U], [r - 0.16 * U, e], [m, e - P + 0.06 * U], [l + 0.16 * U, e]], RED])
    for (let i = 0; i < n - 1; i++) { const g = box(X(i) + w * 0.62, t + 0.03 * U, X(i + 1) - w * 0.62, y - 0.01 * U); fill(g, 0, G * 0.95, 1.5); if (i !== 2) fill(g, 42, G * 1.1, 1.2); else fill(g, 90, G * 0.7, 2.1) }
    pen.to(r + 0.12 * U, y); stairsDown(5, 0.055 * U, 0.042 * U); fill(box(x + 0.27 * U, y, r + 0.12 * U, 0), 0, G * 1.2, 1.1, pen.L, U * 0.55, OCH) }
  M.three = seal(); M.gap3 = pen.cx

  // V 講壇上的蘇格拉底：面向左邊，看著剛才畫過的一切
  pen.to(12.05 * U, 0); { const x = 12.95 * U, S = 0.98 * U, y = -0.3 * U, P = (a) => a.map(([px, py]) => [x + px * S, y - py * S])
    pen.to(x - 0.62 * U, 0).by(0, -0.12 * U).by(0.16 * U, 0).by(0, -0.03 * U).to(x - 0.34 * U, -0.15 * U).to(x - 0.34 * U, y + 0.03 * U).to(x - 0.4 * U, y + 0.03 * U).to(x - 0.4 * U, y).to(P([outline[0]])[0][0], y)
    pen.to(...P([outline[0]])[0]); M.face = pen.L; pen.spline(P(outline.slice(1))); M.bust0 = { x, y, S, at: M.face, to: pen.L }
    pen.to(pen.cx, y).to(x + 0.46 * U, y).to(x + 0.46 * U, y + 0.03 * U).to(x + 0.4 * U, y + 0.03 * U).to(x + 0.4 * U, -0.15 * U).to(x + 0.5 * U, -0.15 * U).by(0, 0.03 * U).to(x + 0.66 * U, -0.12 * U).to(x + 0.66 * U, 0)
    fill(box(x - 0.34 * U, y + 0.03 * U, x + 0.4 * U, -0.15 * U), 0, G * 1.5, 0.8, pen.L, U * 0.55, OCH); fill(box(x + 0.16 * U, y + 0.03 * U, x + 0.4 * U, -0.15 * U), 40, G, 1.2); fill(box(x - 0.62 * U, -0.12 * U, x + 0.66 * U, 0), 0, G * 1.2, 1.1, pen.L, U * 0.55, OCH); M.bustX = x }
  M.bust = seal()

  // VI 元老院的門：尺寸照登入表單來，單位是像素
  { const { hw, cw, hc, ent, ped, step } = portal, cx = 15.6 * U + hw + cw * 2, y = -step; M.doorX = cx; pen.to(cx - hw - cw * 1.75, 0); M.portal = pen.L; stairs(2, cw * 0.18, step / 2)
    const lx = cx - hw - cw * 0.72, rx = cx + hw + cw * 0.72, l = lx - cw * 0.9, r = rx + cw * 0.9, t = y - hc
    // 左柱畫完，沿著楣樑、山牆過去，再從右柱下來，最後沿門檻回到門裡
    column(lx, y, cw, hc); const d1 = pen.L; pen.to(lx + cw * 0.72, y); pen.to(cx - hw * 0.98, y); const f = pen.L
    pen.to(rx - cw * 0.72, y); const d = column(rx, y, cw, hc, true); pen.to(r, t).by(0, -ent * 0.35).to(l, t - ent * 0.35).to(l, t - ent).to(l - cw * 0.3, t - ent).by(0, -ent * 0.25).to(cx, t - ent * 1.25 - ped).to(r + cw * 0.3, t - ent * 1.25).by(0, ent * 0.25).to(l + cw * 1.1, t - ent).to(cx, t - ent - ped * 0.86).to(r - cw * 1.1, t - ent).to(r, t - ent).to(r, t).to(rx + cw * 0.72, t); d()
    fill([[l + cw * 1.1, t - ent], [cx, t - ent - ped * 0.86], [r - cw * 1.1, t - ent]], 0, G, 1.3, pen.L, U * 0.8, OCH); fill([[cx, t - ent - ped * 0.86], [r - cw * 1.1, t - ent], [cx + hw * 0.35, t - ent]], 32, G, 1.2, pen.L, U * 0.8); fill(box(l, t - ent * 0.35, r, t - ent * 0.12), 0, G * 0.8, 1.6, pen.L, U * 0.8); fill(box(l, y, r, 0), 0, G, 1.1, pen.L, U * 0.8, OCH)
    wash.push([box(l, t - ent, r, t), OCH], [[[l - cw * 0.3, t - ent * 1.25], [cx, t - ent * 1.25 - ped], [r + cw * 0.3, t - ent * 1.25], [r - cw * 1.1, t - ent], [cx, t - ent - ped * 0.86], [l + cw * 1.1, t - ent]], RED]); M.doorTop = t }
  M.end = seal()
  return { x: Float32Array.from(pen.x), y: Float32Array.from(pen.y), len: Float32Array.from(pen.len), hatch, wash, M }
}
