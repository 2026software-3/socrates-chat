/** Identifiers only, so pages can use them without loading Three.js. */
export const slots = ['clothes', 'shoes', 'accessory', 'hat'] as const
export type Slot = (typeof slots)[number]
/** The part worn in each slot; `null` leaves the slot empty. */
export type Outfit = Record<Slot, string | null>

/** These match the part identifiers of the backend and must never be renamed. */
export const partIds = {
  clothes: ['robe_classic', 'robe_trim', 'top_06', 'lunar_gown', 'painter_smock', 'doctor_coat', 'santa_suit'],
  shoes: ['sandals', 'sneakers', 'boots', 'embroidered_shoes', 'doctor_shoes', 'santa_boots'],
  accessory: ['round', 'sunglasses', 'hoop', 'ear_brush', 'face_mask'],
  hat: ['olive_wreath', 'mortarboard', 'straw_hat', 'fortune_hat', 'beret', 'santa_hat'],
} as const satisfies Record<Slot, readonly string[]>

export const defaultOutfit: Outfit = { clothes: 'robe_classic', shoes: 'sandals', accessory: null, hat: null }

export const isPart = (slot: Slot, id: string) => (partIds[slot] as readonly string[]).includes(id)
