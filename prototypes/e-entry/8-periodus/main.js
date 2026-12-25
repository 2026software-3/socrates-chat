import gsap from 'gsap'
import { ScrollTrigger } from 'gsap/ScrollTrigger'
import { still, isSmall, setupLogin, useStatic } from '../shared/entry.js'
import { quickLogin } from '../shared/quick.js'

gsap.registerPlugin(ScrollTrigger)
const $ = (s) => document.querySelector(s), $$ = (s) => [...document.querySelectorAll(s)]
const HOME = '../../c-interior/index.html#home', root = document.documentElement, q = new URLSearchParams(location.search)

let view = null
try { if (!root.classList.contains('no-gl')) { const { createVeduta } = await import('../shared/veduta.js'); view = await createVeduta($('#view'), { guide: 'print', dprMax: isSmall() ? 1.75 : 2 }) } } catch (e) { view = null; useStatic(e) }

let W = innerWidth, H = innerHeight, time = 0
const pointer = { x: 0, y: 0, tx: 0, ty: 0 }, lerp = (a, b, t) => a + (b - a) * t
// 窗：x、y、r 是圓點；hook 是問號的鉤還剩多少（0 到 1）。圓點裡是印好的紙，外面是黑色的銅版
const v = { x: 0, y: 0, r: 0, in: 1, hook0: 0, hook1: 1, plate: 1, blank: 0, rim: 0, out: 0.22, ring: 0, ringR: 0, push: 0, wash: 0, face: 0, quiet: 0 }
const wide = () => W >= 1040
// 各階段圓點的位置與大小；問號的比例固定，鉤在點的正上方
const spots = () => { const s = isSmall(), big = Math.hypot(W, H)
  if (wide()) return { q: { x: W * 0.735, y: H * 0.795, r: H * 0.108 }, a: { x: W * 0.735, y: H * 0.66, r: H * 0.17 }, b: { x: W * 0.72, y: H * 0.56, r: H * 0.27 }, c: { x: W * 0.72, y: H * 0.52, r: H * 0.4 }, full: { x: W * 0.6, y: H * 0.52, r: big }, end: { x: W * 0.31, y: H * 0.53, r: Math.min(H * 0.36, W * 0.245) } }
  if (s) { const k = Math.min((H - 305) / 8.38, W * 0.155); return { q: { x: W * 0.56, y: H - 40 - k, r: k }, a: { x: W * 0.5, y: H * 0.68, r: W * 0.27 }, b: { x: W * 0.5, y: H * 0.64, r: W * 0.36 }, c: { x: W * 0.5, y: H * 0.61, r: W * 0.45 }, full: { x: W * 0.5, y: H * 0.6, r: big }, end: { x: W * 0.5, y: H * 0.205, r: Math.min(H * 0.115, W * 0.3) } } }
  return { q: { x: W * 0.7, y: H * 0.82, r: H * 0.075 }, a: { x: W * 0.68, y: H * 0.7, r: W * 0.19 }, b: { x: W * 0.64, y: H * 0.66, r: W * 0.28 }, c: { x: W * 0.6, y: H * 0.62, r: W * 0.36 }, full: { x: W * 0.5, y: H * 0.6, r: big }, end: { x: W * 0.5, y: H * 0.22, r: H * 0.135 } } }

const draw = (dt = 16) => {
  time += Math.min(dt, 50) / 1000
  if (!view) return
  pointer.x += (pointer.tx - pointer.x) * 0.05; pointer.y += (pointer.ty - pointer.y) * 0.05
  const U = view.U, s = isSmall(), M = view.man, R = v.r * v.in
  U.uDisc.value.set(v.x, v.y, R, 1); const hr = v.r / 0.5; U.uHook.value.set(v.x, v.y - hr * 2.42, hr, 0.27); U.uTrim.value.set(v.hook0, v.hook1)
  U.uRing.value.set(v.ringR, v.ring); U.uPlate.value = v.plate; U.uBlank.value = v.blank; U.uRim.value = v.rim; U.uOut.value = v.out; U.uWash.value = v.wash; U.uManLit.value = 0
  U.uPitch.value = s ? 4.4 : Math.max(4.4, Math.min(5.6, W / 300)); U.uInkW.value = s ? 0.9 : 1
  U.uQuiet.value = 1; U.uHush.value = v.blank ? 0 : 0.92 * (1 - v.quiet)
  if (v.quiet > 0 || v.blank) U.uClear.value.set(0.5, s ? 0.17 : 0.18, s ? 0.75 * v.quiet : 0.42 * v.quiet, 0.17); else wide() ? U.uClear.value.set(0.17, 0.5, 0.36, 0.4) : U.uClear.value.set(0.4, 0.2, 0.8, 0.2)
  // 他站在鏡頭前，身後是廣場。讓他的臉一直落在圓點裡
  const k = v.push, cam = { px: 5.7 + pointer.x * 0.1, py: 0.86 - pointer.y * 0.05, pz: 1.15 + pointer.x * 0.12, tx: -4, ty: lerp(0.95, 1.9, k), tz: -1.5, fov: 40 }
  const at = { x: lerp(2.35, 2.0, k), z: lerp(0.32, 0.36, k), h: 0.86 }
  if (M) Object.assign(M, at, { ry: 1.35 + pointer.x * 0.3 + Math.sin(time * 0.5) * 0.03, rz: Math.sin(time * 0.9) * 0.012 })
  view.setCamera(cam); const f = view.project(at.x, at.h * 0.7, at.z), gx = v.x, gy = v.y + Math.min(v.r, H * 0.42) * lerp(0, 0.34, Math.min(1, v.face)), full = Math.min(1, Math.max(0, v.face - 1))
  cam.ox = (lerp(gx, W * (s ? 0.5 : 0.62), full) - f.x) / W; cam.oy = (f.y - lerp(gy, H * 0.72, full)) / H; view.setCamera(cam); view.render(time)
  root.classList.toggle('lit', v.plate < 0.5 || R > W); root.classList.toggle('walk', !still && R > W * 0.92); root.style.setProperty('--fg', v.plate < 0.5 || R > W * 0.92 ? '#1F1A16' : '#F3EEE1')
}

if (still) {
  const paint = () => { W = innerWidth; H = innerHeight; if (!view) return; view.resize(W, H); const s = isSmall(); Object.assign(v, spots().full, { hook0: 1, plate: 0, out: 1, push: 1, face: 2, quiet: 1 }); draw() }
  paint(); addEventListener('resize', paint); setupLogin({ home: HOME }); $('#login-title').dataset.latin = 'Cvria'
} else start()

function start() {
  let tl, st, w0 = innerWidth, opening = null
    const quick = quickLogin({
    story: () => ({ st, tl }), onOpen: () => opening?.progress(1),
    scene(t) { // 圓點先張開蓋過銅版，再收成句號
      const p = spots(), open = v.plate > 0.5 && v.r < W * 0.9, a = open ? 0.46 : 0
      t.to(v, { hook0: 1, duration: 0.3, ease: 'power2.in' }, 0).to(v, { out: 1, ring: 0, duration: 0.45 }, 0)
      if (open) t.to(v, { r: p.full.r * 0.9, x: p.full.x, y: p.full.y, duration: 0.5, ease: 'power2.in' }, 0)
      t.set(v, { plate: 0, blank: 1 }, a + 0.04).to(v, { ...p.end, duration: 0.82, ease: 'power3.out' }, a + 0.05).to(v, { rim: isSmall() ? 5 : 9, push: 1, face: 1, quiet: 0, duration: 0.6 }, a + 0.05)
        .to('.login-wrap', { opacity: 1, x: 0, y: 0, duration: 0.45, ease: 'power2.out' }, a + 0.42)
    },
  })
  const login = setupLogin({
    home: HOME, quick,
    leave(done) { // 上色，然後縮成品牌名稱中間的那一點
      const t = [...$('.mark').childNodes].find((n) => n.nodeType === 3), i = t.data.indexOf('・'), g = document.createRange(); g.setStart(t, i); g.setEnd(t, i + 1); const b = g.getBoundingClientRect()
      gsap.timeline({ onComplete: done }).to(v, { wash: 1, duration: 1.3, ease: 'power1.inOut' }, 0).to('.login-wrap', { opacity: 0, duration: 0.4 }, 0.8)
        .to(v, { r: 2.4, x: b.x + b.width / 2, y: b.y + b.height / 2, rim: 3, duration: 1.05, ease: 'power3.inOut' }, 1.35)
    },
  })
  $('#login-title').dataset.latin = 'Cvria'
  const size = () => { W = innerWidth; H = innerHeight; view?.resize(W, H) }
  size(); build()

  function build() {
    const p = spots(); Object.assign(v, p.q)
    tl = gsap.timeline({ defaults: { ease: 'none' }, paused: true })
    const beat = (el, a, b, y = 18) => { tl.fromTo(el, { opacity: 0, y }, { opacity: 1, y: 0, duration: 1.8, ease: 'power2.out' }, a); if (b) tl.to(el, { opacity: 0, y: -y, duration: 1.3, ease: 'power2.in' }, b) }
    const ask = (t, to) => tl.set(v, { ringR: to.r }, t).fromTo(v, { ring: 0 }, { ring: 1, duration: 4.5, ease: 'power1.inOut', immediateRender: false }, t) // 問題：紅粉筆畫一個更大的圈
    const grow = (t, to, o = {}) => tl.to(v, { x: to.x, y: to.y, r: to.r, ...o, duration: 5, ease: 'power2.inOut' }, t).to(v, { ring: 0, duration: 0.6 }, t + 4.4) // 回答：圓點長到那麼大
    gsap.set('.hero, .cue', { opacity: 1 })
    tl.to('.hero', { opacity: 0, x: -30, duration: 2.6, ease: 'power1.in' }, 0.5).to('.cue', { opacity: 0, duration: 1.2 }, 0.5)
    // 1 問號的鉤收進那一點
    tl.to(v, { hook0: 1, duration: 9, ease: 'power1.inOut' }, 1.5).to(v, { ...p.a, duration: 7, ease: 'power2.inOut' }, 8).to(v, { face: 1, duration: 10 }, 8)
    // 2 問一次，畫一圈；答一次，長一圈
    const [y1, a1, y2, a2, y3, a3, y4] = $$('.talk .say')
    tl.fromTo('.tag', { opacity: 0 }, { opacity: 1, duration: 1.5 }, 14).to('.tag', { opacity: 0, duration: 1.5 }, 60)
    beat(y1, 13, 18.5)
    const at = (o, to) => ({ ...to, x: o.x, y: o.y }) // 圈和圓點同心，圓點長大時才移動
    beat(a1, 20, 26); ask(20.5, at(p.a, p.b)); beat(y2, 27.5, 33.5); tl.to(v, { x: p.b.x, y: p.b.y, duration: 5, ease: 'power2.inOut' }, 21); grow(28.5, p.b, { out: 0.42 })
    beat(a2, 35, 41); ask(35.5, p.c); tl.to(v, { x: p.c.x, y: p.c.y, duration: 5, ease: 'power2.inOut' }, 36); beat(y3, 42.5, 48.5); grow(43.5, p.c, { out: 0.66 })
    beat(a3, 50, 55.5); tl.set(v, { ringR: p.c.r * 1.09 }, 50.5).fromTo(v, { ring: 0 }, { ring: 1, duration: 4.5, ease: 'power1.inOut', immediateRender: false }, 50.5); beat(y4, 57, 61.5)
    // 3 最後一次回答，整張都看清楚了
    tl.to(v, { ring: 0, duration: 1 }, 61).to(v, { ...p.full, duration: 10, ease: 'power2.in' }, 60.5).to(v, { push: 1, duration: 16, ease: 'sine.inOut' }, 57).to(v, { face: 2, out: 1, duration: 10, ease: 'sine.inOut' }, 61).to(v, { quiet: 1, duration: 2 }, 69.5)
    tl.set(v, { plate: 0, blank: 1 }, 71)
    beat('.full', 71, 79)
    // 4 畫下句號，旁邊是登入
    tl.to(v, { x: p.end.x, y: p.end.y, r: p.end.r, duration: 9, ease: 'power3.inOut' }, 80).to(v, { face: 1, duration: 9, ease: 'power2.inOut' }, 80).to(v, { quiet: 0, duration: 4 }, 80).to(v, { rim: isSmall() ? 5 : 9, duration: 5, ease: 'power2.out' }, 85)
    tl.fromTo('.login-wrap', { opacity: 0, x: isSmall() ? 0 : 28, y: isSmall() ? 24 : 0 }, { opacity: 1, x: 0, y: 0, duration: 3.4, ease: 'power2.out' }, 88)
    tl.set({}, {}, 95)
    st = ScrollTrigger.create({ trigger: '.track', start: 'top top', end: 'bottom bottom', animation: tl, scrub: 0.8, onUpdate: (x) => quick.active || login.setOpen(x.progress > 0.965) })
  }
  gsap.ticker.add((_, dt) => { if (!document.hidden) draw(dt) })
  addEventListener('pointermove', (e) => { if (e.pointerType === 'mouse') { pointer.tx = (e.clientX / W) * 2 - 1; pointer.ty = (e.clientY / H) * 2 - 1 } }, { passive: true })

  if (!q.has('login') && !q.has('error')) { // 開場：一筆寫出問號，最後點上那一點
    Object.assign(v, { hook1: 0, in: 0 })
    opening = gsap.timeline().to(v, { hook1: 1, duration: 1.7, ease: 'power2.inOut' }, 0.35).to(v, { in: 1, duration: 0.7, ease: 'back.out(1.9)' }, 1.85)
      .from('.hero > *', { opacity: 0, y: 16, duration: 1.1, stagger: 0.16, ease: 'power3.out' }, 0.5).from('.cue span', { opacity: 0, duration: 1 }, 2.4)
    addEventListener('scroll', () => opening.progress() < 1 && !quick.active && gsap.to(opening, { progress: 1, duration: 0.35 }), { once: true, passive: true })
  }
  addEventListener('resize', () => {
    if (innerWidth === w0 && isSmall()) return
    quick.rebuild(() => { w0 = innerWidth; const p = st.progress; st.kill(); tl.kill(); gsap.set('.beat, .login-wrap', { clearProps: 'all' })
    Object.assign(v, { in: 1, hook0: 0, hook1: 1, plate: 1, blank: 0, rim: 0, out: 0.22, ring: 0, push: 0, face: 0, quiet: 0 }); size(); build(); ScrollTrigger.refresh(); scrollTo(0, p * st.end); tl.progress(p) })
  })
  addEventListener('pageshow', (e) => e.persisted && location.reload())
}
