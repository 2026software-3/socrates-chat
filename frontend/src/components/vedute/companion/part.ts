import type { Slot } from './parts-index'

export type Part = {
  id: string
  category: Slot
  sort_order: number
  name_zh_tw: string
  name_en: string
  name_es: string
  price: number
  enabled: boolean
}
export const categoryLabels = { clothes: 'companion.clothes', shoes: 'companion.shoes', accessory: 'companion.accessories', hat: 'companion.hats' } as const
export type PartView = Part & { owned: boolean }
export function partName(part: Part, lang: string) { return lang === 'en' ? part.name_en : lang === 'es' ? part.name_es : part.name_zh_tw }
