import { Box3, Group, PerspectiveCamera, Scene, Vector3, WebGLRenderer, type Mesh, type ShaderMaterial } from 'three'
import { print, release, type Studio } from '@/components/vedute/companion/engraving'
import { createCompanion } from '@/components/vedute/companion/model'
import { parts, type Build } from '@/components/vedute/companion/parts'
import { defaultOutfit, partIds, slots, type Slot } from '@/components/vedute/companion/parts-index'
import { createView } from '@/components/vedute/companion/view'

const webp = (canvas: HTMLCanvasElement) => canvas.toDataURL('image/webp', 0.9)

/** One part on its own, without the body, on a transparent square. */
function photographPart(slot: Slot, id: string, studio: Studio) {
  const part = new Group()
  ;(parts[slot] as Record<string, Build>)[id]!(part)
  // Sleeves contain arms that belong to the figure, not to the garment. Sandals need the foot to read as sandals.
  const skin = slot !== 'clothes' ? [] : (part.getObjectsByProperty('isMesh', true) as Mesh[]).filter((node) => node.userData.pigment === 'skin')
  for (const node of skin) {
    node.removeFromParent()
    node.geometry.dispose()
  }
  // The two hoops hang a head apart; show them as a pair.
  if (id === 'hoop') for (const hoop of part.children) hoop.position.x *= 0.17

  const printed = print(part, studio)
  const box = new Box3().setFromObject(printed)
  const center = box.getCenter(new Vector3())
  const radius = box.getSize(new Vector3()).length() / 2
  const camera = new PerspectiveCamera(24, 1, 0.1, 50)
  // Shoes and the flat board of the graduation cap only read from above.
  const height = slot === 'shoes' || id === 'mortarboard' ? 0.55 : 0.16
  // The brush points forward, so it only reads from the side.
  const direction = (id === 'ear_brush' ? new Vector3(-1, 0.25, 0.25) : new Vector3(0.32, height, 1)).normalize()
  camera.position.copy(center).addScaledVector(direction, (radius * 1.04) / Math.sin((12 * Math.PI) / 180))
  camera.lookAt(center)
  studio.light.set(-0.4, 1, 0.9).normalize()

  const renderer = new WebGLRenderer({ alpha: true, antialias: true })
  renderer.setSize(512, 512, false)
  renderer.render(new Scene().add(printed), camera)
  const image = webp(renderer.domElement)
  release(printed)
  renderer.dispose()
  renderer.forceContextLoss()
  return image
}

/**
 * The head and each part an avatar can show, all from one camera on the same transparent square, to be stacked by `Avatar`.
 * The figure hides whatever is behind it without being drawn, so the beard still covers a collar in the stack.
 */
function photographAvatar(wanted: (id: string) => boolean, studio: Studio) {
  const renderer = new WebGLRenderer({ alpha: true, antialias: true })
  // Drawn at twice the size and reduced, which keeps the engraved lines smooth in a small circle.
  renderer.setSize(512, 512, false)
  const small = document.createElement('canvas')
  small.width = small.height = 256
  const pen = small.getContext('2d')!
  pen.imageSmoothingQuality = 'high'

  const companion = createCompanion(studio)
  const scene = new Scene().add(companion.root)
  const camera = new PerspectiveCamera(22, 1, 0.1, 50)
  camera.position.set(0, 4.15, 11.06)
  camera.lookAt(0, 3.4, 0)
  studio.light.set(-0.72, 1, 0.68).normalize()
  const shoot = (shown: Slot | 'base') => {
    for (const [name, group] of Object.entries(companion.slots)) group.visible = name === 'base' || name === shown
    for (const node of companion.slots.base.getObjectsByProperty('isMesh', true) as Mesh<never, ShaderMaterial>[]) {
      node.material.colorWrite = shown === 'base'
    }
    renderer.render(scene, camera)
    pen.clearRect(0, 0, 256, 256)
    pen.drawImage(renderer.domElement, 0, 0, 256, 256)
    return webp(small)
  }

  const images: Record<string, string> = {}
  if (wanted('avatar')) {
    images['companion-avatars/figure.webp'] = shoot('base')
    companion.equip('clothes', null)
    images['companion-avatars/no_clothes.webp'] = shoot('clothes')
  }
  for (const slot of ['clothes', 'accessory', 'hat'] as const) {
    for (const id of partIds[slot].filter(wanted)) {
      companion.equip(slot, id)
      images[`companion-avatars/${id}.webp`] = shoot(slot)
    }
  }
  companion.dispose()
  renderer.dispose()
  renderer.forceContextLoss()
  return images
}

/** Called by scripts/companion-images.ts; returns data URLs by file name. */
export function photograph(only: string[]) {
  const styles = getComputedStyle(document.documentElement)
  const studio = { light: new Vector3(), color: (token: string) => styles.getPropertyValue(`--${token}`).trim() }
  const images: Record<string, string> = {}
  const wanted = (id: string) => !only.length || only.includes(id)
  if (wanted('default') || wanted('dialogue')) {
    const canvas = document.createElement('canvas')
    const view = createView(canvas)
    view.equip(defaultOutfit)
    if (wanted('default')) {
      view.draw(512, 768, 0)
      images['companion-default.webp'] = webp(canvas)
    }
    if (wanted('dialogue')) {
      view.draw(480, 660, 0, { portrait: true })
      images['companion-default-dialogue.webp'] = webp(canvas)
    }
    view.dispose()
  }
  for (const slot of slots) {
    for (const id of partIds[slot]) {
      if (wanted(id)) images[`companion-parts/${id}.webp`] = photographPart(slot, id, studio)
    }
  }
  return { ...images, ...photographAvatar(wanted, studio) }
}
