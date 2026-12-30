import { stand, type Shot } from './camera'
import { worldX, worldZ } from './plan'
import { createRoute } from './route'
import { createVeduta } from './veduta'

/** agora.webp 的比例與鏡位；3D 照同樣的裁切對齊，淡入時構圖不會跳 */
const RATIO = 1.6, ANCHOR = 0.72
const FORUM = { p: [4.9, 1.75, 1.5], t: [-4.4, 1.5, -1.6], fov: 40 } as const
const RISE = -0.065
const TALL = 0.9
/** 游標在畫面邊緣時，鏡頭繞著廣場轉幾度、升降多少 */
const TURN = 2.6, LIFT = 0.14

const RAD = Math.PI / 180
const clamp = (low: number, high: number, value: number) => Math.max(low, Math.min(high, value))

/** 和 object-fit: cover、object-position: 72% 100% 相同的裁切；yaw、lift 是游標帶來的偏移 */
export function vistaShot(width: number, height: number, yaw = 0, lift = 0): Shot {
  const boxHeight = Math.max(height, width / RATIO), boxWidth = boxHeight * RATIO
  const { p, t, fov } = FORUM
  const dx = p[0] - t[0], dz = p[2] - t[2], sin = Math.sin(yaw * RAD), cos = Math.cos(yaw * RAD)
  return stand(
    { p: [t[0] + dx * cos + dz * sin, p[1] + lift, t[2] + dz * cos - dx * sin], t, fov: (2 * Math.atan(Math.tan((fov * RAD) / 2) * (height / boxHeight))) / RAD },
    ((boxWidth - width) * (0.5 - ANCHOR)) / width,
    (RISE * boxHeight + (boxHeight - height) / 2) / height,
  )
}

/** 不捲動的阿哥拉：他看向游標，鏡頭跟著微微轉。游標停下、畫面到位後就不再重畫。 */
export async function startVista(view: HTMLElement, life: AbortController) {
  const { signal } = life
  const canvas = document.createElement('canvas')
  const styles = getComputedStyle(document.documentElement)
  const route = createRoute()
  const veduta = await createVeduta(canvas, {
    route, greek: styles.getPropertyValue('--font-greek'), small: false, maxScale: 2,
    color: (token) => styles.getPropertyValue(`--${token}`).trim(),
  })
  if (signal.aborted) return veduta.dispose()

  const { print, model, rise, guide } = veduta
  rise.fill(1)
  model.uPlan.value = 0
  print.uRoute.value = route.near(85, 58.5)
  print.uHush.value = 1
  const step = route.at(route.near(108, 59.4)), x = worldX(step.x), z = worldZ(step.y)

  /** 都是 -1 到 1，0 是沒有游標時的樣子 */
  const aim = { look: 0, x: 0, y: 0 }, now = { ...aim }
  let width = 1, height = 1, feet = 0, frame = 0, last = 0, slow = 0

  function draw() {
    const shot = vistaShot(width, height, now.x * TURN, -now.y * LIFT)
    veduta.setCamera(shot)
    Object.assign(guide, { x, z, height: TALL, turn: Math.atan2(shot.px - x, shot.pz - z) - 0.05 + now.look * 0.7, lean: 0 })
    veduta.render(0)
  }

  function tick(time: number) {
    const elapsed = last ? time - last : 16
    last = time
    const part = 1 - Math.exp(-Math.min(elapsed, 50) / 190)
    let rest = 0
    for (const key of ['look', 'x', 'y'] as const) {
      now[key] += (aim[key] - now[key]) * part
      rest = Math.max(rest, Math.abs(aim[key] - now[key]))
    }
    draw()
    // 連續低於每秒 26 格就少畫一些像素；已經最低還是慢，就回到靜態版
    slow = elapsed > 38 && elapsed < 1000 ? slow + 1 : 0
    if (slow > 24) {
      slow = 0
      if (!veduta.relax()) return life.abort()
    }
    frame = rest > 0.002 ? requestAnimationFrame(tick) : 0
  }
  function wake() {
    if (frame) return
    last = 0
    frame = requestAnimationFrame(tick)
  }

  const resize = new ResizeObserver(() => {
    width = Math.max(1, view.clientWidth)
    height = Math.max(1, view.clientHeight)
    print.uDisc.value.set(width / 2, height / 2, Math.hypot(width, height)) // 整個畫面都在句點裡
    print.uPitch.value = clamp(4.4, 5.6, Math.max(height * RATIO, width) / 300)
    veduta.resize(width, height)
    veduta.setCamera(vistaShot(width, height))
    feet = veduta.project(x, TALL / 2, z).x
    draw() // 改尺寸會清空畫布，馬上補畫才不會閃
  })

  signal.addEventListener('abort', () => {
    cancelAnimationFrame(frame)
    resize.disconnect()
    view.removeAttribute('data-drawn')
    canvas.remove()
    veduta.dispose()
  })
  canvas.addEventListener('webglcontextlost', () => life.abort(), { signal })
  window.addEventListener('pointermove', (event) => {
    if (event.pointerType !== 'mouse') return
    const box = view.getBoundingClientRect()
    aim.look = clamp(-1, 1, ((event.clientX - box.left - feet) / width) * 2.6)
    aim.x = clamp(-1, 1, ((event.clientX - box.left) / width) * 2 - 1)
    aim.y = clamp(-1, 1, ((event.clientY - box.top) / height) * 2 - 1)
    wake()
  }, { signal, passive: true })
  document.documentElement.addEventListener('pointerleave', () => {
    Object.assign(aim, { look: 0, x: 0, y: 0 })
    wake()
  }, { signal })

  view.replaceChildren(canvas)
  resize.observe(view)
  requestAnimationFrame(() => requestAnimationFrame(() => { if (!signal.aborted) view.toggleAttribute('data-drawn', true) }))
}
