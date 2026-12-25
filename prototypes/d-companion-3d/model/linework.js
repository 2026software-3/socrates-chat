import { CatmullRomCurve3, TubeGeometry, Vector3 } from 'three'
import { group, mesh, ring, oval, sides } from './shapes.js'

const ivory = '#d4d0c4'
const dark = '#4a4038'

// Model the tapered ends as part of the stroke, including at side views.
function stroke(parent, points, radius, color = dark) {
  const path = new CatmullRomCurve3(points.map((p) => new Vector3(...p)))
  const steps = 32
  const tube = new TubeGeometry(path, steps, radius, 10)
  const vertices = tube.attributes.position
  const vertex = new Vector3()
  for (let i = 0; i <= steps; i++) {
    const t = i / steps
    const center = path.getPointAt(t)
    const amount = 0.04 + 0.96 * Math.sin(Math.PI * t) ** 0.55
    for (let j = 0; j <= 10; j++) {
      const k = i * 11 + j
      vertex.fromBufferAttribute(vertices, k).lerp(center, 1 - amount)
      vertices.setXYZ(k, vertex.x, vertex.y, vertex.z)
    }
  }
  tube.computeVertexNormals()
  return mesh(parent, tube, color)
}

function portrait(face) {
  for (const brow of face.getObjectsByProperty('name', 'brow')) {
    const s = Math.sign(brow.parent.position.x)
    const old = brow.children[0]
    old.material.dispose()
    old.geometry.dispose()
    brow.clear()
    brow.position.y += s < 0 ? 0.035 : -0.015
    stroke(
      brow,
      [
        [-0.19 * s, 0.008, 0.017],
        [-0.06 * s, 0.037, 0.005],
        [0.088 * s, 0.024, -0.018],
        [0.22 * s, -0.052, -0.094],
      ],
      0.053,
      ivory,
    )
    stroke(
      brow,
      [
        [-0.18 * s, 0.012, 0.04],
        [-0.06 * s, 0.025, 0.055],
        [0.088 * s, 0.009, 0.021],
        [0.2 * s, -0.036, -0.06],
      ],
      0.006,
    )
  }
  // Shallow forehead creases follow the surface of the head.
  for (const [y, width] of [
    [0.47, 0.29],
    [0.525, 0.19],
  ]) {
    const points = Array.from({ length: 12 }, (_, i) => {
      const x = (i / 11 - 0.5) * 2 * width
      const v = y + 0.013 * Math.cos(12 * x)
      return [x, v, 0.92 * Math.sqrt(1 - x * x - (v / 1.03) ** 2) + 0.001]
    })
    stroke(face, points, 0.005, '#9b7858')
  }

  // A short central curl keeps the chin silhouette continuous.
  stroke(
    face,
    [
      [0, -0.635, 0.66],
      [0.012, -0.726, 0.797],
      [-0.014, -0.8, 0.827],
      [0, -0.905, 0.8],
    ],
    0.065,
    ivory,
  )

  // Swept moustache, paired S curls and shorter locks near the jaw.
  for (const s of sides) {
    const lock = (points, radius) =>
      stroke(
        face,
        points.map(([x, y, z]) => [s * x, y, z]),
        radius,
        ivory,
      )
    lock(
      [
        [0.006, -0.313, 0.936],
        [0.105, -0.304, 0.97],
        [0.245, -0.361, 0.93],
        [0.35, -0.36, 0.88],
        [0.377, -0.301, 0.86],
      ],
      0.062,
    )
    lock(
      [
        [0.72, -0.28, 0.57],
        [0.655, -0.41, 0.736],
        [0.555, -0.59, 0.818],
        [0.608, -0.71, 0.78],
        [0.532, -0.79, 0.772],
      ],
      0.103,
    )
    lock(
      [
        [0.48, -0.403, 0.79],
        [0.415, -0.586, 0.847],
        [0.49, -0.74, 0.823],
        [0.374, -0.9, 0.784],
        [0.431, -0.998, 0.699],
      ],
      0.102,
    )
    lock(
      [
        [0.32, -0.536, 0.748],
        [0.254, -0.7, 0.855],
        [0.317, -0.862, 0.811],
        [0.225, -1.044, 0.76],
        [0.276, -1.113, 0.676],
      ],
      0.108,
    )
    lock(
      [
        [0.07, -0.637, 0.693],
        [0.124, -0.755, 0.79],
        [0.077, -0.9, 0.825],
        [0.113, -1.083, 0.763],
        [0.044, -1.174, 0.605],
      ],
      0.105,
    )
    lock(
      [
        [0.82, 0.5, -0.066],
        [0.938, 0.478, 0.086],
        [1.003, 0.35, 0.066],
        [0.93, 0.236, 0.17],
        [0.965, 0.117, 0.17],
      ],
      0.089,
    )
  }
}

function fibula(robe) {
  const pin = group(robe, [0.398, 2.29, 0.433], [0, 0.17, 0])
  oval(pin, '#b39861', [0, 0, 0], [0.091, 0.091, 0.03])
  ring(pin, dark, [0.074, 0.007, 8, 40], { position: [0, 0, 0.019] })
  for (let i = 0; i < 8; i++) {
    const a = (i * Math.PI) / 4
    oval(pin, '#f0e4c4', [Math.sin(a) * 0.04, Math.cos(a) * 0.04, 0.028], [0.009, 0.021, 0.005], [0, 0, -a])
  }
  oval(pin, dark, [0, 0, 0.032], [0.016, 0.016, 0.01])
}

export function linework(root) {
  const face = root.getObjectByName('face')
  if (face) portrait(face)
  if (root.name.startsWith('robe_')) fibula(root)
}
