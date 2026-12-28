import type { Group } from 'three'
import { faceMask, hoops, roundGlasses, sunglasses } from './accessories'
import { classicRobe, doctorCoat, plainShirt, suit, trimmedRobe } from './clothes'
import { mortarboard, oliveWreath, strawHat } from './hats'
import type { partIds, Slot } from './parts-index'
import { bareFeet, boots, doctorShoes, sandals, sneakers } from './shoes'

export type Build = (part: Group) => void

/** One builder for every identifier in parts-index.ts; a missing one is a type error. */
export const parts: { [S in Slot]: Record<(typeof partIds)[S][number], Build> } = {
  clothes: { robe_classic: classicRobe, robe_trim: trimmedRobe, top_06: suit, doctor_coat: doctorCoat },
  shoes: { sandals, sneakers, boots, doctor_shoes: doctorShoes },
  accessory: { round: roundGlasses, sunglasses, hoop: hoops, face_mask: faceMask },
  hat: { olive_wreath: oliveWreath, mortarboard, straw_hat: strawHat },
}

/** What an empty slot shows. */
export const emptyParts: Partial<Record<Slot, Build>> = { clothes: plainShirt, shoes: bareFeet }
