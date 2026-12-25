import gsap from 'gsap'
import { ScrollTrigger } from 'gsap/ScrollTrigger'
import { still, isSmall, setupLogin, useStatic } from '../shared/entry.js'
import { quickLogin } from '../shared/quick.js'
import { LOOP, views, stand, rail, toOrbit } from '../shared/tour.js'
import { lookAround } from '../shared/look.js'

gsap.registerPlugin(ScrollTrigger)
const $ = (s) => document.querySelector(s), $$ = (s) => [...document.querySelectorAll(s)]
const HOME = '../../c-interior/index.html#home'
const root = document.documentElement, RAD = Math.PI / 180
// 路線（平面圖座標）：從聖道進城，經廣場、講壇，走到檔案館正前方，再到元老院門口。每一段都離建築夠遠，人走得過去
const ROAD = [[219, 61], [185, 66], [150, 69], ...LOOP]
const ROUTE = [...ROAD, [90.5, 47.5], [92, 41]], WALK = [...ROAD, [93, 50.2], [99.2, 47.1], [99.6, 40.8]] // 最後他讓到門邊，粉筆線進門
const PIN = [[112, 67], [70, 73], [44, 41], [92, 41]]

const q = new URLSearchParams(location.search)
let view = null, ID, DOOR, BUST, path = null, S = {}, toRoute = 1
try { if (!root.classList.contains('no-gl')) { const m = await import('../shared/veduta.js'); ({ ID, DOOR, BUST } = m); path = m.routeCurve(WALK); path.arcLengthDivisions = 600; toRoute = path.getLength() / m.routeCurve(ROUTE).getLength(); await document.fonts.load('20px "Entry Fell SC"').catch(() => {}); view = await m.createVeduta($('#view'), { doors: true, route: ROUTE, guide: q.has('classic') ? '' : 'color', dprMax: isSmall() ? 1.75 : 2 }) } } catch (e) { view = null; useStatic(e) }

let W = innerWidth, H = innerHeight, time = 0, look = null
const pointer = { x: 0, y: 0, tx: 0, ty: 0 }
// 鏡頭用「看哪裡、多遠、方位、俯角」描述，從正上方落到地面才會順
const c = { tx: 0, ty: 0, tz: 0, d: 40, yaw: 0, pitch: 89.9, fov: 30, ox: 0, oy: 0 }
const v = { plan: 1, poche: 1, solid: 1, l1: 0, l2: 0, l3: 0, sky: 0, route: 0, routeOn: 1, pins: 1, open: 0, wash: 0, sway: 0, hot: 0 }
const rise = new Array(10).fill(0); rise[0] = 1; rise[9] = 1
const intro = { in: 1 }
// 帶路的人：系統裡的 3D 蘇格拉底。r=0 像棋子一樣放在平面圖上（x、z），r=1 走在路線上（s 是走到第幾成）；走動時左右搖，停下來就看向你
if (path) { const near = (x, y) => { let k = 0, b = 1e9; for (let i = 0; i <= 600; i++) { const p = path.getPointAt(i / 600), d = Math.hypot(p.x - x, p.y - y); if (d < b) { b = d; k = i / 600 } } return k }
  S = { lift: near(128, 70), forum: near(isSmall() ? 107 : 120, 71), rostra: near(74.6, 63.5), tab: near(45.6, 42.6), curia: 1 } }
const m = { x: 0, z: 0, h: 0, s: 0, r: 0 }, at3 = { x: 0, y: 0, z: 0 }, gait = { x: 0, z: 0, ph: 0, go: 0, ry: 0 }
const spots = () => { const s = isSmall()
  return {
    plan: s ? { x: 5.6, y: 0, z: 0.6, h: 10 } : { x: 2.4, y: 0, z: 0.5, h: 7 },
    lift: { h: 2.4 }, forum: { h: 1 }, rostra: { h: 0.86 }, tab: { h: s ? 1 : 0.92 }, curia: { h: 0.68 },
  } }
// 站在哪裡；元老院門前有臺階，要跟著往上走
const where = () => {
  at3.x = m.x; at3.z = m.z; if (path && m.r > 0) { const p = path.getPointAt(Math.min(1, m.s)); at3.x += ((p.x - 110) / 10 - m.x) * m.r; at3.z += ((p.y - 75) / 10 - m.z) * m.r }
  at3.y = DOOR && Math.abs(at3.x - DOOR.x) < 1.35 ? 0.2 * Math.max(0, Math.min(1, (DOOR.z + 1.0 - at3.z) / 0.3)) : 0
}
const walk = (dt) => {
  const M = view.man; if (!M) return; where()
  const dx = at3.x - gait.x, dz = at3.z - gait.z, sp = Math.hypot(dx, dz) / Math.max(m.h, 0.1); gait.x = at3.x; gait.z = at3.z
  gait.go += (Math.min(1, sp * 40) - gait.go) * 0.12; gait.ph += Math.min(sp * 9, 0.45)
  const cam = view.camera.position, face = Math.atan2(cam.x - at3.x, cam.z - at3.z), want = sp > 0.002 && gait.go > 0.4 ? face + Math.max(-2.3, Math.min(2.3, Math.atan2(Math.sin(Math.atan2(dx, dz) - face), Math.cos(Math.atan2(dx, dz) - face)))) : face - 0.08 + pointer.x * 0.55
  gait.ry += Math.atan2(Math.sin(want - gait.ry), Math.cos(want - gait.ry)) * 0.14
  Object.assign(M, { x: at3.x, z: at3.z, h: m.h, y: at3.y + Math.abs(Math.sin(gait.ph)) * 0.035 * m.h * gait.go, ry: gait.ry, rz: Math.sin(gait.ph) * 0.07 * gait.go + Math.sin(time * 0.9) * 0.01 })
}

const shots = () => { const s = isSmall()
  const planD = s ? 22 * H / W / (2 * Math.tan(15 * RAD)) * 1.16 : Math.max(34, 25 * H / W * 2.4)
  const dw = s ? W * 1.04 : 452, doorD = Math.min(0.72 * H / (2 * dw * Math.tan(20 * RAD)), 1.21 * H / (2 * 690 * Math.tan(20 * RAD)))
  return {
    plan: { tx: 0, ty: 0, tz: 0, d: planD, yaw: 0, pitch: 89.9, fov: 30, ox: s ? 0 : 0.21, oy: s ? -0.13 : 0 },
    hero: s ? { tx: -0.4, ty: 0, tz: 0, d: planD * 0.92, yaw: 0, pitch: 58, fov: 30, ox: 0, oy: -0.12 } : { tx: 0, ty: 0.6, tz: 0, d: planD * 0.96, yaw: 0, pitch: 50, fov: 30, ox: 0.235, oy: 0.01 },
    lift: { tx: -1, ty: 0.4, tz: 0.2, d: s ? 36 : 25, yaw: 38, pitch: 44, fov: 30, ox: s ? 0 : 0.08, oy: s ? 0.06 : 0 },
    forum: s ? { tx: -4.4, ty: 1.5, tz: -1.2, d: 9.4, yaw: 72, pitch: 1.5, fov: 52, ox: 0, oy: 0.13 } : { tx: -4, ty: 1.7, tz: -1.5, d: 10, yaw: 73.5, pitch: 0.8, fov: 40, ox: 0.12, oy: 0.02 },
    curia: { tx: DOOR.x, ty: 1.25, tz: DOOR.z, d: s ? 6 : 5.4, yaw: 8, pitch: -3, fov: s ? 43 : 40, ox: 0, oy: s ? 0.05 : 0 },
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
  walk(dt); look?.step(); view.render(time)
  pins.forEach((el, i) => { if (v.pins <= 0) { el.style.opacity = 0; return } const p = view.project((PIN[i][0] - 110) / 10, 0.02, (PIN[i][1] - 75) / 10); el.style.opacity = p.front ? v.pins * intro.in : 0; el.style.transform = `translate(${p.x}px, ${p.y}px)` })
}

if (still) {
  const paint = () => { W = innerWidth; H = innerHeight; if (!view) return; view.resize(W, H); const s = shots(); Object.assign(m, { r: 0 }, isSmall() ? { x: -2.2, z: -1, h: 0.95 } : { x: -0.6, z: -1.2, h: 1.1 }); Object.assign(c, s.forum, isSmall() ? { oy: -0.12 } : { ox: 0, oy: -0.16 }); Object.assign(v, { plan: 0, poche: 0, solid: 0, l1: 1, l2: 1, l3: 1, sky: 1, route: 1, pins: 0 }); view.U.uClear.value.set(0.5, 0.2, isSmall() ? 0.75 : 0.4, 0.2); rise.fill(1); draw(); gait.ry = Math.atan2(view.camera.position.x - m.x, view.camera.position.z - m.z); draw() }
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
        .to(m, { h: 0, duration: 0.2, ease: 'power2.in' }, 0).set(m, { r: 1, s: 1 }, 0.21).to(m, { h: spots().curia.h, duration: 0.5, ease: 'back.out(1.5)' }, D * 0.5) // 像棋子一樣拿起來、放到門邊，不穿過建築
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
        .to(m, { x: 0, z: 0.6, r: 0, h: 7, duration: 0.9, ease: 'power2.inOut' }, 1.3).to(m, { h: 0, duration: 0.4, ease: 'power2.in' }, 2.1)
        .to(rise, { 1: 0, 2: 0, 3: 0, 4: 0, 5: 0, 6: 0, 7: 0, 8: 0, duration: 0.9, ease: 'power2.in' }, 1.5)
        .to(v, { l1: 0, l2: 0, l3: 0, sky: 0, routeOn: 0, wash: 0, duration: 0.7 }, 1.6).to(v, { plan: 1, poche: 1, solid: 1, duration: 0.6 }, 2.0)
    },
  })
  let opening = null
  $('#login-title').dataset.latin = 'Cvria'
  if (view) look = lookAround({ view, ID, tag: $('.tagline'), on: () => !quick.active && st.progress < 0.88 && Math.abs(st.getVelocity()) < 400 }) // 停下來時，游標指到哪一棟就描哪一棟
  const size = () => { W = innerWidth; H = innerHeight; view?.resize(W, H) }
  size(); build()

  function build() {
    const s = shots(), sp = spots(), V = { ...views(isSmall()), o: isSmall() ? [0, 0.16] : [0.1, -0.01] }; Object.assign(c, s.hero); Object.assign(m, sp.plan, { r: 0, s: S.lift })
    // 人往前走，地上的紅粉筆跟在腳邊
    const step = (k, t, d, ease = 'sine.inOut') => { tl.to(m, { s: S[k], duration: d, ease }, t).to(m, { h: sp[k].h, duration: d * 0.7, ease: 'sine.inOut' }, t).to(v, { route: k === 'curia' ? 1 : S[k] * toRoute, duration: d, ease }, t) }
    tl = gsap.timeline({ defaults: { ease: 'none' }, paused: true })
    const card = (el, a, b) => { tl.fromTo(el, { opacity: 0, y: 22 }, { opacity: 1, y: 0, duration: 2.2, ease: 'power2.out' }, a).to(el, { opacity: 0, y: -14, duration: 1.4, ease: 'power2.in' }, b) }
    const fly = ({ ...to }, t, d, ease = 'sine.inOut') => { if (to.d === undefined) delete to.d; tl.to(c, { ...to, duration: d, ease }, t) }
    gsap.set('.hero', { opacity: 1 })
    tl.to('.hero', { opacity: 0, x: -30, duration: 3, ease: 'power1.in' }, 0.5)
    // 1 平面圖立起來
    fly(s.lift, 1, 14); tl.to(m, { r: 1, duration: 4.5, ease: 'sine.inOut' }, 0.8).to(m, { h: sp.lift.h, duration: 6, ease: 'sine.inOut' }, 0.8).to(v, { route: S.lift * toRoute, duration: 8 }, 1)
    const order = [ID.tabularium, ID.saturn, ID.rostra, ID.basilica, ID.curia, ID.castor, ID.vesta, ID.city]
    order.forEach((id, i) => tl.to(rise, { [id]: 1, duration: 6.5, ease: 'power2.inOut' }, 3.5 + i * 0.9))
    tl.to(v, { poche: 0, duration: 7, ease: 'power1.inOut' }, 4.5).to(v, { solid: 0, duration: 4 }, 9.5).to(v, { plan: 0, duration: 7 }, 9).to(v, { l1: 1, duration: 8 }, 5).to(v, { l2: 1, duration: 8 }, 7).to(v, { l3: 1, duration: 8 }, 8.5).to(v, { sky: 1, duration: 8 }, 12)
    tl.to(v, { pins: 0, duration: 3 }, 12)
    // 2 落到地面，走四站
    fly(s.forum, 16, 11); step('forum', 14, 10); tl.to(v, { sway: 1, duration: 4 }, 24)
    card('[data-s="1"]', 25.5, 34)
    // 鏡頭跟著他走：講壇正面 → 經過胸像 → 檔案館正前方 → 退出來到元老院
    { const o = V.o, g = (k, x = o[0], y = o[1]) => stand(V[k], x, y), end = (({ tx, ty, tz, d, yaw, pitch, fov, ox, oy }) => { const a = yaw * RAD, b = pitch * RAD; return { px: tx + d * Math.cos(b) * Math.sin(a), py: ty + d * Math.sin(b), pz: tz + d * Math.cos(b) * Math.cos(a), tx, ty, tz, fov, ox, oy } })(s.curia)
      const r = rail([[32, g('forum', s.forum.ox, s.forum.oy)], [37.5, g('near')], [43.5, g('rostra')], [55, g('rostra2')], [58.5, g('pass')], [62, g('round')], [66, g('tab', o[0], o[1] + (isSmall() ? 0.09 : 0.02))], [73, g('tab2', o[0], o[1] + (isSmall() ? 0.09 : 0.02))], [76, g('back')], [79.5, g('cross')], [84, end]], toOrbit); tl.to(c, r.vars, r.at) }
    step('rostra', 32.5, 10)
    card('[data-s="2"]', 41.5, 57)
    $$('.lines p').forEach((p, i) => tl.fromTo(p, { opacity: 0, x: p.className === 'you' ? 12 : -12 }, { opacity: 1, x: 0, duration: 1.8, ease: 'power2.out' }, 43.4 + i * 2))
    step('tab', 54.5, 10)
    card('[data-s="3"]', 64.5, 74)
    // 3 元老院：門打開，門裡就是登入
    step('curia', 73, 11)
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
