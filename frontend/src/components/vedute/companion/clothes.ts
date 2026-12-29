import {
  CylinderGeometry, Float32BufferAttribute, LatheGeometry, Shape, ShapeGeometry, SphereGeometry, SplineCurve, Vector2,
  type Group,
} from 'three'
import { arm } from './figure'
import type { PigmentName } from './pigments'
import { blossom, cord, group, mesh, oval, ring, sides, turned, type Triple } from './shapes'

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

// Follow the jacket surface with a separate shirt and two folded lapels.
function tailoring(part: Group, outline: Vector2[]) {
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
  patch([[-0.17, 2.55], [0.17, 2.55], [0.1, 1.94], [-0.1, 1.94]], 'shirt')
  for (const s of sides) {
    patch([[0.19 * s, 2.53], [0.34 * s, 2.35], [0.22 * s, 2.25], [0.27 * s, 2.18], [0, 1.99]], 'lapel', 0.014)
    cord(part, 'lapel', 0.017, [seam(0.3 * s, 1.78), seam(0.44 * s, 1.8)])
  }
  for (const y of [1.86, 1.67]) oval(part, 'gold', [0, y, surface(0, y) + 0.005], [0.027, 0.027, 0.013])
  cord(part, 'softInk', 0.005, [-0.38, -0.2, 0, 0.2, 0.38].map((x) => seam(x, 1.49)))
}

export function suit(part: Group) {
  const outline = fabric(part, 'linen', [
    [0, 1.38], [0.4, 1.38], [0.55, 1.43], [0.58, 1.6], [0.57, 1.98], [0.55, 2.32], [0.51, 2.46], [0.37, 2.56], [0.21, 2.59], [0, 2.59],
  ], 0.65)
  ring(part, 'linen', 0.22, 0.055, { position: [0, 2.58, 0], rotation: flat, scale: [1, 0.7, 1] })
  tailoring(part, outline)
  oval(part, 'sage', [0, 1.43, 0], [0.52, 0.25, 0.32])
  for (const s of sides) {
    // Cut each leg at the cuff so it stays clear of ankle straps.
    const cuff = Math.acos((0.54 - 0.99) / 0.64)
    mesh(part, new SphereGeometry(1, 28, 20, 0, Math.PI * 2, 0, cuff), 'sage', {
      position: [0.29 * s, 0.99, 0], scale: [0.23, 0.64, 0.245],
    })
    const sleeve = arm(part, s)
    oval(sleeve, 'linen', [0, -0.32, 0], [0.21, 0.49, 0.235])
    mesh(sleeve, new CylinderGeometry(0.168, 0.17, 0.075, 24), 'lapel', { position: [0, -0.64, 0] })
  }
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
