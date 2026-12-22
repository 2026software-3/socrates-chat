import { SphereGeometry } from 'three'
import { eyeX, eyeY, eyeSize } from './base.js'
import { cord, group, mesh, oval, ring, sides } from './shapes.js'

function hoops(parent) {
  for (const s of sides) {
    const stud = group(parent, [1.02 * s, -0.18, 0.14])
    mesh(stud, new SphereGeometry(0.051, 20, 16), '#d5aa60', { metalness: 0.6, roughness: 0.25 })
    ring(stud, '#d5aa60', [0.11, 0.023, 10, 32], {
      position: [0.025 * s, -0.13, 0],
      rotation: [0, 0.28 * s, 0],
      metalness: 0.7,
      roughness: 0.23,
    })
  }
}

export function buildAccessory(parent, id) {
  if (id === 'hoop') return hoops(parent)
  const frames = group(parent, [0, eyeY, 1.04])
  const size = 0.9 + 0.1 * eyeSize
  const bronze = '#735a36'
  for (const s of sides) {
    const lens = group(frames, [eyeX * s, 0, 0])
    lens.scale.setScalar(size)
    if (id === 'round') {
      ring(lens, bronze, [0.235, 0.019, 10, 48], { metalness: 0.55, roughness: 0.28 })
    } else {
      cord(
        lens,
        bronze,
        0.034,
        [
          [-0.23, -0.12, 0],
          [-0.23, 0.12, 0],
          [-0.15, 0.17, 0],
          [0.15, 0.17, 0],
          [0.23, 0.12, 0],
          [0.23, -0.12, 0],
          [0.14, -0.17, 0],
          [-0.14, -0.17, 0],
        ],
        { closed: true, metal: true },
      )
      oval(lens, '#293b44', [0, 0, 0], [0.232, 0.17, 0.018], null, 0.16)
    }
    cord(
      frames,
      bronze,
      0.017,
      [
        [(eyeX + 0.23 * size) * s, 0.05, 0],
        [0.79 * s, 0.05, -0.31],
        [0.98 * s, 0.01, -0.72],
        [0.99 * s, -0.06, -1],
      ],
      { metal: true },
    )
  }
  const bridge = eyeX - 0.235 * size
  cord(
    frames,
    bronze,
    0.017,
    [
      [-bridge, 0.035, 0],
      [0, 0.075, 0.035],
      [bridge, 0.035, 0],
    ],
    { metal: true },
  )
}
