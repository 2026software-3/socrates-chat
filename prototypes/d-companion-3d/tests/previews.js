// Offline item photography. Render a slot in isolation without creating a GL context per tile.
import { chromium } from 'playwright'
import { writeFile } from 'node:fs/promises'

const browser = await chromium.launch({ args: ['--enable-unsafe-swiftshader'] })
try {
  const page = await browser.newPage()
  await page.goto('http://127.0.0.1:4739/')
  const images = await page.evaluate(async () => {
    const {
      Box3,
      Vector3,
      Scene,
      HemisphereLight,
      DirectionalLight,
      OrthographicCamera,
      WebGLRenderer,
      ACESFilmicToneMapping,
    } = await import('three')
    const { createCompanion, catalog } = await import('./model/companion.js')
    const { skin } = await import('./model/shapes.js')
    const { createView } = await import('./view.js')
    const view = createView(document.createElement('canvas'))
    const fallback = await view.thumbnail()
    view.setFinish('vedute')
    const print = await view.thumbnail()
    view.dispose()
    const encode = async (blob) => btoa(String.fromCharCode(...new Uint8Array(await blob.arrayBuffer())))
    const photos = { default: await encode(fallback), vedute: await encode(print) }
    const renderer = new WebGLRenderer({ alpha: true, antialias: true })
    renderer.setSize(300, 240)
    renderer.toneMapping = ACESFilmicToneMapping
    const camera = new OrthographicCamera(-1.25, 1.25, 1, -1, 0.01, 30)
    const scene = new Scene()
    const sun = new DirectionalLight(0xfff4dd, 2.2)
    sun.position.set(-3, 6, 4)
    scene.add(sun, new HemisphereLight(0xfff8ee, 0x947f6d, 1.8))
    const { slots, equip, dispose } = createCompanion()
    for (const [key, items] of Object.entries(catalog)) {
      for (const { id } of items) {
        if (!id) continue
        equip(key, id)
        const part = slots[key].children[0]
        const photo = part.clone()
        if (key === 'clothes')
          photo.traverse((node) => {
            if (node.material?.color.getHexString() === skin.slice(1)) node.visible = false
          })
        if (id === 'hoop') {
          // Bring the pair together in the catalogue only.
          for (const earring of photo.children) earring.position.x *= 0.145
        }
        scene.add(photo)
        photo.rotation.y = key === 'shoes' ? -0.68 : -0.3
        photo.rotation.x = key === 'shoes' ? 0.45 : 0.18
        const bounds = new Box3().setFromObject(photo, true)
        const center = bounds.getCenter(new Vector3())
        const size = bounds.getSize(new Vector3())
        camera.position.copy(center)
        camera.position.z += 8
        camera.zoom = Math.min(2.32 / size.x, 1.9 / size.y)
        camera.updateProjectionMatrix()
        renderer.render(scene, camera)
        photos[id] = renderer.domElement.toDataURL('image/webp', 0.96).split(',')[1]
        scene.remove(photo)
      }
    }
    dispose()
    renderer.dispose()
    return photos
  })
  for (const [id, data] of Object.entries(images)) {
    await writeFile('images/' + id + '.webp', Buffer.from(data, 'base64'))
  }
} finally {
  await browser.close()
}
