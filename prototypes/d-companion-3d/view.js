import {
  ACESFilmicToneMapping,
  CylinderGeometry,
  DirectionalLight,
  Group,
  HemisphereLight,
  PCFShadowMap,
  PerspectiveCamera,
  Scene,
  WebGLRenderer,
} from 'three'
import { engrave } from './model/engraving.js'
import { createCompanion } from './model/companion.js'
import { disposeTree, mesh } from './model/shapes.js'

export function createView(canvas, finish = 'original') {
  const context = canvas.getContext('webgl2', { alpha: true, antialias: true })
  if (!context) throw new Error('WebGL 2 unavailable')
  const renderer = new WebGLRenderer({ canvas, context, alpha: true, antialias: true })
  renderer.toneMapping = ACESFilmicToneMapping
  renderer.shadowMap.type = PCFShadowMap
  const scene = new Scene()
  let model, plinth
  const camera = new PerspectiveCamera(34, 1, 0.1, 50)
  const key = new DirectionalLight(0xffffff, 2.3)
  key.position.set(-3, 6, 5)
  key.castShadow = true
  key.shadow.mapSize.set(1024, 1024)
  key.shadow.normalBias = 0.035
  key.shadow.radius = 4
  const fill = new DirectionalLight(0xd7dff2, 1.1)
  fill.position.set(4, 3, 1)
  const rim = new DirectionalLight(0xfff1d8, 2)
  rim.position.set(0, 5, -4)
  scene.add(new HemisphereLight(0xfff8ed, 0xb4aea7, 2.1), key, fill, rim)

  function setFinish(next) {
    if (model && next === finish) return
    const decorate = next === 'vedute' ? engrave : undefined
    const outfit = model?.selected
    if (model) {
      scene.remove(model.root, plinth)
      model.dispose()
      disposeTree(plinth)
    }
    finish = next
    model = createCompanion({ decorate, outfit })
    plinth = new Group()
    const stone = mesh(plinth, new CylinderGeometry(1.7, 1.76, 0.18, 64), '#ded8cd', {
      position: [0, 0.09, 0],
      roughness: 0.88,
    })
    stone.receiveShadow = true
    decorate?.(plinth)
    renderer.shadowMap.enabled = !decorate
    scene.add(model.root, plinth)
  }
  setFinish(finish)

  let angle = 0
  // Orbit the camera so lights stay fixed relative to the model, as in the source.
  function draw(width, height, degrees = angle, portrait = false) {
    angle = degrees
    const theta = model.root.rotation.y + (angle * Math.PI) / 180
    const distance = Math.hypot(1.2, 9.7)
    const center = portrait ? 2.45 : 2.25
    camera.position.set(Math.sin(theta) * distance, center + 0.75, Math.cos(theta) * distance)
    camera.lookAt(0, center, 0)
    camera.aspect = width / height
    camera.zoom = portrait ? 1.14 : Math.min(1, camera.aspect / 0.62)
    camera.updateProjectionMatrix()
    if (canvas.width !== width || canvas.height !== height) renderer.setSize(width, height, false)
    plinth.visible = !portrait
    renderer.render(scene, camera)
  }

  function thumbnail() {
    const { width, height } = canvas
    try {
      draw(512, 512, angle, true)
      return new Promise((resolve, reject) => {
        canvas.toBlob(
          (blob) => {
            if (blob?.type === 'image/webp') resolve(blob)
            else reject(new Error('瀏覽器無法編碼 WebP'))
          },
          'image/webp',
          0.95,
        )
      })
    } finally {
      draw(width, height)
    }
  }

  function dispose() {
    model.dispose()
    disposeTree(plinth)
    key.shadow.dispose()
    renderer.dispose()
  }
  return {
    get model() {
      return model
    },
    setFinish,
    draw,
    thumbnail,
    dispose,
  }
}
