import type { Group } from 'three'
import { ankle } from './figure'
import { group, oval, ring, sides } from './shapes'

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

/** Worn when the shoes slot is empty. */
export const bareFeet = pair((foot, side) => {
  oval(foot, 'skin', [0, 0.315, 0.115], [0.205, 0.115, 0.32])
  for (let i = 0; i < 4; i++) oval(foot, 'skin', [side * (-0.1 + 0.07 * i), 0.27, 0.42 - 0.025 * i], [0.045, 0.045, 0.06])
})
