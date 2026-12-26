import {
  AlwaysDepth, Box3, BufferAttribute, BufferGeometry, Camera, CanvasTexture, Color, DepthTexture, DoubleSide, GLSL3, HalfFloatType,
  LinearMipmapLinearFilter, LinearSRGBColorSpace, Matrix4, Mesh, NearestFilter, NoColorSpace, OrthographicCamera, PerspectiveCamera, Plane, Raycaster, Scene,
  ShaderMaterial, UnsignedIntType, Vector2, Vector3, Vector4, WebGLRenderer, WebGLRenderTarget,
} from 'three'
import { avenueLine, buildAgora, building, bustStand } from './agora'
import { loadBust } from './bust'
import type { Shot } from './camera'
import { createGuide } from './guide'
import { PLAN, drawPlan, places, type Place } from './plan'
import type { Route } from './route'
import { printFragment, printVertex, sceneFragment, sceneVertex } from './shaders'

const PLAN_SCALE = 10
/** 大螢幕也不超過約 720 萬像素 */
const MAX_PIXELS = 7.2e6

export type Veduta = Awaited<ReturnType<typeof createVeduta>>
type Options = { route: Route; maxScale: number; small: boolean; color: (token: string) => string; greek: string }

/** 把阿哥拉畫成版畫。每一格先 setCamera、改 print 與 rise，再 render。不支援 WebGL 2 時丟出錯誤。 */
export async function createVeduta(canvas: HTMLCanvasElement, { route, maxScale, small, color, greek }: Options) {
  const bust = await loadBust()
  const renderer = new WebGLRenderer({ canvas, antialias: false, powerPreference: 'high-performance' })
  renderer.autoClear = false
  renderer.outputColorSpace = LinearSRGBColorSpace

  // 地面貼圖：平面圖與路線
  const sheet = document.createElement('canvas')
  sheet.width = PLAN.width * PLAN_SCALE
  sheet.height = PLAN.height * PLAN_SCALE
  const context = sheet.getContext('2d')!
  drawPlan(context, PLAN_SCALE, greek)
  route.paint(context, PLAN_SCALE)
  const planMap = new CanvasTexture(sheet)
  planMap.minFilter = LinearMipmapLinearFilter
  planMap.anisotropy = 8

  // 第一趟：模型的明暗、法線、材質
  const scene = new Scene()
  const camera = new PerspectiveCamera(30, 1, 0.12, 120)
  const sun = new Vector3(7.2, 5.6, 6.4).normalize()
  const sunCamera = new OrthographicCamera(-14, 14, 11, -11, 1, 60)
  sunCamera.position.copy(sun).multiplyScalar(28)
  sunCamera.lookAt(0, 0, 0)
  sunCamera.updateMatrixWorld()
  const shadowSize = small ? 1536 : 2560
  const shadow = new WebGLRenderTarget(shadowSize, shadowSize, { depthTexture: new DepthTexture(shadowSize, shadowSize, UnsignedIntType), colorSpace: NoColorSpace })
  /** 每一棟立起多少，位置是 building 的編號 */
  const rise = new Array<number>(10).fill(1)
  const model = {
    uRise: { value: rise },
    uSunMatrix: { value: new Matrix4().multiplyMatrices(sunCamera.projectionMatrix, sunCamera.matrixWorldInverse) },
    uSun: { value: sun }, uShadow: { value: shadow.depthTexture }, uShadowOn: { value: 1 },
    uPlanMap: { value: planMap }, uPlan: { value: 0 }, uAvenue: { value: new Vector3(...avenueLine) },
  }
  const stone = new ShaderMaterial({ glslVersion: GLSL3, vertexShader: sceneVertex, fragmentShader: sceneFragment, uniforms: model, side: DoubleSide })
  const add = (geometry: BufferGeometry) => {
    const mesh = new Mesh(geometry, stone)
    mesh.frustumCulled = false // 著色器會改高度，外框不準
    scene.add(mesh)
    return mesh
  }
  const parts = buildAgora()
  for (const [name, geometry] of Object.entries(parts)) if (name !== 'ground') add(geometry)
  const ground = add(parts.ground)
  add(bust).position.set(bustStand.x, bustStand.y, bustStand.z)

  const guide = createGuide(color)
  const body = add(guide.body)
  const portraitSize = small ? 768 : 1200
  const portrait = new WebGLRenderTarget(portraitSize, portraitSize, {
    samples: small ? 2 : 4, colorSpace: NoColorSpace, generateMipmaps: true, minFilter: LinearMipmapLinearFilter,
  })

  // 第二趟：換成刻線
  const drawing = new WebGLRenderTarget(4, 4, {
    type: HalfFloatType, minFilter: NearestFilter, magFilter: NearestFilter, depthTexture: new DepthTexture(4, 4, UnsignedIntType), colorSpace: NoColorSpace,
  })
  const token = (name: string) => ({ value: new Color().setStyle(color(name), LinearSRGBColorSpace) })
  const number = (value: number) => ({ value })
  const print = {
    uScene: { value: drawing.texture }, uDepth: { value: drawing.depthTexture }, uPlanMap: { value: planMap }, uGuide: { value: portrait.texture },
    uSize: { value: new Vector2() }, uScale: number(1), uTime: number(0),
    uUnproject: { value: new Matrix4() }, uEye: { value: new Vector3() }, uTan: number(1),
    uPitch: number(5), uLine: number(1),
    uPlan: number(0), uHush: number(0), uSky: number(1), uFar: number(1), uOutside: number(1), uPlate: number(0), uBlank: number(0), uRim: number(0), uRoute: number(0),
    uGuideBox: { value: new Vector4(0, 0, 1, 1) }, uGuideOn: number(0),
    uDisc: { value: new Vector3() }, uHook: { value: new Vector3() }, uHookPart: { value: new Vector2(0, 1) }, uRing: { value: new Vector2() },
    uClear: { value: new Vector4() },
    uPaper: token('color-paper'), uInk: token('color-ink'), uChalk: token('color-chalk'), uChalkLit: token('color-chalk-lit'),
  }
  const sheetMaterial = new ShaderMaterial({ glslVersion: GLSL3, vertexShader: printVertex, fragmentShader: printFragment, uniforms: print, depthFunc: AlwaysDepth, depthWrite: false })
  const triangle = new BufferGeometry().setAttribute('position', new BufferAttribute(new Float32Array([-1, -1, 0, 3, -1, 0, -1, 3, 0]), 3))
  const paper = new Mesh(triangle, sheetMaterial)
  paper.frustumCulled = false
  const press = new Scene().add(paper), flatCamera = new Camera()

  let width = 1, height = 1, shadowKey = ''
  const v = new Vector3()
  const project = (x: number, y: number, z: number) => {
    v.set(x, y, z).project(camera)
    return { x: ((v.x + 1) / 2) * width, y: ((1 - v.y) / 2) * height }
  }

  function drawShadow(standing: boolean) {
    const { x, z, height: tall, turn } = guide.pose
    const key = [...rise.map((r) => r.toFixed(3)), ...(standing ? [x / tall / 2, z / tall / 2, tall, turn / 2].map((value) => value.toFixed(1)) : [])].join()
    if (model.uShadowOn.value <= 0 || key === shadowKey) return
    shadowKey = key
    model.uShadow.value = null
    renderer.setRenderTarget(shadow)
    renderer.clear()
    renderer.render(scene, sunCamera)
    model.uShadow.value = shadow.depthTexture
  }

  /** 只畫他站的那一塊方形。俯視時投影的高度變短，改用實際大小，頭和腳才不會被切掉。 */
  function drawGuide() {
    const { x, z, height: tall } = guide.pose
    const foot = project(x, 0, z), head = project(x, tall, z)
    const away = camera.position.distanceTo(v.set(x, tall / 2, z))
    const size = 1.22 * Math.max(33, Math.abs(foot.y - head.y), (tall * height) / (2 * print.uTan.value * away))
    const left = (foot.x + head.x) / 2 - size / 2, top = (foot.y + head.y) / 2 - size / 2
    print.uGuideBox.value.set(left / width, 1 - (top + size) / height, size / width, size / height)
    guide.look(camera)
    const { offsetX = 0, offsetY = 0 } = camera.view?.enabled ? camera.view : {}
    guide.eye.setViewOffset(width, height, offsetX + left, offsetY + top, size, size)
    guide.eye.updateMatrixWorld()
    renderer.setRenderTarget(portrait)
    renderer.setClearColor('black', 0)
    renderer.clear()
    renderer.render(guide.scene, guide.eye)
  }

  // 游標：落在地面哪裡、指到哪一棟（用外框判斷，立起多高算多高）
  const ray = new Raycaster(), pointer = new Vector2(), floor = new Plane(new Vector3(0, 1, 0)), hit = new Vector3(), standing = new Box3()
  const boxes = Object.fromEntries(places.map((place) => {
    parts[place].computeBoundingBox()
    return [place, parts[place].boundingBox!.clone()]
  })) as Record<Place, Box3>
  const aim = (x: number, y: number) => {
    ray.setFromCamera(pointer.set((x / width) * 2 - 1, 1 - (y / height) * 2), camera)
    return ray.ray
  }

  const restore = () => { shadowKey = '' } // 顯示卡重置後，陰影要重畫
  canvas.addEventListener('webglcontextrestored', restore)

  let ceiling = maxScale

  return {
    /** 跑不順時少畫一些像素，構圖不變；已經最低就回傳 false */
    relax() {
      if (ceiling <= 1) return false
      ceiling = Math.max(1, Math.min(ceiling, renderer.getPixelRatio()) * 0.8)
      this.resize(width, height)
      return true
    },
    print, model, rise, boxes, guide: guide.pose, project,
    resize(nextWidth: number, nextHeight: number) {
      width = nextWidth
      height = nextHeight
      let scale = Math.min(ceiling, Math.max(1.5, window.devicePixelRatio || 1))
      scale = Math.min(scale, Math.sqrt(MAX_PIXELS / (width * height)))
      renderer.setPixelRatio(scale)
      renderer.setSize(width, height, false)
      const across = Math.floor(width * scale), down = Math.floor(height * scale)
      drawing.setSize(across, down)
      print.uSize.value.set(across, down)
      print.uScale.value = scale
    },
    setCamera({ px, py, pz, tx, ty, tz, fov, ox, oy }: Shot) {
      const away = Math.hypot(px - tx, py - ty, pz - tz)
      const wide = away > 45 ? 14 : 1
      ground.scale.set(wide, 1, wide)
      camera.near = away > 60 ? away * 0.2 : 0.12
      camera.far = Math.max(120, away * 1.6)
      camera.fov = fov
      camera.aspect = width / height
      camera.position.set(px, py, pz)
      camera.setViewOffset(width, height, -width * ox, height * oy, width, height)
      camera.lookAt(tx, ty, tz)
      camera.updateMatrixWorld()
      print.uUnproject.value.multiplyMatrices(camera.projectionMatrix, camera.matrixWorldInverse).invert()
      print.uEye.value.copy(camera.position)
      print.uTan.value = Math.tan((fov * Math.PI) / 360)
    },
    render(time: number) {
      print.uTime.value = time
      const present = guide.pose.height > 0.01
      body.visible = present
      if (present) guide.place(body)
      drawShadow(present)
      body.visible = false // 他的樣子由 drawGuide 另外畫
      print.uGuideOn.value = present ? 1 : 0
      if (present) drawGuide()
      renderer.setRenderTarget(drawing)
      renderer.setClearColor('black', 1)
      renderer.clear()
      renderer.render(scene, camera)
      renderer.setRenderTarget(null)
      renderer.render(press, flatCamera)
    },
    ground(x: number, y: number) {
      return aim(x, y).intersectPlane(floor, hit) ? { x: hit.x, z: hit.z } : null
    },
    pick(x: number, y: number): Place | null {
      const { origin } = aim(x, y)
      let nearest = Infinity, found: Place | null = null
      for (const place of places) {
        standing.copy(boxes[place])
        standing.max.y *= Math.max(rise[building[place]]!, 0.02)
        const away = ray.ray.intersectBox(standing, hit)?.distanceTo(origin) ?? Infinity
        if (away < nearest) [nearest, found] = [away, place]
      }
      return found
    },
    dispose() {
      canvas.removeEventListener('webglcontextrestored', restore)
      for (const mesh of scene.children as Mesh[]) mesh.geometry.dispose()
      triangle.dispose()
      stone.dispose()
      sheetMaterial.dispose()
      planMap.dispose()
      for (const target of [shadow, portrait, drawing]) {
        target.depthTexture?.dispose()
        target.dispose()
      }
      guide.dispose()
      renderer.dispose()
      renderer.forceContextLoss()
    },
  }
}
