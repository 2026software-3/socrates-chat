import gsap from 'gsap'
import { ScrollTrigger } from 'gsap/ScrollTrigger'
import { still, isSmall, setupLogin, useStatic } from '../shared/entry.js'
import { quickLogin } from '../shared/quick.js'
import { LOOP, views, stand, rail } from '../shared/tour.js'
import { AREAS, HOME_MAP, mountPlan } from '../shared/plan.js'
import { lookAround } from '../shared/look.js'
import { fieldLine } from '../shared/line.js'

gsap.registerPlugin(ScrollTrigger)
const $ = (s) => document.querySelector(s), $$ = (s) => [...document.querySelectorAll(s)]
const HOME = '../../c-interior/index.html#home', root = document.documentElement, q = new URLSearchParams(location.search), RAD = Math.PI / 180
// 路線（平面圖座標）：從灶神殿旁出發，經廣場、講壇、檔案館到元老院。地圖上的紅線、地上的粉筆和他的腳步是同一條
const ROAD = [[172, 66.5], [150, 69], ...LOOP], ROUTE = [...ROAD, [90.5, 47.5], [92, 41]], WALK = [...ROAD, [93, 50.2], [99.2, 47.1], [99.6, 40.8]]
const plan = mountPlan($('.plan'), ROUTE)

let view = null, ID, DOOR, path = null, S = {}, toRoute = 1, look = null
try { if (!root.classList.contains('no-gl')) { const m = await import('../shared/veduta.js'); ({ ID, DOOR } = m); path = m.routeCurve(WALK); path.arcLengthDivisions = 600; toRoute = path.getLength() / m.routeCurve(ROUTE).getLength(); await document.fonts.load('20px "Entry Fell SC"').catch(() => {}); view = await m.createVeduta($('#view'), { doors: true, route: ROUTE, guide: 'color', dprMax: isSmall() ? 1.75 : 2 }) } } catch (e) { view = null; useStatic(e) }
if (path) { const near = (x, y) => { let k = 0, b = 1e9; for (let i = 0; i <= 600; i++) { const p = path.getPointAt(i / 600), d = Math.hypot(p.x - x, p.y - y); if (d < b) { b = d; k = i / 600 } } return k }
  S = { start: near(155, 68.6), forum: near(114, 71), rostra: near(74.6, 63.5), tab: near(45.6, 42.6), curia: 1 } }

let W = innerWidth, H = innerHeight, time = 0, login = null
const pointer = { x: 0, y: 0, tx: 0, ty: 0 }, c = { px: 0, py: 1, pz: 0, tx: 0, ty: 1, tz: 0, fov: 40, ox: 0, oy: 0 }
const v = { route: 0, open: 0, wash: 0, sway: 1, line: 0 }
const m = { s: 0, h: 1 }, at3 = { x: 0, y: 0, z: 0, px: 0, py: 0 }, gait = { x: 0, z: 0, ph: 0, go: 0, ry: 0 }
const where = () => { const p = path.getPointAt(Math.min(1, m.s)); at3.px = p.x; at3.py = p.y; at3.x = (p.x - 110) / 10; at3.z = (p.y - 75) / 10; at3.y = Math.abs(at3.x - DOOR.x) < 1.35 ? 0.2 * Math.max(0, Math.min(1, (DOOR.z + 1.0 - at3.z) / 0.3)) : 0 }
const turn = (a) => Math.atan2(Math.sin(a), Math.cos(a))
const walk = (dt) => { // 走路時朝著路的方向；停下來就看向你，眼神跟著游標
  const M = view.man; if (!M) return; where()
  const dx = at3.x - gait.x, dz = at3.z - gait.z, sp = Math.hypot(dx, dz) / Math.max(m.h, 0.1); gait.x = at3.x; gait.z = at3.z
  gait.go += (Math.min(1, sp * 40) - gait.go) * 0.12; gait.ph += Math.min(sp * 9, 0.45)
  const cam = view.camera.position, face = Math.atan2(cam.x - at3.x, cam.z - at3.z), want = sp > 0.002 && gait.go > 0.4 ? face + Math.max(-2.3, Math.min(2.3, turn(Math.atan2(dx, dz) - face))) : face - 0.06 + gaze
  gait.ry += turn(want - gait.ry) * 0.12
  Object.assign(M, { x: at3.x, z: at3.z, h: m.h, y: at3.y + Math.abs(Math.sin(gait.ph)) * 0.035 * m.h * gait.go, ry: gait.ry, rz: Math.sin(gait.ph) * 0.07 * gait.go + Math.sin(time * 0.9) * 0.01 + gaze * -0.03 })
}
let gaze = 0
const wide = () => W >= 1040
const shots = () => { const s = isSmall(), V = views(s), dw = s ? W * 1.04 : 452, doorD = Math.min(0.72 * H / (2 * dw * Math.tan(20 * RAD)), 1.21 * H / (2 * 690 * Math.tan(20 * RAD)))
  const o = s ? [0, 0.16] : [0.1, 0], g = (k, x = o[0], y = o[1]) => stand(V[k], x, y), low = s ? 0.09 : 0.02
  return {
    gate: stand({ p: s ? [7.0, 1.35, 0.1] : [6.9, 1.2, 0.35], t: [-4, 1.35, -1.6], fov: s ? 54 : 42 }, s ? -0.06 : 0.1, s ? 0.27 : 0.03),
    forum: stand({ p: [3.9, 1.5, 0.85], t: [-4.4, 1.55, -1.7], fov: s ? 56 : 42 }, ...o),
    near: g('near'), rostra: g('rostra'), rostra2: g('rostra2'), pass: g('pass'), round: g('round'), tab: g('tab', o[0], o[1] + low), tab2: g('tab2', o[0], o[1] + low), back: g('back'), cross: g('cross'),
    curia: { px: -1.05, py: 1, pz: s ? 2.2 : 1.6, tx: DOOR.x, ty: 1.25, tz: DOOR.z, fov: s ? 43 : 40, ox: 0, oy: s ? 0.05 : 0 },
    door: { px: DOOR.x, py: DOOR.y + DOOR.h / 2 + 0.01, pz: DOOR.z + doorD, tx: DOOR.x, ty: DOOR.y + DOOR.h / 2 + 0.01, tz: DOOR.z, fov: 40, ox: 0, oy: 0 },
  } }
const chalk = fieldLine($('#line'), { side: () => (wide() ? 'left' : 'right'), start: () => { // 從地圖上的元老院出發
  const r = $('.plan svg').getBoundingClientRect(), x = r.x + (92 / 220) * r.width, y = r.y + (41 / 150) * r.height, f = $('.field .rule').getBoundingClientRect(); return wide() ? [[x, y], [x + 62, y - 2], [226, y + 26], [226 + (f.x - 226) * 0.42, y + (f.y - y) * 0.42], [226 + (f.x - 226) * 0.62, y + (f.y - y) * 0.86]] : [[x, y], [x + r.width * 0.5, y + 10], [Math.min(W - 40, r.right + (W - r.right) * 0.55), y + 26]] } })
const draw = (dt = 16) => {
  time += Math.min(dt, 50) / 1000; if (!view) return
  pointer.x += (pointer.tx - pointer.x) * 0.06; pointer.y += (pointer.ty - pointer.y) * 0.06
  const U = view.U, a = pointer.x * 2 * v.sway * RAD, X = c.px - c.tx, Z = c.pz - c.tz
  view.setCamera({ px: c.tx + X * Math.cos(a) + Z * Math.sin(a), py: c.py + pointer.y * 0.05 * v.sway, pz: c.tz - X * Math.sin(a) + Z * Math.cos(a), tx: c.tx, ty: c.ty, tz: c.tz, fov: c.fov, ox: c.ox, oy: c.oy })
  { const f = view.project(at3.x, 0.7 * m.h, at3.z); gaze = Math.max(-0.75, Math.min(0.75, (pointer.on ? ((pointer.tx + 1) / 2 * W - f.x) / W : 0) * 1.7)) } // 看向游標
  U.uRoute.value = v.route; U.uRouteOn.value = 1; U.uWash.value = v.wash; U.uPitch.value = isSmall() ? 4.4 : Math.max(4.4, Math.min(5.6, W / 300)); U.uInkW.value = isSmall() ? 0.9 : 1
  view.leaves[0].rotation.y = -v.open * 1.95; view.leaves[1].rotation.y = v.open * 1.95
  walk(dt); look?.step(); view.render(time)
  plan.set([at3.px, at3.py], v.route, mapHover || look?.hot || '')
  { const i = m.s > S.tab + 0.12 ? 3 : m.s > S.rostra + 0.08 ? 2 : m.s > S.forum + 0.03 ? 1 : 0, n = '你在' + ['廣場', '講壇', '檔案館', '元老院'][i]; if (now.textContent !== n) { now.textContent = n; [...nav.children].forEach((b, k) => (k === i ? b.setAttribute('aria-current', 'step') : b.removeAttribute('aria-current'))) } }
  if (!still) { nav.inert = root.classList.contains('over'); chalk(v.line) }
}
let mapHover = ''
const now = $('.now'), nav = $('.key')

if (still) {
  const paint = () => { W = innerWidth; H = innerHeight; plan.set([112, 71], 0.3, ''); if (!view) return; view.resize(W, H); const s = shots(); Object.assign(c, s.forum); m.s = S.forum; m.h = 1; Object.assign(v, { route: S.forum * toRoute, sway: 0 }); where(); draw(); gait.ry = Math.atan2(view.camera.position.x - at3.x, view.camera.position.z - at3.z); draw() }
  paint(); addEventListener('resize', paint); setupLogin({ home: HOME }); $('#login-title').dataset.latin = 'Cvria'
} else start()

function start() {
  let tl, st, w0 = innerWidth, stops = [], mark, opening = null
  const quick = quickLogin({
    story: () => ({ st, tl }), onOpen: () => opening?.progress(1),
    scene(t) { // 鏡頭升高越過廣場，落到打開的門前；地圖留在原位，他在圖上也移到元老院
      const s = shots(), D = 1.15, near = c.pz < -1 || Math.hypot(c.px - s.door.px, c.pz - s.door.pz) < 1.5
      t.to(c, { py: near ? 2.6 : 3.4, duration: D * 0.42, ease: 'power2.out' }, 0).to(c, { py: s.door.py, duration: D * 0.55, ease: 'power2.inOut' }, D * 0.42)
        .to(c, { px: s.door.px, pz: s.door.pz, duration: D * 0.85, ease: 'power2.inOut' }, D * 0.08).to(c, { tx: s.door.tx, ty: s.door.ty, tz: s.door.tz, fov: s.door.fov, ox: 0, oy: 0, duration: D * 0.8, ease: 'power2.inOut' }, 0)
        .to(v, { route: 1, duration: 0.7, ease: 'power1.inOut' }, 0.1).to(v, { sway: 0, duration: 0.4 }, 0).to(v, { open: 1, duration: 0.7, ease: 'power2.inOut' }, D * 0.45)
        .to(m, { h: 0, duration: 0.2, ease: 'power2.in' }, 0).set(m, { s: 1 }, 0.21).to(m, { h: 0.68, duration: 0.45, ease: 'back.out(1.5)' }, D * 0.55)
        .to('.login-wrap', { opacity: 1, y: 0, duration: 0.42, ease: 'power2.out' }, D * 0.66).to(v, { line: 1, duration: 0.55, ease: 'power2.inOut' }, D * 0.68)
    },
  })
  const at = (t) => (t / tl.duration()) * st.end
  login = setupLogin({
    home: HOME, quick,
    leave(done) { // 走進門裡：地圖不動，紙從門裡鋪滿畫面，側欄往下展開，標記落在「我的教室」
      const s = shots(), M = HOME_MAP(), r = $('.plan svg').getBoundingClientRect()
      const t = gsap.timeline({ onComplete: done }).to(v, { line: 0, duration: 0.6, ease: 'power2.inOut' }, 0).to('.login-wrap', { opacity: 0, duration: 0.35 }, 0.1)
        .to(c, { pz: DOOR.z + 0.16, duration: 1.2, ease: 'power2.in' }, 0.3).to(m, { h: 0, duration: 0.3 }, 0.9).add(() => root.classList.add('landed'), 1.2)
      if (wide()) t.to('.sheet', { height: H - 56, duration: 0.7, ease: 'power3.inOut' }, 1.0)
      else t.to('.plan', { x: M.x - r.x + 0, y: M.y - r.y, scale: M.w / r.width, duration: 0.8, ease: 'power3.inOut' }, 0.8).to('.plan', { borderColor: 'transparent', backgroundColor: 'transparent', duration: 0.3 }, 1.1).to('.mark', { opacity: 0, duration: 0.3 }, 0.8)
      t.to({}, { duration: 0.35 })
    },
  })
  $('#login-title').dataset.latin = 'Cvria'
  if (view) look = lookAround({ view, ID, tag: $('.tagline'), on: () => !quick.active && st.progress < 0.8 && Math.abs(st.getVelocity()) < 400 })
  for (const b of plan.blds) { b.addEventListener('pointerenter', () => { mapHover = b.dataset.b; look?.force(mapHover) }); b.addEventListener('pointerleave', () => { mapHover = ''; look?.force('') }) }
  const size = () => { W = innerWidth; H = innerHeight; view?.resize(W, H) }
  size(); build()

  function build() {
    const s = shots(); Object.assign(c, s.gate); Object.assign(m, { s: S.start, h: 1 }); v.route = S.start * toRoute
    const step = (k, t, d, h, ease = 'sine.inOut') => tl.to(m, { s: S[k], h, duration: d, ease }, t).to(v, { route: k === 'curia' ? 1 : S[k] * toRoute, duration: d, ease }, t)
    tl = gsap.timeline({ defaults: { ease: 'none' }, paused: true })
    const card = (el, a, b) => tl.fromTo(el, { opacity: 0, y: 22 }, { opacity: 1, y: 0, duration: 2.2, ease: 'power2.out' }, a).to(el, { opacity: 0, y: -14, duration: 1.4, ease: 'power2.in' }, b)
    gsap.set('.hero', { opacity: 1 }); tl.to('.hero', { opacity: 0, y: 20, duration: 2.4, ease: 'power1.in' }, 0.5)
    // 一鏡到底：鏡頭一直在他身邊
    const cam = (keys) => { const r = rail(keys.map(([t, k]) => [t, s[k]])); tl.to(c, r.vars, r.at) }
    cam([[1, 'gate'], [12, 'forum'], [21, 'forum'], [25.5, 'near'], [31.5, 'rostra'], [44, 'rostra2'], [47.5, 'pass'], [51, 'round'], [55.5, 'tab'], [64, 'tab2'], [67, 'back'], [70.5, 'cross'], [75, 'curia']])
    step('forum', 1, 11, 1); card('[data-s="1"]', 11, 20); step('rostra', 20.5, 10.5, 0.86)
    card('[data-s="2"]', 30, 45); $$('.lines p').forEach((p, i) => tl.fromTo(p, { opacity: 0, x: p.className === 'you' ? 12 : -12 }, { opacity: 1, x: 0, duration: 1.8, ease: 'power2.out' }, 31.8 + i * 2))
    step('tab', 44, 11, 0.92); card('[data-s="3"]', 53.5, 63); step('curia', 64, 11.5, 0.68)
    // 門打開，門裡就是登入；地圖上的線接到欄位
    tl.to(v, { open: 1, duration: 8, ease: 'power2.inOut' }, 74.5).to(v, { sway: 0, duration: 4 }, 74.5).to(c, { ...s.door, duration: 10, ease: 'power2.inOut' }, 75.5)
    tl.fromTo('.login-wrap', { opacity: 0, y: 14 }, { opacity: 1, y: 0, duration: 3, ease: 'power2.out' }, 82.5).to(v, { line: 1, duration: 4.5, ease: 'power1.inOut' }, 84); tl.set({}, {}, 90.5)
    stops = [0, 16, 42, 59, 90.5]
    const btn = $$('.key button'), spans = [[0, 20], [20, 45], [45, 64], [64, 90.5]]
    mark = () => { const t = tl.time(); btn.forEach((b, i) => { const [a, z] = spans[i]; b.style.setProperty('--p', gsap.utils.clamp(0, 1, (t - a) / (z - a))) }) }
    tl.eventCallback('onUpdate', mark); mark()
    st = ScrollTrigger.create({ trigger: '.track', start: 'top top', end: 'bottom bottom', animation: tl, scrub: 0.8, onUpdate: (x) => quick.active || login.setOpen(x.progress > 0.965) })
  }
  $$('.key button').forEach((b) => b.addEventListener('click', () => { const i = +b.dataset.go; if (i === 4) { $('.top-login').click(); return } const o = { y: scrollY }; gsap.to(o, { y: at(stops[i]), duration: 1.6, ease: 'power2.inOut', onUpdate: () => scrollTo(0, o.y) }) }))
  gsap.ticker.add((_, dt) => { if (!document.hidden) draw(dt) })
  addEventListener('pointermove', (e) => { if (e.pointerType === 'mouse') { pointer.on = true; pointer.tx = (e.clientX / W) * 2 - 1; pointer.ty = (e.clientY / H) * 2 - 1 } }, { passive: true })

  if (!q.has('login') && !q.has('error')) { // 開場：地圖先畫好，他走到你面前
    const s0 = S.start - 0.05; m.s = s0
    opening = gsap.timeline().from('.atlas', { opacity: 0, duration: 0.8 }, 0.1).from('.hero', { clipPath: 'inset(100% 0% 0% 0%)', duration: 0.9, ease: 'power3.inOut', clearProps: 'clipPath' }, 0.3).from('.hero > *', { opacity: 0, y: 14, duration: 0.9, stagger: 0.12, ease: 'power3.out' }, 0.8)
    const k = { s: s0 }; gsap.to(k, { s: S.start, duration: 1.9, delay: 0.3, ease: 'power1.out', onUpdate() { if (scrollY < 2 && !quick.active) { m.s = k.s; v.route = k.s * toRoute } else this.kill() } })
  }
  addEventListener('resize', () => {
    if (innerWidth === w0 && isSmall()) return
    quick.rebuild(() => { w0 = innerWidth; const p = st.progress; st.kill(); tl.kill(); gsap.set('.beat, .login-wrap, .lines p', { clearProps: 'all' })
    Object.assign(v, { route: 0, open: 0, wash: 0, sway: 1, line: 0 }); size(); build(); ScrollTrigger.refresh(); scrollTo(0, p * st.end); tl.progress(p) })
  })
  addEventListener('pageshow', (e) => e.persisted && location.reload())
}
