import {
  CylinderGeometry, Float32BufferAttribute, LatheGeometry, PlaneGeometry, Shape, ShapeGeometry, SphereGeometry, SplineCurve, Vector2,
  type Group,
} from 'three'
import { arm } from './figure'
import { paintSplash } from './paint-splash'
import type { PigmentName } from './pigments'
import { blossom, cord, furBand, furStrip, group, mesh, oval, ring, sides, turned, type Triple } from './shapes'

type Point = [number, number]
const flat: Triple = [Math.PI / 2, 0, 0]

/** Turns a side profile of [radius, height] points into a garment around the body. */
function fabric(part: Group, pigment: PigmentName, profile: Point[], depth: number) {
  const outline = new SplineCurve(profile.map(([r, y]) => new Vector2(r, y))).getPoints(28)
  for (const point of outline) point.x = Math.max(0, point.x)
  mesh(part, new LatheGeometry(outline, 44), pigment, { scale: [1, 1, depth] })
  return outline
}

/** Depth of the front of a garment at a point of its pattern, so details can lie on the cloth. */
const frontOf = (outline: Vector2[], depth: number) => (x: number, y: number) => {
  let radius = 0
  for (let i = 1; i < outline.length; i++) {
    const a = outline[i - 1]!
    const b = outline[i]!
    const t = (y - a.y) / (b.y - a.y)
    if (t >= 0 && t <= 1) radius = Math.max(radius, a.x + t * (b.x - a.x))
  }
  return depth * Math.sqrt(Math.max(0.002, radius * radius - x * x))
}

function shortSleeves(part: Group) {
  for (const s of sides) {
    const sleeve = arm(part, s)
    oval(sleeve, 'skin', [0, -0.32, 0], [0.21, 0.49, 0.235])
    oval(sleeve, 'linen', [0, -0.1, 0], [0.245, 0.26, 0.26])
  }
}

/** Straight trouser legs, cut at the cuff so they stay clear of ankle straps. */
const leg = { y: 0.99, width: 0.23, height: 0.64, depth: 0.245 }
function trouserLegs(part: Group, pigment: PigmentName) {
  const cuff = Math.acos((0.54 - leg.y) / leg.height)
  for (const s of sides) {
    mesh(part, new SphereGeometry(1, 28, 20, 0, Math.PI * 2, 0, cuff), pigment, {
      position: [0.29 * s, leg.y, 0], scale: [leg.width, leg.height, leg.depth],
    })
  }
}

const robeProfile: Point[] = [
  [0, 0.6], [0.62, 0.6], [0.71, 0.66], [0.69, 0.85], [0.59, 1.42], [0.53, 1.85],
  [0.55, 2.28], [0.52, 2.43], [0.37, 2.54], [0.18, 2.58], [0, 2.58],
]

function robe(part: Group, hem: 'linenSageHem' | 'linenGoldHem') {
  fabric(part, hem, robeProfile, 0.69)
  ring(part, 'sage', 0.694, 0.028, { position: [0, 0.7, 0], rotation: flat, scale: [1, 0.69, 1] })
  oval(part, 'sage', [0.22, 2.16, 0.37], [0.14, 0.57, 0.055], [0, 0, -0.58])
  oval(part, 'sage', [0.5, 2.37, -0.005], [0.17, 0.25, 0.37], [0, 0, -0.35])
  shortSleeves(part)

  const pin = group(part, { position: [0.398, 2.29, 0.433], rotation: [0, 0.17, 0] })
  oval(pin, 'gold', [0, 0, 0], [0.091, 0.091, 0.03])
  ring(pin, 'softInk', 0.074, 0.007, { position: [0, 0, 0.019] })
  for (let i = 0; i < 8; i++) {
    const a = (i * Math.PI) / 4
    oval(pin, 'ivory', [Math.sin(a) * 0.04, Math.cos(a) * 0.04, 0.028], [0.009, 0.021, 0.005], [0, 0, -a])
  }
  oval(pin, 'softInk', [0, 0, 0.032], [0.016, 0.016, 0.01])
}

export const classicRobe = (part: Group) => robe(part, 'linenSageHem')

export function trimmedRobe(part: Group) {
  robe(part, 'linenGoldHem')
  ring(part, 'gold', 0.25, 0.023, { position: [0, 2.565, 0], rotation: flat, scale: [1, 0.75, 1] })
  for (const s of sides) {
    cord(part, 'gold', 0.014, [
      [0.43 * s, 2.36, 0.235], [0.4 * s, 1.95, 0.258], [0.42 * s, 1.4, 0.294], [0.5 * s, 0.76, 0.35],
    ])
  }
}

/** Worn when the clothes slot is empty: an undyed long shirt with a slit collar, a cord belt and nothing else. */
export function plainShirt(part: Group) {
  fabric(part, 'linen', [
    [0, 0.72], [0.5, 0.72], [0.56, 0.76], [0.54, 1], [0.49, 1.5], [0.47, 1.8],
    [0.51, 2.25], [0.5, 2.43], [0.37, 2.54], [0.18, 2.58], [0, 2.58],
  ], 0.67)
  ring(part, 'strap', 0.484, 0.02, { position: [0, 1.62, 0], rotation: flat, scale: [1, 0.68, 1] })
  cord(part, 'softInk', 0.009, [[0, 2.42, 0.335], [0, 2.3, 0.347], [0, 2.14, 0.343]])
  for (const s of sides) cord(part, 'strap', 0.016, [[0, 1.62, 0.34], [0.05 * s, 1.5, 0.353], [0.08 * s, 1.32, 0.352]])
  shortSleeves(part)
}

/** Flat patterns and seams that follow the surface of a garment made by `fabric` with a depth of 0.65. */
function drape(part: Group, outline: Vector2[]) {
  const front = frontOf(outline, 0.65)
  const surface = (x: number, y: number) => front(x, y) + 0.016

  // Subdivide the flat pattern before projecting it onto the curved torso.
  function patch(points: Point[], pigment: PigmentName, lift = 0) {
    const pattern = new ShapeGeometry(new Shape(points.map(([x, y]) => new Vector2(x, y)))).toNonIndexed()
    const corners = pattern.getAttribute('position')
    const vertices: number[] = []
    function split(a: Vector2, b: Vector2, c: Vector2, level: number) {
      if (!level) {
        for (const { x, y } of [a, b, c]) vertices.push(x, y, surface(x, y) + lift)
        return
      }
      const ab = a.clone().lerp(b, 0.5)
      const bc = b.clone().lerp(c, 0.5)
      const ca = c.clone().lerp(a, 0.5)
      split(a, ab, ca, level - 1)
      split(ab, b, bc, level - 1)
      split(ca, bc, c, level - 1)
      split(ab, bc, ca, level - 1)
    }
    const corner = (i: number) => new Vector2().set(corners.getX(i), corners.getY(i))
    for (let i = 0; i < corners.count; i += 3) split(corner(i), corner(i + 1), corner(i + 2), 3)
    pattern.deleteAttribute('uv')
    pattern.deleteAttribute('normal')
    pattern.setAttribute('position', new Float32BufferAttribute(vertices, 3))
    pattern.computeVertexNormals()
    mesh(part, pattern, pigment)
  }

  const seam = (x: number, y: number): Triple => [x, y, surface(x, y) + 0.008]
  return { surface, patch, seam }
}

function longSleeves(part: Group, pigment: PigmentName) {
  for (const s of sides) {
    const sleeve = arm(part, s)
    oval(sleeve, pigment, [0, -0.32, 0], [0.21, 0.49, 0.235])
    mesh(sleeve, new CylinderGeometry(0.168, 0.17, 0.075, 24), 'lapel', { position: [0, -0.64, 0] })
  }
}

export function suit(part: Group) {
  const outline = fabric(part, 'linen', [
    [0, 1.38], [0.4, 1.38], [0.55, 1.43], [0.58, 1.6], [0.57, 1.98], [0.55, 2.32], [0.51, 2.46], [0.37, 2.56], [0.21, 2.59], [0, 2.59],
  ], 0.65)
  ring(part, 'linen', 0.22, 0.055, { position: [0, 2.58, 0], rotation: flat, scale: [1, 0.7, 1] })
  // A separate shirt and two folded lapels follow the jacket.
  const { surface, patch, seam } = drape(part, outline)
  patch([[-0.17, 2.55], [0.17, 2.55], [0.1, 1.94], [-0.1, 1.94]], 'shirt')
  for (const s of sides) patch([[0.19 * s, 2.53], [0.34 * s, 2.35], [0.22 * s, 2.25], [0.27 * s, 2.18], [0, 1.99]], 'lapel', 0.014)
  for (const s of sides) cord(part, 'lapel', 0.017, [seam(0.3 * s, 1.78), seam(0.44 * s, 1.8)])
  for (const y of [1.86, 1.67]) oval(part, 'gold', [0, y, surface(0, y) + 0.005], [0.027, 0.027, 0.013])
  cord(part, 'softInk', 0.005, [-0.38, -0.2, 0, 0.2, 0.38].map((x) => seam(x, 1.49)))
  oval(part, 'sage', [0, 1.43, 0], [0.52, 0.25, 0.32])
  trouserLegs(part, 'sage')
  longSleeves(part, 'linen')
}

/** A red New Year gown: standing collar, a slanted closing with knotted buttons and a gold fret along the hem. */
export function lunarGown(part: Group) {
  const depth = 0.69
  const outline = fabric(part, 'cinnabarHem', [
    [0, 0.6], [0.6, 0.6], [0.7, 0.66], [0.685, 0.85], [0.62, 1.42], [0.575, 1.85],
    [0.565, 2.28], [0.53, 2.43], [0.38, 2.54], [0.2, 2.58], [0, 2.58],
  ], depth)
  const front = frontOf(outline, depth)
  const on = (x: number, y: number, lift: number): Triple => [x, y, front(x, y) + lift]
  ring(part, 'gold', 0.69, 0.022, { position: [0, 0.68, 0], rotation: flat, scale: [1, depth, 1] })
  turned(part, 'cinnabar', [[0.2, 2.5], [0.29, 2.52], [0.27, 2.7], [0.22, 2.7]], { scale: [1, 1, 0.85] }, 28)
  ring(part, 'gold', 0.255, 0.02, { position: [0, 2.7, 0], rotation: flat, scale: [1, 0.85, 1] })

  // The closing slants from the collar to the wearer's right side, then runs straight down.
  const closing: Point[] = [[0, 2.5], [-0.08, 2.36], [-0.23, 2.2], [-0.38, 2.07], [-0.435, 1.9], [-0.44, 1.5], [-0.46, 1.1], [-0.48, 0.92]]
  cord(part, 'gold', 0.021, closing.map(([x, y]) => on(x, y, 0.008)))
  for (const [x, y, tilt] of [[-0.1, 2.335, -0.7], [-0.29, 2.145, -0.8], [-0.437, 1.72, 0], [-0.445, 1.38, 0]] as const) {
    const knot = group(part, { position: on(x, y, 0.03), rotation: [0, 0.85 * Math.asin(x / 0.62), tilt] })
    for (const s of sides) ring(knot, 'gold', 0.034, 0.012, { position: [0.072 * s, 0, 0], scale: [1.35, 0.8, 1] })
    oval(knot, 'gold', [0, 0, 0.012], [0.032, 0.032, 0.026])
  }

  const roundel = group(part, { position: on(0, 1.62, 0.014), rotation: [-0.06, 0, 0] })
  ring(roundel, 'gold', 0.18, 0.012)
  blossom(roundel, 'gold', 'cinnabar', 0.085)

  const shoulder = new SplineCurve([
    [0.27, -0.7], [0.258, -0.5], [0.24, -0.25], [0.222, -0.06], [0.17, 0.07], [0.09, 0.125], [0, 0.14],
  ].map(([r, y]) => new Vector2(r, y))).getPoints(18)
  for (const s of sides) {
    const sleeve = arm(part, s)
    turned(sleeve, 'cinnabar', [[0.2, -0.7], ...shoulder.map(({ x, y }): Point => [Math.max(0, x), y])], {}, 28)
    turned(sleeve, 'gold', [[0.262, -0.71], [0.284, -0.71], [0.278, -0.6], [0.258, -0.6]], {}, 28)
  }
}

/** A short, loose linen smock with patch pockets, a red neckerchief and splashes of paint, over navy trousers. */
export function painterSmock(part: Group) {
  const depth = 0.68
  const outline = fabric(part, 'linen', [
    [0, 1.12], [0.6, 1.12], [0.69, 1.17], [0.675, 1.35], [0.625, 1.75], [0.585, 2.1], [0.56, 2.32], [0.51, 2.46], [0.37, 2.55], [0.2, 2.59], [0, 2.59],
  ], depth)
  const front = frontOf(outline, depth)
  const on = (x: number, y: number, lift: number): Triple => [x, y, front(x, y) + lift]
  ring(part, 'lapel', 0.683, 0.018, { position: [0, 1.17, 0], rotation: flat, scale: [1, depth, 1] })

  ring(part, 'cinnabar', 0.27, 0.07, { position: [0, 2.6, 0], rotation: flat, scale: [1, 0.85, 1.2] })
  for (const s of sides) oval(part, 'cinnabar', [0.1 * s, 2.36, 0.4], [0.075, 0.17, 0.04], [0, 0, 0.38 * s])
  oval(part, 'cinnabar', [0, 2.48, 0.4], [0.07, 0.06, 0.06])

  // Placket, buttons and the gathers beside them.
  for (const s of sides) cord(part, 'lapel', 0.012, [2.3, 2.05, 1.8].map((y) => on(0.07 * s, y, 0.01)))
  cord(part, 'lapel', 0.012, [on(-0.07, 1.8, 0.01), on(0, 1.79, 0.01), on(0.07, 1.8, 0.01)])
  for (const y of [2.1, 1.92]) oval(part, 'strap', on(0, y, 0.012), [0.026, 0.026, 0.013])
  for (const [x, y] of [[-0.3, 2.12], [-0.2, 2.02], [0.2, 2.02], [0.3, 2.12]] as const) {
    cord(part, 'crease', 0.005, [on(x, y, 0.004), on(x * 1.04, y - 0.16, 0.004), on(x * 1.1, y - 0.32, 0.004)])
  }

  for (const s of sides) {
    const middle = 0.3 * s
    const [left, right, top, bottom] = [middle - 0.135, middle + 0.135, 1.56, 1.32]
    const pocket = new PlaneGeometry(0.27, 0.24, 8, 5).translate(middle, 1.44, 0)
    const points = pocket.getAttribute('position')
    for (let i = 0; i < points.count; i++) points.setZ(i, front(points.getX(i), points.getY(i)) + 0.016)
    pocket.computeVertexNormals()
    mesh(part, pocket, 'linen')
    const seam: Point[] = [
      [left, top], [left, 1.44], [left + 0.02, bottom], [middle, bottom - 0.012], [right - 0.02, bottom], [right, 1.44], [right, top],
    ]
    cord(part, 'lapel', 0.009, seam.map(([x, y]) => on(x, y, 0.018)))
    cord(part, 'lapel', 0.018, [on(left, top, 0.018), on(middle, top, 0.02), on(right, top, 0.018)])
  }

  // Later splashes lie on top of earlier ones. `x` runs around the body from the middle of the chest.
  const splashes = [
    { paint: 'paintYellow', x: 0.02, y: 1.98, size: 0.09 },
    { paint: 'paintGreen', x: 0.46, y: 1.92, size: 0.17, runs: true },
    { paint: 'paintBlue', x: 0.2, y: 1.36, size: 0.12 },
    { paint: 'paintRed', x: -0.34, y: 1.62, size: 0.21, runs: true },
    { paint: 'paintYellow', x: -0.2, y: 1.3, size: 0.07 },
    { paint: 'paintBlue', x: -0.95, y: 1.98, size: 0.13 },
    { paint: 'paintYellow', x: -1.35, y: 1.4, size: 0.17 },
    { paint: 'paintRed', x: 1.3, y: 1.45, size: 0.11 },
    { paint: 'paintBlue', x: 1.85, y: 1.85, size: 0.2, runs: true },
    { paint: 'paintGreen', x: -2, y: 2, size: 0.1 },
  ] as const
  splashes.forEach((splash, i) => {
    const lift = 0.021 + 0.002 * i
    paintSplash(part, (x, y) => {
      // Paint stops at the hem.
      const level = Math.max(1.19, y)
      const radius = front(0, level) / depth
      const angle = x / 0.62
      return [Math.sin(angle) * (radius + lift), level, Math.cos(angle) * (radius * depth + lift)]
    }, { ...splash, seed: 3 * i + 7 })
  })

  // Only the underside of the seat shows below the smock.
  mesh(part, new SphereGeometry(1, 20, 8), 'navy', { position: [0, 1.3, 0], scale: [0.5, 0.25, 0.31] })
  trouserLegs(part, 'navy')
  paintSplash(part, (x, y) => {
    const width = Math.sqrt(1 - ((y - leg.y) / leg.height) ** 2)
    return [0.29 + x, y, leg.depth * width * Math.sqrt(Math.max(0, 1 - (x / (leg.width * width)) ** 2)) + 0.007]
  }, { paint: 'paintYellow', x: -0.02, y: 0.97, size: 0.08, seed: 22 })

  const profile = new SplineCurve([
    [0.18, -0.64], [0.235, -0.58], [0.265, -0.45], [0.25, -0.2], [0.222, -0.04], [0.17, 0.07], [0.09, 0.125], [0, 0.14],
  ].map(([r, y]) => new Vector2(r, y))).getPoints(12)
  for (const s of sides) {
    const sleeve = arm(part, s)
    turned(sleeve, 'linen', profile.map(({ x, y }): Point => [Math.max(0, x), y]), {}, 28)
    mesh(sleeve, new CylinderGeometry(0.178, 0.178, 0.09, 24), 'lapel', { position: [0, -0.635, 0] })
    paintSplash(sleeve, (x, y) => [Math.sin(x / 0.276) * 0.276, y, Math.cos(x / 0.276) * 0.276],
      s > 0 ? { paint: 'paintBlue', x: 0.02, y: -0.3, size: 0.1, seed: 25 } : { paint: 'paintGreen', x: -0.25, y: -0.48, size: 0.06, seed: 23 })
  }
}

/** A white coat to the knee over navy trousers, with pockets and a pen; it carries no medical emblem. */
export function doctorCoat(part: Group) {
  const outline = fabric(part, 'shirt', [
    [0, 0.96], [0.5, 0.96], [0.64, 0.98], [0.64, 1.1], [0.6, 1.4], [0.57, 1.7], [0.565, 2], [0.55, 2.32], [0.51, 2.46], [0.37, 2.56], [0.21, 2.59], [0, 2.59],
  ], 0.65)
  ring(part, 'shirt', 0.22, 0.055, { position: [0, 2.58, 0], rotation: flat, scale: [1, 0.7, 1] })
  const { surface, patch, seam } = drape(part, outline)
  patch([[-0.17, 2.55], [0.17, 2.55], [0, 1.96]], 'gauze')
  for (const s of sides) {
    const lapel: Point[] = [[0.19 * s, 2.53], [0.36 * s, 2.34], [0.24 * s, 2.25], [0.3 * s, 2.18], [0, 1.96]]
    patch(lapel, 'shirt', 0.014)
    // One cord per edge keeps the notch crisp.
    lapel.slice(1).forEach(([x, y], i) => {
      const [px, py] = lapel[i]!
      const steps = i === 3 ? [0, 0.5, 1] : [0, 1]
      cord(part, 'softInk', 0.006, steps.map((t): Triple => {
        const [ex, ey] = [px + (x - px) * t, py + (y - py) * t]
        return [ex, ey, surface(ex, ey) + 0.016]
      }))
    })
  }
  // The front closes with buttons to the waist and falls open below them.
  cord(part, 'softInk', 0.006, [1.95, 1.7, 1.45, 1.2, 0.99].map((y) => seam(0, y)))
  for (const y of [1.84, 1.62, 1.4]) oval(part, 'lapel', [0.06, y, surface(0.06, y) + 0.005], [0.026, 0.026, 0.013])
  const pocket = (left: number, right: number, bottom: number, top: number) => {
    const edge: Point[] = [[left, top], [left, bottom + 0.04], [left + 0.04, bottom], [right - 0.04, bottom], [right, bottom + 0.04], [right, top]]
    cord(part, 'softInk', 0.005, edge.map(([x, y]): Triple => [x, y, surface(x, y) + 0.004]))
    cord(part, 'lapel', 0.013, [left, (left + right) / 2, right].map((x): Triple => [x, top, surface(x, top) + 0.008]))
  }
  for (const s of sides) pocket(0.27 * s - 0.115, 0.27 * s + 0.115, 1.16, 1.42)
  pocket(0.2, 0.38, 1.76, 1.94)
  cord(part, 'navy', 0.014, [[0.31, 1.86, surface(0.31, 1.86) + 0.03], [0.31, 2.01, surface(0.31, 2.01) + 0.03]])
  trouserLegs(part, 'navy')
  longSleeves(part, 'shirt')
}

/** A belted red jacket with fur edges and matching trousers. */
export function santaSuit(part: Group) {
  const depth = 0.68
  fabric(part, 'cinnabar', [
    [0, 1.2], [0.5, 1.2], [0.63, 1.23], [0.62, 1.4], [0.57, 1.66], [0.57, 1.98], [0.55, 2.32], [0.51, 2.46], [0.37, 2.56], [0.21, 2.59], [0, 2.59],
  ], depth)
  furBand(part, 0.6, 0.085, { position: [0, 1.24, 0], scale: [1, 1, depth + 0.02] })
  furStrip(part, 0.055, [[0, 1.26, 0.43], [0, 1.45, 0.415], [0, 1.66, 0.365], [0, 1.98, 0.388], [0, 2.3, 0.375], [0, 2.46, 0.345]])
  furBand(part, 0.3, 0.095, { position: [0, 2.53, 0], scale: [1, 1, 0.85] })

  turned(part, 'black', [[0.58, 1.55], [0.615, 1.56], [0.6, 1.73], [0.565, 1.74]], { scale: [1, 1, depth + 0.04] })
  const buckle = group(part, { position: [0, 1.645, 0.455] })
  cord(buckle, 'gold', 0.026, [
    [-0.13, -0.08, 0], [-0.13, 0.08, 0], [-0.11, 0.1, 0], [0.11, 0.1, 0],
    [0.13, 0.08, 0], [0.13, -0.08, 0], [0.11, -0.1, 0], [-0.11, -0.1, 0],
  ], true)
  cord(buckle, 'gold', 0.016, [[-0.12, 0, 0.005], [0.03, 0, 0.018]])

  trouserLegs(part, 'cinnabar')
  for (const s of sides) {
    const sleeve = arm(part, s)
    // The sleeve ends inside its cuff.
    mesh(sleeve, new SphereGeometry(1, 28, 18, 0, Math.PI * 2, 0, Math.acos(-0.32 / 0.49)), 'cinnabar', {
      position: [0, -0.32, 0], scale: [0.215, 0.49, 0.24],
    })
    furBand(sleeve, 0.14, 0.062, { position: [0, -0.62, 0] })
  }
}
