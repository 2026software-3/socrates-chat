import { isPart, type Outfit, type partIds } from './parts-index'

const files = import.meta.glob<string>('../../../assets/companion-avatars/*.webp', { eager: true, import: 'default', query: '?url&no-inline' })
const picture = (name: string) => files[`../../../assets/companion-avatars/${name}.webp`]

/**
 * The pictures that make up the head of an outfit, from back to front. All share one square, so they stack without 3D.
 * Parts a newer backend offers but this version cannot draw are left out.
 */
export function avatarLayers({ clothes, accessory, hat }: Outfit) {
  return [
    picture('figure'),
    clothes && isPart('clothes', clothes) ? picture(clothes) : picture('no_clothes'),
    accessory && isPart('accessory', accessory) ? picture(accessory) : undefined,
    hat && isPart('hat', hat) ? picture(hat) : undefined,
  ].filter((url) => url !== undefined)
}

/** How the square sits behind the round frame, in percent: its width, and how far down the middle of the frame is. */
type Crop = { width: number; middle: number }
const face: Crop = { width: 140, middle: 48.5 }
const tallHat: Crop = { width: 126, middle: 46 }

/** Low hats leave room for a larger face; tall ones need the space above it. */
const crops: Record<(typeof partIds)['hat'][number], Crop> = {
  olive_wreath: face,
  mortarboard: tallHat,
  straw_hat: tallHat,
  fortune_hat: tallHat,
  beret: { width: 134, middle: 47 },
  santa_hat: { width: 120, middle: 44 },
}

export const avatarCrop = ({ hat }: Outfit): Crop => hat && isPart('hat', hat) ? crops[hat as keyof typeof crops] : face
