import type { BuildingId } from './areas'

/** 頁首版畫，由 scripts/header-plates.ts 從入口的 3D 阿哥拉輸出。lg 5:1 給桌機與平板，sm 5:2 給手機與教室卡。 */
export type PlateAsset = { lgAvif: string; lgWebp: string; smAvif: string; smWebp: string }

const files = import.meta.glob<string>('../../../assets/plates/*.{avif,webp}', { eager: true, import: 'default' })

function plate(building: BuildingId): PlateAsset {
  const file = (name: string) => {
    const url = files[`../../../assets/plates/${building}-${name}`]
    if (!url) throw new Error(`Missing header plate ${building}-${name}; run npm run plates:images`)
    return url
  }
  return { lgAvif: file('lg.avif'), lgWebp: file('lg.webp'), smAvif: file('sm.avif'), smWebp: file('sm.webp') }
}

export const PLATES: Record<BuildingId, PlateAsset> = {
  south: plate('south'),
  tholos: plate('tholos'),
  zeus: plate('zeus'),
  heroes: plate('heroes'),
  hephaistos: plate('hephaistos'),
  metroon: plate('metroon'),
  basileios: plate('basileios'),
}

export const DEFAULT_CARD_PLATE = PLATES.south
