import { Vector3, type Group } from 'three'
import { eyes } from './figure'
import { cord, group, oval, ring, sides, turned } from './shapes'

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
