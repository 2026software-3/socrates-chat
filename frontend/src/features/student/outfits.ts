import { isPart, slots, type Outfit } from '@/components/vedute/companion/parts-index'
import type { PartView } from '@/components/vedute/companion/part'
import { useFetch } from '@/lib/use-fetch'

export type OutfitView = Outfit & { number: number; active: boolean }

export const outfitNumbers = [1, 2, 3]
export const bare: Outfit = { clothes: null, shoes: null, accessory: null, hat: null }

/** `?look=2` in the address, so 編輯 and 退出 stay on the same outfit; without it, the outfit in use. */
export function lookFrom(params: URLSearchParams, active: number) {
  const look = Number(params.get('look'))
  return outfitNumbers.includes(look) ? look : active
}

export const activeNumber = (outfits: OutfitView[]) => outfits.find(({ active }) => active)?.number ?? 1

export const sameOutfit = (a: Outfit, b: Outfit) => slots.every((slot) => a[slot] === b[slot])

export const canWear = (part: PartView) => part.owned && isPart(part.category, part.id)

/** Leaves out parts the student cannot wear, for example after the server refused one. */
export function wearable({ clothes, shoes, accessory, hat }: Outfit, parts: PartView[]): Outfit {
  const outfit: Outfit = { clothes, shoes, accessory, hat }
  for (const slot of slots) {
    if (!parts.some((part) => part.category === slot && part.id === outfit[slot] && canWear(part))) outfit[slot] = null
  }
  return outfit
}

/** The saved outfits and the parts they are made of; both are needed to show anything. */
export function useOutfits() {
  const outfits = useFetch<OutfitView[]>('/api/outfits')
  const parts = useFetch<PartView[]>('/api/parts')
  return {
    data: outfits.data && parts.data ? { outfits: outfits.data, parts: parts.data } : undefined,
    error: outfits.error ?? parts.error,
    loading: outfits.loading || parts.loading,
    reload: () => {
      outfits.reload()
      parts.reload()
    },
  }
}
