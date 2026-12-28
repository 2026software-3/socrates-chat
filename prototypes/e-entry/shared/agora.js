// 雅典阿哥拉的 3D 模型（提案十一）。配置見 agora-plan.js；積木、材質與刻線和羅馬廣場共用。
// 蘇格拉底在世時（約西元前 410 年）的樣子，柱子都是多立克式：沒有柱礎、柱頭是一塊圓墊加方板。示意重建，不是考古復原。
import * as THREE from 'three'
import { mergeGeometries } from 'three/addons/utils/BufferGeometryUtils.js'
import { Part, lathe, tri, extrude, steps, statue, KIND, X, Z } from './forum.js'
import { drawAgora } from './agora-plan.js'

export const ID = { ground: 0, metroon: 1, heroes: 2, zeus: 3, basileios: 4, south: 5, hephaistos: 6, tholos: 7, city: 8 }
export const BUST = { x: X(78), y: 0.98, z: Z(47), id: ID.city }

const cache = new Map()
function doric(p, x, y, z, h, r, seg = 16) {
  const key = [h, r, seg].join()
  if (!cache.has(key)) { const c = r * 1.15, shaft = []; for (let i = 0; i <= 6; i++) { const t = i / 6; shaft.push([r * (1 - 0.2 * t ** 1.5), (h - c) * t]) }
    cache.set(key, { shaft: lathe(shaft, seg), cap: lathe([[r * 0.8, h - c], [r * 0.86, h - c * 0.94], [r * 0.82, h - c * 0.88], [r * 1.24, h - c * 0.5], [r * 1.28, h - c * 0.42]], seg) }) }
  const g = cache.get(key); p.add(g.shaft, KIND.column, x, y, z).add(g.cap, KIND.marble, x, y, z).box(r * 2.7, r * 0.48, r * 2.7, KIND.marble, x, y + h - r * 0.48, z)
}
/** 多立克檐部：素面楣樑、三槽板、挑檐。faces：哪幾面有三槽板 */
function frieze(p, w, d, y, h, x = 0, z = 0, gap = 0.2, faces = ['f', 'b', 'l', 'r']) {
  p.box(w, h * 0.38, d, KIND.marble, x, y, z).box(w + 0.02, h * 0.06, d + 0.02, KIND.marble, x, y + h * 0.38, z).box(w - 0.015, h * 0.36, d - 0.015, KIND.marble, x, y + h * 0.44, z, { shade: 0.88 }).box(w + h * 0.5, h * 0.2, d + h * 0.5, KIND.marble, x, y + h * 0.8, z)
  const tg = (n, len, put) => { for (let i = 0; i <= n; i++) for (const k of [-1, 0, 1]) put(-len / 2 + (i / n) * len + k * gap * 0.13) }
  for (const f of faces) { const along = f === 'f' || f === 'b', len = (along ? w : d) - gap * 0.4, s = f === 'f' || f === 'r' ? 1 : -1
    tg(Math.max(2, Math.round(len / gap)), len, (t) => (along ? p.box(gap * 0.09, h * 0.36, 0.02, KIND.marble, x + t, y + h * 0.44, z + s * d / 2) : p.box(0.02, h * 0.36, gap * 0.09, KIND.marble, x + s * w / 2, y + h * 0.44, z + t))) }
  return y + h
}
/** 山牆朝前後的瓦頂 */
function pediment(p, w, d, y, h, x = 0, z = 0) {
  const frame = tri(w, h); frame.holes.push(new THREE.Path([[-w / 2 + h * 0.75, h * 0.14], [0, h * 0.78], [w / 2 - h * 0.75, h * 0.14]].map((q) => new THREE.Vector2(...q))))
  for (const f of [d / 2 - 0.07, -d / 2 - 0.02]) p.add(extrude(frame, 0.09), KIND.marble, x, y, z + f)
  p.add(extrude(tri(w * 0.97, h * 0.96), d - 0.1), KIND.marble, x, y, z - d / 2 + 0.02, { shade: 0.8 })
  const len = Math.hypot(w / 2, h) + 0.05, a = Math.atan2(h, w / 2); for (const s of [-1, 1]) p.add(new THREE.BoxGeometry(len, 0.04, d + 0.12), KIND.roof, x + s * w / 4, y + h / 2 + 0.03, z, { rz: -s * a })
}
/** 屋脊沿長邊的瓦頂 */
function ridge(p, w, d, y, h, x = 0, z = 0) {
  p.add(extrude(tri(d, h), w), KIND.marble, x - w / 2, y, z, { ry: Math.PI / 2, shade: 0.84 })
  const len = Math.hypot(d / 2, h) + 0.05, a = Math.atan2(h, d / 2); for (const s of [-1, 1]) p.add(new THREE.BoxGeometry(w + 0.1, 0.04, len), KIND.roof, x, y + h / 2 + 0.03, z + s * d / 4, { rx: s * a })
}
const row = (n, a, b, put) => { for (let i = 0; i < n; i++) put(n > 1 ? a + ((b - a) * i) / (n - 1) : (a + b) / 2) }

function tree(p, px, py, s, k = 0) { // 懸鈴木：客蒙在阿哥拉種的樹
  const x = X(px), z = Z(py); p.add(lathe([[0.05 * s, 0], [0.034 * s, 0.4 * s], [0.03 * s, 0.75 * s]], 8), KIND.figure, x, 0, z, { shade: 0.6 })
  for (const [a, b, c, r] of [[0, 1.02, 0, 0.34], [0.24, 0.84, 0.08, 0.24], [-0.23, 0.88, 0.05, 0.25], [0.05, 0.8, 0.24, 0.23], [-0.04, 0.84, -0.24, 0.24]]) { const g = new THREE.IcosahedronGeometry(r * s, 2), q = g.attributes.position; for (let i = 0; i < q.count; i++) { const t = 1 + 0.13 * Math.sin(q.getX(i) * 31 / s + k) * Math.sin(q.getY(i) * 27 / s + k * 2) * Math.sin(q.getZ(i) * 29 / s); q.setXYZ(i, q.getX(i) * t, q.getY(i) * t * 0.86, q.getZ(i) * t) } g.deleteAttribute('uv'); g.computeVertexNormals(); p.add(g, KIND.figure, x + a * s, b * s, z + c * s, { ry: k, shade: 0.78 }) }
}

export function buildAgora() {
  const parts = {}, E = Math.PI / 2
  // Γ 宙斯柱廊：兩翼往前伸，中間九柱、兩翼各六柱，朝東。相傳他在這裡和朋友談話
  { const p = new Part(ID.zeus, 61, 49, E), F = 0.12, H = 1.12, R = 0.052
    p.box(4.24, 0.06, 1.3, KIND.marble, 0, 0, -0.08).box(4.16, F, 1.22, KIND.marble, 0, 0, -0.08)
    for (const s of [-1, 1]) p.box(1.06, 0.06, 1.86, KIND.marble, s * 1.59, 0, 0.2).box(0.98, F, 1.78, KIND.marble, s * 1.59, 0, 0.2)
    p.box(4.1, H, 0.1, KIND.ashlar, 0, F, -0.6, { shade: 0.8 }); for (const s of [-1, 1]) p.box(0.1, H, 1.1, KIND.ashlar, s * 2.0, F, -0.1)
    row(9, -0.94, 0.94, (x) => doric(p, x, F, 0.44, H, R)); row(7, -1.65, 1.65, (x) => doric(p, x, F, -0.1, H, R * 0.8, 12))
    for (const s of [-1, 1]) { row(6, s * 1.59 - 0.41, s * 1.59 + 0.41, (x) => doric(p, x, F, 1.0, H, R)); for (const t of [-1, 1]) row(2, 0.63, 0.82, (z) => t * s < 0 && doric(p, s * 1.59 + t * 0.41, F, z, H, R, 14)); p.box(0.1, H, 0.42, KIND.ashlar, s * 2.0, F, 0.66) }
    p.box(4.0, H * 0.6, 0.012, KIND.marble, 0, F + H * 0.25, -0.545, { shade: 1.05 }) // 牆上的畫
    const y = frieze(p, 4.12, 1.16, F + H, 0.24, 0, -0.08, 0.21, ['f', 'b', 'l', 'r']); ridge(p, 4.2, 1.26, y, 0.34, 0, -0.08)
    for (const s of [-1, 1]) { frieze(p, 0.96, 1.6, F + H, 0.24, s * 1.59, 0.28, 0.19, ['f', 'l', 'r']); pediment(p, 1.08, 1.7, y, 0.3, s * 1.59, 0.28); statue(p, s * 1.59, y + 0.32, 1.06, 0.3) }
    parts.zeus = p.done() }

  // 王者柱廊：小而舊，八柱夾在兩牆之間，朝東；門前是執政官宣誓的石頭
  { const p = new Part(ID.basileios, 65.5, 15, E), F = 0.12, H = 0.98
    p.box(2.08, 0.06, 1.18, KIND.marble, 0, 0, 0).box(2.0, F, 1.1, KIND.marble, 0, 0, 0)
    p.box(1.94, H, 0.1, KIND.ashlar, 0, F, -0.48, { shade: 0.8 }); for (const s of [-1, 1]) p.box(0.1, H, 1.02, KIND.ashlar, s * 0.92, F, 0)
    row(8, -0.75, 0.75, (x) => doric(p, x, F, 0.45, H, 0.048)); row(4, -0.6, 0.6, (x) => doric(p, x, F, -0.05, H, 0.04, 12)); p.box(0.34, 0.7, 0.03, KIND.dark, 0, F, -0.42)
    const y = frieze(p, 1.96, 1.04, F + H, 0.22, 0, 0, 0.21); ridge(p, 2.06, 1.14, y, 0.32); for (const s of [-1, 1]) statue(p, s * 0.98, y + 0.3, 0, 0.28, E)
    parts.basileios = p.done() }

  // ΣΤ 檔案館：舊議事廳，後來是眾神之母的聖所和國家檔案庫。方形、四坡頂，朝東
  { const p = new Part(ID.metroon, 58, 86, E), F = 0.18, H = 1.34
    steps(p, 2.3, 3, 0.06, 0.07, 0, 1.02); p.box(2.24, F, 2.2, KIND.marble, 0, 0, 0)
    for (const s of [-1, 1]) p.box(0.14, H, 2.1, KIND.ashlar, s * 1.0, F, 0).box(0.18, H, 0.16, KIND.marble, s * 1.0, F, 0.98)
    p.box(2.0, H, 0.12, KIND.ashlar, 0, F, -1.0).box(1.96, H, 0.1, KIND.ashlar, 0, F, 0.5, { shade: 0.86 })
    row(5, -0.64, 0.64, (x) => doric(p, x, F, 0.97, H, 0.066, 20))
    p.box(0.4, 1.0, 0.03, KIND.dark, 0, F, 0.56).box(0.5, 0.06, 0.06, KIND.marble, 0, F + 1.0, 0.57); for (const s of [-1, 1]) { p.box(0.05, 1.0, 0.05, KIND.marble, s * 0.225, F, 0.57); p.box(0.36, 0.72, 0.02, KIND.marble, s * 0.62, F + 0.28, 0.56); for (let i = 0; i < 5; i++) p.box(0.3, 0.014, 0.012, KIND.dark, s * 0.62, F + 0.38 + i * 0.12, 0.572) } // 牆上的石刻文書
    const y = frieze(p, 2.16, 2.16, F + H, 0.28, 0, 0, 0.22), g = new THREE.ConeGeometry(1.66, 0.62, 4, 1); g.rotateY(Math.PI / 4); p.add(g, KIND.roof, 0, y + 0.31, 0)
    parts.metroon = p.done() }

  // Β 圓堂：執政團吃飯、值夜的地方。沒有外圈的柱子，尖頂像一頂遮陽帽
  { const p = new Part(ID.tholos, 58, 111, E)
    p.add(lathe([[1.0, 0], [1.0, 0.07], [0.95, 0.07], [0.95, 0.12], [0, 0.12]], 44), KIND.marble).add(lathe([[0.88, 0.12], [0.88, 1.2]], 44), KIND.ashlar)
    p.add(lathe([[0.88, 1.2], [0.96, 1.21], [0.96, 1.27], [1.04, 1.29], [1.04, 1.34]], 44), KIND.marble).add(lathe([[1.06, 1.33], [0.09, 2.02], [0.05, 2.06], [0.08, 2.12], [0, 2.2]], 44), KIND.roof)
    p.box(0.36, 0.78, 0.06, KIND.dark, 0, 0.12, 0.865).box(0.5, 0.08, 0.1, KIND.marble, 0, 0.9, 0.87); for (const s of [-1, 1]) p.box(0.06, 0.78, 0.1, KIND.marble, s * 0.21, 0.12, 0.865)
    for (const a of [-1.1, -0.6, 0.6, 1.1]) p.box(0.14, 0.22, 0.05, KIND.dark, Math.sin(a) * 0.865, 0.72, Math.cos(a) * 0.865, { ry: a })
    parts.tholos = p.done() }

  // Δ 名祖英雄碑：十位部族英雄的銅像，基座就是全城的公告欄
  { const p = new Part(ID.heroes, 84, 107, E)
    p.box(1.8, 0.06, 0.4, KIND.marble, 0, 0, 0).box(1.7, 0.42, 0.26, KIND.marble, 0, 0.06, 0).box(1.76, 0.06, 0.32, KIND.marble, 0, 0.48, 0)
    row(10, -0.68, 0.68, (x) => statue(p, x, 0.54, 0, 0.44, 0.2 * Math.sin(x * 9)))
    for (const f of [-1, 1]) for (let i = 0; i < 6; i++) { const x = -0.7 + i * 0.28; p.box(0.2, 0.26, 0.012, KIND.marble, x, 0.14, f * 0.136, { shade: 1.1 }); for (let k = 0; k < 4; k++) p.box(0.14, 0.009, 0.01, KIND.dark, x, 0.19 + k * 0.05, f * 0.142) }
    parts.heroes = p.done() }

  // Α 南柱廊：雙排柱，後面一長排房間，朝北
  { const p = new Part(ID.south, 118, 132, Math.PI), F = 0.12, H = 1.02
    p.box(7.84, 0.06, 1.48, KIND.marble, 0, 0, 0).box(7.76, F, 1.4, KIND.marble, 0, 0, 0)
    row(28, -3.72, 3.72, (x) => doric(p, x, F, 0.62, H, 0.05, 14)); row(14, -3.6, 3.6, (x) => doric(p, x, F, 0.3, H, 0.04, 10))
    p.box(7.7, H, 0.08, KIND.ashlar, 0, F, 0, { shade: 0.84 }).box(7.7, H, 0.08, KIND.ashlar, 0, F, -0.64); for (const s of [-1, 1]) p.box(0.08, H, 1.32, KIND.ashlar, s * 3.82, F, 0)
    row(15, -3.55, 3.55, (x) => p.box(0.17, 0.72, 0.02, KIND.dark, x, F, 0.05))
    const y = frieze(p, 7.72, 1.36, F + H, 0.22, 0, 0, 0.22); ridge(p, 7.84, 1.46, y, 0.36)
    parts.south = p.done() }

  // Ε 赫菲斯托斯神殿：六柱乘十三柱，站在山丘上，朝東。工匠之神的家
  { const p = new Part(ID.hephaistos, 25, 60, E), // 山丘用地面的材質：壓平時就是地圖上的等高線
      B = 0.62, F = B + 0.12, H = 0.96, R = 0.062
    for (let i = 0; i < 4; i++) { const k = 1 - i * 0.075, g = new THREE.CylinderGeometry(0.97, 1, B / 4, 56, 1); g.scale(1.92 * k, 1, 2.2 * k); const n = g.attributes.normal; for (let j = 0; j < n.count; j++) n.setXYZ(j, n.getX(j) * 0.2, 1, n.getZ(j) * 0.2); p.add(g, KIND.ground, 0, B / 4 * (i + 0.5), 0) }
    for (let i = 0; i < 3; i++) p.box(1.62 - i * 0.08, 0.04, 3.1 - i * 0.08, KIND.marble, 0, B + i * 0.04, 0)
    row(6, -0.64, 0.64, (x) => { for (const s of [-1, 1]) doric(p, x, F, s * 1.38, H, R, 18) }); row(13, -1.38, 1.38, (z) => { if (Math.abs(z) < 1.3) for (const s of [-1, 1]) doric(p, s * 0.64, F, z, H, R, 16) })
    p.box(0.84, H, 1.9, KIND.ashlar, 0, F, -0.05, { shade: 0.86 }).box(0.34, 0.76, 0.03, KIND.dark, 0, F, 0.91)
    const y = frieze(p, 1.44, 2.92, F + H, 0.26, 0, 0, 0.13); pediment(p, 1.6, 3.08, y, 0.34)
    parts.hephaistos = p.done() }

  // 不是頁面的部分：彩繪柱廊、十二神祭壇、街區、樹、人
  { const list = []
    const block = (x0, y0, x1, y1, h, n, along = 'x') => { for (let i = 0; i < n; i++) {
      const t0 = i / n, t1 = (i + 1) / n, ax = along === 'x' ? [x0 + (x1 - x0) * t0, x0 + (x1 - x0) * t1, y0, y1] : [x0, x1, y0 + (y1 - y0) * t0, y0 + (y1 - y0) * t1]
      const w = (ax[1] - ax[0]) / 10 - 0.05, d = (ax[3] - ax[2]) / 10 - 0.05, H = h * (0.75 + 0.5 * Math.abs(Math.sin(i * 7.3 + x0))), p = new Part(ID.city, (ax[0] + ax[1]) / 2, (ax[2] + ax[3]) / 2, w < d ? E : 0), W = Math.max(w, d), D = Math.min(w, d)
      p.box(W, H, D, KIND.city, 0, 0, 0, { shade: 0.92 }); for (let k = 0; k < Math.floor(W / 0.4); k++) for (const f of [-1, 1]) p.box(0.08, 0.13, 0.01, KIND.dark, -W / 2 + 0.22 + k * 0.4, H * 0.6, f * (D / 2 + 0.004), { shade: 0.8 })
      const r = new THREE.BoxGeometry(W + 0.08, 0.035, D * 0.56 + 0.04); for (const f of [-1, 1]) p.add(r, KIND.roof, 0, H + D * 0.11, f * D * 0.26, { rx: f * 0.42 }); list.push(p.done()) } }
    block(152, -2, 220, 8, 0.9, 8); block(212, 40, 226, 118, 0.8, 8, 'y'); block(60, 144, 180, 156, 0.7, 12); block(-2, 96, 32, 124, 0.7, 4); block(0, -4, 50, 7, 0.8, 6); block(-30, 0, -6, 130, 0.9, 11, 'y'); block(100, -18, 216, -7, 0.9, 11); block(-56, -10, -36, 140, 1.1, 10, 'y'); block(0, 7, 26, 20, 0.6, 3)
    { const p = new Part(ID.city, 124, 7, 0); p.box(3.66, 0.12, 0.96, KIND.marble, 0, 0, 0).box(3.5, 1, 0.08, KIND.ashlar, 0, 0.12, -0.42); for (const s of [-1, 1]) p.box(0.08, 1, 0.86, KIND.ashlar, s * 1.74, 0.12, 0); row(14, -1.58, 1.58, (x) => doric(p, x, 0.12, 0.38, 1, 0.048, 12)); const y = frieze(p, 3.58, 0.9, 1.12, 0.22, 0, 0, 0.24, ['f']); ridge(p, 3.68, 1.0, y, 0.3); list.push(p.done()) }
    const p = new Part(ID.city, 110, 75)
    p.box(0.46, 0.08, 0.46, KIND.marble, BUST.x, 0, BUST.z).box(0.3, 0.82, 0.3, KIND.marble, BUST.x, 0.08, BUST.z).box(0.36, 0.08, 0.36, KIND.marble, BUST.x, 0.9, BUST.z) // 宙斯柱廊前的方柱：放古典胸像
    p.box(0.24, 0.1, 0.5, KIND.ashlar, X(74), 0, Z(11.5)) // 王者柱廊門前，執政官宣誓的石頭
    { const x = X(98.5), z = Z(31.5); p.box(0.92, 0.05, 0.92, KIND.marble, x, 0, z).box(0.34, 0.26, 0.22, KIND.marble, x, 0.05, z); for (const s of [-1, 1]) for (const t of [-0.42, -0.21, 0, 0.21, 0.42]) if (!(s > 0 && t === 0)) { p.box(0.05, 0.24, 0.05, KIND.marble, x + s * 0.42, 0.05, z + t); p.box(0.05, 0.24, 0.05, KIND.marble, x + t, 0.05, z + s * 0.42) } for (const s of [-1, 1]) p.box(0.9, 0.04, 0.05, KIND.marble, x, 0.29, z + s * 0.42) }
    for (const [x, y, s, k] of [[128, 108, 1, 0], [140, 112, 0.86, 1.3], [112, 113, 0.9, 2.2], [176, 76, 1, 0.7], [188, 92, 0.9, 2.8], [122, 34, 0.9, 1.9], [136, 40, 1, 3.4], [168, 50, 1.05, 0.3], [186, 44, 0.9, 1.1], [44, 90, 0.8, 2], [42, 104, 0.9, 0.9], [48, 22, 0.8, 1.6]]) tree(p, x, y, s, k)
    for (const [x, y, r] of [[128, 88, 0], [130.5, 89, 2], [104, 44, 1], [118, 84, 3], [144, 92, 2.4], [160, 66, 0.6], [77, 32, 1.1], [75.5, 38, 0.4], [77.5, 65, 2.5], [150, 60, 1], [76, 95, 1.2], [79, 118, 0.4]]) statue(p, X(x), 0, Z(y), 0.21, r)
    list.push(p.done()); parts.city = mergeGeometries(list) }

  const ground = new THREE.PlaneGeometry(90, 70); ground.rotateX(-E)
  ground.setAttribute('meta', new THREE.BufferAttribute(new Float32Array(ground.attributes.position.count * 4).map((_, i) => (i % 4 === 0 ? KIND.ground : i % 4 === 1 ? 1 : 0)), 4))
  const g = ground.toNonIndexed(); g.deleteAttribute('uv'); parts.ground = g
  return parts
}
/** 給 createVeduta 的 world。way：大道的直線（平面圖上從 (106, 34) 到 (190, 122)） */
export const AGORA = { build: buildAgora, ID, BUST, DOOR: { x: 0, y: 0, z: 0, half: 0, h: 0 }, plan: drawAgora, way: (() => { const a = [X(106), Z(34)], b = [X(190), Z(122)], l = Math.hypot(b[0] - a[0], b[1] - a[1]), n = [-(b[1] - a[1]) / l, (b[0] - a[0]) / l]; return [...n, n[0] * a[0] + n[1] * a[1]] })() }
