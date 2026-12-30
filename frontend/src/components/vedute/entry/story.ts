import gsap from 'gsap'
import { ScrollTrigger } from 'gsap/ScrollTrigger'
import { building } from './agora'
import { above, rail, stand, stops, type Shot, type Stand } from './camera'
import { framing, mapShot, phoneForm, type Framing, type Screen } from './framing'
import { modeOf } from './layout'
import { PLAN, places, worldX, worldZ, type Place } from './plan'
import type { Cutout, Print } from './passage'
import { createRoute, type Route } from './route'
import type { Veduta } from './veduta'

gsap.registerPlugin(ScrollTrigger)

/** story：看故事；end：捲到最後的登入；login：從故事中途直接進登入，可以返回 */
export type Phase = 'story' | 'end' | 'login'
type Options = {
  start: 'story' | 'login'
  onPhase: (phase: Phase) => void
  /** 登入畫面的游標停在哪一棟建築 */
  onPlace: (place: Place | null) => void
  /** 3D 開不起來，或顯示卡中斷後沒有恢復 */
  onFail: () => void
  /** 送出中不能退回故事 */
  isBusy: () => boolean
}
export type Story = ReturnType<typeof startStory>

/** 時間軸上表單完全出現、可以操作的位置 */
const READY = 0.915
/** 按箭頭依序停下的地方：每一句話、走過的地圖、登入 */
const STOPS = [14, 21.5, 29.5, 37, 44.5, 52, 59.5, 73.5, 94]
const ease = (x: number) => x * x * (3 - 2 * x)
const clamp = (low: number, high: number, value: number) => Math.max(low, Math.min(high, value))
const mix = (from: number, to: number, part: number) => from + (to - from) * part

/** 動畫只改這些數字，每一格由 draw() 讀出來畫 */
const opening = {
  x: 0, y: 0, r: 0, // 句點停在哪裡、多大
  follow: 1, // 1 跟著他在地圖上走，0 停在 x、y
  roam: 1, // 能不能被游標帶走
  dot: 1, // 句點落下了沒
  hookFrom: 0, hookTo: 1, // 問號的鉤從哪裡畫到哪裡
  plate: 1, blank: 0, // 句點外面：黑版，或空白的紙
  rim: 0, ring: 0, ringR: 0, // 句點的墨邊；紅粉筆的外圈畫了幾成、半徑
  outside: 0.4, plan: 1, sky: 0, // 句點外的景多清楚；是不是平面圖；天空
  hush: 0, // 平面圖上，文字後面的建築淡掉幾成
  up: 0, near: 1, // 所有建築一起立起來；只有句點附近的立起來
  route: 0, live: 0, // 紅粉筆的路走到第幾成；登入的地圖能不能指
}

export function startStory(root: HTMLElement, { start, onPhase, onPlace, onFail, isBusy }: Options) {
  const find = <T extends HTMLElement = HTMLElement>(name: string) => root.querySelector<T>(`.entry-${name}`)!
  const page = document.documentElement
  const view = find('view'), login = find('login'), story = find('story'), tag = find('tag'), top = find('top')
  const coarse = window.matchMedia('(pointer: coarse)')
  const life = new AbortController()
  const listen = { signal: life.signal }, passive = { signal: life.signal, passive: true }

  // 每次進來都是新的畫布：放掉的 WebGL context 不能再用
  const canvas = document.createElement('canvas')
  view.replaceChildren(canvas)

  let veduta: Veduta | null = null, route: Route | null = null
  const marks = { start: 0, street: 0, zeus: 0, archive: 0, end: 1 } // 路上的地點，第幾成
  const v = { ...opening }
  const shot: Shot = { px: 0, py: 40, pz: 0.1, tx: 0, ty: 0, tz: 0, fov: 30, ox: 0, oy: 0 }
  const man = { at: 0, tall: 2 }
  const pointer = { x: 0, y: 0, last: -Infinity, on: false, scene: false }
  const drift = { x: 0, y: 0 }, disc = { x: 0, y: 0 }
  const raised = new Array<number>(10).fill(0)
  let screen: Screen = { width: 1, height: 1, visible: 1, mode: 'desk', formTop: 0 }
  let place: Framing = framing(screen)
  let pace = 16, slow = 0
  let titleEnd = 0, talkTop = 0, tallest = 0, time = 0, gaze = 0, shownPlace: Place | null = null

  const sideBySide = () => screen.mode === 'desk' || screen.mode === 'low'
  const phone = () => screen.mode === 'phone'

  // ---- 每一格 ----

  /** 他現在站在哪裡：地圖上的位置，與畫面上的像素 */
  function standing({ project }: Veduta, way: Route) {
    const step = way.at(man.at), x = worldX(step.x), z = worldZ(step.y)
    return { x, z, feet: project(x, man.tall * 0.36, z) }
  }

  /** 句點的原位：跟著他，或停在定點 */
  const homeOf = (feet: { x: number; y: number }) => ({ x: mix(v.x, feet.x, v.follow), y: mix(v.y, feet.y, v.follow) })

  /** 句點：靜止時游標可以把它帶走，放開就回到原位 */
  function moveDisc(feet: { x: number; y: number }, pointing: boolean) {
    const home = homeOf(feet)
    let dx = 0, dy = 0
    if (v.roam > 0 && pointing) {
      dx = pointer.x - home.x
      dy = pointer.y - home.y
    } else if (v.roam > 0 && !pointer.on && v.dot >= 1) { // 觸控：句點自己走去看一眼再回來
      const out = ease(clamp(0, 1, Math.sin(time * 0.42 - 3.2) * 2 - 1))
      dx = -screen.width * (phone() ? 0.36 : 0.27) * out
      dy = Math.sin(time * 0.9) * screen.height * 0.02 * out
    }
    drift.x += (dx * v.roam - drift.x) * 0.085
    drift.y += (dy * v.roam - drift.y) * 0.085
    disc.x = home.x + drift.x
    disc.y = home.y + drift.y
    const away = clamp(0, 1, Math.hypot(drift.x, drift.y) / (v.r * 2) - 0.4) // 離開問號去探路時，圓窗大一點
    return { home, r: v.r * v.dot * (1 + 0.5 * away * v.roam) }
  }

  /** 離句點近的建築立起來；登入時改成跟著游標 */
  function raise({ ground, boxes, rise }: Veduta, r: number, pointing: boolean) {
    const lens = v.live ? (pointing ? ground(pointer.x, pointer.y) : null) : ground(disc.x, disc.y)
    const reach = v.live ? 1.1 : r / place.unit
    for (const name of places) {
      const i = building[name], { min, max } = boxes[name]
      const away = lens ? Math.hypot(Math.max(min.x - lens.x, 0, lens.x - max.x), Math.max(min.z - lens.z, 0, lens.z - max.z)) : Infinity
      const target = (1 - ease(clamp(0, 1, (away - reach * 0.25) / (reach * 0.8 + 0.3)))) * Math.max(v.near, v.live * 0.8)
      raised[i]! += (target - raised[i]!) * 0.13
      rise[i] = Math.max(v.up, raised[i]!)
    }
    rise[building.city] = v.up
  }

  function draw(elapsed: number) {
    time += Math.min(elapsed, 50) / 1000
    const { width: W, height: H } = screen
    const onPaper = v.plate < 0.5
    if (!veduta || !route) {
      root.toggleAttribute('data-lit', onPaper)
      return
    }
    const { print, model, guide } = veduta
    veduta.setCamera(shot)
    const { x, z, feet } = standing(veduta, route)
    const pointing = pointer.on && (v.live ? pointer.scene : performance.now() - pointer.last < 4000)
    const { home, r } = moveDisc(feet, pointing)
    const hook = v.r / 0.5
    print.uDisc.value.set(disc.x, disc.y, r)
    print.uHook.value.set(home.x, home.y - hook * 2.42, hook)
    print.uHookPart.value.set(v.hookFrom, v.hookTo)
    print.uRing.value.set(v.ringR, v.ring)
    raise(veduta, r, pointing)

    const look = pointer.on ? clamp(-0.7, 0.7, ((pointer.x - feet.x) / W) * 1.8) : Math.sin(time * 0.5) * 0.05
    gaze += (look - gaze) * 0.08
    Object.assign(guide, { x, z, height: man.tall, turn: Math.atan2(shot.px - x, shot.pz - z) - 0.05 + gaze, lean: Math.sin(time * 0.9) * 0.012 })

    print.uPlate.value = v.plate
    print.uBlank.value = v.blank
    print.uRim.value = v.rim
    print.uOutside.value = v.outside
    print.uSky.value = v.sky
    print.uRoute.value = v.route
    print.uPlan.value = model.uPlan.value = v.plan
    print.uHush.value = Math.max(1 - v.plan, v.hush)
    model.uShadowOn.value = 1 - v.plan
    print.uFar.value = 1 - 0.85 * v.plan
    print.uPitch.value = phone() ? 4.4 : clamp(4.4, 5.6, W / 300)
    print.uLine.value = phone() ? 0.9 : 1
    if (onPaper) print.uClear.value.set(0, 0, 0, 0)
    else if (sideBySide()) print.uClear.value.set(0.17 + 0.05 * v.hush * v.plan, 0.5, 0.36 + 0.08 * v.hush * v.plan, 0.42)
    else print.uClear.value.set(0.4, talkTop / H, 0.8, 0.2)
    veduta.render(time)

    // 整個畫面都是景時，頁首才換成紙條；句點只是經過時由 entry.css 反色
    const strip = (!quick && r > W * 0.92) || (phone() && onPaper)
    root.toggleAttribute('data-lit', onPaper || strip)
    root.toggleAttribute('data-strip', strip)
    showPlace(pointing && v.live ? placeAt(veduta) : null)
  }

  /** 手指沒有游標準，點在建築旁邊一點也算 */
  function placeAt({ pick }: Veduta) {
    const slack = coarse.matches ? [[0, 0], [0, -14], [0, 14], [-14, 0], [14, 0]] as const : [[0, 0]] as const
    for (const [x, y] of slack) {
      const found = pick(pointer.x + x, pointer.y + y)
      if (found) return found
    }
    return null
  }

  function showPlace(next: Place | null) {
    if (next !== shownPlace) onPlace((shownPlace = next))
    if (!next) return
    const left = Math.min(screen.width - tag.offsetWidth - 8, pointer.x + 16)
    const under = top.getBoundingClientRect().bottom + 8 // 靠近頁首的建築，標籤不被頁首蓋住
    tag.style.transform = `translate(${left}px, ${clamp(under, screen.height - 70, pointer.y - 66)}px)`
  }

  // 停在登入、畫面沒有變化時就不重畫，手機不會一直發熱
  let last = '', calm = 0, printed = false // printed：登入成功、已經印成圖，不必再畫
  const tick = (_time: number, elapsed: number) => {
    if (document.hidden || printed) return
    if (v.live) {
      const now = [...Object.values(v), ...Object.values(shot), man.tall, screen.width, screen.height, pointer.on, pointer.scene && pointer.x, pointer.scene && pointer.y, !!veduta].join()
      calm = now === last ? calm + 1 : 0
      last = now
      if (calm > 60) return
    } else calm = 0
    draw(elapsed)
    if (!veduta) return
    // 連續一段時間低於每秒 26 格，就降一級解析度；省電模式鎖在 30 格不算
    pace += (Math.min(elapsed, 100) - pace) * 0.08
    if (pace < 38) slow = 0
    else if (++slow > 24) {
      slow = -30
      veduta.relax()
    }
  }

  // ---- 版面 ----

  function measure() {
    const width = window.innerWidth, mode = modeOf(width, window.innerHeight)
    root.dataset.mode = mode
    const gauge = document.createElement('i') // 手機網址列還在時的高度
    gauge.className = 'entry-gauge'
    root.append(gauge)
    const visible = Math.min(window.innerHeight, gauge.offsetHeight || window.innerHeight)
    gauge.remove()
    screen = { width, height: view.clientHeight || window.innerHeight, visible, mode, formTop: 0 }
    login.style.removeProperty('--entry-form')
    login.style.removeProperty('--entry-airy')
    if (!sideBySide()) {
      const bottom = phone() ? phoneForm(width) : visible, needed = Math.ceil(login.getBoundingClientRect().height)
      screen.formTop = Math.floor(Math.max(phone() ? 150 : 420, Math.min(visible - needed, bottom)))
      login.style.setProperty('--entry-airy', `${login.firstElementChild!.clientHeight + 120}px`)
      login.style.setProperty('--entry-form', `${screen.formTop}px`)
    }
    veduta?.resize(screen.width, screen.height)
    titleEnd = root.querySelector('.entry-hero p')!.getBoundingClientRect().bottom
    place = framing(screen)
  }

  // ---- 故事 ----

  let timeline: gsap.core.Timeline, trigger: ScrollTrigger

  /** 對話最高的一句；換語言或字型載好時會變 */
  const lines = [...root.querySelectorAll<HTMLElement>('.entry-say')]
  const tallestLine = () => Math.max(...lines.map((line) => line.offsetHeight))

  function build() {
    const { width: W, height: H } = screen, small = phone(), side = sideBySide()
    const views = stops(small), { near, far, full, end, map } = place
    Object.assign(shot, map)
    if (veduta && route) { // 問號不壓到標題與頁首
      veduta.setCamera(shot)
      const step = route.at(marks.start)
      const { y } = veduta.project(worldX(step.x), place.tall * 0.36, worldZ(step.y))
      place.dot = Math.min(place.dot, (y - (side ? (screen.mode === 'low' ? 56 : 72) : titleEnd + 16)) / 7.4)
    }
    if (!side) { // 對話貼著圓的上緣，最高的一句也不頂到頁首
      const gap = small ? 14 : 26, bar = small ? 84 : 100
      tallest = tallestLine()
      const top = Math.max(far.y - far.r * 1.07 - gap, small ? 186 : 260, bar + tallest)
      for (const circle of [near, far]) { // 放不下時圓從上面縮小，下緣留在原處
        const bottom = circle.y + circle.r
        circle.r = Math.min(circle.r, (bottom - top - gap) / 2.07)
        circle.y = bottom - circle.r
      }
      talkTop = top - 56
      root.style.setProperty('--entry-talk', `${top}px`)
    }
    Object.assign(man, { at: marks.start, tall: place.tall })
    Object.assign(v, { r: place.dot, x: 0, y: 0, route: marks.start })

    /** 鏡頭看的地方正好落在圓的中央 */
    const through = (view: Stand, circle: { x: number; y: number }, dx = 0) => stand(view, circle.x / W - 0.5 + dx, 0.5 - circle.y / H)
    const tl = gsap.timeline({ defaults: { ease: 'none' }, paused: true })
    const beat = (element: Element, from: number, to: number) => {
      tl.fromTo(element, { opacity: 0, y: 18 }, { opacity: 1, y: 0, duration: 1.8, ease: 'power2.out' }, from)
      tl.to(element, { opacity: 0, y: -18, duration: 1.3, ease: 'power2.in' }, to)
    }
    /** 他問的時候圈只畫到八成，學生答了才合起來：句點由你畫完 */
    const ask = (from: number, r: number, reply: number) => tl.set(v, { ringR: r }, from)
      .fromTo(v, { ring: 0 }, { ring: 0.8, duration: 4.5, ease: 'power1.inOut', immediateRender: false }, from)
      .to(v, { ring: 1, duration: 2, ease: 'power2.inOut' }, reply)
    const walk = (to: keyof typeof marks, from: number, duration: number) => tl.to(man, { at: marks[to], duration, ease: 'sine.inOut' }, from)
      .to(v, { route: marks[to], duration, ease: 'sine.inOut' }, from)
    const fly = (keys: [number, Shot][]) => {
      const { at, vars } = rail(keys)
      tl.to(shot, vars, at)
    }
    const hero = find('hero'), cue = find('cue'), whole = find('full'), banner = whole.querySelector('h2')!
    const [say1, ask1, say2, ask2, say3, ask3, say4] = lines as Element[] as [Element, Element, Element, Element, Element, Element, Element]

    gsap.set([hero, cue], { opacity: 1 })
    tl.to(hero, { opacity: 0, ...(side ? { x: -30 } : { y: -18 }), duration: 2.6, ease: 'power1.in' }, 0.5).to(v, { roam: 0, duration: 2 }, 0.3)

    // 1 問號收成一點，沿著地圖上的路走，經過的建築立起來
    tl.to(v, { hookFrom: 1, duration: 8, ease: 'power1.inOut' }, 1.5)
    walk('street', 6, 11)
    tl.to(v, { r: place.dot * 1.55, duration: 9, ease: 'sine.inOut' }, 7)
    const map2 = side ? map : { ...map, oy: small ? -0.12 : -0.13 } // 直放時標題走了，地圖往上補
    if (!side) tl.to(shot, { oy: map2.oy, duration: 10, ease: 'sine.inOut' }, 4)
    tl.to(v, { hush: 1, duration: 4 }, 7)
    beat(say1, 11, 17)
    beat(ask1, 18.5, 25)

    // 2 句點落到街上：宙斯柱廊
    const high = through(side ? { p: [4.2, 5, 3], t: [-3.4, 0.6, -1.8], fov: 38 } : { p: [6.2, 6.4, 4.6], t: [-2.2, 0.5, -1.7], fov: 42 }, near)
    fly([
      [18, map2], [23.5, high], [27, through(views.near, near)], [31, through(views.zeus, near)], [37, through(views.zeusClose, near)],
      [40, through(views.pass, far)], [43, through(views.round, far)], [47, through(views.metroon, far, 0.03)], [58, through(views.metroonClose, far, 0.03)],
    ])
    tl.set(v, { x: near.x, y: near.y }, 17.9).to(v, { follow: 0, duration: 6, ease: 'sine.inOut' }, 23).to(v, { r: near.r, duration: 8, ease: 'power2.inOut' }, 19)
      .to(man, { tall: 0.86, duration: 7, ease: 'power2.out' }, 18).to(v, { up: 1, plan: 0, duration: 7, ease: 'sine.inOut' }, 19.5)
      .to(v, { sky: 1, duration: 4 }, 25).to(v, { outside: 0.3, duration: 6 }, 20).to(v, { outside: 0.42, duration: 6 }, 27)
    if (side) walk('zeus', 21, 9)
    else walk('zeus', 18.5, 8.5)
    beat(say2, 26.5, 32.5)

    // 3 跟著他到檔案館：問一次畫一圈，答一次長一圈
    beat(ask2, 34, 40)
    ask(34, near.r * 1.14, 41.5)
    tl.to(v, { ringR: far.r * 1.07, duration: 6, ease: 'power2.inOut' }, 40).to(v, { ring: 0, duration: 1.2, ease: 'power1.in' }, 46.6)
    walk('archive', 37, 10.5)
    tl.to(v, { ...far, duration: 6, ease: 'power2.inOut' }, 40).to(v, { outside: 0.62, duration: 6 }, 40)
    beat(say3, 41.5, 47.5)
    beat(ask3, 49, 55)
    ask(49, far.r * 1.07, 56.5)
    beat(say4, 56.5, 61.5)

    // 4 句點張開，升到空中：整座廣場都立起來了
    const sky = side ? above(26, 47, { oy: -0.1, yaw: 24, tx: 0.2 }) : above(small ? 40 : 34, 50, { oy: -0.07, yaw: small ? 62 : 48, tx: -0.6 })
    const drifted = { ...sky, px: sky.px * 0.94 }
    tl.to(v, { ring: 0, duration: 1 }, 60).to(v, { ...full, duration: 8, ease: 'power2.in' }, 58.5).to(v, { outside: 1, duration: 6 }, 59)
    fly([
      [58, through(views.metroonClose, far, 0.03)], [62, through({ p: [1.1, 3.4, 1.8], t: [-4.6, 1.2, 0.4], fov: 48 }, full)],
      [66, stand({ p: [3.2, 8.5, 5.4], t: [-2.2, 0.6, -0.8], fov: 38 }, 0.04, -0.04)], [71, sky], [77.5, drifted],
    ])
    tl.set(v, { plate: 0, blank: 1 }, 67).to(v, { sky: 0, duration: 3 }, 62).to(man, { at: marks.end, tall: 0, duration: 4, ease: 'sine.in' }, 62)
      .to(v, { route: 1, duration: 9, ease: 'sine.inOut' }, 60)
    // 紙條由中間展開、收起，建築的線不會透進字裡
    const shut = 'inset(0% 50% 0% 50%)', open = 'inset(0% 0% 0% 0%)'
    tl.set(whole, { opacity: 1 }, 68).fromTo(banner, { clipPath: shut }, { clipPath: open, duration: 2, ease: 'power2.out' }, 68)
      .to(banner, { clipPath: shut, duration: 1.4, ease: 'power2.in' }, 76).set(whole, { opacity: 0 }, 77.4)

    // 5 廣場壓平成地圖，句點圈住它，表單在旁邊淡入
    fly([[77.5, drifted], [87, mapShot(place, screen)]])
    tl.to(v, { up: 0, near: 0, duration: 7, ease: 'power2.inOut' }, 78.5).to(v, { plan: 1, duration: 5 }, 80)
      .to(v, { ...end, duration: 9.5, ease: 'power3.inOut' }, 77.5).to(v, { rim: place.rim, duration: 5, ease: 'power2.out' }, 83)
      .fromTo(login, { opacity: 0, x: side ? 28 : 0, y: side ? 0 : 24 }, { opacity: 1, x: 0, y: 0, duration: 3.4, ease: 'power2.out' }, 85.5)
      .to(cue, { autoAlpha: 0, duration: 2 }, 80).set(v, { live: 1 }, 88).set({}, {}, 94)

    timeline = tl
    trigger = ScrollTrigger.create({
      trigger: find('track'), start: 'top top', end: 'bottom bottom', animation: tl, scrub: 0.8,
      onUpdate: ({ progress }) => {
        if (quick) return
        const next = progress > READY ? 'end' : 'story'
        const leaving = next === 'story' && login.contains(document.activeElement)
        setPhase(next)
        if (leaving) focusToggle() // 表單看不見了，焦點不能留在裡面
      },
    })
  }

  // ---- 隨時登入：從當下的畫面接一段約一秒的短動畫，返回時原路倒轉 ----

  let phase: Phase = start === 'login' ? 'login' : 'story'
  let quick: gsap.core.Timeline | null = null
  let hello: gsap.core.Timeline | null = null

  function setPhase(next: Phase) {
    if (next === phase) return
    phase = next
    // 不等 React 更新，馬上生效，才能接著移動焦點
    root.dataset.phase = next
    login.inert = next === 'story'
    onPhase(next)
  }

  /** 手機先不叫出鍵盤，動畫才看得完整 */
  const focusForm = () => login.querySelector<HTMLElement>(coarse.matches ? 'h2' : 'input')?.focus({ preventScroll: true })

  const focusToggle = () => root.querySelector<HTMLElement>('.entry-toggle')?.focus({ preventScroll: true })

  // ---- 箭頭：捲到下一段；連按就接著往後，自己捲動就停下 ----

  let glide: gsap.core.Tween | null = null, heading = 0

  function next() {
    if (phase !== 'story' || quick) return
    const now = glide ? heading : trigger.progress * timeline.duration()
    glideTo(STOPS.find((stop) => stop > now + 1) ?? timeline.duration())
  }

  function glideTo(stop: number) {
    heading = stop
    glide?.kill()
    const scroll = { y: window.scrollY }, y = mix(trigger.start, trigger.end, heading / timeline.duration())
    let at = scroll.y
    glide = gsap.to(scroll, {
      y, duration: 1.8, ease: 'sine.inOut',
      onUpdate: () => {
        if (Math.abs(window.scrollY - at) > 2) return stopGlide() // 拖捲軸或別的方式捲走了，不把人拉回來
        window.scrollTo(0, scroll.y)
        at = window.scrollY
      },
      onComplete: () => {
        glide = null
        if (heading !== STOPS.at(-1)) return
        ScrollTrigger.update() // 掉格時最後一格直接跳到底，表單要先解除 inert 才接得到焦點
        focusForm() // 箭頭收起了，焦點接到表單
      },
    })
  }

  function stopGlide() {
    glide?.kill()
    glide = null
  }

  /** 還沒畫過就要直接停在登入時，句點原本該在的位置；3D 還沒載好就先用畫面中央，載好後 rebuild 會重算 */
  function discHome() {
    if (!veduta || !route) return { x: screen.width / 2, y: screen.height / 2 }
    veduta.setCamera(shot)
    return homeOf(standing(veduta, route).feet)
  }

  function enter({ instant = false, focus = true } = {}) {
    if (phase === 'end') return focusForm() // 已經捲到登入
    setPhase('login')
    page.classList.add('entry-held')
    if (focus && !login.contains(document.activeElement)) focusForm()
    if (quick) return void quick.timeScale(1).play() // 退到一半又按登入
    stopGlide()
    trigger.getTween()?.pause()
    hello?.progress(1)
    if (instant) Object.assign(disc, discHome()) // 返回時圓收到這裡
    const { full, end, rim } = place
    const dark = v.plate > 0.5 && v.r < screen.width * 0.9, opened = dark ? 0.42 : 0
    quick = gsap.timeline({
      onReverseComplete: () => {
        quick = null
        page.classList.remove('entry-held')
        trigger.getTween()?.play()
      },
    })
    // 圓點先張開蓋過銅版，鏡頭同時升空，再收成圈住地圖的句點
    quick.to(story, { autoAlpha: 0, duration: 0.28, ease: 'power1.out' }, 0)
      .set(v, { x: disc.x, y: disc.y, follow: 0, roam: 0 }, 0).to(v, { hookFrom: 1, duration: 0.25, ease: 'power2.in' }, 0).to(v, { outside: 1, ring: 0, duration: 0.4 }, 0)
    if (dark) quick.to(v, { ...full, duration: 0.46, ease: 'power2.in' }, 0)
    quick.to(shot, { py: Math.max(shot.py, 7), duration: 0.3, ease: 'power2.in' }, 0).to(shot, { ...mapShot(place, screen), duration: 0.95, ease: 'power3.out' }, 0.28)
      .to(v, { up: 0, near: 0, plan: 1, sky: 0, route: 1, duration: 0.55, ease: 'power2.inOut' }, 0.15).to(man, { tall: 0, duration: 0.25, ease: 'power2.in' }, 0)
      .set(v, { plate: 0, blank: 1 }, opened + 0.05).to(v, { ...end, duration: 0.78, ease: 'power3.out' }, opened + 0.06).to(v, { rim, duration: 0.5 }, opened + 0.1)
      .to(login, { opacity: 1, x: 0, y: 0, duration: 0.42, ease: 'power2.out' }, opened + 0.36).set(v, { live: 1 }, opened + 0.9)
    if (instant) quick.progress(1)
  }

  function back() {
    if (phase === 'end' && !isBusy()) return glideTo(STOPS.at(-2)!) // 一路捲到登入的人，退回上一段
    if (phase !== 'login' || !quick || isBusy()) return
    setPhase('story')
    focusToggle()
    quick.timeScale(1.35).reverse()
  }

  /** 視窗大小改變：放掉短動畫，重建故事，再回到原來的地方 */
  function rebuild(keepScroll: boolean) {
    const atLogin = phase === 'login', { progress } = trigger
    stopGlide()
    quick?.kill()
    quick = null
    trigger.kill()
    timeline.kill()
    gsap.set([story, login, ...root.querySelectorAll('.entry-beat, .entry-full h2')], { clearProps: 'all' })
    Object.assign(v, opening)
    measure()
    build()
    ScrollTrigger.refresh()
    if (keepScroll) window.scrollTo(0, progress * trigger.end)
    timeline.progress(progress)
    if (atLogin) {
      phase = 'story'
      enter({ instant: true, focus: false })
    } else page.classList.remove('entry-held')
  }

  /** 從畫布剪下一個圓；超出畫面的部分留空 */
  function cut(x: number, y: number, r: number): Cutout {
    const scale = canvas.width / screen.width
    const left = Math.max(0, x - r), top = Math.max(0, y - r)
    const width = Math.min(screen.width, x + r) - left, height = Math.min(screen.height, y + r) - top
    const picture = document.createElement('canvas')
    picture.width = Math.round(width * scale)
    picture.height = Math.round(height * scale)
    const context = picture.getContext('2d')!
    context.setTransform(scale, 0, 0, scale, -left * scale, -top * scale)
    context.beginPath()
    context.arc(x, y, r, 0, Math.PI * 2)
    context.save()
    context.clip()
    context.drawImage(canvas, 0, 0, screen.width, screen.height)
    context.restore()
    return { picture, left, top, width, height }
  }

  /** 登入成功時，把句點圈住的地圖印成一張圖；地圖還沒壓平就不印 */
  function print(): Print | null {
    if (!veduta || !v.live) return null
    draw(0) // WebGL 的畫面只留到這一格結束，重畫後馬上抄下來
    const west = veduta.project(worldX(0), 0, 0), east = veduta.project(worldX(PLAN.width), 0, 0)
    const north = veduta.project(0, 0, worldZ(0)), south = veduta.project(0, 0, worldZ(PLAN.height))
    const map = { x: (west.x + east.x) / 2, y: (north.y + south.y) / 2, width: east.x - west.x, height: south.y - north.y }
    const ring = { x: disc.x, y: disc.y, r: v.r + v.rim / 2, rim: v.rim }, { width: W, height: H } = screen
    const at = { x: ring.x, y: ring.y } // 圓心在畫布上的位置
    printed = true
    // 直放手機的圓比畫面大：畫布加寬、圓移到中間，把畫面外的部分也畫出來。鏡頭的遠近不變，線條和原本的完全重合
    if (ring.x < ring.r || ring.y < ring.r) {
      screen.width = Math.ceil(ring.r * 2)
      Object.assign(at, { x: screen.width / 2, y: H / 2 })
      Object.assign(shot, { ox: (shot.ox * W + W / 2 - ring.x) / screen.width, oy: shot.oy + ring.y / H - 0.5 })
      veduta.resize(screen.width, H)
    }
    Object.assign(v, { r: Math.hypot(screen.width, H), rim: 0 }) // 黑圈在路上就淡掉，要和地圖分開
    draw(0)
    const flying = cut(at.x, at.y, ring.r - 0.5)
    return { flying: { ...flying, left: flying.left + ring.x - at.x, top: flying.top + ring.y - at.y }, ring, map }
  }

  // ---- 開始 ----

  const formerScroll = window.history.scrollRestoration
  window.history.scrollRestoration = 'manual'
  window.scrollTo(0, 0)
  measure()
  build()
  if (start === 'login') {
    phase = 'story'
    enter({ instant: true, focus: false })
  }
  root.toggleAttribute('data-ready', true)
  gsap.ticker.lagSmoothing(0) // 畫得再慢，登入動畫也照實際時間走完
  gsap.ticker.add(tick)

  /** 3D 另外載入：文字和登入表單先可用，畫好了再淡入 */
  async function load() {
    const { createVeduta } = await import('./veduta')
    const styles = getComputedStyle(page)
    const greek = styles.getPropertyValue('--font-greek')
    await document.fonts.load(`20px ${greek}`, 'ΑΓΟΡΑ').catch(() => undefined)
    if (life.signal.aborted) return
    const way = createRoute()
    const made = await createVeduta(canvas, {
      route: way, greek, small: Math.min(window.innerWidth, window.innerHeight) < 760, maxScale: sideBySide() && !coarse.matches ? 2 : 1.75,
      color: (token) => styles.getPropertyValue(`--${token}`).trim(),
    })
    if (life.signal.aborted) return made.dispose()
    Object.assign(marks, {
      start: phone() ? way.near(140, 70) : way.near(150, 79), street: way.near(108, 59.4), zeus: way.near(85, 58.5), archive: way.near(85.5, 85),
    })
    route = way
    veduta = made
    rebuild(false)
    root.toggleAttribute('data-drawn', true)
    if (phase !== 'story' || quick || window.scrollY > 4) return
    // 開場：一筆寫出問號，最後點上那一點
    Object.assign(v, { hookTo: 0, dot: 0 })
    time = 0
    hello = gsap.timeline().to(v, { hookTo: 1, duration: 1.7, ease: 'power2.inOut' }, 0.1).to(v, { dot: 1, duration: 0.7, ease: 'back.out(1.9)' }, 1.6)
    window.addEventListener('scroll', () => {
      if (hello && hello.progress() < 1 && !quick) gsap.to(hello, { progress: 1, duration: 0.35 })
    }, { ...passive, once: true })
  }
  load().catch((error: unknown) => {
    if (life.signal.aborted) return
    console.warn('The 3D entry is unavailable', error)
    onFail()
  })

  // 顯示卡中斷：1.5 秒內沒恢復，就換成靜態版
  let lost: number | undefined
  canvas.addEventListener('webglcontextlost', (event) => {
    event.preventDefault()
    lost = window.setTimeout(onFail, 1500)
  }, listen)
  canvas.addEventListener('webglcontextrestored', () => {
    window.clearTimeout(lost)
    last = ''
  }, listen)

  // ---- 游標與觸控 ----

  const onControls = (event: Event) => event.target instanceof Element && !!event.target.closest('.entry-top, .entry-cue, .entry-login > *')
  window.addEventListener('pointermove', (event) => {
    if (event.pointerType !== 'mouse') return
    const blocked = onControls(event)
    Object.assign(pointer, { on: true, x: event.clientX, y: event.clientY, scene: !blocked, last: blocked ? -Infinity : performance.now() })
  }, passive)
  document.addEventListener('pointerleave', () => Object.assign(pointer, { scene: false, last: -Infinity }), listen)

  // 觸控：點一下或左右拖，句點就過去看一眼；上下滑還是捲動（entry.css 的 touch-action: pan-y）
  let release: number | undefined, drag: { x: number; y: number; moving: boolean } | null = null
  const touch = (event: MouseEvent, stay: number) => {
    Object.assign(pointer, { on: true, x: event.clientX, y: event.clientY, scene: true, last: performance.now() })
    window.clearTimeout(release)
    release = window.setTimeout(() => { pointer.on = false }, stay)
  }
  const ignored = (event: PointerEvent) => event.pointerType === 'mouse' || onControls(event) || (v.roam < 0.5 && !v.live)
  window.addEventListener('pointerdown', (event) => {
    const atEdge = event.clientX < 24 || event.clientX > screen.width - 24 // 留給系統的返回手勢
    drag = ignored(event) || atEdge ? null : { x: event.clientX, y: event.clientY, moving: false }
  }, listen)
  window.addEventListener('pointermove', (event) => {
    if (!drag || event.pointerType === 'mouse') return
    drag.moving ||= Math.abs(event.clientX - drag.x) > 10
    if (drag.moving) touch(event, 3000)
  }, passive)
  window.addEventListener('pointercancel', () => { drag = null }, listen)
  window.addEventListener('click', (event) => {
    if (event instanceof PointerEvent && !ignored(event)) touch(event, 3600)
  }, listen)
  window.addEventListener('scroll', () => {
    if (window.scrollY > 4 && trigger.progress < 0.95) pointer.last = -Infinity
  }, passive)
  for (const name of ['wheel', 'touchmove'] as const) window.addEventListener(name, stopGlide, passive)
  window.addEventListener('keydown', (event) => {
    if (event.key !== 'Enter' && event.key !== ' ') stopGlide()
    if (event.key === 'Escape') back()
  }, listen)

  let built = { width: window.innerWidth, height: window.innerHeight }
  window.addEventListener('resize', () => {
    const { innerWidth: width, innerHeight: height } = window
    const typing = document.activeElement instanceof HTMLInputElement
    if (width === built.width && coarse.matches && (typing || Math.abs(height - built.height) < built.height * 0.25)) return // 手機網址列收合、鍵盤打開，都不重排
    built = { width, height }
    rebuild(true)
  }, listen)
  // 公告、示範帳號或錯誤訊息晚一點才出現，表單放不下：地圖讓出位置。已經在登入時只讓不收，畫面不會來回跳
  let formHeight = 0
  const grown = new ResizeObserver(([entry]) => {
    const height = Math.round(entry!.contentRect.height)
    const keyboard = coarse.matches && window.innerHeight < built.height * 0.75 // 鍵盤開著時量不準，先讓表單自己捲動
    const wanted = phase === 'story' ? height !== formHeight && !quick : height > formHeight
    if (formHeight && wanted && !sideBySide() && !keyboard && !printed) rebuild(true)
    formHeight = height
  })
  if (login.firstElementChild) grown.observe(login.firstElementChild)
  const reworded = new ResizeObserver(() => {
    if (tallestLine() !== tallest && !sideBySide() && !(phase === 'story' && quick) && !printed) rebuild(true)
  })
  for (const line of lines) reworded.observe(line)

  return {
    toggle: () => (phase === 'story' ? enter() : back()),
    next,
    print,
    dispose() {
      life.abort()
      stopGlide()
      grown.disconnect()
      reworded.disconnect()
      window.clearTimeout(lost)
      window.clearTimeout(release)
      gsap.ticker.remove(tick)
      gsap.ticker.lagSmoothing(500, 33)
      quick?.kill()
      hello?.kill()
      trigger.kill()
      timeline.kill()
      gsap.killTweensOf([v, shot, man])
      veduta?.dispose()
      // 換成靜態版時還是同一份內容，把動畫留下的樣子清掉
      gsap.set([story, login, ...root.querySelectorAll('.entry-beat, .entry-full h2')], { clearProps: 'all' })
      login.inert = false
      view.replaceChildren()
      for (const name of ['lit', 'strip', 'drawn', 'ready']) root.removeAttribute(`data-${name}`)
      page.classList.remove('entry-held')
      window.history.scrollRestoration = formerScroll
      window.scrollTo(0, 0)
    },
  }
}
