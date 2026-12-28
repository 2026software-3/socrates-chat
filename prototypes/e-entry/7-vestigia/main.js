import gsap from 'gsap'
import { ScrollTrigger } from 'gsap/ScrollTrigger'
import { still, isSmall, setupLogin, useStatic } from '../shared/entry.js'
import { quickLogin } from '../shared/quick.js'
import { LOOP, views, stand, rail } from '../shared/tour.js'
import { lookAround } from '../shared/look.js'

gsap.registerPlugin(ScrollTrigger)
const $ = (s) => document.querySelector(s), $$ = (s) => [...document.querySelectorAll(s)]
const HOME = '../../c-interior/index.html#home'
const root = document.documentElement, RAD = Math.PI / 180
// 路線（平面圖座標）：從灶神殿旁出發，經廣場、講壇，走到檔案館正前方，再到元老院門口。每一段都離建築夠遠，人走得過去
const ROAD = [[181, 65.5], [165, 67.5], [150, 69], ...LOOP, [92, 50.5]]

const q = new URLSearchParams(location.search)
let view = null, ID, path = null, S = {}, L = 1
try { if (!root.classList.contains('no-gl')) { const m = await import('../shared/veduta.js'); ({ ID } = m); path = m.routeCurve(ROAD); path.arcLengthDivisions = 600; await document.fonts.load('20px "Entry Fell SC"').catch(() => {}); view = await m.createVeduta($('#view'), { route: ROAD, reach: ROAD, guide: 'color', dprMax: isSmall() ? 1.75 : 2 }); L = view.reachLength } } catch (e) { view = null; useStatic(e) }
if (path) { const near = (x, y) => { let k = 0, b = 1e9; for (let i = 0; i <= 600; i++) { const p = path.getPointAt(i / 600), d = Math.hypot(p.x - x, p.y - y); if (d < b) { b = d; k = i / 600 } } return k }
  S = { start: near(174, 66), mid: near(150, 69), forum: near(isSmall() ? 107 : 120, 71), rostra: near(74.6, 63.5), corner: near(45.6, 42.6), end: 1 } }

let W = innerWidth, H = innerHeight, time = 0, look = null
const pointer = { x: 0, y: 0, tx: 0, ty: 0 }
const c = { px: 0, py: 40, pz: 0.1, tx: 0, ty: 0, tz: 0, fov: 30, ox: 0, oy: 0 }
// front：刻線畫到哪裡；chalk：紅粉筆打稿到哪裡（都是沿路線的距離）
const v = { front: 0, chalk: 0, plan: 0, poche: 0, solid: 0, sky: 0, route: 0, routeOn: 1, wash: 0, sway: 1, hush: 1, line: 0, lineOn: 1, deep: 0, trace: 0, side: 0 }
const rise = new Array(10).fill(1), intro = { in: 1 }
const m = { x: 0, z: 0, h: 0, s: 0, r: 1 }, at3 = { x: 0, z: 0 }, gait = { x: 0, z: 0, ph: 0, go: 0, ry: 0 }
const where = () => { at3.x = m.x; at3.z = m.z; if (path && m.r > 0) { const p = path.getPointAt(Math.min(1, m.s)); at3.x += ((p.x - 110) / 10 - m.x) * m.r; at3.z += ((p.y - 75) / 10 - m.z) * m.r } }
const walk = (dt) => {
  const M = view.man; if (!M) return; where()
  const dx = at3.x - gait.x, dz = at3.z - gait.z, sp = Math.hypot(dx, dz) / Math.max(m.h, 0.1); gait.x = at3.x; gait.z = at3.z
  gait.go += (Math.min(1, sp * 40) - gait.go) * 0.12; gait.ph += Math.min(sp * 9, 0.45)
  const cam = view.camera.position, face = Math.atan2(cam.x - at3.x, cam.z - at3.z), go = Math.atan2(dx, dz) - face, want = sp > 0.002 && gait.go > 0.4 ? face + Math.max(-2.3, Math.min(2.3, Math.atan2(Math.sin(go), Math.cos(go)))) : face - 0.08 + pointer.x * 0.55
  gait.ry += Math.atan2(Math.sin(want - gait.ry), Math.cos(want - gait.ry)) * 0.14
  Object.assign(M, { x: at3.x, z: at3.z, h: m.h, y: Math.abs(Math.sin(gait.ph)) * 0.035 * m.h * gait.go, ry: gait.ry, rz: Math.sin(gait.ph) * 0.07 * gait.go + Math.sin(time * 0.9) * 0.01 })
}

const wide = () => W >= 1040
// 鏡頭：站在哪裡、看哪裡。每一段直線移動都走在空地上，不穿過建築
const orbit = (o) => { const y = o.yaw * RAD, p = o.pitch * RAD; return { px: o.tx + o.d * Math.cos(p) * Math.sin(y), py: o.ty + o.d * Math.sin(p), pz: o.tz + o.d * Math.cos(p) * Math.cos(y), tx: o.tx, ty: o.ty, tz: o.tz, fov: o.fov, ox: o.ox, oy: o.oy } }
const plan = (d, pitch, ox, oy) => orbit({ tx: 0, ty: 0, tz: 0, d, yaw: 0, pitch, fov: 30, ox, oy })
const shots = () => { const s = isSmall(), tall = !wide()
  const top = 66, room = H * (s ? (H < 720 ? 0.3 : 0.34) : 0.38) - top - 6 // 直式畫面：地圖放在表單上方剩下的高度裡
  const mapD = tall ? Math.max(24.5 * H / W, 15.4 * H / room) / (2 * Math.tan(15 * RAD)) : Math.max(36, 24 * H / (W * 0.56) / (2 * Math.tan(15 * RAD)) * 0.9)
  return {
    hero: s ? orbit({ tx: 6.4, ty: 0.55, tz: -0.75, d: 5.2, yaw: -62, pitch: 3, fov: 40, ox: 0.08, oy: -0.2 }) : orbit({ tx: 6.4, ty: 0.7, tz: -0.7, d: 4.5, yaw: -66, pitch: 3, fov: 40, ox: 0.2, oy: -0.06 }),
    mid: { px: s ? 3.7 : 3.3, py: 1.15, pz: s ? 2.3 : 2.1, tx: s ? 3.8 : 3.0, ty: s ? 0.7 : 0.9, tz: -1.4, fov: s ? 52 : 46, ox: s ? 0 : 0.06, oy: s ? -0.16 : -0.08 },
    forum: s ? orbit({ tx: -4.4, ty: 1.5, tz: -1.2, d: 9.4, yaw: 72, pitch: 1.5, fov: 52, ox: 0, oy: -0.02 }) : orbit({ tx: -4, ty: 1.8, tz: -1.5, d: 10, yaw: 73.5, pitch: 0.8, fov: 42, ox: 0.1, oy: -0.02 }),
    lift: orbit({ tx: -0.4, ty: 0.4, tz: 0.4, d: s ? 44 : 25, yaw: 30, pitch: 47, fov: 30, ox: s ? 0 : 0.12, oy: s ? -0.12 : -0.06 }),
    map: plan(mapD, tall ? 66 : 60, tall ? 0 : -0.2, tall ? 0.5 - (top + room / 2) / H : 0.01),
  } }
const draw = (dt = 16) => {
  time += Math.min(dt, 50) / 1000
  if (!view) return
  pointer.x += (pointer.tx - pointer.x) * 0.05; pointer.y += (pointer.ty - pointer.y) * 0.05
  const U = view.U, g = view.g, a = pointer.x * 1.6 * v.sway * RAD, X = c.px - c.tx, Z = c.pz - c.tz
  view.setCamera({ px: c.tx + X * Math.cos(a) + Z * Math.sin(a), py: c.py + pointer.y * 0.06 * v.sway, pz: c.tz - X * Math.sin(a) + Z * Math.cos(a), tx: c.tx, ty: c.ty, tz: c.tz, fov: c.fov, ox: c.ox, oy: c.oy })
  U.uFront.value = v.front * intro.in + (1 - intro.in) * -2; U.uFrontC.value = v.chalk; U.uL3.value = v.deep; U.uChalk.value = v.trace; U.uSky.value = v.sky; U.uSolid.value = v.solid; U.uRoute.value = v.route; U.uRouteOn.value = v.routeOn; U.uWash.value = v.wash; U.uHush.value = v.hush * 0.9
  U.uPitch.value = isSmall() ? 4.4 : Math.max(4.4, Math.min(5.6, W / 300)); U.uInkW.value = isSmall() ? 0.9 : 1
  isSmall() ? U.uClear.value.set(0.4, 0.19, 0.62, 0.15) : U.uClear.value.set(0.2 + 0.55 * v.side, 0.24, 0.3, 0.19)
  U.uQuiet.value = v.hush; root.classList.toggle('walk', !still && v.hush < 0.5 && v.plan < 0.5)
  g.uPlan.value = v.plan; g.uPoche.value = v.poche; g.uShOn.value = 1 - v.plan
  for (let i = 1; i < 9; i++) view.rise[i] = rise[i]
  walk(dt); look?.step(); view.render(time); if (!still) drawLine()
}

// 粉筆線離開地圖，走到正在填的欄位底下
const pen = $('#line'), px = pen.getContext('2d'); let pts = [], stopsAt = [0.7, 1], reach = { k: 0 }, stamp = ''
function lineTo() { // 由元老院門口往外，繞進帳號欄位，再折回密碼欄位
  const f = $$('.field .rule').map((e) => { let x = 0, y = 0, n = e; while (n && n !== document.body) { x += n.offsetLeft; y += n.offsetTop; n = n.offsetParent } const wrap = $('.login-wrap'); return { x: x, y: y - wrap.scrollTop, w: e.offsetWidth } })
  const a = view.project((ROAD.at(-1)[0] - 110) / 10, 0, (ROAD.at(-1)[1] - 75) / 10), b = view.project(5, 0, -2.35), [p, w] = f
  const P = wide() ? [[a.x, a.y], [(a.x + b.x) / 2, (a.y + b.y) / 2 + 3], [b.x, b.y], [p.x - 70, p.y - 26], [p.x - 8, p.y + 1], [p.x + p.w * 0.5, p.y], [p.x + p.w, p.y], [p.x + p.w + 26, p.y + 22], [w.x + w.w, w.y], [w.x + w.w * 0.5, w.y + 1], [w.x, w.y]]
    : [[a.x, a.y], [(a.x + b.x) / 2, (a.y + b.y) / 2 + 3], [b.x, b.y], [Math.min(W - 16, p.x + p.w + 14), (b.y + p.y) / 2], [p.x + p.w, p.y], [p.x + p.w * 0.5, p.y + 1], [p.x, p.y], [p.x - 16, p.y + 20], [w.x, w.y], [w.x + w.w * 0.5, w.y], [w.x + w.w, w.y]]
  const out = []; const at = (i) => P[Math.max(0, Math.min(P.length - 1, i))]
  for (let i = 0; i < P.length - 1; i++) { const [A, B, C, D] = [at(i - 1), at(i), at(i + 1), at(i + 2)], n = Math.max(4, Math.ceil(Math.hypot(C[0] - B[0], C[1] - B[1]) / 5)), flat = Math.abs(B[1] - C[1]) < 2
    for (let k = 0; k < n; k++) { const t = k / n, z = (j) => 0.5 * (2 * B[j] + (C[j] - A[j]) * t + (2 * A[j] - 5 * B[j] + 4 * C[j] - D[j]) * t * t + (3 * B[j] - A[j] - 3 * C[j] + D[j]) * t * t * t); out.push([z(0), flat ? B[1] + (C[1] - B[1]) * t : z(1)]) } if (i === 5) stopsAt[0] = out.length }
  stopsAt[0] /= out.length; pts = out
}
function drawLine() {
  const d = Math.min(devicePixelRatio, 2); if (pen.width !== Math.round(W * d) || pen.height !== Math.round(H * d)) { pen.width = Math.round(W * d); pen.height = Math.round(H * d) }
  if (v.line <= 0 || v.lineOn <= 0) { if (stamp) { px.setTransform(1, 0, 0, 1, 0, 0); px.clearRect(0, 0, pen.width, pen.height); stamp = '' } return }
  lineTo(); const want = document.activeElement?.id === 'pwd' ? 1 : stopsAt[0]; reach.k += (want - reach.k) * 0.13; if (Math.abs(want - reach.k) < 0.002) reach.k = want
  const k = v.line * reach.k, end = k * (pts.length - 1), key = [end.toFixed(1), v.lineOn.toFixed(2), pts[0].map(Math.round), pts.at(-1).map(Math.round)].join(); if (key === stamp) return; stamp = key
  px.setTransform(d, 0, 0, d, 0, 0); px.clearRect(0, 0, W, H); px.globalAlpha = v.lineOn; px.strokeStyle = '#A9442B'; px.lineCap = 'round'
  for (let i = 0; i < end; i++) { const n = 0.78 + 0.3 * Math.sin(i * 0.9) * Math.sin(i * 0.37), on = i / pts.length; px.lineWidth = (on < 0.34 ? 5 - on * 6 : 3) * n * (isSmall() ? 0.8 : 1); const a = pts[i], b = pts[i + 1]; px.beginPath(); px.moveTo(a[0], a[1]); px.lineTo(b[0], b[1]); px.stroke() }
  px.globalCompositeOperation = 'destination-out'; px.globalAlpha = 0.5; for (let i = 0; i < end; i++) { const r = Math.sin(i * 12.9898) * 43758.5453, u = r - Math.floor(r); if (u > 0.55) px.fillRect(pts[i][0] + u * 4 - 2, pts[i][1] + (u * 37 % 1) * 5 - 2.5, 1.2, 1.2) } px.globalCompositeOperation = 'source-over'
}

if (still) {
  const paint = () => { W = innerWidth; H = innerHeight; if (!view) return; view.resize(W, H); const s = shots(), sm = isSmall(); Object.assign(m, { r: 0 }, sm ? { x: -2.2, z: -1, h: 0.95 } : { x: -0.6, z: -1.2, h: 1.1 }); Object.assign(c, s.forum, sm ? { oy: -0.17 } : { ox: 0, oy: -0.2 }); Object.assign(v, { front: S.forum * L + 7.2, chalk: S.forum * L + 11, route: S.forum, hush: 1, deep: 1 }); view.U.uClear.value.set(0.5, 0.2, 0.5, 0.2); draw(); gait.ry = Math.atan2(view.camera.position.x - at3.x, view.camera.position.z - at3.z); draw(); draw() }
  paint(); addEventListener('resize', paint); setupLogin({ home: HOME }); $('#login-title').dataset.latin = 'Cvria'
} else start()

function start() {
  let tl, st, w0 = innerWidth, opening = null
  const END = L + 14, piece = () => ({ x: 5.2, z: 1.7, h: isSmall() ? 4.6 : 3.8 })
  const toMap = { plan: 1, poche: 1, solid: 1, sky: 0, deep: 1, trace: 0, side: 0, front: END, chalk: 0, route: 1, hush: 0, sway: 0 }
  const quick = quickLogin({
    story: () => ({ st, tl }), onOpen: () => opening?.progress(1),
    scene(t) { // 直接升空：廣場壓平成地圖，粉筆線從地圖走到帳號欄位
      const s = shots(), D = 1.05
      t.to(c, { py: Math.max(c.py, 6), duration: 0.3, ease: 'power2.in' }, 0) // 先往上，不穿過建築
        .to(c, { ...s.map, duration: D - 0.3, ease: 'power3.out' }, 0.3)
        .to(v, { ...toMap, duration: 0.7 }, 0.1).to(rise, { 1: 0, 2: 0, 3: 0, 4: 0, 5: 0, 6: 0, 7: 0, 8: 0, duration: 0.6, ease: 'power2.in' }, 0.1)
        .to(m, { h: 0, duration: 0.2, ease: 'power2.in' }, 0).set(m, { r: 0, x: piece().x, z: piece().z }, 0.21).to(m, { h: piece().h, duration: 0.45, ease: 'back.out(1.5)' }, 0.75)
        .to('.login-wrap', { opacity: 1, x: 0, y: 0, duration: 0.45, ease: 'power2.out' }, 0.6).to(v, { line: 1, duration: 0.62, ease: 'power2.inOut' }, 0.72)
    },
  })
  const login = setupLogin({
    home: HOME, quick,
    leave(done) { // 粉筆線收回，地圖縮到內頁側欄的位置
      const small = isSmall(), pw = small ? 40 : 183, d = 22 * H / (2 * pw * Math.tan(15 * RAD)), cx = small ? 36 : 16 + 91.5, cy = small ? 27 : 74 + 62.4
      gsap.timeline({ onComplete: done })
        .to(v, { line: 0, duration: 0.7, ease: 'power2.inOut' }, 0).to('.login-wrap, .plate', { opacity: 0, duration: 0.4 }, 0.1)
        .to(m, { h: 0, duration: 0.4, ease: 'power2.in' }, 1.1)
        .to(c, { ...plan(d, 89.9, cx / W - 0.5, 0.5 - cy / H), duration: 1.15, ease: 'power3.inOut' }, 1.0).to(v, { routeOn: 0, duration: 0.6 }, 1.5)
    },
  })
  $('#login-title').dataset.latin = 'Cvria'
  if (view) look = lookAround({ view, ID, tag: $('.tagline'), on: () => !quick.active && st.progress < 0.9 && Math.abs(st.getVelocity()) < 400 }) // 停下來時，游標指到哪一棟就描哪一棟
  const size = () => { W = innerWidth; H = innerHeight; view?.resize(W, H) }
  size(); build()

  function build() {
    const s = shots(); Object.assign(c, s.hero); Object.assign(m, { r: 1, s: S.start, h: 1.02 }); Object.assign(v, { front: S.start * L + 2.6, chalk: 0, route: S.start })
    tl = gsap.timeline({ defaults: { ease: 'none' }, paused: true })
    const beat = (el, a, b, y = 18) => { tl.fromTo(el, { opacity: 0, y }, { opacity: 1, y: 0, duration: 1.8, ease: 'power2.out' }, a); if (b) tl.to(el, { opacity: 0, y: -y, duration: 1.3, ease: 'power2.in' }, b) }
    const fly = (k, t, d, ease = 'sine.inOut') => tl.to(c, { ...s[k], duration: d, ease }, t)
    // 他往前走：粉筆線跟在腳邊，廣場在身邊畫出來
    const step = (k, t, d, ahead, h) => { const o = { duration: d, ease: 'sine.inOut' }; tl.to(m, { s: S[k], ...(h ? { h } : {}), ...o }, t).to(v, { route: S[k], ...o }, t).to(v, { front: S[k] * L + ahead, ...o }, t) }
    const ask = (k, t, far) => tl.to(v, { chalk: S[k] * L + far, duration: 4.5, ease: 'power1.out' }, t) // 問題：紅粉筆先打稿
    const cut = (k, t, far) => tl.to(v, { front: S[k] * L + far, duration: 5, ease: 'power1.inOut' }, t) // 回答：才刻下去
    gsap.set('.hero, .cue', { opacity: 1 })
    tl.to('.hero', { opacity: 0, x: -30, duration: 2.6, ease: 'power1.in' }, 0.5).to('.cue', { opacity: 0, duration: 1.2 }, 0.5)
    // 1 走進空白的紙
    fly('mid', 1, 10); step('mid', 1.5, 9, 2.4)
    beat('.blank', 6, 15); tl.to(v, { hush: 0, duration: 3 }, 15.5) // 只有開場的空白處留白，之後建築都完整畫出來
    fly('forum', 11, 11); step('forum', 11, 10.5, 2.2, 1)
    // 2 三次追問，三次畫開
    const [y1, a1, y2, a2, y3, a3, y4] = $$('.talk .say')
    tl.fromTo('.tag', { opacity: 0 }, { opacity: 1, duration: 1.5 }, 20).to('.tag', { opacity: 0, duration: 1.5 }, 76)
    beat(y1, 19, 24); beat(a1, 25.5, 31); ask('forum', 25.5, 11); beat(y2, 32.5, 38.5); cut('forum', 33, 7.2)
    // 鏡頭跟著他走：講壇正面 → 經過胸像 → 檔案館正前方
    { const V = views(isSmall()), o = isSmall() ? [0, -0.06] : [0.1, -0.05], g = (k, x = o[0], y = o[1]) => stand(V[k], x, y); const r = rail([[37.5, s.forum], [42.5, g('near')], [48, g('rostra')], [57, g('rostra2')], [60.5, g('pass')], [64, g('round')], [68, g('tab')], [78.5, g('tab2')]]); tl.to(c, r.vars, r.at) }
    step('rostra', 38.5, 9, 2.4, 0.86)
    beat(a2, 43.5, 50); ask('rostra', 44.5, 11.5); beat(y3, 51.5, 57.5); cut('rostra', 52, 7.2)
    tl.to(v, { side: 1, duration: 4 }, 59).to(v, { side: 0, duration: 3 }, 79); step('corner', 57, 11, 1.4, 0.74)
    beat(a3, 65.5, 71); tl.to(v, { trace: 1, duration: 4 }, 66); beat(y4, 72.5, 78); tl.to(v, { deep: 1, sky: 1, duration: 4.5 }, 73).to(v, { trace: 0, duration: 3 }, 73.5); cut('corner', 73, 9)
    // 3 升空回頭看：走過的路，就是側欄那張圖
    fly('lift', 79, 9, 'power2.inOut'); step('end', 78, 8, 14, 0.9); tl.to(v, { chalk: 0, duration: 3 }, 76)
    beat('.back', 85, 91)
    fly('map', 91, 7, 'power2.inOut'); tl.to(rise, { 1: 0, 2: 0, 3: 0, 4: 0, 5: 0, 6: 0, 7: 0, 8: 0, duration: 5, ease: 'power2.inOut' }, 90.5)
    tl.to(v, { poche: 1, solid: 1, plan: 1, sway: 0, duration: 4 }, 92.5).to(m, { h: 0, duration: 1.6, ease: 'power2.in' }, 88.5).set(m, { r: 0, x: piece().x, z: piece().z }, 90.2).to(m, { h: piece().h, duration: 2.4, ease: 'back.out(1.4)' }, 95.6)
    // 4 線離開地圖，走到登入欄位
    tl.fromTo('.login-wrap', { opacity: 0, x: isSmall() ? 0 : 24, y: isSmall() ? 20 : 0 }, { opacity: 1, x: 0, y: 0, duration: 3, ease: 'power2.out' }, 96.5).to(v, { line: 1, duration: 4.5, ease: 'power1.inOut' }, 97)
    tl.set({}, {}, 103)
    st = ScrollTrigger.create({ trigger: '.track', start: 'top top', end: 'bottom bottom', animation: tl, scrub: 0.8, onUpdate: (x) => quick.active || login.setOpen(x.progress > 0.965) })
  }
  gsap.ticker.add((_, dt) => { if (!document.hidden) draw(dt) })
  addEventListener('pointermove', (e) => { if (e.pointerType === 'mouse') { pointer.tx = (e.clientX / W) * 2 - 1; pointer.ty = (e.clientY / H) * 2 - 1 } }, { passive: true })

  if (!q.has('login') && !q.has('error')) { // 開場：先有人，再有腳邊的幾筆
    intro.in = 0; const h = m.h, k = { h: 0 }
    opening = gsap.timeline().to(intro, { in: 1, duration: 2.6, ease: 'power1.inOut' }, 0.5).from('.hero > *', { opacity: 0, y: 16, duration: 1.1, stagger: 0.16, ease: 'power3.out' }, 0.5).from('.cue span', { opacity: 0, duration: 1 }, 2)
    m.h = 0; gsap.to(k, { h: 1, duration: 0.8, delay: 0.25, ease: 'back.out(1.5)', onUpdate() { if (scrollY < 2 && !quick.active) m.h = h * k.h; else { this.kill(); if (!quick.active) m.h = h } } })
  }
  addEventListener('resize', () => {
    if (innerWidth === w0 && isSmall()) return
    quick.rebuild(() => { w0 = innerWidth; const p = st.progress; st.kill(); tl.kill(); gsap.set('.beat, .login-wrap', { clearProps: 'all' })
    Object.assign(v, { plan: 0, poche: 0, solid: 0, sky: 0, deep: 0, trace: 0, side: 0, routeOn: 1, sway: 1, hush: 1, line: 0, lineOn: 1 }); rise.fill(1); size(); build(); ScrollTrigger.refresh(); scrollTo(0, p * st.end); tl.progress(p) })
  })
  addEventListener('pageshow', (e) => e.persisted && location.reload())
}
