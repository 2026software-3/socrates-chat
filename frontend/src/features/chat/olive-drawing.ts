/** 橄欖樹的刻線：全部由資料即時算成 SVG 路徑，同一個 seed 每次畫出來都一樣。 */
export type Point = readonly [x: number, y: number]
export type Rect = { x: number; y: number; width: number; height: number }
export type Limb = { outline: string; grain: string; length: number; at: (t: number) => Point }
/** 葉子分幾層畫，後一層蓋住前一層，疊在一起才不會變成一團線。 */
export type Foliage = { twigs: string; layers: { blades: string; veins: string }[] }

const LEAF_LAYERS = 4
const RADIANS = Math.PI / 180

export function randomFrom(seed: string): () => number {
  let hash = 2166136261
  for (const char of seed) hash = Math.imul(hash ^ char.charCodeAt(0), 16777619)
  return () => {
    hash = Math.imul(hash ^ (hash >>> 15), 2246822507)
    hash = Math.imul(hash ^ (hash >>> 13), 3266489909)
    hash ^= hash >>> 16
    return (hash >>> 0) / 4294967296
  }
}

export const round = (n: number) => String(Math.round(n * 10) / 10)
const pair = (x: number, y: number) => `${round(x)} ${round(y)}`

function grainLanes(width: number) {
  if (width > 40) return [-0.82, -0.62, -0.4, -0.15, 0.12, 0.34, 0.52, 0.66, 0.78, 0.9]
  if (width > 16) return [-0.6, -0.1, 0.35, 0.6, 0.82]
  return width > 7 ? [0.1, 0.6] : [0.4]
}

/** 一段有粗細與木紋的枝幹，沿著四個控制點的曲線，從 `from` 寬漸變到 `to` 寬。 */
export function limb([a, b, c, d]: readonly [Point, Point, Point, Point], from: number, to: number, seed: string): Limb {
  const random = randomFrom(seed)
  const at = (t: number): Point => {
    const u = 1 - t
    const mix = (i: 0 | 1) => u ** 3 * a[i] + 3 * u * u * t * b[i] + 3 * u * t * t * c[i] + t ** 3 * d[i]
    return [mix(0), mix(1)]
  }
  const length = Math.hypot(d[0] - a[0], d[1] - a[1]) * 1.15
  const steps = Math.max(10, Math.round(length / 7))
  const phase = random() * 6
  const phase2 = random() * 6
  const rings = Array.from({ length: steps + 1 }, (_, i) => {
    const t = i / steps
    const point = at(t)
    const ahead = at(Math.min(1, t + 0.01))
    const behind = at(Math.max(0, t - 0.01))
    const dx = ahead[0] - behind[0]
    const dy = ahead[1] - behind[1]
    const size = Math.hypot(dx, dy) || 1
    const wobble = (Math.sin((t * length) / 17 + phase) * 0.07 + Math.sin((t * length) / 41 + phase2) * 0.1) * Math.min(1, 5 * t, 5 * (1 - t))
    return { point, nx: -dy / size, ny: dx / size, half: ((from + (to - from) * t ** 0.8) / 2) * (1 + wobble) }
  })
  const side = (k: number) => rings.map(({ point, nx, ny, half }) => pair(point[0] + nx * half * k, point[1] + ny * half * k))

  // 木紋順著枝走，背光的右側較密
  let grain = ''
  const right = (rings[steps >> 1]?.nx ?? 0) >= 0 ? 1 : -1
  for (const lane of grainLanes(from)) {
    const line = side(lane * right)
    const dense = lane > 0.3
    let i = Math.floor(random() * 4)
    while (i < steps - 1) {
      const end = Math.min(steps - 1, i + 3 + Math.floor(random() * (dense ? 14 : 7)))
      grain += `M${line.slice(i, end + 1).join('L')}`
      i = end + 1 + Math.floor(random() * (dense ? 2 : 7))
    }
  }
  return { outline: `M${side(1).join('L')}L${side(-1).reverse().join('L')}Z`, grain, length, at }
}

export function emptyFoliage(): Foliage {
  return { twigs: '', layers: Array.from({ length: LEAF_LAYERS }, () => ({ blades: '', veins: '' })) }
}

let nextLayer = 0
function addLeaf(foliage: Foliage, x: number, y: number, degrees: number, scale: number) {
  const cos = Math.cos(degrees * RADIANS) * scale
  const sin = Math.sin(degrees * RADIANS) * scale
  const p = (px: number, py: number) => pair(x + px * cos - py * sin, y + px * sin + py * cos)
  const layer = foliage.layers[nextLayer++ % foliage.layers.length]!
  layer.blades += `M${p(0, 0)}C${p(6, -5)} ${p(17, -5)} ${p(25, 0)}C${p(17, 4)} ${p(6, 4)} ${p(0, 0)}Z`
  layer.veins += `M${p(0, 0)}L${p(20, 0)}M${p(8, 0)}L${p(12, 2)}M${p(13, 0)}L${p(17, 1.6)}`
}

/** 枝上的細枝與葉。 */
export function addLeavesAlong(foliage: Foliage, branch: Limb, seed: string, { from: first = 0.35, to: last = 0.85, step = 0.3, scale = 0.7 } = {}) {
  nextLayer = 0
  const random = randomFrom(`${seed}/leaves`)
  for (let t = first; t <= last; t += step * (1.2 - t * 0.6)) {
    const from = branch.at(t)
    const ahead = branch.at(Math.min(1, t + 0.03))
    const heading = Math.atan2(ahead[1] - from[1], ahead[0] - from[0]) / RADIANS
    for (const turn of [-1, 1]) {
      const angle = heading + turn * (30 + random() * 34)
      const length = (16 + random() * 20) * scale
      const x = from[0] + Math.cos(angle * RADIANS) * length
      const y = from[1] + Math.sin(angle * RADIANS) * length
      foliage.twigs += `M${pair(from[0], from[1])}L${pair(x, y)}`
      addLeaf(foliage, x, y, angle, scale * (0.8 + random() * 0.4))
      for (const spread of [48, -48]) addLeaf(foliage, (from[0] + x) / 2, (from[1] + y) / 2, angle + spread, scale * (0.65 + random() * 0.3))
    }
  }
}

/** 卡片背後長出的葉叢；`amount` 是疏密，只是造型，不代表好壞。 */
export function addSprig(foliage: Foliage, card: Rect, seed: string, amount: number) {
  nextLayer = 0
  const random = randomFrom(`${seed}/sprig`)
  const count = Math.round((card.width / 11) * amount)
  for (let i = 0; i < count; i++) {
    const across = (i + 0.5) / count
    const x = card.x + card.width * across
    addLeaf(foliage, x, card.y + 5, -90 + (across - 0.5) * 110 + (random() - 0.5) * 56, 0.95 + random() * 0.6)
    if (random() > 0.45) addLeaf(foliage, x, card.y - 12 - random() * 9, -90 + (across - 0.5) * 90 + (random() - 0.5) * 90, 0.75 + random() * 0.4)
  }
  for (const [x, facing] of [[card.x + 4, -168], [card.x + card.width - 4, -12]] as const) {
    for (let y = 8; y < card.height * 0.8; y += 13) {
      if (random() < amount) addLeaf(foliage, x, card.y + y, facing + (random() - 0.5) * 80, 0.75 + random() * 0.5)
    }
  }
}

/** 還在想：花苞。 */
export function buds(x: number, y: number, seed: string) {
  const random = randomFrom(`${seed}/buds`)
  let stems = ''
  let heads = ''
  for (const offset of [-34, -17, 0, 16, 33]) {
    const height = 13 + random() * 11
    stems += `M${pair(x + offset * 0.6, y)}q${pair(offset * 0.1, -height * 0.6)} ${pair(offset * 0.4, -height)}`
    heads += `M${pair(x + offset, y - height + 1)}c-6-4-5-11 0-15c5 4 6 11 0 15z`
  }
  return { stems, heads }
}

/** 反駁：枝上的節。 */
export function knot(x: number, y: number) {
  return [[13, 6], [8, 3.4], [3, 1.2]].map(([rx = 0, ry = 0]) =>
    `M${pair(x - rx, y)}a${pair(rx, ry)} 0 1 0 ${pair(rx * 2, 0)}a${pair(rx, ry)} 0 1 0 ${pair(-rx * 2, 0)}Z`).join('')
}

/** 限制：枝上綁的一圈繩。 */
export function rope(branch: Limb) {
  return [0.72, 0.76, 0.8, 0.84].map((t) => {
    const [x, y] = branch.at(t)
    const [x2, y2] = branch.at(t + 0.01)
    const size = Math.hypot(x2 - x, y2 - y) || 1
    const nx = (-(y2 - y) / size) * 10
    const ny = ((x2 - x) / size) * 10
    return `M${pair(x - nx, y - ny)}Q${pair(x + ny * 0.6, y - nx * 0.6)} ${pair(x + nx, y + ny)}`
  }).join('')
}

/** 地面與草。 */
export function ground(from: number, width: number, y: number) {
  const random = randomFrom('ground')
  const bumps = Math.max(1, Math.round(width / 60))
  const bump = width / bumps
  let line = `M${pair(from, y)}`
  for (let i = 0; i < bumps; i++) line += `q${pair(bump / 2, (random() - 0.5) * 8)} ${pair(bump, 0)}`
  let grass = ''
  for (let x = from + 12; x < from + width; x += 34 + random() * 60) grass += `M${pair(x, y)}q-2-7-6-11M${pair(x, y)}v-13M${pair(x, y)}q3-7 7-10`
  for (let row = 0; row < 5; row++) {
    for (let x = from + random() * 40; x < from + width - 40; x += 30 + random() * (40 + row * 30)) grass += `M${pair(x, y + 8 + row * 7)}h${round(10 + random() * 26)}`
  }
  return { line, grass }
}

/** 包住起初主張的種子。 */
export function seedShell(card: Rect) {
  const x = card.x + card.width / 2
  const y = card.y + card.height / 2
  const rx = card.width / 2 + 26
  const ry = card.height / 2 + 30
  return `M${pair(x, y - ry)}C${pair(x + rx * 0.8, y - ry)} ${pair(x + rx, y - ry * 0.5)} ${pair(x + rx, y)}`
    + `C${pair(x + rx, y + ry * 0.7)} ${pair(x + rx * 0.6, y + ry)} ${pair(x, y + ry)}`
    + `C${pair(x - rx * 0.6, y + ry)} ${pair(x - rx, y + ry * 0.7)} ${pair(x - rx, y)}`
    + `C${pair(x - rx, y - ry * 0.5)} ${pair(x - rx * 0.8, y - ry)} ${pair(x, y - ry)}Z`
}

export type TurnArrow = { from: Point; to: Point; shaft: string; head: string; faint: boolean }
/** 立場改變的箭頭：從起初的主張往上，穿過「想法轉變」那張卡，指到目前的主張下緣。 */
export function turnArrow(turn: Rect, original: Rect, current: Rect, faint = false): TurnArrow {
  // 三張卡都碰得到的位置，並避開中間的樹幹
  const edge = Math.min(...[turn, original, current].map((card) => card.x + card.width)) - 22
  const x = Math.min(edge, turn.x + turn.width / 2)
  const from: Point = [x, original.y]
  const to: Point = [x, current.y + current.height]
  return {
    from, to, faint,
    shaft: `M${pair(...from)}V${round(to[1] + 9)}`,
    head: `M${pair(x, to[1] + 1)}l7.5 14l-7.5 -3.5l-7.5 3.5Z`,
  }
}
