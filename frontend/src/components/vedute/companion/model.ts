import { Group } from 'three'
import { buildFigure, headCenter, headScale } from './figure'
import { print, release, type Studio } from './engraving'
import { emptyParts, parts, type Build } from './parts'
import { defaultOutfit, isPart, slots as slotNames, type Outfit, type Slot } from './parts-index'
import { group } from './shapes'

export type Companion = ReturnType<typeof createCompanion>

/** The figure without a canvas: one group per slot, so changing a part never touches the others. */
export function createCompanion(studio: Studio) {
  const root = new Group()
  root.rotation.y = -0.12
  const head = { position: headCenter, scale: headScale }
  const slots: Record<'base' | Slot, Group> = {
    base: group(root),
    shoes: group(root),
    clothes: group(root),
    accessory: group(root, head),
    hat: group(root, head),
  }
  const outfit: Outfit = { clothes: null, shoes: null, accessory: null, hat: null }

  function fill(slot: 'base' | Slot, name: string, build: Build | undefined) {
    release(slots[slot])
    slots[slot].clear()
    if (!build) return
    const part = new Group()
    build(part)
    const printed = print(part, studio)
    printed.name = name
    slots[slot].add(printed)
  }

  function equip(slot: Slot, id: string | null) {
    if (id !== null && !isPart(slot, id)) throw new RangeError(`Unknown ${slot} part: ${id}`)
    if (outfit[slot] === id && slots[slot].children.length) return
    outfit[slot] = id
    fill(slot, id ?? 'empty', id === null ? emptyParts[slot] : (parts[slot] as Record<string, Build>)[id])
  }

  fill('base', 'figure', buildFigure)
  for (const slot of slotNames) equip(slot, defaultOutfit[slot])
  return { root, slots, outfit, equip, dispose: () => release(root) }
}
