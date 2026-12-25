import gsap from 'gsap'
import { ScrollTrigger } from 'gsap/ScrollTrigger'
import { still, setupLogin, useStatic } from '../shared/entry.js'
import { quickLogin } from '../shared/quick.js'
import { stand, rail } from '../shared/tour.js'
import { HOME_MAP } from '../shared/plan.js'
import { AREAS, tagText } from '../shared/agora-plan.js'

gsap.registerPlugin(ScrollTrigger)
const $ = (s) => document.querySelector(s), $$ = (s) => [...document.querySelectorAll(s)]
const HOME = 'home.html#home', root = document.documentElement, q = new URLSearchParams(location.search), RAD = Math.PI / 180
// 版面由 index.html 的 layout() 決定；side：句點和表單左右並排
const mode = () => root.dataset.mode, phone = () => mode() === 'phone', side = () => mode() === 'desk' || mode() === 'low', coarse = matchMedia('(pointer: coarse)')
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
  tab2: { p: [0.62, 1.08, 1.28], t: [-4.4, 1.46, 1.0], fov: s ? 64 : 54 },
})

let view = null, ID, path = null, S = { start: 0, forum: 0, zeus: 0, tab: 0, end: 1 }, names = {}
// 3D 另外載入：登入表單和文字先可用，畫好了再淡入
const load = async () => {
  if (root.classList.contains('no-gl')) return
  const [m, a] = await Promise.all([import('../shared/veduta.js'), import('../shared/agora.js')]), way = m.routeCurve(ROAD); way.arcLengthDivisions = 600
  await document.fonts.load('20px "Entry Greek"', 'ΑΓΟΡΑ').catch(() => {})
  const made = await m.createVeduta($('#view'), { world: a.AGORA, route: ROAD, guide: 'print', dprMax: side() && !coarse.matches ? 2 : 1.75 })
  const near = (x, y) => { let k = 0, b = 1e9; for (let i = 0; i <= 600; i++) { const p = way.getPointAt(i / 600), d = Math.hypot(p.x - x, p.y - y); if (d < b) { b = d; k = i / 600 } } return k }
  S = { start: near(phone() ? 140 : 150, phone() ? 70 : 79), forum: near(108, 59.4), zeus: near(85, 58.5), tab: near(85.5, 85), end: 1 }
  ID = a.ID; path = way; view = made; names = Object.fromEntries(Object.entries(ID).filter(([k]) => AREAS[k]).map(([k, n]) => [n, k])); root.classList.add('drawn')
}

// H 是畫布的高（手機網址列收起後的高度），SH 是網址列還在時看得到的高度；表單以 SH 排，永遠按得到
let W = innerWidth, H = innerHeight, SH = innerHeight, formTop = 0, heroEnd = 0, talkY = 0, time = 0
const pointer = { x: 0, y: 0, last: -1e9, on: false }, lerp = (a, b, t) => a + (b - a) * t, clamp = (a, b, x) => Math.max(a, Math.min(b, x)), ease = (x) => x * x * (3 - 2 * x)
// 圓點（句點）：follow = 1 時跟著他在地圖上走，0 時停在畫面的 x、y。圓點裡是印好的廣場，外面是黑版上的地圖
const v = { x: 0, y: 0, r: 0, in: 1, follow: 1, roam: 1, hook0: 0, hook1: 1, plate: 1, blank: 0, rim: 0, rimC: 0, out: 0.4, ring: 0, ringR: 0, up: 0, near: 1, plan: 1, sky: 0, quiet: 0, route: 0, pop: 0 }
const c = { px: 0, py: 40, pz: 0.1, tx: 0, ty: 0, tz: 0, fov: 30, ox: 0, oy: 0 }, m = { s: 0, h: 2 }, off = { x: 0, y: 0 }, disc = { x: 0, y: 0, r: 0 }, home = { x: 0, y: 0 }
const over = (d, pitch, ox, oy, yaw = 0, tx = 0, tz = 0) => { const a = yaw * RAD, p = pitch * RAD; return { px: tx + d * Math.cos(p) * Math.sin(a), py: d * Math.sin(p), pz: tz + d * Math.cos(p) * Math.cos(a), tx, ty: 0, tz, fov: 30, ox, oy } }
const dist = (unit) => H / (2 * Math.tan(15 * RAD) * unit) // 一單位（平面圖 10 格）要多少像素 → 鏡頭多遠
const spots = () => { const big = Math.hypot(W, H), R = (x, y, r) => ({ x, y, r })
  if (side()) { const low = mode() === 'low', u = Math.min(W * 0.0275, H * 0.044), r = low ? SH * 0.4 : Math.min(SH * 0.36, W * 0.245), end = R(low ? Math.min(W * 0.045 + r + 8, W * 0.445 - r) : W >= 1280 ? W / 2 - 271 : W * 0.31, SH * (low ? 0.565 : 0.53), r)
    return { unit: u, r0: H * (low ? 0.074 : 0.088), map: over(dist(u), 57, 0.2, -0.23), h: 2.5, a: R(W * 0.72, H * 0.56, H * (low ? 0.32 : 0.26)), b: R(W * 0.72, H * 0.54, H * 0.4), full: R(W * 0.6, H * 0.52, big), end, ring: { x: end.x, y: end.y, w: r * 1.95 }, rim: low ? 6 : 9 } }
  if (phone()) { // 句點放大到超出畫面兩側，像從頁首垂下來的一輪；地圖佔滿寬度，表單接在弧線下面
    const u = W * 0.049, top = 212, rb = Math.min(W * 0.46, 260), ra = W * 0.4, bottom = formTop - 14, w = clamp(W * 0.94, W * 1.16, (bottom - 92) * 1.467), r = w * 0.68
    return { unit: u, r0: Math.min(W * 0.125, H * 0.062), map: over(dist(u), 57, 0.02, -0.34), h: 3.6, a: R(W * 0.5, Math.max(H * 0.6, top + ra), ra), b: R(W * 0.5, Math.max(H * 0.57, top + rb), rb), full: R(W * 0.5, H * 0.6, big), end: R(W * 0.5, bottom - r, r), ring: { x: W * 0.5, y: bottom - 30 - w * 0.295, w }, rim: 6 } }
  const u = W * 0.041, r = Math.min(W * 0.43, (formTop - 84 - 30) / 2), end = R(W * 0.5, 84 + (formTop - 84 - 30) / 2, r)
  return { unit: u, r0: H * 0.065, map: over(dist(u), 57, 0.02, -0.29), h: 2.8, a: R(W * 0.56, H * 0.6, W * 0.33), b: R(W * 0.53, H * 0.555, W * 0.42), full: R(W * 0.5, H * 0.6, big), end, ring: { x: end.x, y: end.y, w: r * 1.95 }, rim: 8 } }
// 句點圈住整張地圖時的鏡頭
const inRing = (pitch = 70) => { const { x, y, w } = spots().ring; return over(dist(w / 22), pitch, x / W - 0.5, 0.5 - y / H + (pitch < 80 ? w * 0.023 / H : 0)) }

const raise = new Array(10).fill(0), at3 = { x: 0, z: 0 }, tag = $('.tagline'); let shown = ''
const draw = (dt = 16) => {
  time += Math.min(dt, 50) / 1000; if (!view) { const p = v.plate < 0.5; root.classList.toggle('lit', p); root.style.setProperty('--fg', p ? '#1F1A16' : '#F3EEE1'); return }
  const U = view.U, g = view.g, s = phone(), M = view.man; let R = v.r * v.in
  view.setCamera(c); const p = path.getPointAt(clamp(0, 1, m.s)); at3.x = (p.x - 110) / 10; at3.z = (p.y - 75) / 10
  // 圓點在哪裡：跟著他，或停在定點；靜止時游標可以把它帶走，放開就回到原位
  const f = view.project(at3.x, m.h * 0.36, at3.z); home.x = lerp(v.x, f.x, v.follow); home.y = lerp(v.y, f.y, v.follow)
  let wx = 0, wy = 0; const live = pointer.on && (v.pop > 0.5 ? pointer.scene : performance.now() - pointer.last < 4000) // 登入畫面：游標停在建築上就一直立著
  if (v.roam > 0) { if (live) { wx = pointer.x - home.x; wy = pointer.y - home.y } else if (!pointer.on && !still && v.in >= 1) { const k = ease(clamp(0, 1, Math.sin(time * 0.42 - 3.2) * 2 - 1)); wx = -W * (s ? 0.36 : 0.27) * k; wy = Math.sin(time * 0.9) * H * 0.02 * k } } // 觸控：句點自己走去看一眼再回來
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
  if (v.quiet > 0 || v.plate < 0.5) U.uClear.value.set(0.5, s ? 0.17 : 0.18, s ? 0.75 * v.quiet : 0.42 * v.quiet, 0.17); else side() ? U.uClear.value.set(0.17, 0.5, 0.36, 0.42) : U.uClear.value.set(0.4, talkY / H, 0.8, 0.2)
  view.render(time)
  // 圓窗碰到左上角的名稱時，頁首就換成紙條，字不會淺色疊淺色
  const paper = v.plate < 0.5, met = !paper && R > Math.hypot(disc.x - (side() || W >= 700 ? 360 : 190), disc.y - 48)
  root.classList.toggle('lit', paper || met); root.classList.toggle('walk', !still && (met || R > W * 0.92 || (s && paper))); root.style.setProperty('--fg', paper || met ? '#1F1A16' : '#F3EEE1')
  // 圓點照到哪一棟，小牌說它登入後是哪一頁
  const hot = live && v.pop < 0.5 && v.roam > 0.5 && Math.hypot(off.x, off.y) > v.r ? names[view.pick(disc.x, disc.y)] || '' : live && v.pop > 0.5 && pointer.scene ? names[view.pick(pointer.x, pointer.y)] || '' : ''
  if (hot !== shown) { shown = hot; if (hot) { const [t, n] = tagText(hot); tag.innerHTML = `<b>${t}</b><span>${n}</span>` } tag.classList.toggle('on', !!hot) }
  if (hot) { const x = v.pop > 0.5 ? pointer.x + 16 : disc.x + R * 0.8, y = v.pop > 0.5 ? pointer.y - 66 : disc.y + R * 0.7; tag.style.transform = `translate(${Math.min(W - tag.offsetWidth - 8, x)}px, ${Math.min(H - 70, y)}px)` }
}
let gaze = 0

// 這一版的地名與說明
const dress = () => { $('#login-title').dataset.latin = 'ΣΤΟΑ ΒΑΣΙΛΕΙΟΣ'; $('.login .sub').remove(); $$('.login .hint').at(-1).textContent = '不開放自行註冊。老師把你加入修課名單後，就能使用。' }

if (still) {
  const paint = () => { layout(); W = innerWidth; H = $('#view').clientHeight || innerHeight; if (!view) return; view.resize(W, H); const p = spots(), s = phone(); Object.assign(v, p.full, { follow: 0, roam: 0, hook0: 1, plate: 0, out: 1, quiet: 1, up: 1, plan: 0, sky: 1, route: S.zeus }); Object.assign(c, stand(views(s).forum, 0, s ? -0.14 : -0.12)); m.s = S.forum; m.h = 0.9; draw(); draw() }
  setupLogin({ home: HOME }); dress(); addEventListener('resize', paint); addEventListener('pageshow', (e) => e.persisted && location.reload()); load().catch(useStatic).then(paint)
} else start()

// 網址列還在時的高度
function probe() { const e = document.createElement('i'); e.style.cssText = 'position:fixed;height:100svh;visibility:hidden'; document.body.append(e); const h = e.offsetHeight; e.remove(); return h || innerHeight }

function start() {
  let tl, st, w0 = innerWidth, h0 = innerHeight, opening = null
  const endState = { follow: 0, roam: 0, hook0: 1, ring: 0, out: 1, up: 0, near: 0, plan: 1, sky: 0, quiet: 0, route: 1 }
  const quick = quickLogin({
    story: () => ({ st, tl }), onOpen: () => opening?.progress(1),
    scene(t) { // 圓點先張開蓋過銅版，鏡頭同時升空，再收成圈住地圖的句點
      const p = spots(), dark = v.plate > 0.5 && v.r < W * 0.9, a = dark ? 0.42 : 0
      t.set(v, { x: disc.x, y: disc.y, follow: 0, roam: 0 }, 0).to(v, { hook0: 1, duration: 0.25, ease: 'power2.in' }, 0).to(v, { out: 1, ring: 0, duration: 0.4 }, 0)
      if (dark) t.to(v, { r: p.full.r, x: p.full.x, y: p.full.y, duration: 0.46, ease: 'power2.in' }, 0)
      t.to(c, { py: Math.max(c.py, 7), duration: 0.3, ease: 'power2.in' }, 0).to(c, { ...inRing(), duration: 0.95, ease: 'power3.out' }, 0.28)
        .to(v, { up: 0, near: 0, plan: 1, sky: 0, quiet: 0, route: 1, duration: 0.55, ease: 'power2.inOut' }, 0.15).to(m, { h: 0, duration: 0.25, ease: 'power2.in' }, 0)
        .set(v, { plate: 0, blank: 1 }, a + 0.05).to(v, { ...p.end, duration: 0.78, ease: 'power3.out' }, a + 0.06).to(v, { rim: p.rim, duration: 0.5 }, a + 0.1)
        .to('.login-wrap', { opacity: 1, x: 0, y: 0, duration: 0.42, ease: 'power2.out' }, a + 0.36).to(v, { pop: 1, duration: 0.01 }, a + 0.9)
    },
  })
  const login = setupLogin({
    home: HOME, quick,
    leave(done) { // 地圖縮到內頁左上的位置，句點落在「我的教室」
      const M = HOME_MAP(), d = dist(M.w / 22), to = over(d, 89.9, (M.x + M.w / 2) / W - 0.5, 0.5 - (M.y + M.w * 75 / 220) / H), [x, y] = AREAS.south.pin, k = M.w / 220, X = M.x + x * k, Y = M.y + y * k, small = W < 768
      gsap.set('.spot', { x: X, y: Y })
      gsap.timeline({ onComplete: done }).to('.login-wrap, .plate', { opacity: 0, duration: 0.35 }, 0.1).set(v, { pop: 0 }, 0.1)
        .to(v, { blank: 0, duration: 0.5 }, 0.45).to(c, { ...to, duration: 1.25, ease: 'power3.inOut' }, 0.45).to(v, { route: 0, duration: 0.6 }, 0.4)
        .to(v, { r: small ? 3 : 7 * k + 0.6, x: X, y: Y, duration: 1.35, ease: 'power3.inOut' }, 0.5).to(v, { rim: small ? 1.2 : 1.6, rimC: 1, duration: 0.9 }, 0.8)
        .to('.spot', { opacity: small ? 0 : 1, duration: 0.25 }, 1.75).to({}, { duration: 0.35 })
    },
  })
  dress()
  const size = () => { layout(); W = innerWidth; H = $('#view').clientHeight || innerHeight; SH = Math.min(innerHeight, probe()); view?.resize(W, H)
    const wrap = $('.login-wrap'); wrap.style.setProperty('--form', 'auto'); formTop = side() ? 0 : Math.round(Math.max(phone() ? 150 : 420, Math.min(SH - wrap.offsetHeight, (phone() ? SH * 0.56 : SH)))); wrap.style.setProperty('--form', `${formTop}px`)
    const p = $('.hero p').getBoundingClientRect(); heroEnd = p.bottom }
  size(); build()

  function build() {
    const p = spots(), s = phone(), V = views(s); Object.assign(c, p.map)
    if (view && !side()) { view.setCamera(c); const q = path.getPointAt(S.start); p.r0 = Math.min(p.r0, (view.project((q.x - 110) / 10, p.h * 0.36, (q.y - 75) / 10).y - heroEnd - 16) / 7.4) } // 問號不壓到標題
    if (!side()) { const y = Math.max(p.b.y - p.b.r * 1.07 - (s ? 14 : 26), s ? 186 : 260); talkY = y - 56; root.style.setProperty('--talk', `${y}px`) } // 對話貼著圓的上緣
    Object.assign(m, { s: S.start, h: p.h }); Object.assign(v, { r: p.r0, x: 0, y: 0, route: S.start })
    // 鏡頭看的地方正好落在圓點中央
    const g = (k, o, dx = 0, dy = 0) => stand(V[k], o.x / W - 0.5 + dx, 0.5 - o.y / H + dy)
    tl = gsap.timeline({ defaults: { ease: 'none' }, paused: true })
    const beat = (el, a, b, y = 18) => { tl.fromTo(el, { opacity: 0, y }, { opacity: 1, y: 0, duration: 1.8, ease: 'power2.out' }, a); if (b) tl.to(el, { opacity: 0, y: -y, duration: 1.3, ease: 'power2.in' }, b) }
    // 他問的時候圈只畫到八成，學生答了才合起來：句點由你畫完
    const ask = (t, r, reply) => tl.set(v, { ringR: r }, t).fromTo(v, { ring: 0 }, { ring: 0.8, duration: 4.5, ease: 'power1.inOut', immediateRender: false }, t).to(v, { ring: 1, duration: 2, ease: 'power2.inOut' }, reply)
    const walk = (k, t, d) => tl.to(m, { s: S[k], duration: d, ease: 'sine.inOut' }, t).to(v, { route: S[k], duration: d, ease: 'sine.inOut' }, t)
    gsap.set('.hero, .cue', { opacity: 1 })
    tl.to('.hero', { opacity: 0, x: -30, duration: 2.6, ease: 'power1.in' }, 0.5).to('.cue', { opacity: 0, duration: 1.2 }, 0.5).to(v, { roam: 0, duration: 2 }, 0.3)
    // 1 問號收成一點，沿著地圖上的路走，經過的建築立起來
    tl.to(v, { hook0: 1, duration: 8, ease: 'power1.inOut' }, 1.5); walk('forum', 6, 11); tl.to(v, { r: p.r0 * 1.55, duration: 9, ease: 'sine.inOut' }, 7)
    const low = side() ? p.map : { ...p.map, oy: s ? -0.12 : -0.13 }; if (!side()) tl.to(c, { oy: low.oy, duration: 10, ease: 'sine.inOut' }, 4) // 直放時標題走了，地圖往上補
    const [y1, a1, y2, a2, y3, a3, y4] = $$('.talk .say'); tl.fromTo('.tag', { opacity: 0 }, { opacity: 1, duration: 1.5 }, 12).to('.tag', { opacity: 0, duration: 1.5 }, 60)
    beat(y1, 11, 17); beat(a1, 18.5, 25)
    // 2 句點落到街上：宙斯柱廊
    const high = stand(side() ? { p: [4.2, 5.0, 3.0], t: [-3.4, 0.6, -1.8], fov: 38 } : { p: [6.2, 6.4, 4.6], t: [-2.2, 0.5, -1.7], fov: 42 }, p.a.x / W - 0.5, 0.5 - p.a.y / H)
    const go = (keys) => { const r = rail(keys); tl.to(c, r.vars, r.at) }
    go([[18, low], [23.5, high], [27, g('near', p.a)], [31, g('zeus', p.a)], [37, g('zeus2', p.a)], [40, g('pass', p.b)], [43, g('round', p.b)], [47, g('tab', p.b, 0.03)], [58, g('tab2', p.b, 0.03)]])
    tl.set(v, { x: p.a.x, y: p.a.y }, 17.9).to(v, { follow: 0, duration: 6, ease: 'sine.inOut' }, 23).to(v, { r: p.a.r, duration: 8, ease: 'power2.inOut' }, 19).to(m, { h: 0.86, duration: 7, ease: 'power2.out' }, 18)
      .to(v, { up: 1, plan: 0, duration: 7, ease: 'sine.inOut' }, 19.5).to(v, { sky: 1, duration: 4 }, 25).to(v, { out: 0.3, duration: 6 }, 20).to(v, { out: 0.42, duration: 6 }, 27)
    side() ? walk('zeus', 21, 9) : walk('zeus', 18.5, 8.5); beat(y2, 26.5, 32.5)
    // 3 跟著他到檔案館：問一次畫一圈，答一次長一圈
    beat(a2, 34, 40); ask(34, p.a.r * 1.14, 41.5); tl.to(v, { ringR: p.b.r * 1.07, duration: 6, ease: 'power2.inOut' }, 40).to(v, { ring: 0, duration: 1.2, ease: 'power1.in' }, 46.6); walk('tab', 37, 10.5); tl.to(v, { x: p.b.x, y: p.b.y, r: p.b.r, duration: 6, ease: 'power2.inOut' }, 40).to(v, { out: 0.62, duration: 6 }, 40)
    beat(y3, 41.5, 47.5); beat(a3, 49, 55); ask(49, p.b.r * 1.07, 56.5); beat(y4, 56.5, 61.5)
    // 4 句點張開，升到空中：整座廣場都立起來了
    tl.to(v, { ring: 0, duration: 1 }, 60).to(v, { ...p.full, duration: 8, ease: 'power2.in' }, 58.5).to(v, { out: 1, duration: 6 }, 59)
    const sky = side() ? over(26, 47, 0, -0.1, 24, 0.2, 0) : over(s ? 40 : 34, 50, 0, -0.07, s ? 62 : 48, -0.6, 0) // 直放時轉個方向，長邊順著畫面
    go([[58, g('tab2', p.b, 0.03)], [62, stand({ p: [1.1, 3.4, 1.8], t: [-4.6, 1.2, 0.4], fov: 48 }, p.full.x / W - 0.5, 0.5 - p.full.y / H)], [66, stand({ p: [3.2, 8.5, 5.4], t: [-2.2, 0.6, -0.8], fov: 38 }, 0.04, -0.04)], [71, sky], [77.5, { ...sky, px: sky.px * 0.94 }]])
    tl.set(v, { plate: 0, blank: 1 }, 67).to(v, { sky: 0, duration: 3 }, 62).to(m, { s: S.end, h: 0, duration: 4, ease: 'sine.in' }, 62).to(v, { route: 1, duration: 9, ease: 'sine.inOut' }, 60)
    // 紙條由中間展開、收起，建築的線不會透進字裡
    tl.set('.full', { opacity: 1 }, 68).fromTo('.full h2', { clipPath: 'inset(0% 50% 0% 50%)' }, { clipPath: 'inset(0% 0% 0% 0%)', duration: 2, ease: 'power2.out' }, 68).to('.full h2', { clipPath: 'inset(0% 50% 0% 50%)', duration: 1.4, ease: 'power2.in' }, 76).set('.full', { opacity: 0 }, 77.4)
    // 5 廣場壓平成地圖，句點圈住它，表單在旁邊淡入
    go([[77.5, { ...sky, px: sky.px * 0.94 }], [87, inRing()]]); tl.to(v, { up: 0, near: 0, duration: 7, ease: 'power2.inOut' }, 78.5).to(v, { plan: 1, duration: 5 }, 80)
      .to(v, { ...p.end, duration: 9.5, ease: 'power3.inOut' }, 77.5).to(v, { rim: p.rim, duration: 5, ease: 'power2.out' }, 83)
    tl.fromTo('.login-wrap', { opacity: 0, x: side() ? 28 : 0, y: side() ? 0 : 24 }, { opacity: 1, x: 0, y: 0, duration: 3.4, ease: 'power2.out' }, 85.5).set(v, { pop: 1 }, 88) /* 表單能用時（0.945），地圖也能指 */; tl.set({}, {}, 94)
    st = ScrollTrigger.create({ trigger: '.track', start: 'top top', end: 'bottom bottom', animation: tl, scrub: 0.8, onUpdate: (x) => quick.active || (x.progress < 0.945 && $('.login').contains(document.activeElement) && x.progress > 0.8) || login.setOpen(x.progress > 0.945) })
  }
  // 停在登入、畫面沒有變化時就不重畫，手機不會一直發熱
  let was = '', calm = 0
  gsap.ticker.add((_, dt) => {
    if (document.hidden) return
    if (v.pop > 0.5) { const now = `${Object.values(v)}|${Object.values(c)}|${m.h}|${W},${H}|${pointer.on && pointer.scene ? `${pointer.x},${pointer.y}` : ''}|${!!view}`; calm = now === was ? calm + 1 : 0; was = now; if (calm > 60) return } else calm = 0
    draw(dt)
  })
  // 顯示卡中斷：1.5 秒內沒恢復，正在登入就只留表單，看故事就換成靜態版
  let gone = 0
  $('#view').addEventListener('webglcontextlost', () => { gone = setTimeout(plain, 1500) })
  $('#view').addEventListener('webglcontextrestored', () => { clearTimeout(gone); was = ''; root.classList.add('drawn') })
  function plain() { if (quick.active || !$('.login-wrap').inert) { root.classList.remove('drawn'); return } q.set('nogl', ''); location.replace(`?${q}`) }
  addEventListener('pointermove', (e) => { if (e.pointerType === 'mouse') { const over = e.target.closest?.('.top, .login'); Object.assign(pointer, { on: true, x: e.clientX, y: e.clientY, scene: !over, last: over ? -1e9 : performance.now() }) } }, { passive: true })
  // 觸控：點一下或左右拖，句點就過去看一眼；上下滑還是捲動（style.css 的 touch-action: pan-y）
  const touch = (e, stay) => { Object.assign(pointer, { on: true, x: e.clientX, y: e.clientY, scene: true, last: performance.now() }); clearTimeout(pointer.t); pointer.t = setTimeout(() => { pointer.on = false }, stay) }
  let drag = null
  const idle = (e) => e.pointerType === 'mouse' || e.target.closest?.('.top, .login') || (v.roam < 0.5 && v.pop < 0.5)
  addEventListener('pointerdown', (e) => { drag = idle(e) || e.clientX < 24 || e.clientX > W - 24 ? null : { x: e.clientX, y: e.clientY, go: false } })
  addEventListener('pointermove', (e) => { if (!drag || e.pointerType === 'mouse') return; if (drag.go || Math.abs(e.clientX - drag.x) > 10) { drag.go = true; touch(e, 3000) } }, { passive: true })
  addEventListener('pointercancel', () => { drag = null })
  addEventListener('click', (e) => { if (!idle(e)) touch(e, 3600) })
  document.addEventListener('pointerleave', () => { pointer.last = -1e9; pointer.scene = false })
  addEventListener('scroll', () => { if (scrollY > 4 && st.progress < 0.95) pointer.last = -1e9 }, { passive: true })

  const remake = (scroll) => quick.rebuild(() => { w0 = innerWidth; h0 = innerHeight; const p = st.progress; st.kill(); tl.kill(); gsap.set('.beat, .full h2, .login-wrap', { clearProps: 'all' })
    Object.assign(v, { in: 1, follow: 1, roam: 1, hook0: 0, hook1: 1, plate: 1, blank: 0, rim: 0, rimC: 0, out: 0.4, ring: 0, up: 0, near: 1, plan: 1, sky: 0, quiet: 0, pop: 0 }); size(); build(); ScrollTrigger.refresh(); if (scroll) scrollTo(0, p * st.end); tl.progress(p) })
  const direct = q.has('login') || q.has('error')
  if (!direct) gsap.from('.hero > *', { opacity: 0, y: 16, duration: 1.1, stagger: 0.16, ease: 'power3.out', delay: 0.1 })
  load().then(() => {
    remake(false); if (direct || quick.active || scrollY > 4) return
    // 開場：一筆寫出問號，最後點上那一點
    Object.assign(v, { hook1: 0, in: 0 }); time = 0
    opening = gsap.timeline().to(v, { hook1: 1, duration: 1.7, ease: 'power2.inOut' }, 0.1).to(v, { in: 1, duration: 0.7, ease: 'back.out(1.9)' }, 1.6)
    addEventListener('scroll', () => opening.progress() < 1 && !quick.active && gsap.to(opening, { progress: 1, duration: 0.35 }), { once: true, passive: true })
  }).catch((e) => { // 3D 開不起來：表單照常可用；還在看故事就換成排好版的靜態版
    console.warn('3D 載入失敗', e); plain()
  })
  addEventListener('resize', () => {
    if (innerWidth === w0 && coarse.matches && (Math.abs(innerHeight - h0) < h0 * 0.25 || document.activeElement?.matches('input'))) return // 手機網址列收合、鍵盤打開，都不重排
    remake(true)
  })
  addEventListener('pageshow', (e) => e.persisted && location.reload())
}
