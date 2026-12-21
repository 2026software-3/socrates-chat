import { ankle } from './base.js'
import { group, oval, ring, sides, skin } from './shapes.js'

export function buildShoes(parent, id) {
  for (const s of sides) {
    const foot = group(parent, ankle(s))
    if (id === 'sandals') {
      oval(foot, '#715542', [0, 0.265, 0.13], [0.235, 0.065, 0.36])
      oval(foot, skin, [0, 0.34, 0.13], [0.21, 0.105, 0.32])
      for (const z of [0.12, 0.3]) oval(foot, '#8b6c4e', [0, 0.42, z], [0.22, 0.035, 0.055])
      ring(foot, '#8b6c4e', [0.156, 0.03, 10, 24], {
        position: [0, 0.5, 0],
        rotation: [Math.PI / 2, 0, 0],
        roughness: 0.9,
      })
    } else if (id === 'sneakers') {
      oval(foot, '#e9e5de', [0, 0.3, 0.13], [0.265, 0.1, 0.39])
      oval(foot, '#41414b', [0, 0.38, 0.1], [0.265, 0.17, 0.37])
      for (let i = 0; i < 3; i++) {
        oval(foot, '#f5eee3', [0, 0.508 - 0.017 * i, 0.16 + 0.07 * i], [0.125, 0.018, 0.018])
      }
    } else {
      // Temporary bare foot, keeping the same contact plane as both soles.
      oval(foot, skin, [0, 0.315, 0.115], [0.205, 0.115, 0.32])
    }
  }
}
