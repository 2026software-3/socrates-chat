import {
  SphereGeometry,
  Float32BufferAttribute,
  Color,
  CylinderGeometry,
  LatheGeometry,
  Shape,
  ShapeGeometry,
  SplineCurve,
  Vector2,
} from 'three'
import { arm, ankle } from './base.js'
import { mesh, ring, cord, oval, group, sides, skin } from './shapes.js'

const linen = '#eee2c9'
const sage = '#879687'
const gold = '#c5a66b'
const horizontal = [Math.PI / 2, 0, 0]

function fabric(parent, points, depth, segments, samples, roughness) {
  const path = new SplineCurve(points.map(([r, y]) => new Vector2(r, y)))
  const outline = path.getPoints(samples)
  for (const p of outline) p.x = Math.max(0, p.x)
  mesh(parent, new LatheGeometry(outline, segments), linen, {
    scale: [1, 1, depth],
    shadow: true,
    roughness,
  })
  return outline
}

function robe(parent, trim) {
  fabric(
    parent,
    [
      [0, 0.6],
      [0.62, 0.6],
      [0.71, 0.66],
      [0.69, 0.85],
      [0.59, 1.42],
      [0.53, 1.85],
      [0.55, 2.28],
      [0.52, 2.43],
      [0.37, 2.54],
      [0.18, 2.58],
      [0, 2.58],
    ],
    0.69,
    64,
    80,
    0.94,
  )
  for (const x of [-0.43, -0.23, 0, 0.23, 0.43]) {
    oval(
      parent,
      linen,
      [x, 1.17, 0.38 - 0.15 * Math.abs(x)],
      [0.036, 0.48, 0.06],
      [0, 0, -0.12 * x],
      0.95,
    ).name = 'pleat'
  }
  ring(parent, sage, [0.694, 0.028, 10, 64], {
    position: [0, 0.7, 0],
    rotation: horizontal,
    scale: [1, 0.69, 1],
    roughness: 0.9,
  })
  oval(parent, sage, [0.22, 2.16, 0.37], [0.14, 0.57, 0.055], [0, 0, -0.58])
  oval(parent, sage, [0.5, 2.37, -0.005], [0.17, 0.25, 0.37], [0, 0, -0.35])
  oval(parent, '#b39861', [0.42, 2.36, 0.28], [0.07, 0.07, 0.022], null, 0.42)
  if (!trim) return
  ring(parent, gold, [0.25, 0.023, 10, 48], {
    position: [0, 2.565, 0],
    rotation: horizontal,
    scale: [1, 0.75, 1],
    roughness: 0.4,
    metalness: 0.4,
  })
  for (const s of sides) {
    cord(parent, gold, 0.014, [
      [0.43 * s, 2.36, 0.235],
      [0.4 * s, 1.95, 0.258],
      [0.42 * s, 1.4, 0.294],
      [0.5 * s, 0.76, 0.35],
    ])
  }
  ring(parent, gold, [0.705, 0.012, 10, 64], {
    position: [0, 0.77, 0],
    rotation: horizontal,
    scale: [1, 0.69, 1],
    roughness: 0.5,
  })
}

// Follow the jacket surface with a separate shirt and two folded lapels.
function tailoring(parent, outline) {
  function surface(x, y) {
    let radius = 0
    for (let i = 1; i < outline.length; i++) {
      const a = outline[i - 1],
        b = outline[i]
      if (a.y === b.y) continue
      const t = (y - a.y) / (b.y - a.y)
      if (t >= 0 && t <= 1) radius = Math.max(radius, a.x + t * (b.x - a.x))
    }
    return 0.65 * Math.sqrt(Math.max(0.002, radius * radius - x * x)) + 0.016
  }

  // Subdivide the flat pattern before projecting it onto the curved torso.
  function patch(points, color, lift = 0) {
    const shape = new Shape(points.map(([x, y]) => new Vector2(x, y)))
    const flat = new ShapeGeometry(shape)
    const geometry = flat.toNonIndexed()
    flat.dispose()
    const positions = geometry.attributes.position
    const vertices = []
    function split(a, b, c, level) {
      if (!level) {
        for (const { x, y } of [a, b, c]) vertices.push(x, y, surface(x, y) + lift)
        return
      }
      const ab = a.clone().lerp(b, 0.5),
        bc = b.clone().lerp(c, 0.5),
        ca = c.clone().lerp(a, 0.5)
      split(a, ab, ca, level - 1)
      split(ab, b, bc, level - 1)
      split(ca, bc, c, level - 1)
      split(ab, bc, ca, level - 1)
    }
    const vertex = (i) => new Vector2().fromBufferAttribute(positions, i)
    for (let i = 0; i < positions.count; i += 3) split(vertex(i), vertex(i + 1), vertex(i + 2), 3)
    geometry.setAttribute('position', new Float32BufferAttribute(vertices, 3))
    geometry.deleteAttribute('uv')
    geometry.deleteAttribute('normal')
    geometry.computeVertexNormals()
    mesh(parent, geometry, color, { roughness: 0.88 })
  }

  const seam = (x, y) => [x, y, surface(x, y) + 0.008]
  const dark = new Color(linen).multiplyScalar(0.77)
  patch(
    [
      [-0.17, 2.55],
      [0.17, 2.55],
      [0.1, 1.94],
      [-0.1, 1.94],
    ],
    '#f3ead9',
  )
  for (const s of sides) {
    patch(
      [
        [0.19 * s, 2.53],
        [0.34 * s, 2.35],
        [0.22 * s, 2.25],
        [0.27 * s, 2.18],
        [0, 1.99],
      ],
      dark,
      0.014,
    )
    cord(parent, dark, 0.017, [seam(0.3 * s, 1.78), seam(0.44 * s, 1.8)])
  }
  for (const y of [1.86, 1.67])
    oval(parent, '#b9a27b', [0, y, surface(0, y) + 0.005], [0.027, 0.027, 0.013])
  const thread = new Color(linen).lerp(new Color('#f5ecd9'), 0.25)
  cord(
    parent,
    thread,
    0.007,
    [-0.38, -0.2, 0, 0.2, 0.38].map((x) => seam(x, 1.49)),
  )
}

function suit(parent) {
  const outline = fabric(
    parent,
    [
      [0, 1.38],
      [0.4, 1.38],
      [0.55, 1.43],
      [0.58, 1.6],
      [0.57, 1.98],
      [0.55, 2.32],
      [0.51, 2.46],
      [0.37, 2.56],
      [0.21, 2.59],
      [0, 2.59],
    ],
    0.65,
    48,
    72,
    0.82,
  )
  ring(parent, linen, [0.22, 0.055, 12, 40], {
    position: [0, 2.58, 0],
    rotation: horizontal,
    scale: [1, 0.7, 1],
    roughness: 0.9,
  })
  tailoring(parent, outline)
  oval(parent, sage, [0, 1.43, 0], [0.52, 0.25, 0.32])
  for (const s of sides) {
    // Keep the original ellipsoid above a shared cuff plane, clear of ankle straps.
    const cuff = Math.acos((0.54 - 0.99) / 0.64)
    const leg = group(parent, ankle(s))
    leg.name = 'trouser-leg'
    mesh(leg, new SphereGeometry(1, 32, 24, 0, Math.PI * 2, 0, cuff), sage, {
      position: [0, 0.99, 0],
      scale: [0.23, 0.64, 0.245],
      shadow: true,
    })
  }
}

export function buildClothes(parent, id) {
  const jacket = id === 'top_06'
  if (jacket) suit(parent)
  else if (id) robe(parent, id === 'robe_trim')
  else {
    // Plain temporary underlayer only for the empty slot.
    oval(parent, linen, [0, 1.98, 0], [0.56, 0.68, 0.37])
    oval(parent, linen, [0, 1.41, 0], [0.5, 0.31, 0.31])
    for (const s of sides) oval(parent, linen, [0.29 * s, 1.09, 0], [0.2, 0.48, 0.21])
  }
  for (const s of sides) {
    const sleeve = arm(parent, s)
    oval(sleeve, jacket ? linen : skin, [0, -0.32, 0], [0.21, 0.49, 0.235])
    if (jacket) {
      mesh(sleeve, new CylinderGeometry(0.168, 0.17, 0.075, 32), new Color(linen).multiplyScalar(0.8), {
        position: [0, -0.64, 0],
        roughness: 0.9,
      })
    } else {
      oval(sleeve, linen, [0, -0.1, 0], [0.245, 0.26, 0.26])
    }
  }
}
