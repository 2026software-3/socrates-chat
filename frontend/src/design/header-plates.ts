import { Matrix4, OrthographicCamera, Vector3 } from 'three'
import { building } from '@/components/vedute/entry/agora'
import { createRoute } from '@/components/vedute/entry/route'
import { stand, type Shot, type Stand } from '@/components/vedute/entry/camera'
import type { Place } from '@/components/vedute/entry/plan'
import { createVeduta } from '@/components/vedute/entry/veduta'

/** 頁首很扁（桌機約 7:1），手機較方；兩種各自取景。建築放在右邊，左邊會被標題的白色蓋住。 */
const FRAMES = {
  lg: { width: 1280, height: 256, scale: 1.5, ox: 0.2 },
  sm: { width: 400, height: 160, scale: 2, ox: 0.12 },
} as const
type Size = keyof typeof FRAMES

const VIEWS: Record<Place, { stand: Stand; wide?: number; hide?: Place[]; sun?: [number, number, number] }> = {
  south: { stand: { p: [-2.2, 1.7, -2.6], t: [0.8, 1.15, 5.7], fov: 17 }, wide: 1.5, sun: [-6, 5.6, -7] },
  tholos: { stand: { p: [1.2, 1.6, 4.9], t: [-5.2, 1.25, 3.6], fov: 20 }, hide: ['south', 'heroes'] },
  zeus: { stand: { p: [2.2, 1.5, -0.6], t: [-4.9, 1.05, -2.6], fov: 17 }, wide: 1.5, hide: ['metroon', 'tholos'] },
  heroes: { stand: { p: [0.6, 1.1, 1.9], t: [-2.6, 0.72, 3.2], fov: 20 }, wide: 1.2, hide: ['south'] },
  hephaistos: { stand: { p: [0.2, 1.7, 2.4], t: [-8.5, 1.5, -1.5], fov: 14 }, hide: ['zeus', 'metroon', 'tholos'] },
  metroon: { stand: { p: [0.6, 1.5, 0.2], t: [-5.2, 1.35, 1.1], fov: 23 } },
  basileios: { stand: { p: [0.4, 1.4, -4.6], t: [-4.45, 1.0, -6], fov: 20 }, hide: ['zeus'] },
}

/** 把每一棟畫成頁首版畫，回傳 PNG 與 WebP（AVIF 由 scripts/header-plates.ts 轉檔） */
export async function engrave(only: readonly string[]) {
  const styles = getComputedStyle(document.documentElement)
  const canvas = document.createElement('canvas')
  const veduta = await createVeduta(canvas, {
    route: createRoute(), maxScale: 2, small: false, greek: 'serif',
    color: (token) => styles.getPropertyValue(`--${token}`).trim(),
  })
  veduta.guide.height = 0
  veduta.print.uBlank.value = 0
  const light = (from: readonly [number, number, number]) => {
    const camera = new OrthographicCamera(-14, 14, 11, -11, 1, 60)
    veduta.model.uSun.value.set(...from).normalize()
    camera.position.copy(new Vector3(...from).normalize().multiplyScalar(28))
    camera.lookAt(0, 0, 0)
    camera.updateMatrixWorld()
    veduta.model.uSunMatrix.value = new Matrix4().multiplyMatrices(camera.projectionMatrix, camera.matrixWorldInverse)
  }
  const images: Record<string, string> = {}
  for (const [place, { stand: from, wide = 1, hide = [], sun = [7.2, 5.6, 6.4] as const }] of Object.entries(VIEWS)) {
    if (only.length && !only.includes(place)) continue
    veduta.rise.fill(1)
    for (const other of hide) veduta.rise[building[other]] = 0
    light(sun)
    for (const [size, frame] of Object.entries(FRAMES) as [Size, (typeof FRAMES)[Size]][]) {
      Object.defineProperty(window, 'devicePixelRatio', { value: frame.scale, configurable: true })
      veduta.resize(frame.width, frame.height)
      const shot: Shot = stand({ ...from, fov: from.fov * (size === 'sm' ? wide : 1) }, frame.ox, 0)
      veduta.setCamera(shot)
      veduta.render(0)
      images[`${place}-${size}.png`] = canvas.toDataURL('image/png')
      images[`${place}-${size}.webp`] = canvas.toDataURL('image/webp', 0.7)
    }
  }
  veduta.dispose()
  return images
}
