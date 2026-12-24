// 迷宮的平面：古羅馬馬賽克常見的方形單線迷宮，由下方進入，不分岔，走完每一圈才到中心。
export const N = 7
const key = (x, y) => `${x},${y}`

const ring = (k) => { // 第 k 圈的格子，從正下方順時針
  const c = []
  for (let x = 0; x > -k; x--) c.push([x, -k])
  for (let y = -k; y < k; y++) c.push([-k, y])
  for (let x = -k; x < k; x++) c.push([x, k])
  for (let y = k; y > -k; y--) c.push([k, y])
  for (let x = k; x > 0; x--) c.push([x, -k])
  return c
}

export function buildPath() {
  const sector = (k, i) => { const r = ring(k); return i === 0 ? r.slice(0, 2 * k + 1) : i === 1 ? r.slice(2 * k + 1, 6 * k) : r.slice(6 * k) }
  const path = [[0, -N - 3], [0, -N - 2], [0, -N - 1]]
  let flip = false
  const sweep = (k, i) => { const s = sector(k, i); path.push(...(flip ? s.reverse() : s)); flip = !flip }
  for (let k = N; k >= 1; k--) sweep(k, 0)
  flip = false
  for (let k = 1; k <= N; k++) sweep(k, 1)
  flip = false
  for (let k = N; k >= 2; k--) sweep(k, 2)
  path.push([1, -1], [0, -1.0001]) // 收進中心前的最後一彎
  path.pop(); path.push([1, 0], [0, 0])
  return path
}

/** 相鄰兩格若不是前後步，中間就有牆；把同一直線上的牆併成長條。 */
export function buildWalls(path) {
  const order = new Map(path.map((c, i) => [key(...c), i]))
  const joined = (a, b) => { const i = order.get(a), j = order.get(b); return i !== undefined && j !== undefined && Math.abs(i - j) === 1 }
  const H = new Map(), V = new Map() // H：橫牆（y 固定），V：直牆（x 固定）
  const add = (m, line, at) => (m.get(line) ?? m.set(line, []).get(line)).push(at)
  for (let x = -N; x <= N; x++) for (let y = -N - 1; y <= N; y++) if (!joined(key(x, y), key(x, y + 1)) ) add(H, y + 0.5, x)
  for (let y = -N; y <= N; y++) for (let x = -N - 1; x <= N; x++) if (!joined(key(x, y), key(x + 1, y))) add(V, x + 0.5, y)
  const out = []
  const merge = (m, horizontal) => m.forEach((list, line) => {
    list.sort((a, b) => a - b)
    let from = list[0], to = list[0]
    const flush = () => out.push(horizontal ? { x: (from + to) / 2, y: line, w: to - from + 1, d: 0 } : { x: line, y: (from + to) / 2, w: 0, d: to - from + 1 })
    for (const at of list.slice(1)) { if (at === to + 1) to = at; else { flush(); from = to = at } }
    flush()
  })
  merge(H, true); merge(V, false)
  return out
}

/** 路徑上第 t 格的位置，轉角以二次曲線修圓。回傳世界座標 [x, z]（下方＝+z）。 */
export function sampler(path) {
  const at = (i) => path[Math.max(0, Math.min(path.length - 1, i))]
  return (t) => {
    const k = Math.max(0, Math.min(path.length - 1, Math.round(t))), f = Math.max(0, Math.min(1, t - k + 0.5))
    const [a, b, c] = [at(k - 1), at(k), at(k + 1)]
    const p = [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2], q = [(b[0] + c[0]) / 2, (b[1] + c[1]) / 2]
    const g = 1 - f
    return [g * g * p[0] + 2 * g * f * b[0] + f * f * q[0], -(g * g * p[1] + 2 * g * f * b[1] + f * f * q[1])]
  }
}
