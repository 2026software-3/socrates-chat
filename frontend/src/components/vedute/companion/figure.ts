import { BufferGeometry, Float32BufferAttribute, Shape, SphereGeometry, type Group, type Object3D } from 'three'
import { group, mesh, oval, sides, stroke, type Triple } from './shapes'

/**
 * Anchors shared by every part. Y points up, the face looks along +Z and the soles touch y = 0.2.
 * Accessories and hats are built in head coordinates: origin at the head centre, crown at y = 1.03.
 */
export const headCenter: Triple = [0, 3.65, 0]
export const headScale: Triple = [1.08, 1, 1]
export const eyes = { x: 0.35, y: 0.05, size: 0.88 }
export const ankle = (side: number): Triple => [side * 0.29, 0, 0]

/** The shoulder frame shared by hands and sleeves. */
export function arm(parent: Object3D, side: number) {
  return group(parent, { position: [0.64 * side, 2.39, 0], rotation: [0, 0, 0.17 * side] })
}

/** Distance from the head centre to the front of the face at a point of the head frame. */
export const faceDepth = (x: number, y: number) => 0.92 * Math.sqrt(Math.max(0, 1 - x * x - (y / 1.03) ** 2))

function eye(head: Group, side: number) {
  const x = side * eyes.x
  const socket = group(head, { position: [x, eyes.y, faceDepth(x, eyes.y)], rotation: [0, side * 0.12, 0] })
  socket.scale.setScalar(eyes.size)
  oval(socket, 'eye', [0, 0, 0], [0.155, 0.205, 0.045])
  oval(socket, 'iris', [0, 0, 0.041], [0.084, 0.137, 0.03])
  oval(socket, 'ink', [0, -0.008, 0.063], [0.043, 0.097, 0.014])
  oval(socket, 'white', [-0.022, 0.044, 0.078], [0.023, 0.03, 0.009])
  // One raised brow gives the questioning look.
  const brow = group(socket, { position: [0, side < 0 ? 0.335 : 0.285, -0.025], rotation: [0, 0, -side * 0.17] })
  stroke(brow, 'lock', 0.053, [
    [-0.19 * side, 0.008, 0.017], [-0.06 * side, 0.037, 0.005], [0.088 * side, 0.024, -0.018], [0.22 * side, -0.052, -0.094],
  ])
  stroke(brow, 'softInk', 0.006, [
    [-0.18 * side, 0.012, 0.04], [-0.06 * side, 0.025, 0.055], [0.088 * side, 0.009, 0.021], [0.2 * side, -0.036, -0.06],
  ])
}

// Join corresponding samples of two Bézier arcs to form a curved smile.
function smile(head: Group) {
  const half = 0.17
  const arc = (y: number) => new Shape()
    .moveTo(-half, 0.024).bezierCurveTo(-half * 0.48, y, half * 0.48, y, half, 0.024).getPoints(16)
  const top = arc(-0.039)
  const bottom = arc(-0.063)
  const positions: number[] = []
  const indices: number[] = []
  top.forEach((upper, i) => {
    for (const { x, y } of [upper, bottom[i]!]) positions.push(x, y - 0.43, faceDepth(x, y - 0.43) + 0.008)
    const k = 2 * i
    if (i) indices.push(k - 2, k - 1, k, k, k - 1, k + 1)
  })
  const geometry = new BufferGeometry()
  geometry.setAttribute('position', new Float32BufferAttribute(positions, 3))
  geometry.setIndex(indices)
  geometry.computeVertexNormals()
  mesh(head, geometry, 'ink')
}

function hairAndBeard(head: Group) {
  const curl = (position: Triple, scale: Triple, rotation?: Triple) => oval(head, 'hair', position, scale, rotation)
  curl([0, -0.01, -0.64], [0.9, 0.74, 0.34])
  for (const s of sides) {
    curl([0.92 * s, 0.16, -0.23], [0.16, 0.4, 0.46], [0, 0, -0.16 * s])
    curl([0.49 * s, -0.51, 0.59], [0.23, 0.39, 0.27], [0, -0.2 * s, -0.22 * s])
    curl([0.3 * s, -0.77, 0.52], [0.29, 0.32, 0.32], [0, 0, -0.25 * s])
    curl([0.16 * s, -0.325, 0.88], [0.2, 0.071, 0.085], [0, 0, -0.18 * s])
  }
  curl([0, -0.9, 0.43], [0.4, 0.3, 0.32])

  // Loose locks break up the smooth back of the head and turn under at the nape.
  for (const x of [-0.6, -0.36, -0.12, 0.12, 0.36, 0.6]) {
    const back = (y: number) => -0.64 - 0.35 * Math.sqrt(Math.max(0, 1 - (x / 0.9) ** 2 - ((y + 0.01) / 0.74) ** 2))
    const turn = Math.sign(x) * 0.05
    stroke(head, 'lock', 0.075, [
      [x * 0.86, 0.36, back(0.36)], [x + turn, 0.08, back(0.08)], [x - turn, -0.2, back(-0.2)],
      [x * 0.94 + turn, -0.44, back(-0.44)], [x * 0.86 - turn, -0.68, -0.68],
    ])
  }

  // Swept moustache, paired S curls and shorter locks near the jaw.
  stroke(head, 'lock', 0.065, [[0, -0.635, 0.66], [0.012, -0.726, 0.797], [-0.014, -0.8, 0.827], [0, -0.905, 0.8]])
  const locks: [number, Triple[]][] = [
    [0.062, [[0.006, -0.313, 0.936], [0.105, -0.304, 0.97], [0.245, -0.361, 0.93], [0.35, -0.36, 0.88], [0.377, -0.301, 0.86]]],
    [0.103, [[0.72, -0.28, 0.57], [0.655, -0.41, 0.736], [0.555, -0.59, 0.818], [0.608, -0.71, 0.78], [0.532, -0.79, 0.772]]],
    [0.102, [[0.48, -0.403, 0.79], [0.415, -0.586, 0.847], [0.49, -0.74, 0.823], [0.374, -0.9, 0.784], [0.431, -0.998, 0.699]]],
    [0.108, [[0.32, -0.536, 0.748], [0.254, -0.7, 0.855], [0.317, -0.862, 0.811], [0.225, -1.044, 0.76], [0.276, -1.113, 0.676]]],
    [0.105, [[0.07, -0.637, 0.693], [0.124, -0.755, 0.79], [0.077, -0.9, 0.825], [0.113, -1.083, 0.763], [0.044, -1.174, 0.605]]],
    [0.075, [[0.93, 0.06, 0.24], [0.94, -0.08, 0.3], [0.88, -0.22, 0.38], [0.85, -0.34, 0.45], [0.74, -0.44, 0.58]]],
    [0.07, [[0.95, 0.02, 0.17], [0.93, -0.14, 0.22], [0.9, -0.28, 0.3], [0.81, -0.42, 0.42], [0.72, -0.56, 0.5]]],
    [0.089, [[0.82, 0.5, -0.066], [0.938, 0.478, 0.086], [1.003, 0.35, 0.066], [0.93, 0.236, 0.17], [0.965, 0.117, 0.17]]],
    [0.095, [[0.97, 0.47, -0.2], [1.08, 0.3, -0.16], [1.03, 0.12, -0.24], [1.06, -0.06, -0.2], [0.96, -0.24, -0.26]]],
    [0.095, [[0.9, 0.46, -0.46], [1.03, 0.26, -0.46], [0.97, 0.06, -0.52], [0.99, -0.14, -0.46], [0.86, -0.34, -0.5]]],
  ]
  for (const s of sides) {
    for (const [radius, points] of locks) {
      stroke(head, 'lock', radius, points.map(([x, y, z]) => [s * x, y, z]))
    }
  }
}

export function buildFigure(part: Group) {
  const head = group(part, { position: headCenter, scale: headScale })
  oval(head, 'skin', [0, 0, 0], [1, 1.03, 0.92])
  for (const s of sides) {
    oval(head, 'skin', [0.97 * s, -0.02, 0], [0.145, 0.21, 0.135])
    oval(head, 'innerEar', [0.994 * s, -0.02, 0.11], [0.07, 0.12, 0.025])
    mesh(head, new SphereGeometry(1, 20, 12), 'blush', {
      position: [0.56 * s, -0.27, 0.755], rotation: [0, 0.52 * s, 0], scale: [0.17, 0.075, 0.016],
    })
    eye(head, s)
    const hand = arm(part, s)
    oval(hand, 'skin', [0, -0.74, 0.025], [0.162, 0.24, 0.175])
    oval(hand, 'skin', [-0.125 * s, -0.73, 0.1], [0.07, 0.11, 0.085])
    oval(group(part, { position: ankle(s) }), 'skin', [0, 0.65, 0], [0.15, 0.36, 0.17])
  }
  oval(head, 'skin', [0, -0.17, faceDepth(0, -0.17) + 0.034], [0.155, 0.155, 0.155])
  smile(head)
  // Shallow forehead creases follow the surface of the head.
  for (const [y, width] of [[0.47, 0.29], [0.525, 0.19]] as const) {
    stroke(head, 'crease', 0.005, Array.from({ length: 8 }, (_, i): Triple => {
      const x = (i / 7 - 0.5) * 2 * width
      const v = y + 0.013 * Math.cos(12 * x)
      return [x, v, faceDepth(x, v) + 0.001]
    }))
  }
  hairAndBeard(head)
  oval(part, 'skin', [0, 2.65, 0], [0.19, 0.24, 0.19])
}
