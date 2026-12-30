import { BufferGeometry, Float32BufferAttribute, Vector3, type Group } from 'three'
import { eyes } from './figure'
import { cord, group, mesh, oval, ring, sides, stroke, turned, type Triple } from './shapes'

const lensSize = 0.9 + 0.1 * eyes.size

/** Temples and bridge shared by every pair of glasses; `lens` draws one rim around its own origin. */
const glasses = (lens: (rim: Group) => void) => (part: Group) => {
  const frames = group(part, { position: [0, eyes.y, 1.04] })
  for (const s of sides) {
    const rim = group(frames, { position: [eyes.x * s, 0, 0] })
    rim.scale.setScalar(lensSize)
    lens(rim)
    cord(frames, 'bronze', 0.017, [
      [(eyes.x + 0.23 * lensSize) * s, 0.05, 0], [0.79 * s, 0.05, -0.31], [1.06 * s, 0.01, -0.72], [1.1 * s, -0.06, -1],
    ])
  }
  const bridge = eyes.x - 0.235 * lensSize
  cord(frames, 'bronze', 0.017, [[-bridge, 0.035, 0], [0, 0.075, 0.035], [bridge, 0.035, 0]])
}

export const roundGlasses = glasses((rim) => { ring(rim, 'bronze', 0.235, 0.019) })

export const sunglasses = glasses((rim) => {
  cord(rim, 'bronze', 0.034, [
    [-0.23, -0.12, 0], [-0.23, 0.12, 0], [-0.15, 0.17, 0], [0.15, 0.17, 0],
    [0.23, 0.12, 0], [0.23, -0.12, 0], [0.14, -0.17, 0], [-0.14, -0.17, 0],
  ], true)
  oval(rim, 'glass', [0, 0, 0], [0.232, 0.17, 0.018])
})

export function hoops(part: Group) {
  for (const s of sides) {
    const stud = group(part, { position: [1.02 * s, -0.18, 0.14] })
    oval(stud, 'gold', [0, 0, 0], [0.051, 0.051, 0.051])
    ring(stud, 'gold', 0.11, 0.023, { position: [0.025 * s, -0.13, 0], rotation: [0, 0.28 * s, 0] })
  }
}

/** A paintbrush tucked over the wearer's right ear, below the brim of every hat. */
export function earBrush(part: Group) {
  const end = new Vector3(-1.24, 0.12, -0.54)
  const tip = new Vector3(-0.89, 0.39, 0.54)
  const brush = group(part, { position: end.toArray() })
  // The brush is turned around its own Y axis, from the end of the handle to the tip.
  brush.quaternion.setFromUnitVectors(new Vector3(0, 1, 0), tip.sub(end).normalize())
  turned(brush, 'strap', [[0, 0], [0.022, 0.01], [0.034, 0.12], [0.046, 0.5], [0.036, 0.74], [0.034, 0.76]], {}, 14)
  turned(brush, 'gold', [[0.034, 0.74], [0.043, 0.745], [0.052, 0.9], [0.045, 0.91]], {}, 14)
  turned(brush, 'leather', [[0.045, 0.9], [0.066, 0.97], [0.063, 1.04], [0.05, 1.08]], {}, 14)
  turned(brush, 'cinnabar', [[0.05, 1.03], [0.066, 1.035], [0.055, 1.1], [0.028, 1.17], [0, 1.21]], {}, 14)
}

const maskHalf = 0.7
/** The mask bulges past the nose and the moustache; `u` runs across it from -1 to 1 and `v` from its upper to its lower edge. */
function maskPoint(u: number, v: number): Triple {
  const x = u * maskHalf
  // The upper edge peaks over the nose and dips below the eyes.
  const dip = Math.min(1, Math.max(0, (Math.abs(x) - 0.05) / 0.24))
  const top = -0.17 * dip * dip * (3 - 2 * dip)
  const bottom = -0.97 + 0.21 * u * u
  const y = top + (bottom - top) * v
  // Below the mouth it curls in under the chin, just clear of the beard.
  const chin = Math.max(0, -0.65 - y)
  return [x, y, 1.15 - 0.25 * x * x - 0.5 * x ** 4 - 0.3 * (y + 0.2) ** 2 - 0.4 * chin * chin]
}

function maskSheet(part: Group, inside: boolean) {
  const columns = 16
  const rows = 8
  const positions: number[] = []
  const indices: number[] = []
  for (let j = 0; j <= rows; j++) {
    for (let i = 0; i <= columns; i++) {
      const [x, y, z] = maskPoint((i / columns) * 2 - 1, j / rows)
      positions.push(x, y, inside ? z - 0.02 : z)
      if (!i || !j) continue
      const d = j * (columns + 1) + i
      const [a, b, c] = [d - columns - 2, d - columns - 1, d - 1]
      indices.push(...(inside ? [a, b, c, b, d, c] : [a, c, b, b, c, d]))
    }
  }
  const sheet = new BufferGeometry()
  sheet.setAttribute('position', new Float32BufferAttribute(positions, 3))
  sheet.setIndex(indices)
  sheet.computeVertexNormals()
  mesh(part, sheet, 'gauze')
}

/** A pleated mask over the nose and the mouth. The beard shows below it and the loops hook behind the ears. */
export function faceMask(part: Group) {
  maskSheet(part, false)
  maskSheet(part, true)
  const across = [-1, -0.75, -0.5, -0.25, 0, 0.25, 0.5, 0.75, 1]
  cord(part, 'gauze', 0.024, across.map((u) => maskPoint(u, 0)))
  // The lower edge is an even curve and needs fewer points.
  cord(part, 'gauze', 0.024, [-1, -0.5, 0, 0.5, 1].map((u) => maskPoint(u, 1)))
  for (const v of [0.34, 0.54, 0.74]) {
    stroke(part, 'softInk', 0.008, across.map((u): Triple => {
      const [x, y, z] = maskPoint(u * 0.94, v)
      return [x, y, z + 0.012]
    }))
  }
  for (const s of sides) {
    cord(part, 'gauze', 0.024, [0, 0.5, 1].map((v) => maskPoint(s, v)))
    cord(part, 'gauze', 0.018, [
      maskPoint(s, 0.04), [1.02 * s, -0.01, 0.38], [1.12 * s, 0.09, 0.02],
      [1.1 * s, -0.14, -0.02], [0.99 * s, -0.46, 0.38], maskPoint(s, 0.96),
    ])
  }
}
