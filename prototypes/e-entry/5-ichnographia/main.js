import gsap from 'gsap'
import { ScrollTrigger } from 'gsap/ScrollTrigger'
import { still, isSmall, setupLogin } from '../shared/entry.js'
import { quickLogin } from '../shared/quick.js'

gsap.registerPlugin(ScrollTrigger)
const $ = (s) => document.querySelector(s), $$ = (s) => [...document.querySelectorAll(s)]
const HOME = '../../c-interior/index.html#home'
const root = document.documentElement, RAD = Math.PI / 180
// 路線（平面圖座標）：從聖道進城，經廣場、講壇、檔案館，到元老院門口
const ROUTE = [[219, 61], [185, 66], [150, 69], [112, 71], [84, 70], [62, 73], [42, 71], [35.5, 62], [36, 50], [48, 46], [72, 46.5], [88, 46], [92, 40]]
const PIN = [[112, 67], [62, 73], [35.5, 57], [92, 41]]

const q = new URLSearchParams(location.search)
let view = null, ID, DOOR, BUST
try { if (!root.classList.contains('no-gl')) { const m = await import('../shared/veduta.js'); ({ ID, DOOR, BUST } = m); await document.fonts.load('20px "Entry Fell SC"').catch(() => {}); view = await m.createVeduta($('#view'), { doors: true, route: ROUTE, guide: q.has('classic') ? '' : 'color', dprMax: isSmall() ? 1.75 : 2 }) } } catch (e) { console.info('廣場載入失敗，改用靜態圖', e); root.classList.add('no-gl') }

let W = innerWidth, H = innerHeight, time = 0
const pointer = { x: 0, y: 0, tx: 0, ty: 0 }
// 鏡頭用「看哪裡、多遠、方位、俯角」描述，從正上方落到地面才會順
const c = { tx: 0, ty: 0, tz: 0, d: 40, yaw: 0, pitch: 89.9, fov: 30, ox: 0, oy: 0 }
const v = { plan: 1, poche: 1, solid: 1, l1: 0, l2: 0, l3: 0, sky: 0, route: 0, routeOn: 1, pins: 1, open: 0, wash: 0, sway: 0, hot: 0 }
const rise = new Array(10).fill(0); rise[0] = 1; rise[9] = 1
const intro = { in: 1 }
// 帶路的人：系統裡的 3D 蘇格拉底。只記站在哪、多高；走動時左右搖，停下來就看向你
const m = { x: 0, y: 0, z: 0, h: 0 }, gait = { x: 0, z: 0, ph: 0, go: 0, ry: 0 }
const spots = () => { const s = isSmall()
  return {
    plan: s ? { x: 5.6, y: 0, z: 0.6, h: 10 } : { x: 2.4, y: 0, z: 0.5, h: 7 },
    lift: { x: 1.2, y: 0, z: -0.4, h: 2.6 },
    forum: s ? { x: 0.4, y: 0, z: -0.4, h: 1.15 } : { x: 1.3, y: 0, z: -0.9, h: 1.0 },
    rostra: s ? { x: -2.6, y: 0, z: -3, h: 0.6 } : { x: -4.25, y: 0.72, z: -1.8, h: 0.62 },
    tab: s ? { x: -6.35, y: 0, z: -1.35, h: 1.45 } : { x: -6.5, y: 0, z: -0.7, h: 0.95 },
    curia: { x: DOOR.x + 0.76, y: 0.2, z: DOOR.z + 0.16, h: 0.68 },
  } }
const walk = (dt) => {
  const M = view.man; if (!M) return
  const dx = m.x - gait.x, dz = m.z - gait.z, sp = Math.hypot(dx, dz) / Math.max(m.h, 0.1); gait.x = m.x; gait.z = m.z
  gait.go += (Math.min(1, sp * 40) - gait.go) * 0.12; gait.ph += Math.min(sp * 9, 0.45)
  const cam = view.camera.position, face = Math.atan2(cam.x - m.x, cam.z - m.z), want = sp > 0.002 && gait.go > 0.4 ? face + Math.max(-1.1, Math.min(1.1, Math.atan2(Math.sin(Math.atan2(dx, dz) - face), Math.cos(Math.atan2(dx, dz) - face)))) : face - 0.08 + pointer.x * 0.2
  gait.ry += Math.atan2(Math.sin(want - gait.ry), Math.cos(want - gait.ry)) * 0.14
  Object.assign(M, { x: m.x, z: m.z, h: m.h, y: m.y + Math.abs(Math.sin(gait.ph)) * 0.035 * m.h * gait.go, ry: gait.ry, rz: Math.sin(gait.ph) * 0.07 * gait.go + Math.sin(time * 0.9) * 0.01 })
}

const shots = () => { const s = isSmall()
  const planD = s ? 22 * H / W / (2 * Math.tan(15 * RAD)) * 1.16 : Math.max(34, 25 * H / W * 2.4)
  const dw = s ? W * 1.04 : 452, doorD = Math.min(0.72 * H / (2 * dw * Math.tan(20 * RAD)), 1.21 * H / (2 * 690 * Math.tan(20 * RAD)))
  return {
    plan: { tx: 0, ty: 0, tz: 0, d: planD, yaw: 0, pitch: 89.9, fov: 30, ox: s ? 0 : 0.21, oy: s ? -0.13 : 0 },
    hero: s ? { tx: -0.4, ty: 0, tz: 0, d: planD * 0.92, yaw: 0, pitch: 58, fov: 30, ox: 0, oy: -0.12 } : { tx: 0, ty: 0.6, tz: 0, d: planD * 0.96, yaw: 0, pitch: 50, fov: 30, ox: 0.235, oy: 0.01 },
    lift: { tx: -1, ty: 0.4, tz: 0.2, d: s ? 36 : 25, yaw: 38, pitch: 44, fov: 30, ox: s ? 0 : 0.08, oy: s ? 0.06 : 0 },
    forum: s ? { tx: -4.4, ty: 1.5, tz: -1.2, d: 9.4, yaw: 72, pitch: 1.5, fov: 52, ox: 0, oy: 0.13 } : { tx: -4, ty: 1.7, tz: -1.5, d: 10, yaw: 73.5, pitch: 0.8, fov: 40, ox: 0.12, oy: 0.02 },
    rostra: { tx: BUST.x, ty: BUST.y + 0.32, tz: BUST.z, d: s ? 2.5 : 1.95, yaw: 48, pitch: 3, fov: 40, ox: s ? 0 : 0.17, oy: s ? 0.2 : 0 },
    tab: { tx: -8.4, ty: 1.6, tz: -2.0, d: s ? 6 : 5.6, yaw: 62, pitch: -4, fov: 44, ox: s ? 0 : 0.14, oy: s ? 0.13 : 0 },
    curia: { tx: DOOR.x, ty: 1.25, tz: DOOR.z, d: s ? 6.6 : 5.4, yaw: 8, pitch: -3, fov: 40, ox: 0, oy: s ? 0.05 : 0 },
    door: { tx: DOOR.x, ty: DOOR.y + DOOR.h / 2 + 0.01, tz: DOOR.z, d: doorD, yaw: 0, pitch: 0, fov: 40, ox: 0, oy: 0 },
  } }
const pins = $$('.pins i')
const draw = (dt = 16) => {
  time += Math.min(dt, 50) / 1000
  if (!view) return
  pointer.x += (pointer.tx - pointer.x) * 0.05; pointer.y += (pointer.ty - pointer.y) * 0.05
  const U = view.U, g = view.g, yaw = (c.yaw + pointer.x * 2.2 * v.sway) * RAD, pitch = (c.pitch + pointer.y * 0.8 * v.sway) * RAD
  view.setCamera({ px: c.tx + c.d * Math.cos(pitch) * Math.sin(yaw), py: Math.max(0.16, c.ty + c.d * Math.sin(pitch)), pz: c.tz + c.d * Math.cos(pitch) * Math.cos(yaw), tx: c.tx, ty: c.ty, tz: c.tz, fov: c.fov, ox: c.ox, oy: c.oy })
  U.uL1.value = v.l1; U.uL2.value = v.l2; U.uL3.value = v.l3; U.uSky.value = v.sky; U.uSolid.value = v.solid; U.uRoute.value = v.route; U.uRouteOn.value = v.routeOn; U.uWash.value = v.wash; U.uFade.value = 1 - intro.in
  U.uPitch.value = isSmall() ? 4.4 : Math.max(4.4, Math.min(5.6, W / 300)); U.uInkW.value = isSmall() ? 0.9 : 1
  g.uPlan.value = v.plan; g.uPoche.value = v.poche; g.uShOn.value = 1 - v.plan
  for (let i = 1; i < 9; i++) view.rise[i] = rise[i]
  view.leaves[0].rotation.y = -v.open * 1.95; view.leaves[1].rotation.y = v.open * 1.95
  walk(dt); view.render(time)
  pins.forEach((el, i) => { if (v.pins <= 0) { el.style.opacity = 0; return } const p = view.project((PIN[i][0] - 110) / 10, 0.02, (PIN[i][1] - 75) / 10); el.style.opacity = p.front ? v.pins * intro.in : 0; el.style.transform = `translate(${p.x}px, ${p.y}px)` })
}

if (still) {
  const paint = () => { W = innerWidth; H = innerHeight; if (!view) return; view.resize(W, H); const s = shots(); Object.assign(m, spots().forum, isSmall() ? { x: -2.2, z: -1, h: 0.95 } : { x: -0.6, z: -1.2, h: 1.1 }); Object.assign(c, s.forum, isSmall() ? { oy: -0.12 } : { ox: 0, oy: -0.16 }); Object.assign(v, { plan: 0, poche: 0, solid: 0, l1: 1, l2: 1, l3: 1, sky: 1, route: 1, pins: 0 }); view.U.uClear.value.set(0.5, 0.2, isSmall() ? 0.75 : 0.4, 0.2); rise.fill(1); draw(); gait.ry = Math.atan2(view.camera.position.x - m.x, view.camera.position.z - m.z); gait.x = m.x; gait.z = m.z; draw() }
  paint(); addEventListener('resize', paint); setupLogin({ home: HOME }); $('#login-title').dataset.latin = 'Cvria'
} else start()

function start() {
  let tl, st, w0 = innerWidth, stops = [], mark
  const quick = quickLogin({
    story: () => ({ st, tl }),
    onOpen: () => opening?.progress(1),
    scene(t) { // 鏡頭從現在的位置直接落到元老院門口，門同時打開
      const s = shots(), high = v.plan > 0.4, D = high ? 1.25 : 1.1; t.eventCallback('onUpdate', () => { root.classList.toggle('walk', tl.time() > 8 || t.progress() > 0.45) })
      t.to(c, { tx: s.door.tx, tz: s.door.tz, ty: s.door.ty, fov: s.door.fov, ox: 0, oy: 0, duration: D * 0.76, ease: 'power2.inOut' }, 0)
      high ? t.to(c, { yaw: 0, duration: D * 0.8, ease: 'power2.inOut' }, 0).to(c, { d: s.door.d, duration: D, ease: 'power3.inOut' }, 0)
        : t.to(c, { d: s.door.d, duration: D * 0.86, ease: 'power2.inOut' }, 0).to(c, { yaw: 0, duration: D * 0.7, ease: 'power2.inOut' }, D * 0.3) // 先靠近再轉正，才不會擦過會堂
      high ? t.to(c, { pitch: 58, duration: D * 0.4, ease: 'sine.out' }, 0).to(c, { pitch: 0, duration: D * 0.5, ease: 'sine.inOut' }, D * 0.5) : t.to(c, { pitch: '+=9', duration: D * 0.4, ease: 'sine.out' }, 0).to(c, { pitch: 0, duration: D * 0.6, ease: 'sine.inOut' }, D * 0.4)
      t.to(rise, { 1: 1, 2: 1, 3: 1, 4: 1, 5: 1, 6: 1, 7: 1, 8: 1, duration: D * 0.6, ease: 'power2.out' }, 0)
        .to(v, { plan: 0, poche: 0, solid: 0, l1: 1, l2: 1, l3: 1, sky: 1, route: 1, pins: 0, sway: 0, duration: D * 0.6 }, 0)
        .to(m, { ...spots().curia, duration: D * 0.85, ease: 'power2.inOut' }, 0)
        .to(v, { open: 1, duration: 0.7, ease: 'power2.inOut' }, D * 0.5).to('.login-wrap', { opacity: 1, y: 0, duration: 0.45, ease: 'power2.out' }, D * 0.75)
    },
  })
  const at = (t) => (t / tl.duration()) * st.end
  const login = setupLogin({
    home: HOME, quick,
    leave(done) { // 後退、升空，整座城壓回平面圖，縮到內頁側欄那張圖的位置
      const small = isSmall(), px = small ? 40 : 183, d = 22 * H / (2 * px * Math.tan(15 * RAD)), cx = small ? 36 : 16 + 91.5, cy = small ? 27 : 74 + 62.4
      gsap.timeline({ onComplete: done })
        .to('.login-wrap', { opacity: 0, duration: 0.35 }, 0)
        .to('.key, .plate', { opacity: 0, duration: 0.4 }, 0)
        .to(v, { wash: 1, duration: 1.1, ease: 'power1.in' }, 0.1)
        .to(c, { d: 9, pitch: 56, ty: 0.6, ox: 0, oy: 0, duration: 0.9, ease: 'power2.in' }, 0.1) // 先往上，才不會撞進會堂
        .to(c, { ...shots().lift, pitch: 60, yaw: 14, ox: 0, oy: 0, duration: 0.7, ease: 'power1.out' }, 1.0)
        .to(c, { ...shots().plan, d, ox: cx / W - 0.5, oy: 0.5 - cy / H, duration: 1.15, ease: 'power3.inOut' }, 1.55)
        .to(m, { x: 0, z: 0.6, h: 7, duration: 1.1, ease: 'power2.inOut' }, 1.1).to(m, { h: 0, duration: 0.4, ease: 'power2.in' }, 2.1)
        .to(rise, { 1: 0, 2: 0, 3: 0, 4: 0, 5: 0, 6: 0, 7: 0, 8: 0, duration: 0.9, ease: 'power2.in' }, 1.5)
        .to(v, { l1: 0, l2: 0, l3: 0, sky: 0, routeOn: 0, wash: 0, duration: 0.7 }, 1.6).to(v, { plan: 1, poche: 1, solid: 1, duration: 0.6 }, 2.0)
    },
  })
  let opening = null
  $('#login-title').dataset.latin = 'Cvria'
  const size = () => { W = innerWidth; H = innerHeight; view?.resize(W, H) }
  size(); build()

  function build() {
    const s = shots(), sp = spots(); Object.assign(c, s.hero); Object.assign(m, sp.plan)
    const step = (to, t, d) => tl.to(m, { ...to, duration: d, ease: 'sine.inOut' }, t)
    tl = gsap.timeline({ defaults: { ease: 'none' }, paused: true })
    const card = (el, a, b) => { tl.fromTo(el, { opacity: 0, y: 22 }, { opacity: 1, y: 0, duration: 2.2, ease: 'power2.out' }, a).to(el, { opacity: 0, y: -14, duration: 1.4, ease: 'power2.in' }, b) }
    const fly = (to, t, d, ease = 'sine.inOut') => tl.to(c, { ...to, duration: d, ease }, t)
    gsap.set('.hero', { opacity: 1 })
    tl.to('.hero', { opacity: 0, x: -30, duration: 3, ease: 'power1.in' }, 0.5)
    // 1 平面圖立起來
    fly(s.lift, 1, 14); step(sp.lift, 1, 13); tl.to(v, { route: 0.42, duration: 12 }, 2)
    const order = [ID.tabularium, ID.saturn, ID.rostra, ID.basilica, ID.curia, ID.castor, ID.vesta, ID.city]
    order.forEach((id, i) => tl.to(rise, { [id]: 1, duration: 6.5, ease: 'power2.inOut' }, 3.5 + i * 0.9))
    tl.to(v, { poche: 0, duration: 7, ease: 'power1.inOut' }, 4.5).to(v, { solid: 0, duration: 4 }, 9.5).to(v, { plan: 0, duration: 7 }, 9).to(v, { l1: 1, duration: 8 }, 5).to(v, { l2: 1, duration: 8 }, 7).to(v, { l3: 1, duration: 8 }, 8.5).to(v, { sky: 1, duration: 8 }, 12)
    tl.to(v, { pins: 0, duration: 3 }, 12)
    // 2 落到地面，走四站
    fly(s.forum, 16, 11); step(sp.forum, 15, 10); tl.to(v, { route: 0.5, duration: 14 }, 14).to(v, { sway: 1, duration: 4 }, 24)
    card('[data-s="1"]', 25.5, 34)
    fly(s.rostra, 33, 11); step(sp.rostra, 32.5, 10); tl.to(v, { route: 0.6, duration: 9 }, 32)
    card('[data-s="2"]', 41.5, 57)
    $$('.lines p').forEach((p, i) => tl.fromTo(p, { opacity: 0, x: p.className === 'you' ? 12 : -12 }, { opacity: 1, x: 0, duration: 1.8, ease: 'power2.out' }, 43.4 + i * 2))
    tl.to(c, { yaw: '+=9', duration: 11 }, 44.5)
    fly(s.tab, 56, 10); step(sp.tab, 55, 9); tl.to(v, { route: 0.8, duration: 9 }, 55)
    card('[data-s="3"]', 64.5, 74)
    // 3 元老院：門打開，門裡就是登入
    fly(s.curia, 73, 10); step(sp.curia, 72, 11); tl.to(v, { route: 1, duration: 10 }, 73)
    tl.to(v, { open: 1, duration: 8, ease: 'power2.inOut' }, 83).to(v, { sway: 0, duration: 4 }, 83)
    fly(s.door, 84, 11, 'power2.inOut')
    tl.fromTo('.login-wrap', { opacity: 0, y: 14 }, { opacity: 1, y: 0, duration: 3.4, ease: 'power2.out' }, 92)
    tl.set({}, {}, 97)
    stops = [0, 29.5, 53.5, 69.5, 97]
    const btn = $$('.key button'), key = $('.key'), spans = [[14, 34], [34, 57], [57, 74], [74, 97]]
    mark = () => { const t = tl.time(); key.classList.toggle('on', t > 14 && t < 91); root.classList.toggle('walk', t > 8); btn.forEach((b, i) => { const [a, z] = spans[i]; b.style.setProperty('--p', gsap.utils.clamp(0, 1, (t - a) / (z - a))); t >= a && (t < z || i === 3) ? b.setAttribute('aria-current', 'step') : b.removeAttribute('aria-current') }) }
    tl.eventCallback('onUpdate', mark); mark()
    st = ScrollTrigger.create({ trigger: '.track', start: 'top top', end: 'bottom bottom', animation: tl, scrub: 0.8, onUpdate: (x) => quick.active || login.setOpen(x.progress > 0.965) })
  }
  $$('.key button').forEach((b) => b.addEventListener('click', () => { const i = +b.dataset.go; if (i === 4) { $('.top-login').click(); return } const o = { y: scrollY }; gsap.to(o, { y: at(stops[i]), duration: 1.4, ease: 'power2.inOut', onUpdate: () => scrollTo(0, o.y) }) }))
  gsap.ticker.add((_, dt) => { if (!document.hidden) draw(dt) })
  addEventListener('pointermove', (e) => { if (e.pointerType === 'mouse') { pointer.tx = (e.clientX / W) * 2 - 1; pointer.ty = (e.clientY / H) * 2 - 1 } }, { passive: true })

  if (!q.has('login') && !q.has('error')) {
    intro.in = 0; const far = { k: 1, h: 1 }, base = c.d
    opening = gsap.timeline().to(intro, { in: 1, duration: 1.4, ease: 'power1.out' }, 0.1).from('.hero > *', { opacity: 0, y: 16, duration: 1.1, stagger: 0.16, ease: 'power3.out' }, 0.5)
    const top = m.h; gsap.fromTo(far, { k: 1.12, h: 0 }, { k: 1, h: 1, duration: 2.4, ease: 'power3.out', onUpdate() { if (scrollY < 2 && !quick.active) { c.d = base * far.k; m.h = top * far.h } else this.kill() } })
    gsap.fromTo(v, { route: 0 }, { route: 0.3, duration: 1.8, delay: 0.9, ease: 'power2.out', overwrite: false, onUpdate() { if (scrollY > 2 || quick.active) this.kill() } })
  }
  addEventListener('resize', () => {
    if (innerWidth === w0 && isSmall()) return
    quick.rebuild(() => { w0 = innerWidth; const p = st.progress; st.kill(); tl.kill(); gsap.set('.beat, .login-wrap, .lines p', { clearProps: 'all' })
    Object.assign(v, { plan: 1, poche: 1, solid: 1, l1: 0, l2: 0, l3: 0, sky: 0, route: 0, routeOn: 1, pins: 1, open: 0, sway: 0 }); for (let i = 1; i < 9; i++) rise[i] = 0
    size(); build(); ScrollTrigger.refresh(); scrollTo(0, p * st.end); tl.progress(p) })
  })
  addEventListener('pageshow', (e) => e.persisted && location.reload())
}
