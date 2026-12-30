import type { Group } from 'three'
import { earBrush, faceMask, hoops, roundGlasses, sunglasses } from './accessories'
import { classicRobe, doctorCoat, lunarGown, painterSmock, plainShirt, santaSuit, suit, trimmedRobe } from './clothes'
import { beret, fortuneHat, mortarboard, oliveWreath, santaHat, strawHat } from './hats'
import type { partIds, Slot } from './parts-index'
import { bareFeet, boots, doctorShoes, embroideredShoes, sandals, santaBoots, sneakers } from './shoes'

export type Build = (part: Group) => void

/** One builder for every identifier in parts-index.ts; a missing one is a type error. */
export const parts: { [S in Slot]: Record<(typeof partIds)[S][number], Build> } = {
  clothes: { robe_classic: classicRobe, robe_trim: trimmedRobe, top_06: suit, lunar_gown: lunarGown, painter_smock: painterSmock, doctor_coat: doctorCoat, santa_suit: santaSuit },
  shoes: { sandals, sneakers, boots, embroidered_shoes: embroideredShoes, doctor_shoes: doctorShoes, santa_boots: santaBoots },
  accessory: { round: roundGlasses, sunglasses, hoop: hoops, ear_brush: earBrush, face_mask: faceMask },
  hat: { olive_wreath: oliveWreath, mortarboard, straw_hat: strawHat, fortune_hat: fortuneHat, beret, santa_hat: santaHat },
}

/** What an empty slot shows. */
export const emptyParts: Partial<Record<Slot, Build>> = { clothes: plainShirt, shoes: bareFeet }
