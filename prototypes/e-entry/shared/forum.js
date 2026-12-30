// 羅馬廣場的 3D 模型。配置與內頁側欄的平面圖（frontend forum-plan.tsx，220×150）相同：西在左、北在上。
// 世界座標：x =（平面圖 x − 110）/ 10，z =（平面圖 y − 75）/ 10，y 朝上。
import * as THREE from 'three'
import { mergeGeometries } from 'three/addons/utils/BufferGeometryUtils.js'

export const X = (x) => (x - 110) / 10, Z = (y) => (y - 75) / 10
export const KIND = { marble: 0, ashlar: 1, brick: 2, roof: 3, dark: 4, bronze: 5, ground: 6, column: 7, figure: 8, city: 9 }
export const ID = { ground: 0, tabularium: 1, saturn: 2, rostra: 3, curia: 4, basilica: 5, castor: 6, vesta: 7, city: 8 }
export const PINS = { tabularium: [20, 55], saturn: [51, 91], rostra: [53, 56], curia: [92, 24], basilica: [113, 120], castor: [175, 118], vesta: [196, 74] }

const V = THREE.Vector3
class Part { // 一棟建築：在本地座標堆積木（正面朝 +z），最後合併成一個幾何
  constructor(id, px, py, ry = 0) { this.id = id; this.list = []; this.m = new THREE.Matrix4().makeRotationY(ry).setPosition(X(px), 0, Z(py)) }
  add(geo, kind, x = 0, y = 0, z = 0, { shade = 1, ry = 0, rx = 0, rz = 0 } = {}) {
    let g = geo.index ? geo.toNonIndexed() : geo.clone()
    const n = g.attributes.position.count
    const ang = g.attributes.ang ? g.attributes.ang.array : null
    const meta = new Float32Array(n * 4)
    for (let i = 0; i < n; i++) meta.set([kind, shade, this.id, ang ? ang[i] : 0], i * 4)
    const out = new THREE.BufferGeometry()
    out.setAttribute('position', g.attributes.position); out.setAttribute('normal', g.attributes.normal)
    out.setAttribute('meta', new THREE.BufferAttribute(meta, 4))
    out.applyMatrix4(new THREE.Matrix4().makeRotationFromEuler(new THREE.Euler(rx, ry, rz)).setPosition(x, y, z))
    this.list.push(out)
    return this
  }
  box(w, h, d, kind, x, y, z, o) { return this.add(new THREE.BoxGeometry(w, h, d), kind, x, y + h / 2, z, o) } // y 是底面
  done() { const g = mergeGeometries(this.list); g.applyMatrix4(this.m); return g }
}

const lathe = (pts, seg) => { // [半徑, 高度] 的旋轉體，附上角度給凹槽用
  const g = new THREE.LatheGeometry(pts.map(([r, y]) => new THREE.Vector2(r, y)), seg)
  const uv = g.attributes.uv, a = new Float32Array(uv.count)
  for (let i = 0; i < uv.count; i++) a[i] = uv.getX(i)
  g.setAttribute('ang', new THREE.BufferAttribute(a, 1))
  const n = g.toNonIndexed(); return n
}
const columnCache = new Map()
const leafCache = new Map()
function leaf(w, h) { const k = w.toFixed(4) + h.toFixed(4); if (!leafCache.has(k)) { const g = new THREE.SphereGeometry(1, 6, 5); g.scale(w, h, w * 0.55); g.rotateX(0.32); leafCache.set(k, g) } return leafCache.get(k) }
function column(p, x, y, z, h, r, seg = 18) { // 柱礎、收分的柱身、科林斯柱頭
  const key = [h, r, seg].join(), b = r * 1.1, c = r * 2.1
  if (!columnCache.has(key)) {
    const shaft = []; for (let i = 0; i <= 6; i++) { const t = i / 6; shaft.push([r * (1 - 0.15 * t * t), b + (h - b - c) * t]) }
    columnCache.set(key, {
      shaft: lathe(shaft, seg),
      base: lathe([[r * 1.42, 0], [r * 1.42, b * 0.35], [r * 1.12, b * 0.5], [r * 1.26, b * 0.72], [r * 1.05, b]], seg),
      cap: lathe([[r * 0.88, h - c], [r * 1.02, h - c * 0.96], [r * 0.94, h - c * 0.9], [r * 1.2, h - c * 0.6], [r * 1.02, h - c * 0.55], [r * 1.42, h - c * 0.2], [r * 1.3, h - c * 0.16]], seg),
    })
  }
  const g = columnCache.get(key)
  p.add(g.base, KIND.marble, x, y, z).add(g.shaft, KIND.column, x, y, z).add(g.cap, KIND.figure, x, y, z)
  if (seg >= 16) for (const [n, at, out, s, o] of [[8, 0.93, 1.16, 1, 0], [8, 0.62, 1.34, 0.95, 0.5], [4, 0.34, 1.72, 0.8, 0.5]]) for (let i = 0; i < n; i++) { // 莨苕葉與渦卷
    const a = ((i + o) / n) * Math.PI * 2
    p.add(leaf(r * 0.42 * s, c * 0.3 * s), KIND.figure, x + Math.sin(a) * r * out, y + h - c * at + c * 0.12, z + Math.cos(a) * r * out, { ry: a, shade: 0.94 })
  }
  p.box(r * 3, c * 0.18, r * 3, KIND.marble, x, y + h - c * 0.18, z)
}
function entablature(p, w, d, y, h, x = 0, z = 0, dentils = true) {
  p.box(w, h * 0.34, d, KIND.marble, x, y, z).box(w - 0.02, h * 0.3, d - 0.02, KIND.marble, x, y + h * 0.34, z, { shade: 0.9 })
  p.box(w + h * 0.36, h * 0.14, d + h * 0.36, KIND.marble, x, y + h * 0.72, z).box(w + h * 0.62, h * 0.14, d + h * 0.62, KIND.marble, x, y + h * 0.86, z)
  if (dentils) { const s = h * 0.24, n = Math.floor(w / s); for (let i = 0; i < n; i++) for (const f of [-1, 1]) p.box(s * 0.55, h * 0.1, h * 0.12, KIND.marble, x - w / 2 + (i + 0.5) * (w / n), y + h * 0.63, z + f * (d / 2 + h * 0.08)) }
  return y + h
}
const tri = (w, h) => { const s = new THREE.Shape(); s.moveTo(-w / 2, 0); s.lineTo(w / 2, 0); s.lineTo(0, h); s.closePath(); return s }
const extrude = (s, depth, curveSegments = 14) => new THREE.ExtrudeGeometry(s, { depth, bevelEnabled: false, curveSegments })
function gable(p, w, d, y, h, x = 0, z = 0) { // 山牆：外框、內凹的三角、兩片瓦頂
  const frame = tri(w, h), inner = new THREE.Path([[-w / 2 + h * 0.62, h * 0.13], [0, h * 0.8], [w / 2 - h * 0.62, h * 0.13]].map((q) => new THREE.Vector2(...q)))
  frame.holes.push(inner)
  for (const f of [d / 2 - 0.09, -d / 2 - 0.02]) p.add(extrude(frame, 0.11), KIND.marble, x, y, z + f)
  p.add(extrude(tri(w * 0.97, h * 0.96), d - 0.12), KIND.marble, x, y, z - d / 2 + 0.02, { shade: 0.84 })
  const len = Math.hypot(w / 2, h) + 0.06, a = Math.atan2(h, w / 2)
  for (const s of [-1, 1]) p.add(new THREE.BoxGeometry(len, 0.045, d + 0.14), KIND.roof, x + s * w / 4, y + h / 2 + 0.03, z, { rz: -s * a })
}
function steps(p, w, n, h, tread, x, z, kind = KIND.ashlar) { for (let i = 0; i < n; i++) p.box(w, h * (n - i), tread, kind, x, 0, z + tread * (i + 0.5)) }

// 連拱牆：真的挖空的拱，加上拱圈與半露柱
function arcade(p, { n, bay, h, d, y, z = 0, x = 0, kind = KIND.marble, half = true, back = true }) {
  const w = n * bay, r = bay * 0.33, spring = h * 0.52
  const s = new THREE.Shape(); s.moveTo(-w / 2, 0); s.lineTo(w / 2, 0); s.lineTo(w / 2, h); s.lineTo(-w / 2, h); s.closePath()
  for (let i = 0; i < n; i++) {
    const cx = -w / 2 + (i + 0.5) * bay, a = new THREE.Path()
    a.moveTo(cx - r, 0.001); a.lineTo(cx - r, spring); a.absarc(cx, spring, r, Math.PI, 0, true); a.lineTo(cx + r, 0.001); a.closePath(); s.holes.push(a)
    const ring = new THREE.Shape(); ring.absarc(cx, spring, r * 1.24, 0, Math.PI, false); ring.absarc(cx, spring, r * 1.0, Math.PI, 0, true); ring.closePath()
    p.add(extrude(ring, 0.03), KIND.marble, x, y, z + d / 2)
    p.box(r * 0.26, r * 0.42, 0.055, KIND.marble, x + cx, y + spring + r * 0.94, z + d / 2 + 0.02)
    if (back) p.box(r * 2.2, h * 0.98, 0.02, KIND.dark, x + cx, y, z - d / 2 - 0.4, { shade: 0.5 })
  }
  p.add(extrude(s, d), kind, x, y, z - d / 2)
  for (let i = 0; i <= n; i++) {
    const cx = x - w / 2 + i * bay
    p.box(r * 0.72, 0.035, d + 0.05, KIND.marble, cx, y + spring - 0.035, z)
    if (half) column(p, cx, y, z + d / 2 + 0.01, h, bay * 0.062, 10)
  }
  return y + h
}
function beam(p, w, d, y, h, x, z) { return entablature(p, w, d, y, h, x, z, false) }

export function buildForum() {
  const parts = {}
  // I 尤利亞會堂：兩層連拱，正面朝北（廣場）
  { const p = new Part(ID.basilica, 113, 120, Math.PI)
    p.box(8.6, 0.16, 3.2, KIND.ashlar, 0, 0, 0); steps(p, 8.6, 3, 0.05, 0.07, 0, 1.6)
    let y = arcade(p, { n: 11, bay: 0.77, h: 1.12, d: 0.22, y: 0.16, z: 1.42 }); y = beam(p, 8.5, 0.32, y, 0.17, 0, 1.42)
    y = arcade(p, { n: 11, bay: 0.77, h: 0.92, d: 0.2, y, z: 1.38 }); y = beam(p, 8.5, 0.32, y, 0.2, 0, 1.38)
    for (const s of [-1, 1]) p.box(0.2, y - 0.16, 2.9, KIND.ashlar, s * 4.17, 0.16, -0.05)
    p.box(8.4, y - 0.16, 0.2, KIND.ashlar, 0, 0.16, -1.45); p.box(8.5, 0.05, 2.7, KIND.roof, 0, y - 0.06, -0.1)
    p.box(7.4, 0.62, 1.5, KIND.ashlar, 0, y, -0.2); for (let i = 0; i < 10; i++) p.box(0.28, 0.3, 0.02, KIND.dark, -3.1 + i * 0.69, y + 0.17, 0.56)
    // 會堂不用山牆，用長向瓦頂
    const g = new THREE.BoxGeometry(7.6, 0.05, 0.95); for (const s of [-1, 1]) p.add(g, KIND.roof, 0, y + 0.8, -0.2 + s * 0.44, { rx: s * 0.42 })
    parts.basilica = p.done() }

  // 檔案館：高牆基座，上面一排拱廊，正面朝東
  { const p = new Part(ID.tabularium, 20, 55, Math.PI / 2)
    p.box(7.8, 1.45, 2.4, KIND.ashlar, 0, 0, 0, { shade: 0.9 }).box(7.95, 0.1, 2.55, KIND.marble, 0, 1.4, 0)
    for (let i = 0; i < 6; i++) p.box(0.26, 0.42, 0.03, KIND.dark, -3.05 + i * 1.22, 0.62, 1.2)
    p.box(0.52, 0.86, 0.03, KIND.dark, 0.05, 0, 1.2)
    let y = arcade(p, { n: 9, bay: 0.84, h: 1.16, d: 0.3, y: 1.5, z: 0.95 }); y = entablature(p, 7.7, 0.4, y, 0.22, 0, 0.95)
    p.box(7.5, y - 1.5, 0.2, KIND.ashlar, 0, 1.5, -1.05); for (const s of [-1, 1]) p.box(0.25, y - 1.5, 2.1, KIND.ashlar, s * 3.7, 1.5, 0)
    p.box(7.6, 0.06, 2.2, KIND.roof, 0, y - 0.05, 0)
    p.box(6.4, 0.7, 1.3, KIND.ashlar, 0, y, -0.3); for (let i = 0; i < 9; i++) p.box(0.24, 0.32, 0.02, KIND.dark, -2.8 + i * 0.7, y + 0.18, 0.36)
    const g = new THREE.BoxGeometry(6.6, 0.05, 0.85); for (const s of [-1, 1]) p.add(g, KIND.roof, 0, y + 0.86, -0.3 + s * 0.39, { rx: s * 0.4 })
    parts.tabularium = p.done() }

  // 農神殿：高台基、六柱正面，朝東
  { const p = new Part(ID.saturn, 51, 91, Math.PI / 2)
    p.box(2.6, 0.72, 1.8, KIND.ashlar, 0, 0, 0).box(2.7, 0.07, 1.9, KIND.marble, 0, 0.69, 0); steps(p, 1.6, 8, 0.09, 0.075, 0, 0.9)
    for (let i = 0; i < 6; i++) column(p, -1.12 + i * 0.448, 0.76, 0.72, 1.62, 0.085, 22)
    for (const s of [-1, 1]) for (let i = 1; i < 3; i++) column(p, s * 1.12, 0.76, 0.72 - i * 0.46, 1.62, 0.085, 18)
    p.box(2.1, 1.62, 1.0, KIND.ashlar, 0, 0.76, -0.3).box(0.52, 1.12, 0.03, KIND.dark, 0, 0.76, 0.2)
    const y = entablature(p, 2.5, 1.75, 2.38, 0.3); gable(p, 2.75, 1.95, y, 0.58)
    parts.saturn = p.done() }

  // II 講壇：弧面朝南，船首、欄杆、五根紀念柱
  { const p = new Part(ID.rostra, 53, 56.5)
    const s = new THREE.Shape(); s.moveTo(-1.3, -0.45); s.lineTo(1.3, -0.45); s.lineTo(1.3, 0.35); s.quadraticCurveTo(0, 0.95, -1.3, 0.35); s.closePath()
    const slab = (h) => { const g = extrude(s, h, 20); g.rotateX(Math.PI / 2); g.translate(0, h, 0); return g }
    p.add(slab(0.5), KIND.ashlar, 0, 0, 0); const top = slab(0.06); top.scale(1.04, 1, 1.05); p.add(top, KIND.marble, 0, 0.5, 0)
    for (let i = 0; i < 7; i++) { const x = -1.05 + i * 0.35, z = 0.35 + 0.3 * (1 - (x / 1.3) ** 2); p.add(new THREE.ConeGeometry(0.055, 0.26, 8), KIND.bronze, x, 0.3, z + 0.12, { rx: Math.PI / 2 }) }
    for (let i = 0; i < 5; i++) { const x = -1.08 + i * 0.54; p.box(0.24, 0.3, 0.24, KIND.marble, x, 0.56, -0.28); column(p, x, 0.86, -0.28, 1.5, 0.07, 20); p.box(0.2, 0.06, 0.2, KIND.marble, x, 2.36, -0.28); statue(p, x, 2.42, -0.28, 0.4) }
    p.box(0.5, 0.56, 0.42, KIND.marble, 0.92, 0.56, 0.2).box(0.58, 0.06, 0.5, KIND.marble, 0.92, 0.56, 0.2).box(0.58, 0.06, 0.5, KIND.marble, 0.92, 1.09, 0.2)
    statue(p, -0.3, 0.56, 0.3, 0.42, -0.5)
    parts.rostra = p.done() }

  // IV 元老院：磚造高堂，正面朝南，中央銅門（門扇另外做，可以打開）
  { const p = new Part(ID.curia, 92, 24)
    const s = new THREE.Shape(); s.moveTo(-1.2, 0); s.lineTo(1.2, 0); s.lineTo(1.2, 2.5); s.lineTo(-1.2, 2.5); s.closePath()
    const door = new THREE.Path([[-0.36, 0.2], [-0.36, 1.42], [0.36, 1.42], [0.36, 0.2]].map((q) => new THREE.Vector2(...q))); s.holes.push(door)
    for (const x of [-0.72, 0, 0.72]) s.holes.push(new THREE.Path([[x - 0.16, 1.78], [x - 0.16, 2.24], [x + 0.16, 2.24], [x + 0.16, 1.78]].map((q) => new THREE.Vector2(...q))))
    p.add(extrude(s, 0.16), KIND.brick, 0, 0, 1.24)
    for (const x of [-1, 1]) p.box(0.16, 2.5, 2.6, KIND.brick, x * 1.12, 0, -0.06)
    p.box(2.4, 2.5, 0.16, KIND.brick, 0, 0, -1.32)
    for (const x of [-0.72, 0, 0.72]) p.box(0.4, 0.5, 0.02, KIND.dark, x, 1.76, 1.2)
    // 門框與門楣
    for (const x of [-1, 1]) p.box(0.1, 1.24, 0.08, KIND.marble, x * 0.41, 0.2, 1.43)
    p.box(0.92, 0.1, 0.1, KIND.marble, 0, 1.42, 1.44).box(1.06, 0.05, 0.18, KIND.marble, 0, 1.52, 1.46)
    for (const x of [-1, 1]) p.box(0.14, 2.42, 0.06, KIND.marble, x * 1.13, 0.08, 1.42)
    p.box(2.5, 0.08, 2.9, KIND.marble, 0, 0, 0)
    p.box(2.3, 0.2, 0.45, KIND.ashlar, 0, 0, 1.62); steps(p, 2.3, 3, 0.05, 0.1, 0, 1.845) // 門前的平臺：帶路的人站在這裡
    const y = entablature(p, 2.42, 2.82, 2.5, 0.22); gable(p, 2.62, 3.0, y, 0.66)
    parts.curia = p.done() }

  // 卡斯托神殿：留下三根柱的著名遺跡
  { const p = new Part(ID.castor, 175, 118, Math.PI)
    p.box(2.2, 0.8, 3.4, KIND.ashlar, 0, 0, -0.1, { shade: 0.86 }).box(1.5, 0.24, 1.6, KIND.ashlar, -0.3, 0.8, -0.8, { shade: 0.86 }); steps(p, 1.7, 7, 0.1, 0.085, 0, 1.6)
    for (let i = 0; i < 3; i++) column(p, 0.92, 0.8, 0.95 - i * 0.62, 2.35, 0.115, 26)
    p.box(0.3, 0.16, 1.62, KIND.marble, 0.92, 3.15, 0.33).box(0.28, 0.14, 1.5, KIND.marble, 0.92, 3.31, 0.3, { shade: 0.9 }).box(0.44, 0.08, 1.3, KIND.marble, 0.92, 3.45, 0.26)
    for (const [x, z, h] of [[-0.92, 1.0, 0.5], [-0.92, 0.38, 0.26], [0.3, 1.1, 0.2]]) p.add(lathe([[0.15, 0], [0.13, 0.08], [0.115, 0.1], [0.112, h], [0, h]], 18), KIND.column, x, 0.8, z)
    parts.castor = p.done() }

  // 灶神殿：圓形
  { const p = new Part(ID.vesta, 196, 74)
    p.add(lathe([[1.12, 0], [1.12, 0.36], [1.18, 0.38], [1.18, 0.44], [0, 0.44]], 40), KIND.ashlar)
    p.add(lathe([[0.66, 0.44], [0.66, 1.9]], 32), KIND.ashlar); p.box(0.4, 0.95, 0.06, KIND.dark, -0.64, 0.44, 0, { ry: Math.PI / 2 })
    for (let i = 0; i < 14; i++) { const a = ((i + 0.5) / 14) * Math.PI * 2; column(p, Math.cos(a) * 0.98, 0.44, Math.sin(a) * 0.98, 1.42, 0.07, 16) }
    p.add(lathe([[0.9, 1.86], [1.08, 1.86], [1.08, 1.98], [1.06, 1.98], [1.06, 2.06], [1.18, 2.08], [1.2, 2.14], [1.1, 2.15]], 40), KIND.marble)
    p.add(lathe([[1.16, 2.14], [0.24, 2.62], [0.24, 2.7], [0.1, 2.76], [0.06, 2.92], [0, 2.94]], 40), KIND.roof)
    parts.vesta = p.done() }

  // 周圍的城：平面圖上淡色的街區
  { const list = []
    const block = (x0, y0, x1, y1, h, n, along = 'x') => { for (let i = 0; i < n; i++) {
      const t0 = i / n, t1 = (i + 1) / n, ax = along === 'x' ? [x0 + (x1 - x0) * t0, x0 + (x1 - x0) * t1, y0, y1] : [x0, x1, y0 + (y1 - y0) * t0, y0 + (y1 - y0) * t1]
      const w = (ax[1] - ax[0]) / 10 - 0.05, d = (ax[3] - ax[2]) / 10 - 0.05, H = h * (0.75 + 0.5 * Math.abs(Math.sin(i * 7.3 + x0)))
      const p = new Part(ID.city, (ax[0] + ax[1]) / 2, (ax[2] + ax[3]) / 2, w < d ? Math.PI / 2 : 0), W = Math.max(w, d), D = Math.min(w, d)
      p.box(W, H, D, KIND.city, 0, 0, 0, { shade: 0.92 }); for (let k = 0; k < Math.floor(W / 0.34); k++) for (const f of [-1, 1]) p.box(0.09, 0.15, 0.01, KIND.dark, -W / 2 + 0.2 + k * 0.34, H * 0.55, f * (D / 2 + 0.004), { shade: 0.8 })
      const r = new THREE.BoxGeometry(W + 0.08, 0.035, D * 0.56 + 0.04); for (const f of [-1, 1]) p.add(r, KIND.roof, 0, H + D * 0.11, f * D * 0.26, { rx: f * 0.42 })
      list.push(p.done()) } }
    block(0, -8, 70, 6, 1.0, 7); block(112, 0, 208, 12, 1.25, 8); block(212, -6, 226, 40, 1.1, 4, 'y'); block(60, 141, 156, 154, 0.9, 8); block(190, 134, 224, 152, 0.8, 3); block(-22, 100, 3, 150, 1.2, 4, 'y')
    block(-26, 2, -4, 96, 1.9, 7, 'y'); block(-52, -10, -30, 120, 2.6, 8, 'y'); block(20, 152, 60, 166, 1.0, 3); block(78, -14, 210, -3, 1.5, 9)
    // 散落的柱鼓與石塊
    const p = new Part(ID.city, 110, 75)
    for (const [x, y, w, d, h] of [[133, 54, 3, 2, 0.09], [127, 50, 1.5, 1.1, 0.2], [141, 57, 1.2, 1.2, 0.26]]) p.box(w, h, d, KIND.ashlar, X(x), 0, Z(y), { shade: 0.9 }) // 只剩地基的街區
    for (const [x, y, r] of [[150, 92, 0.4], [139, 100, 1.2], [161, 84, 2.1], [106, 86, 0.2], [184, 92, 1.7]]) p.add(lathe([[0, -0.16], [0.13, -0.16], [0.125, 0.16], [0, 0.16]], 18), KIND.column, X(x), 0.125, Z(y), { rx: Math.PI / 2, ry: r })
    for (const [x, y, r] of [[146, 95, 0.4], [166, 90, 0.9], [100, 78, 1.4], [178, 88, 0.1]]) p.box(0.3, 0.14, 0.18, KIND.marble, X(x), 0, Z(y), { ry: r })
    // 街上的人，給畫面一個尺度；都站在路線旁邊，不擋路
    for (const [x, y, r] of [[126, 85, 0], [129, 86, 2], [98, 59, 1], [84, 82, 3], [142, 85, 2.4], [168, 78, 0.6], [108, 46, 1.1], [73, 38, 0.4], [75, 36.5, 2.5], [154, 83, 1]]) statue(p, X(x), 0, Z(y), 0.21, r)
    list.push(p.done()); parts.city = mergeGeometries(list) }

  const ground = new THREE.PlaneGeometry(90, 70); ground.rotateX(-Math.PI / 2)
  ground.setAttribute('meta', new THREE.BufferAttribute(new Float32Array(ground.attributes.position.count * 4).map((_, i) => (i % 4 === 0 ? KIND.ground : i % 4 === 1 ? 1 : 0)), 4))
  parts.ground = mergeGeometries([ground.toNonIndexed()].map((g) => { g.deleteAttribute('uv'); return g }))
  return parts
}

function statue(p, x, y, z, h, ry = 0) { // 披袍的人：只求剪影
  const k = h, body = lathe([[0.125 * k, 0], [0.13 * k, 0.08 * k], [0.115 * k, 0.4 * k], [0.13 * k, 0.6 * k], [0.15 * k, 0.76 * k], [0.12 * k, 0.82 * k], [0.04 * k, 0.85 * k], [0.04 * k, 0.88 * k]], 12)
  body.scale(1, 1, 0.66); const head = new THREE.SphereGeometry(0.062 * k, 10, 8); head.scale(0.9, 1.15, 1)
  p.add(body, KIND.figure, x, y, z, { ry, shade: 0.86 }).add(head, KIND.figure, x, y + 0.935 * k, z, { shade: 0.9 })
  const c = Math.cos(ry), n = Math.sin(ry), at = (a, b) => [x + (a * c + b * n) * k, z + (-a * n + b * c) * k] // 搭在臂上的袍褶
  const [ax, az] = at(-0.12, 0.07); p.add(new THREE.CylinderGeometry(0.035 * k, 0.05 * k, 0.5 * k, 7), KIND.figure, ax, y + 0.44 * k, az, { ry, shade: 0.7 })
  const [bx, bz] = at(0.02, 0.09); p.add(new THREE.CylinderGeometry(0.028 * k, 0.034 * k, 0.32 * k, 7), KIND.figure, bx, y + 0.63 * k, bz, { ry, rz: 1.0, shade: 0.8 })
}

// 銅門：兩扇，繞門軸旋轉
export function buildDoors() {
  const leaf = (s) => { const p = new Part(ID.curia, 110, 75), w = 0.355; p.m.identity()
    p.box(w, 1.21, 0.045, KIND.bronze, s * w / 2, 0, 0)
    for (let i = 0; i < 4; i++) { p.box(w * 0.7, 0.21, 0.02, KIND.bronze, s * w / 2, 0.07 + i * 0.285, 0.026, { shade: 1.5 }); p.add(new THREE.SphereGeometry(0.018, 8, 6), KIND.bronze, s * w * 0.22, 0.045 + i * 0.285, 0.03, { shade: 1.6 }) }
    p.add(new THREE.TorusGeometry(0.035, 0.008, 6, 14), KIND.bronze, s * w * 0.86, 0.62, 0.05, { shade: 1.8 })
    return p.done() }
  return [leaf(1), leaf(-1)]
}
export const DOOR = { x: X(92), y: 0.2, z: Z(24) + 1.33, half: 0.36, h: 1.21 }
export const BUST = { x: X(53) + 0.92, y: 1.15, z: Z(56.5) + 0.2 }
// 提案十一（雅典）共用的積木
export { Part, lathe, tri, extrude, steps, statue }
