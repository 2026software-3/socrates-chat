import type { Group } from 'three'
import { ankle } from './figure'
import { group, oval, ring, sides, turned } from './shapes'

const pair = (build: (foot: Group, side: number) => void) => (part: Group) => {
  for (const side of sides) build(group(part, { position: ankle(side) }), side)
}

export const sandals = pair((foot) => {
  oval(foot, 'leather', [0, 0.265, 0.13], [0.235, 0.065, 0.36])
  oval(foot, 'skin', [0, 0.34, 0.13], [0.21, 0.105, 0.32])
  for (const z of [0.12, 0.3]) oval(foot, 'strap', [0, 0.42, z], [0.22, 0.035, 0.055])
  ring(foot, 'strap', 0.156, 0.03, { position: [0, 0.5, 0], rotation: [Math.PI / 2, 0, 0] })
})

export const sneakers = pair((foot) => {
  oval(foot, 'rubber', [0, 0.3, 0.13], [0.265, 0.1, 0.39])
  oval(foot, 'navy', [0, 0.38, 0.1], [0.265, 0.17, 0.37])
  for (let i = 0; i < 3; i++) oval(foot, 'rubber', [0, 0.53 - 0.017 * i, 0.16 + 0.07 * i], [0.125, 0.02, 0.02])
})

/** Tall riding boots: the shafts swallow the trouser legs and disappear under longer clothes. */
export const boots = pair((foot, side) => {
  oval(foot, 'strap', [0, 0.265, 0.13], [0.25, 0.065, 0.385])
  oval(foot, 'leather', [0, 0.375, 0.13], [0.24, 0.165, 0.36])
  turned(foot, 'leather', [[0.2, 0.36], [0.208, 0.46], [0.212, 0.56], [0.23, 0.72], [0.246, 0.86], [0.2, 0.88]], {}, 28)
  turned(foot, 'strap', [[0.235, 0.79], [0.256, 0.8], [0.262, 0.89], [0.235, 0.9]], {}, 28)
  ring(foot, 'strap', 0.212, 0.02, { position: [0, 0.5, 0], rotation: [Math.PI / 2 + 0.12, 0, 0] })
  oval(foot, 'gold', [0.215 * side, 0.5, 0.03], [0.022, 0.042, 0.042])
})

/** Plain black lace-ups, low enough to stay under every hem. */
export const doctorShoes = pair((foot) => {
  oval(foot, 'black', [0, 0.255, 0.13], [0.25, 0.055, 0.385])
  oval(foot, 'black', [0, 0.35, 0.13], [0.235, 0.15, 0.36])
  turned(foot, 'black', [[0.17, 0.38], [0.2, 0.4], [0.195, 0.5], [0.175, 0.535], [0.155, 0.525]], {}, 24)
  for (let i = 0; i < 3; i++) oval(foot, 'lapel', [0, 0.51 - 0.018 * i, 0.19 + 0.065 * i], [0.085, 0.014, 0.014])
})

/** Worn when the shoes slot is empty. */
export const bareFeet = pair((foot, side) => {
  oval(foot, 'skin', [0, 0.315, 0.115], [0.205, 0.115, 0.32])
  for (let i = 0; i < 4; i++) oval(foot, 'skin', [side * (-0.1 + 0.07 * i), 0.27, 0.42 - 0.025 * i], [0.045, 0.045, 0.06])
})
