// 廣場導覽：他走的路、每一站鏡頭站在哪裡看哪裡，以及跟著他走的平滑鏡頭軌道。提案五、七、十共用。
// 路線是平面圖座標；鏡位是世界座標（x =（平面圖 x − 110）/ 10，z =（平面圖 y − 75）/ 10）。
// 路線從講壇東側經過胸像，走到檔案館正前方，再回頭到元老院：全程不會走到建築後面，鏡頭也有空間跟著
export const LOOP = [[112, 71], [92, 70], [78, 67.5], [72.6, 59], [68, 49.2], [57, 44.8], [48.5, 43.8], [44.4, 41.4], [48.5, 38.6], [60, 40], [73, 45.2], [84, 49.8]]

/** 鏡位：p 站的位置、t 看的位置。s 是不是手機 */
export const views = (s) => ({
  forum: { p: [5.59, 1.84, 1.34], t: [-4, 1.7, -1.5], fov: s ? 52 : 40 },
  near: { p: [0.9, 1.55, 1.0], t: [-4.8, 1.45, -1.6], fov: s ? 56 : 42 }, // 往講壇走
  rostra: { p: [-2.6, 1.25, 2.3], t: [s ? -4.5 : -4.95, 1.25, -1.7], fov: s ? 64 : 47 }, // 講壇正面：五根柱、船首、胸像都在畫面裡
  rostra2: { p: [-2.45, 1.2, 2.05], t: [s ? -4.5 : -4.95, 1.22, -1.75], fov: s ? 64 : 47 },
  pass: { p: [-2.85, 1.1, 0.35], t: [-4.9, 1.2, -2.6], fov: s ? 60 : 48 }, // 跟著他經過胸像
  round: { p: [-3.35, 1.08, -1.5], t: [-6.4, 1.3, -3.3], fov: s ? 60 : 52 },
  tab: { p: [-3.45, 1.12, -3.0], t: [-8, 1.72, -3.05], fov: s ? 66 : 56 }, // 檔案館：站在正前方，鏡頭和牆面垂直
  tab2: { p: [-3.75, 1.1, -3.0], t: [-8, 1.78, -3.05], fov: s ? 66 : 56 },
  back: { p: [-3.2, 1.15, -1.55], t: [-5.4, 1.35, -3.9], fov: s ? 60 : 50 }, // 退出來，讓他走到前面
  cross: { p: [-2.1, 1.12, 0.1], t: [s ? -3.1 : -2.5, 1.3, -4.2], fov: s ? 50 : 44 },
})

const slope = (t, y) => { const n = t.length, d = [], m = Array(n).fill(0); for (let i = 0; i < n - 1; i++) d.push((y[i + 1] - y[i]) / (t[i + 1] - t[i])); for (let i = 1; i < n - 1; i++) if (d[i - 1] * d[i] > 0) { const a = 2 * (t[i + 1] - t[i]) + t[i] - t[i - 1], b = t[i + 1] - t[i] + 2 * (t[i] - t[i - 1]); m[i] = (a + b) / (a / d[i - 1] + b / d[i]) } return m }
/** 平滑通過每個關鍵點（單調三次內插，不會衝過頭），回傳 GSAP 的 tween 設定。keys：[時間, { 屬性 }]；map 可以換成別種鏡頭參數 */
export function rail(keys, map = (o) => o, per = 6) {
  const t = keys.map((k) => k[0]), a = t[0], b = t.at(-1), N = Math.max(8, Math.round((b - a) * per)), names = Object.keys(keys[0][1]), Y = {}, M = {}, out = {}
  for (const k of names) { Y[k] = keys.map((q) => q[1][k]); M[k] = slope(t, Y[k]) }
  for (let j = 0; j <= N; j++) { const x = a + ((b - a) * j) / N; let i = 0; while (i < t.length - 2 && x > t[i + 1]) i++; const h = t[i + 1] - t[i], u = Math.min(1, (x - t[i]) / h), o = {}
    for (const k of names) o[k] = (2 * u ** 3 - 3 * u * u + 1) * Y[k][i] + (u ** 3 - 2 * u * u + u) * h * M[k][i] + (3 * u * u - 2 * u ** 3) * Y[k][i + 1] + (u ** 3 - u * u) * h * M[k][i + 1]
    for (const [k, y] of Object.entries(map(o))) (out[k] ??= []).push(y) }
  return { at: a, vars: { keyframes: { ...out, easeEach: 'none', ease: 'none' }, duration: b - a, ease: 'none' } }
}
/** 鏡位 → { px, py, pz, tx, ty, tz, fov, ox, oy } */
export const stand = (o, ox = 0, oy = 0) => ({ px: o.p[0], py: o.p[1], pz: o.p[2], tx: o.t[0], ty: o.t[1], tz: o.t[2], fov: o.fov, ox, oy })
/** 位置＋目標 → 距離、方位、俯角 */
export const toOrbit = ({ px, py, pz, tx, ty, tz, ...rest }) => { const x = px - tx, y = py - ty, z = pz - tz, d = Math.hypot(x, y, z); return { tx, ty, tz, d, yaw: Math.atan2(x, z) * 180 / Math.PI, pitch: Math.asin(y / d) * 180 / Math.PI, ...rest } }
