import gsap from 'gsap'
import { ScrollTrigger } from 'gsap/ScrollTrigger'
import { still, isSmall, setupLogin, useStatic } from '../shared/entry.js'
import { quickLogin } from '../shared/quick.js'
import { stand, rail } from '../shared/tour.js'
import { HOME_MAP } from '../shared/plan.js'
import { AREAS, tagText } from '../shared/agora-plan.js'
import { fieldLine } from '../shared/line.js'

gsap.registerPlugin(ScrollTrigger)
const $ = (s) => document.querySelector(s), $$ = (s) => [...document.querySelectorAll(s)]
const HOME = 'home.html#home', root = document.documentElement, q = new URLSearchParams(location.search), RAD = Math.PI / 180
// 他從泛雅典娜大道走進來 → 宙斯柱廊 → 檔案館 → 往北到王者柱廊
const ROAD = [[178, 109], [164, 94], [150, 79], [137, 67.5], [122, 61], [104, 59], [92, 57.5], [85, 58.5], [82.5, 66], [83, 76], [85.5, 85], [92.5, 80], [95, 66], [92, 48], [86, 32], [80, 19]]
/** 鏡位：從東邊往西看，和建築的正面相對 */
const views = (s) => ({
  forum: { p: [4.9, 1.75, 1.5], t: [-4.4, 1.5, -1.6], fov: s ? 52 : 40 },
  near: { p: [3.0, 1.55, 0.7], t: [-4.4, 1.35, -2.2], fov: s ? 56 : 42 },
  zeus: { p: [1.15, 1.2, 0.15], t: [s ? -3.6 : -4.3, 1.12, -2.45], fov: s ? 62 : 47 },
  zeus2: { p: [0.95, 1.16, 0], t: [s ? -3.6 : -4.3, 1.1, -2.5], fov: s ? 62 : 47 },
  pass: { p: [0.95, 1.12, 0.55], t: [-4.3, 1.2, -0.9], fov: s ? 60 : 48 },
  round: { p: [0.85, 1.1, 1.0], t: [-4.3, 1.3, 0.3], fov: s ? 62 : 52 },
  tab: { p: [0.75, 1.1, 1.3], t: [-4.4, 1.42, 1.0], fov: s ? 64 : 54 },
  tab2: { p: [0.45, 1.08, 1.28], t: [-4.4, 1.46, 1.0], fov: s ? 64 : 54 },
})

let view = null, ID, path = null, S = {}
try { if (!root.classList.contains('no-gl')) { const [m, a] = await Promise.all([import('../shared/veduta.js'), import('../shared/agora.js')]); ({ ID } = a); path = m.routeCurve(ROAD); path.arcLengthDivisions = 600; await document.fonts.load('20px "Entry Greek"', 'ΑΓΟΡΑ').catch(() => {}); view = await m.createVeduta($('#view'), { world: a.AGORA, route: ROAD, guide: 'print', dprMax: isSmall() ? 1.75 : 2 }) } } catch (e) { view = null; useStatic(e) }
if (path) { const near = (x, y) => { let k = 0, b = 1e9; for (let i = 0; i <= 600; i++) { const p = path.getPointAt(i / 600), d = Math.hypot(p.x - x, p.y - y); if (d < b) { b = d; k = i / 600 } } return k }
  S = { start: near(isSmall() ? 140 : 150, isSmall() ? 70 : 79), forum: near(108, 59.4), zeus: near(85, 58.5), tab: near(85.5, 85), end: 1 } }

let W = innerWidth, H = innerHeight, time = 0
const pointer = { x: 0, y: 0, last: -1e9, on: false }, lerp = (a, b, t) => a + (b - a) * t, clamp = (a, b, x) => Math.max(a, Math.min(b, x)), ease = (x) => x * x * (3 - 2 * x)
// 圓點（句點）：follow = 1 時跟著他在地圖上走，0 時停在畫面的 x、y。圓點裡是印好的廣場，外面是黑版上的地圖
const v = { x: 0, y: 0, r: 0, in: 1, follow: 1, roam: 1, hook0: 0, hook1: 1, plate: 1, blank: 0, rim: 0, rimC: 0, out: 0.4, ring: 0, ringR: 0, up: 0, near: 1, plan: 1, sky: 0, quiet: 0, route: 0, line: 0, pop: 0 }
const c = { px: 0, py: 40, pz: 0.1, tx: 0, ty: 0, tz: 0, fov: 30, ox: 0, oy: 0 }, m = { s: 0, h: 2 }, off = { x: 0, y: 0 }, disc = { x: 0, y: 0, r: 0 }, home = { x: 0, y: 0 }
const wide = () => W >= 1040
const over = (d, pitch, ox, oy, yaw = 0, tx = 0, tz = 0) => { const a = yaw * RAD, p = pitch * RAD; return { px: tx + d * Math.cos(p) * Math.sin(a), py: d * Math.sin(p), pz: tz + d * Math.cos(p) * Math.cos(a), tx, ty: 0, tz, fov: 30, ox, oy } }
const dist = (unit) => H / (2 * Math.tan(15 * RAD) * unit) // 一單位（平面圖 10 格）要多少像素 → 鏡頭多遠
const spots = () => { const s = isSmall(), big = Math.hypot(W, H)
  if (wide()) { const u = Math.min(W * 0.0275, H * 0.044), r = Math.min(H * 0.36, W * 0.245); return { unit: u, r0: H * 0.088, map: over(dist(u), 57, 0.2, -0.23), h: 2.5, a: { x: W * 0.72, y: H * 0.56, r: H * 0.26 }, b: { x: W * 0.72, y: H * 0.54, r: H * 0.4 }, full: { x: W * 0.6, y: H * 0.52, r: big }, end: { x: W * 0.31, y: H * 0.53, r } } }
  if (s) { const u = W * 0.049; return { unit: u, r0: Math.min(W * 0.125, H * 0.062), map: over(dist(u), 57, 0.02, -0.34), h: 3.6, a: { x: W * 0.5, y: H * 0.66, r: W * 0.36 }, b: { x: W * 0.5, y: H * 0.62, r: W * 0.46 }, full: { x: W * 0.5, y: H * 0.6, r: big }, end: { x: W * 0.5, y: H * 0.205, r: Math.min(H * 0.115, W * 0.3) } } }
  const u = W * 0.04; return { unit: u, r0: H * 0.065, map: over(dist(u), 57, 0.02, -0.3), h: 2.8, a: { x: W * 0.64, y: H * 0.66, r: W * 0.28 }, b: { x: W * 0.6, y: H * 0.62, r: W * 0.38 }, full: { x: W * 0.5, y: H * 0.6, r: big }, end: { x: W * 0.5, y: H * 0.22, r: H * 0.135 } } }
// 句點圈住整張地圖時的鏡頭
const inRing = (pitch = 70) => { const e = spots().end; return over(dist(e.r * 2 / 20.6), pitch, e.x / W - 0.5, 0.5 - e.y / H + (pitch < 80 ? e.r * 0.05 / H : 0)) }

const names = ID ? Object.fromEntries(Object.entries(ID).filter(([k]) => AREAS[k]).map(([k, n]) => [n, k])) : {}, raise = new Array(10).fill(0), at3 = { x: 0, z: 0 }, tag = $('.tagline'); let shown = ''
const draw = (dt = 16) => {
  time += Math.min(dt, 50) / 1000; if (!view) return
  const U = view.U, g = view.g, s = isSmall(), M = view.man; let R = v.r * v.in
  view.setCamera(c); const p = path.getPointAt(clamp(0, 1, m.s)); at3.x = (p.x - 110) / 10; at3.z = (p.y - 75) / 10
  // 圓點在哪裡：跟著他，或停在定點；靜止時游標可以把它帶走，放開就回到原位
  const f = view.project(at3.x, m.h * 0.36, at3.z); home.x = lerp(v.x, f.x, v.follow); home.y = lerp(v.y, f.y, v.follow)
  let wx = 0, wy = 0; const live = pointer.on && performance.now() - pointer.last < 4000
  if (v.roam > 0) { if (live) { wx = pointer.x - home.x; wy = pointer.y - home.y } else if (!pointer.on && !still && v.in >= 1) { const k = ease(clamp(0, 1, Math.sin(time * 0.55 - 1.9) * 1.6)); wx = -W * (s ? 0.42 : 0.27) * k; wy = Math.sin(time * 0.9) * H * 0.02 * k } } // 觸控：句點自己走去看一眼再回來
  off.x += (wx * v.roam - off.x) * 0.085; off.y += (wy * v.roam - off.y) * 0.085
  disc.x = home.x + off.x; disc.y = home.y + off.y
  R *= 1 + 0.5 * clamp(0, 1, Math.hypot(off.x, off.y) / (v.r * 2) - 0.4) * v.roam; disc.r = R // 離開問號去探路時，圓窗大一點
  U.uDisc.value.set(disc.x, disc.y, R, 1); const hr = v.r / 0.5; U.uHook.value.set(home.x, home.y - hr * 2.42, hr, 0.27); U.uTrim.value.set(v.hook0, v.hook1)
  // 離圓點近的建築立起來；已經回答過的留著。登入時改成跟著游標
  const lens = v.pop > 0 ? (live ? view.ground(pointer.x, pointer.y) : null) : view.ground(disc.x, disc.y), rw = v.pop > 0 ? 1.1 : R / spots().unit
  for (let i = 1; i < 9; i++) { let k = 0; if (i !== ID.city && lens) { const b = view.boxes[i], d = Math.hypot(Math.max(b.min.x - lens.x, 0, lens.x - b.max.x), Math.max(b.min.z - lens.z, 0, lens.z - b.max.z)); k = 1 - ease(clamp(0, 1, (d - rw * 0.25) / (rw * 0.8 + 0.3))) } k *= Math.max(v.near, v.pop * 0.8)
    raise[i] += (k - raise[i]) * 0.13; view.rise[i] = Math.max(v.up, raise[i]) }
  if (M) { const cam = view.camera.position, face = Math.atan2(cam.x - at3.x, cam.z - at3.z), look = pointer.on ? clamp(-0.7, 0.7, (pointer.x - f.x) / W * 1.8) : Math.sin(time * 0.5) * 0.05; gaze += (look - gaze) * 0.08; Object.assign(M, { x: at3.x, z: at3.z, h: m.h, ry: face - 0.05 + gaze, rz: Math.sin(time * 0.9) * 0.012, on: m.h > 0.01 ? 1 : 0 }) }
  U.uRing.value.set(v.ringR, v.ring); U.uPlate.value = v.plate; U.uBlank.value = v.blank; U.uRim.value = v.rim; U.uRimC.value = v.rimC; U.uOut.value = v.out; U.uManLit.value = 1; U.uSky.value = v.sky
  U.uPitch.value = s ? 4.4 : Math.max(4.4, Math.min(5.6, W / 300)); U.uInkW.value = s ? 0.9 : 1; U.uRoute.value = v.route; U.uRouteOn.value = 1; U.uSolid.value = v.plan; U.uPart.value = g.uPart.value = 1
  g.uPlan.value = v.plan; g.uShOn.value = 1 - v.plan
  U.uQuiet.value = 1; U.uHush.value = v.plate > 0.5 ? 0.9 : 0; U.uFar.value = 1 - 0.85 * v.plan
  if (v.quiet > 0 || v.plate < 0.5) U.uClear.value.set(0.5, s ? 0.17 : 0.18, s ? 0.75 * v.quiet : 0.42 * v.quiet, 0.17); else wide() ? U.uClear.value.set(0.17, 0.5, 0.36, 0.42) : U.uClear.value.set(0.4, 0.2, 0.8, 0.22)
  view.render(time)
  root.classList.toggle('lit', v.plate < 0.5 || R > W); root.classList.toggle('walk', !still && R > W * 0.92); root.style.setProperty('--fg', v.plate < 0.5 || R > W * 0.92 ? '#1F1A16' : '#F3EEE1')
  // 圓點照到哪一棟，小牌說它登入後是哪一頁
  const hot = live && v.pop < 0.5 && v.roam > 0.5 && Math.hypot(off.x, off.y) > v.r ? names[view.pick(disc.x, disc.y)] || '' : live && v.pop > 0.5 && pointer.scene ? names[view.pick(pointer.x, pointer.y)] || '' : ''
  if (hot !== shown) { shown = hot; if (hot) { const [t, n] = tagText(hot); tag.innerHTML = `<b>${t}</b><span>${n}</span>` } tag.classList.toggle('on', !!hot) }
  if (hot) { const x = v.pop > 0.5 ? pointer.x + 16 : disc.x + R * 0.8, y = v.pop > 0.5 ? pointer.y - 66 : disc.y + R * 0.7; tag.style.transform = `translate(${Math.min(W - tag.offsetWidth - 8, x)}px, ${Math.min(H - 70, y)}px)` }
  if (!still) chalk(v.line)
}
let gaze = 0
const chalk = fieldLine($('#line'), { side: () => (wide() ? 'left' : 'right'), start: () => { // 從句點的邊上離開
  const f = $('.field .rule').getBoundingClientRect(), a = wide() ? 0.16 : 0.5, x = v.x + v.r * Math.cos(a), y = v.y + v.r * Math.sin(a); return wide() ? [[x, y], [lerp(x, f.x, 0.38), y + 12]] : [[x, y], [x + (W - x) * 0.45, y + 18]] } })

if (still) {
  const paint = () => { W = innerWidth; H = innerHeight; if (!view) return; view.resize(W, H); const p = spots(), s = isSmall(); Object.assign(v, p.full, { follow: 0, roam: 0, hook0: 1, plate: 0, out: 1, quiet: 1, up: 1, plan: 0, sky: 1, route: S.zeus }); Object.assign(c, stand(views(s).forum, 0, s ? -0.14 : -0.12)); m.s = S.forum; m.h = 0.9; draw(); draw() }
  paint(); addEventListener('resize', paint); setupLogin({ home: HOME }); $('#login-title').dataset.latin = 'ΣΤΟΑ ΒΑΣΙΛΕΙΟΣ'
} else start()

function start() {
  let tl, st, w0 = innerWidth, opening = null
  const endState = { follow: 0, roam: 0, hook0: 1, ring: 0, out: 1, up: 0, near: 0, plan: 1, sky: 0, quiet: 0, route: 1 }
  const quick = quickLogin({
    story: () => ({ st, tl }), onOpen: () => opening?.progress(1),
    scene(t) { // 圓點先張開蓋過銅版，鏡頭同時升空，再收成圈住地圖的句點
      const p = spots(), dark = v.plate > 0.5 && v.r < W * 0.9, a = dark ? 0.42 : 0
      t.set(v, { x: disc.x, y: disc.y, follow: 0, roam: 0 }, 0).to(v, { hook0: 1, duration: 0.25, ease: 'power2.in' }, 0).to(v, { out: 1, ring: 0, duration: 0.4 }, 0)
      if (dark) t.to(v, { r: p.full.r, x: p.full.x, y: p.full.y, duration: 0.46, ease: 'power2.in' }, 0)
      t.to(c, { py: Math.max(c.py, 7), duration: 0.3, ease: 'power2.in' }, 0).to(c, { ...inRing(), duration: 0.95, ease: 'power3.out' }, 0.28)
        .to(v, { up: 0, near: 0, plan: 1, sky: 0, quiet: 0, route: 1, duration: 0.55, ease: 'power2.inOut' }, 0.15).to(m, { h: 0, duration: 0.25, ease: 'power2.in' }, 0)
        .set(v, { plate: 0, blank: 1 }, a + 0.05).to(v, { ...p.end, duration: 0.78, ease: 'power3.out' }, a + 0.06).to(v, { rim: isSmall() ? 5 : 9, duration: 0.5 }, a + 0.1)
        .to('.login-wrap', { opacity: 1, x: 0, y: 0, duration: 0.42, ease: 'power2.out' }, a + 0.36).to(v, { line: 1, duration: 0.5, ease: 'power2.inOut' }, a + 0.42).to(v, { pop: 1, duration: 0.01 }, a + 0.9)
    },
  })
  const login = setupLogin({
    home: HOME, quick,
    leave(done) { // 地圖縮到內頁左上的位置，句點落在「我的教室」
      const M = HOME_MAP(), d = dist(M.w / 22), to = over(d, 89.9, (M.x + M.w / 2) / W - 0.5, 0.5 - (M.y + M.w * 75 / 220) / H), [x, y] = AREAS.south.pin, k = M.w / 220, X = M.x + x * k, Y = M.y + y * k, small = isSmall()
      gsap.set('.spot', { x: X, y: Y })
      gsap.timeline({ onComplete: done }).to(v, { line: 0, duration: 0.55, ease: 'power2.inOut' }, 0).to('.login-wrap, .plate', { opacity: 0, duration: 0.35 }, 0.1).set(v, { pop: 0 }, 0.1)
        .to(v, { blank: 0, duration: 0.5 }, 0.45).to(c, { ...to, duration: 1.25, ease: 'power3.inOut' }, 0.45).to(v, { route: 0, duration: 0.6 }, 0.4)
        .to(v, { r: small ? 3 : 7 * k + 0.6, x: X, y: Y, duration: 1.35, ease: 'power3.inOut' }, 0.5).to(v, { rim: small ? 1.2 : 1.6, rimC: 1, duration: 0.9 }, 0.8)
        .to('.spot', { opacity: small ? 0 : 1, duration: 0.25 }, 1.75).to({}, { duration: 0.35 })
    },
  })
  $('#login-title').dataset.latin = 'ΣΤΟΑ ΒΑΣΙΛΕΙΟΣ'
  const size = () => { W = innerWidth; H = innerHeight; view?.resize(W, H) }
  size(); build()

  function build() {
    const p = spots(), s = isSmall(), V = views(s); Object.assign(c, p.map); Object.assign(m, { s: S.start, h: p.h }); Object.assign(v, { r: p.r0, x: 0, y: 0, route: S.start })
    // 鏡頭看的地方正好落在圓點中央
    const g = (k, o, dx = 0, dy = 0) => stand(V[k], o.x / W - 0.5 + dx, 0.5 - o.y / H + dy)
    tl = gsap.timeline({ defaults: { ease: 'none' }, paused: true })
    const beat = (el, a, b, y = 18) => { tl.fromTo(el, { opacity: 0, y }, { opacity: 1, y: 0, duration: 1.8, ease: 'power2.out' }, a); if (b) tl.to(el, { opacity: 0, y: -y, duration: 1.3, ease: 'power2.in' }, b) }
    const ask = (t, r) => tl.set(v, { ringR: r }, t).fromTo(v, { ring: 0 }, { ring: 1, duration: 4.5, ease: 'power1.inOut', immediateRender: false }, t)
    const walk = (k, t, d) => tl.to(m, { s: S[k], duration: d, ease: 'sine.inOut' }, t).to(v, { route: S[k], duration: d, ease: 'sine.inOut' }, t)
    gsap.set('.hero, .cue', { opacity: 1 })
    tl.to('.hero', { opacity: 0, x: -30, duration: 2.6, ease: 'power1.in' }, 0.5).to('.cue', { opacity: 0, duration: 1.2 }, 0.5).to(v, { roam: 0, duration: 2 }, 0.3)
    // 1 問號收成一點，沿著地圖上的路走，經過的建築立起來
    tl.to(v, { hook0: 1, duration: 8, ease: 'power1.inOut' }, 1.5); walk('forum', 6, 11); tl.to(v, { r: p.r0 * 1.55, duration: 9, ease: 'sine.inOut' }, 7)
    const [y1, a1, y2, a2, y3, a3, y4] = $$('.talk .say'); tl.fromTo('.tag', { opacity: 0 }, { opacity: 1, duration: 1.5 }, 12).to('.tag', { opacity: 0, duration: 1.5 }, 60)
    beat(y1, 11, 17); beat(a1, 18.5, 25)
    // 2 句點落到街上：宙斯柱廊
    const high = stand({ p: [4.2, 5.0, 3.0], t: [-3.4, 0.6, -1.8], fov: 38 }, p.a.x / W - 0.5, 0.5 - p.a.y / H)
    const go = (keys) => { const r = rail(keys); tl.to(c, r.vars, r.at) }
    go([[18, p.map], [23.5, high], [27, g('near', p.a)], [31, g('zeus', p.a)], [37, g('zeus2', p.a)], [40, g('pass', p.b)], [43, g('round', p.b)], [47, g('tab', p.b, 0.03)], [58, g('tab2', p.b, 0.03)]])
    tl.set(v, { x: p.a.x, y: p.a.y }, 17.9).to(v, { follow: 0, duration: 5, ease: 'sine.inOut' }, 18).to(v, { r: p.a.r, duration: 8, ease: 'power2.inOut' }, 19).to(m, { h: 0.86, duration: 7, ease: 'power2.out' }, 18)
      .to(v, { up: 1, plan: 0, duration: 7, ease: 'sine.inOut' }, 19.5).to(v, { sky: 1, duration: 4 }, 25).to(v, { out: 0.3, duration: 6 }, 20).to(v, { out: 0.42, duration: 6 }, 27)
    walk('zeus', 21, 9); beat(y2, 26.5, 32.5)
    // 3 跟著他到檔案館：問一次畫一圈，答一次長一圈
    beat(a2, 34, 40); ask(34, p.a.r * 1.14); walk('tab', 37, 10.5); tl.to(v, { x: p.b.x, y: p.b.y, r: p.b.r, duration: 6, ease: 'power2.inOut' }, 40).to(v, { ring: 0, duration: 0.6 }, 40).to(v, { out: 0.62, duration: 6 }, 40)
    beat(y3, 41.5, 47.5); beat(a3, 49, 55); ask(49, p.b.r * 1.07); beat(y4, 56.5, 61.5)
    // 4 句點張開，升到空中：整座廣場都立起來了
    tl.to(v, { ring: 0, duration: 1 }, 60).to(v, { ...p.full, duration: 8, ease: 'power2.in' }, 58.5).to(v, { out: 1, duration: 6 }, 59)
    const sky = over(s ? 36 : 26, 47, 0, s ? -0.08 : -0.1, 24, s ? -1.5 : 0.2, 0)
    go([[58, g('tab2', p.b, 0.03)], [62, stand({ p: [1.1, 3.4, 1.8], t: [-4.6, 1.2, 0.4], fov: 48 }, p.full.x / W - 0.5, 0.5 - p.full.y / H)], [66, stand({ p: [3.2, 8.5, 5.4], t: [-2.2, 0.6, -0.8], fov: 38 }, 0.04, -0.04)], [71, sky], [77.5, { ...sky, px: sky.px * 0.94 }]])
    tl.set(v, { plate: 0, blank: 1 }, 67).to(v, { sky: 0, duration: 3 }, 62).to(m, { s: S.end, h: 0, duration: 4, ease: 'sine.in' }, 62).to(v, { route: 1, duration: 9, ease: 'sine.inOut' }, 60)
    beat('.full', 68, 76)
    // 5 廣場壓平成地圖，句點圈住它；粉筆線接到登入欄位
    go([[77.5, { ...sky, px: sky.px * 0.94 }], [87, inRing()]]); tl.to(v, { up: 0, near: 0, duration: 7, ease: 'power2.inOut' }, 78.5).to(v, { plan: 1, duration: 5 }, 80)
      .to(v, { ...p.end, duration: 9.5, ease: 'power3.inOut' }, 77.5).to(v, { rim: s ? 5 : 9, duration: 5, ease: 'power2.out' }, 83)
    tl.fromTo('.login-wrap', { opacity: 0, x: s ? 0 : 28, y: s ? 24 : 0 }, { opacity: 1, x: 0, y: 0, duration: 3.4, ease: 'power2.out' }, 85.5).to(v, { line: 1, duration: 4.5, ease: 'power1.inOut' }, 87).to(v, { pop: 1, duration: 0.5 }, 91); tl.set({}, {}, 94)
    st = ScrollTrigger.create({ trigger: '.track', start: 'top top', end: 'bottom bottom', animation: tl, scrub: 0.8, onUpdate: (x) => quick.active || login.setOpen(x.progress > 0.965) })
  }
  gsap.ticker.add((_, dt) => { if (!document.hidden) draw(dt) })
  addEventListener('pointermove', (e) => { if (e.pointerType === 'mouse') { const over = e.target.closest?.('.top, .login'); Object.assign(pointer, { on: true, x: e.clientX, y: e.clientY, scene: !over, last: over ? -1e9 : performance.now() }) } }, { passive: true })
  document.addEventListener('pointerleave', () => { pointer.last = -1e9 })
  addEventListener('scroll', () => { if (scrollY > 4 && st.progress < 0.95) pointer.last = -1e9 }, { passive: true })

  if (!q.has('login') && !q.has('error')) { // 開場：一筆寫出問號，最後點上那一點
    Object.assign(v, { hook1: 0, in: 0 })
    opening = gsap.timeline().to(v, { hook1: 1, duration: 1.7, ease: 'power2.inOut' }, 0.35).to(v, { in: 1, duration: 0.7, ease: 'back.out(1.9)' }, 1.85)
      .from('.hero > *', { opacity: 0, y: 16, duration: 1.1, stagger: 0.16, ease: 'power3.out' }, 0.5).from('.cue span', { opacity: 0, duration: 1 }, 2.4)
    addEventListener('scroll', () => opening.progress() < 1 && !quick.active && gsap.to(opening, { progress: 1, duration: 0.35 }), { once: true, passive: true })
  }
  addEventListener('resize', () => {
    if (innerWidth === w0 && isSmall()) return
    quick.rebuild(() => { w0 = innerWidth; const p = st.progress; st.kill(); tl.kill(); gsap.set('.beat, .login-wrap', { clearProps: 'all' })
    Object.assign(v, { in: 1, follow: 1, roam: 1, hook0: 0, hook1: 1, plate: 1, blank: 0, rim: 0, rimC: 0, out: 0.4, ring: 0, up: 0, near: 1, plan: 1, sky: 0, quiet: 0, line: 0, pop: 0 }); size(); build(); ScrollTrigger.refresh(); scrollTo(0, p * st.end); tl.progress(p) })
  })
  addEventListener('pageshow', (e) => e.persisted && location.reload())
}
