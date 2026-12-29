import type { Group } from 'three'
import { hoops, roundGlasses, sunglasses } from './accessories'
import { classicRobe, lunarGown, plainShirt, suit, trimmedRobe } from './clothes'
import { fortuneHat, mortarboard, oliveWreath, strawHat } from './hats'
import type { partIds, Slot } from './parts-index'
import { bareFeet, boots, embroideredShoes, sandals, sneakers } from './shoes'

export type Build = (part: Group) => void

/** One builder for every identifier in parts-index.ts; a missing one is a type error. */
export const parts: { [S in Slot]: Record<(typeof partIds)[S][number], Build> } = {
  clothes: { robe_classic: classicRobe, robe_trim: trimmedRobe, top_06: suit, lunar_gown: lunarGown },
  shoes: { sandals, sneakers, boots, embroidered_shoes: embroideredShoes },
  accessory: { round: roundGlasses, sunglasses, hoop: hoops },
  hat: { olive_wreath: oliveWreath, mortarboard, straw_hat: strawHat, fortune_hat: fortuneHat },
}

/** What an empty slot shows. */
export const emptyParts: Partial<Record<Slot, Build>> = { clothes: plainShirt, shoes: bareFeet }
