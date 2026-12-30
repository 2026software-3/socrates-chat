import { expect, it } from 'vitest'
import { avatarLayers } from './avatar-layers'
import { defaultOutfit, partIds } from './parts-index'

const names = (...args: Parameters<typeof avatarLayers>) => avatarLayers(...args).map((url) => url.replace(/.*\/|\.webp.*/g, ''))

it.each(['clothes', 'accessory', 'hat'] as const)('has a picture for every part in %s', (slot) => {
  // Run `npm run companion:images -- <id>` when a new part is missing here.
  for (const id of partIds[slot]) expect(names({ ...defaultOutfit, [slot]: id })).toContain(id)
})

it('leaves out shoes, which the avatar never shows', () => {
  expect(names({ clothes: 'robe_trim', shoes: 'boots', accessory: 'hoop', hat: 'beret' })).toEqual(['figure', 'robe_trim', 'hoop', 'beret'])
})
