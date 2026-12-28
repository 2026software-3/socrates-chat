import { CylinderGeometry, Group, PerspectiveCamera, Scene, Vector3, WebGLRenderer } from 'three'
import { print, release } from './engraving'
import { createCompanion } from './model'
import { slots, type Outfit } from './parts-index'
import { mesh } from './shapes'

export type View = ReturnType<typeof createView>

/** Draws the figure on a canvas. Nothing is animated: call `draw` after every change. Throws without WebGL 2. */
export function createView(canvas: HTMLCanvasElement) {
  const options = { alpha: true, antialias: true }
  const context = canvas.getContext('webgl2', options) as WebGL2RenderingContext | null
  if (!context) throw new Error('WebGL 2 unavailable')
  const renderer = new WebGLRenderer({ canvas, context, ...options })
  const light = new Vector3()
  const styles = getComputedStyle(document.documentElement)
  const studio = { light, color: (token: string) => styles.getPropertyValue(`--${token}`).trim() }
  const companion = createCompanion(studio)
  const plinth = new Group()
  mesh(plinth, new CylinderGeometry(1.7, 1.76, 0.18, 64), 'stone', { position: [0, 0.09, 0] })
  const stand = print(plinth, studio)
  const scene = new Scene().add(companion.root, stand)
  const camera = new PerspectiveCamera(34, 1, 0.1, 50)

  return {
    equip(outfit: Outfit) {
      for (const slot of slots) companion.equip(slot, outfit[slot])
    },
    /** `width` and `height` are device pixels; `angle` is how far the figure has turned to the viewer's right, in degrees. `lift` and `lean` pose it above the plinth. */
    draw(width: number, height: number, angle: number, { bust = false, lift = 0, lean = 0, portrait = false } = {}) {
      companion.root.position.y = lift
      companion.root.rotation.z = lean
      const theta = companion.root.rotation.y - (angle * Math.PI) / 180
      const center = bust ? 2.5 : portrait ? 2.68 : 2.3
      camera.position.set(Math.sin(theta) * 10.26, center + 0.75, Math.cos(theta) * 10.26)
      camera.lookAt(0, center, 0)
      camera.aspect = width / height
      camera.zoom = bust ? 1.1 : portrait ? 1.18 : Math.min(1, camera.aspect / 0.62)
      camera.updateProjectionMatrix()
      // The lamp follows the viewer, so the sides and back stay as light as the front.
      light.set(-0.72, 1, 0.68).normalize().applyAxisAngle(camera.up, theta)
      stand.visible = !bust && !portrait
      if (canvas.width !== width || canvas.height !== height) renderer.setSize(width, height, false)
      renderer.render(scene, camera)
      if (portrait && context.isContextLost()) throw new Error('WebGL 2 context lost')
    },
    dispose() {
      companion.dispose()
      release(stand)
      renderer.dispose()
      // Browsers keep only a few contexts alive; free this one now instead of waiting for collection.
      renderer.forceContextLoss()
    },
  }
}
