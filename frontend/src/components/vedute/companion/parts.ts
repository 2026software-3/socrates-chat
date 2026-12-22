import type { Group } from 'three'
import { hoops, roundGlasses, sunglasses } from './accessories'
import { classicRobe, plainShirt, suit, trimmedRobe } from './clothes'
import { oliveWreath } from './hats'
import type { partIds, Slot } from './parts-index'
import { bareFeet, sandals, sneakers } from './shoes'

export type Build = (part: Group) => void

/** One builder for every identifier in parts-index.ts; a missing one is a type error. */
export const parts: { [S in Slot]: Record<(typeof partIds)[S][number], Build> } = {
  clothes: { robe_classic: classicRobe, robe_trim: trimmedRobe, top_06: suit },
  shoes: { sandals, sneakers },
  accessory: { round: roundGlasses, sunglasses, hoop: hoops },
  hat: { olive_wreath: oliveWreath },
}

/** What an empty slot shows. */
export const emptyParts: Partial<Record<Slot, Build>> = { clothes: plainShirt, shoes: bareFeet }
