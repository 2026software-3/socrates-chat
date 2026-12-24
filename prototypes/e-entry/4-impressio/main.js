import gsap from 'gsap'
import { ScrollTrigger } from 'gsap/ScrollTrigger'
import { still, isSmall, setupLogin } from '../shared/entry.js'
import { quickLogin } from '../shared/quick.js'

gsap.registerPlugin(ScrollTrigger)
const $ = (s) => document.querySelector(s), $$ = (s) => [...document.querySelectorAll(s)]
const HOME = '../../c-interior/index.html#home'
const root = document.documentElement

let view = null
try { if (!root.classList.contains('no-gl')) { const { createVeduta } = await import('../shared/veduta.js'); await document.fonts.load('20px "Entry Fell SC"').catch(() => {}); view = await createVeduta($('#view'), { guide: new URLSearchParams(location.search).has('classic') ? '' : 'print', dprMax: isSmall() ? 1.75 : 2 }) } } catch (e) { console.info('版畫載入失敗，改用靜態圖', e); root.classList.add('no-gl') }

const v = { edge: 1, l1: 1, l2: 1, l3: 1, sky: 1, chalk: 0, wash: 0, plate: 0, roll: -1, quiet: 1, push: 0, frame: 0, leave: 0, shown: 0 }
const intro = { edge: 1, l1: 1, l2: 1, l3: 1, sky: 1, back: 0 }
const pointer = { x: 0, y: 0, tx: 0, ty: 0 }
let W = innerWidth, H = innerHeight, time = 0
const lerp = (a, b, t) => a + (b - a) * t

// 取景：桌機看得到農神殿、講壇與元老院；手機改取講壇與檔案館
const cam = () => { const s = isSmall(), k = v.push
  return s ? { px: 3.4 - k * 1.2 + intro.back * 2, py: 0.62, pz: 0.5, tx: -4.2, ty: 3.15 - k * 0.5, tz: -1.0, fov: 58 }
    : { px: 5.6 - k * 1.3 + intro.back * 2.2 + pointer.x * 0.12, py: 0.62 + intro.back * 0.3 - pointer.y * 0.06, pz: 1.35 + pointer.x * 0.1, tx: -4, ty: 2.75 - k * 0.3, tz: -1.5, fov: 40 } }

// 印樣在畫面上的位置：一開始滿版，最後縮成紙上的一張畫，登入成功後變成內頁的頁首版畫
const plate = $('.plate'), print = $('.print'), canvas = $('#view'), caption = $('.caption')
const strip = () => (isSmall() ? Math.min(H * (H < 720 ? 0.16 : 0.25), 230) : H * 0.31)
const rects = () => { const s = isSmall(), g = s ? 24 : Math.min(56, W * 0.034)
  const full = { x: 0, y: 0, w: W, h: H, m: 14 }
  const sheet = s ? { x: g, y: 78, w: W - 2 * g, h: strip(), m: 0 } : W < 1040 ? { x: g, y: 96, w: W - 2 * g, h: strip(), m: 0 } : { x: g, y: Math.max(92, H * 0.13), w: Math.min(W * 0.55, W - 560), h: H - Math.max(92, H * 0.13) - Math.max(76, H * 0.12), m: 0 }
  const head = s ? { x: 0, y: 53, w: W, h: 120, m: 0 } : { x: 216, y: 54, w: W - 216, h: 177, m: 0 } // 內頁頁首
  return { full, sheet, head } }
const place = () => { const { full, sheet, head } = rects(), mix = (a, b, t) => Object.fromEntries(Object.keys(a).map((k) => [k, lerp(a[k], b[k], t)]))
  let r = mix(full, sheet, v.frame); if (v.leave) r = mix(r, head, v.leave)
  const k = Math.max(r.w / W, r.h / H), fy = W < 1040 ? lerp(0.6, 0.82, v.frame) : 0.6, dx = r.x + (r.w - W * k) / 2, dy = r.y + (r.h - H * k) * fy
  canvas.style.transform = k > 0.9999 ? 'none' : `translate(${dx}px, ${dy}px) scale(${k})`
  print.style.clipPath = k > 0.9999 ? 'none' : `inset(${r.y}px ${W - r.x - r.w}px ${H - r.y - r.h}px ${r.x}px)`
  Object.assign(plate.style, { left: r.x + r.m + 'px', top: r.y + r.m + 'px', width: r.w - 2 * r.m + 'px', height: r.h - 2 * r.m + 'px' })
  if (v.frame > 0) Object.assign(caption.style, { left: r.x + 'px', top: r.y + r.h + 10 + 'px', width: r.w + 'px' })
}
const draw = (dt = 16) => {
  time += Math.min(dt, 50) / 1000
  pointer.x += (pointer.tx - pointer.x) * 0.05; pointer.y += (pointer.ty - pointer.y) * 0.05
  if (!still) place()
  if (!view) return
  const U = view.U, s = isSmall()
  for (const [k, a] of [['uEdge', 'edge'], ['uL1', 'l1'], ['uL2', 'l2'], ['uL3', 'l3'], ['uSky', 'sky']]) U[k].value = Math.min(v[a], intro[a])
  U.uChalk.value = v.chalk; U.uWash.value = v.wash; U.uPlate.value = v.plate; U.uFlip.value = v.plate; U.uRoll.value = v.roll; U.uQuiet.value = v.quiet
  U.uPitch.value = s ? 4.4 : Math.max(4.4, Math.min(5.6, W / 300)); U.uInkW.value = s ? 0.9 : 1
  U.uClear.value.set(0.5, s ? 0.2 : 0.21, s ? 0.75 : 0.38, s ? 0.2 : 0.2)
  // 站在前景的是系統裡的 3D 蘇格拉底：先是線，登入後才上色；講壇上仍是古典胸像
  if (view.man) Object.assign(view.man, s ? { x: 1.15 - v.push * 1.1 - v.frame * 0.7, z: -0.15, h: 0.72, ry: 1.0 } : { x: 3.05 - v.push * 1.3, z: W < 1040 ? 0.75 : 1.2, h: 0.8, ry: 1.12 }, { rz: Math.sin(time * 0.9) * 0.012 }), view.man.ry += pointer.x * 0.12 + Math.sin(time * 0.5) * 0.03
  view.setCamera(cam()); view.render(time)
}

// 滾筒：照圓柱的弧度畫直線，兩側密、中間疏
function paintRoller() {
  const c = $('#roller'), x = c.getContext('2d'), d = Math.min(devicePixelRatio, 2), w = 132; c.width = w * d; c.height = H * d; x.scale(d, d)
  x.fillStyle = '#E8E1CF'; x.fillRect(0, 0, w, H); x.strokeStyle = '#1F1A16'
  for (let i = 0; i <= 34; i++) { const a = (i / 34) * Math.PI, p = w / 2 - Math.cos(a) * (w / 2 - 1), dark = 0.35 + 1.9 * Math.abs(Math.cos(a * 0.92 + 0.35)) ** 1.6; x.lineWidth = dark; x.beginPath(); for (let y = 0; y <= H; y += 24) x.lineTo(p + Math.sin(y * 0.02 + i) * 0.35, y); x.stroke() }
  x.lineWidth = 2; x.strokeRect(1, -4, w - 2, H + 8)
}

if (still) {
  v.push = 0; const paint = () => { W = innerWidth; H = innerHeight; view?.resize(W, H); draw() }
  paint(); addEventListener('resize', paint); setupLogin({ home: HOME }); $('#login-title').dataset.latin = 'Cvria'
} else start()

function start() {
  let tl, st, w0 = innerWidth, fg
  const quick = quickLogin({
    story: () => ({ st, tl }),
    onOpen: () => intro.done?.(),
    scene(t) { // 版還是黑的就先壓一次，然後縮成紙上的一張畫
      const dark = v.plate > 0.5, a = dark ? 0.42 : 0; t.eventCallback('onUpdate', () => fg())
      if (dark) t.to(v, { roll: 1.1, duration: 0.62, ease: 'power1.inOut' }, 0).set(v, { plate: 0, roll: -1 }, 0.63)
      t.to(v, { edge: 1, l1: 1, l2: 1, l3: 1, sky: 1, chalk: 0, duration: 0.45, ease: 'power1.out' }, 0)
        .to(v, { frame: 1, push: 1, quiet: 0, duration: 0.85, ease: 'power3.inOut' }, a)
        .to('.login-wrap', { opacity: 1, x: 0, y: 0, duration: 0.5, ease: 'power2.out' }, a + 0.45).to('.caption', { opacity: 1, duration: 0.4 }, a + 0.5)
    },
  })
  const login = setupLogin({
    home: HOME, quick,
    leave(done) { // 上色，然後成為內頁的頁首
      gsap.timeline({ onComplete: done })
        .to(v, { wash: 1, duration: 1.5, ease: 'power1.inOut' }, 0)
        .to('.login-wrap, .caption', { opacity: 0, duration: 0.4 }, 0.7)
        .to(v, { leave: 1, duration: 0.95, ease: 'power3.inOut' }, 1.0)
    },
  })
  $('#login-title').dataset.latin = 'Cvria'
  const size = () => { W = innerWidth; H = innerHeight; view?.resize(W, H); paintRoller() }
  size(); build()

  function build() {
    tl = gsap.timeline({ defaults: { ease: 'none' }, paused: true })
    const beat = (el, a, b, y = 18) => { tl.fromTo(el, { opacity: 0, y }, { opacity: 1, y: 0, duration: 2, ease: 'power2.out' }, a); if (b) tl.to(el, { opacity: 0, y: -y, duration: 1.4, ease: 'power2.in' }, b) }
    const roll = $('#roller'), across = (from, to, t, d) => { // 滾筒經過：左邊是紙，右邊是版
      tl.fromTo(v, { roll: from }, { roll: to, duration: d, ease: 'power1.inOut', immediateRender: false }, t)
    }
    gsap.set('.hero, .cue', { opacity: 1 })
    tl.to('.hero', { opacity: 0, y: -40, duration: 3.5, ease: 'power1.in' }, 0.5).to('.cue', { opacity: 0, duration: 1.5 }, 0.5)
    // 1 把印好的畫退回銅版
    tl.set(v, { plate: 1, roll: 1.1 }, 3.9); across(1.1, -0.1, 4, 9)
    beat('.turn', 12.5, 18)
    // 2 刻線一層一層退掉，剩一塊空白的版
    tl.to(v, { l3: 0, duration: 2.6 }, 15).to(v, { l2: 0, sky: 0, duration: 2.6 }, 16.2).to(v, { l1: 0, duration: 2.8 }, 17.6).to(v, { edge: 0, duration: 2.8 }, 19)
    // 3 一問一答：紅粉筆打稿，學生的回答才下刀
    const [y1, a1, y2, a2, y3, a3] = gsap.utils.toArray('.talk .sky'), S = $$('.status .beat')
    tl.fromTo('.tag', { opacity: 0 }, { opacity: 1, duration: 1.5 }, 23).to('.tag', { opacity: 0, duration: 1.5 }, 62)
    beat(y1, 22, 28); tl.to(v, { edge: 1, duration: 6 }, 23.5); beat(S[0], 27, 34)
    beat(a1, 29.5, 36); tl.to(v, { chalk: 1, duration: 4 }, 30)
    beat(y2, 37.5, 43); tl.to(v, { l1: 1, duration: 6 }, 38.5).to(v, { chalk: 0, duration: 3 }, 40.5); beat(S[1], 41, 48)
    beat(a2, 44.5, 50.5); tl.to(v, { chalk: 1, duration: 4 }, 45)
    beat(y3, 52, 57.5); tl.to(v, { l2: 1, duration: 5.5 }, 53).to(v, { l3: 1, sky: 1, duration: 6 }, 54).to(v, { chalk: 0, duration: 3 }, 55); beat(S[2], 56, 63)
    beat(a3, 59, 65)
    tl.to(v, { push: 1, duration: 60, ease: 'sine.inOut' }, 20)
    // 4 上墨，過壓印機：黑版變成紙，畫也左右轉正
    across(-0.1, 1.1, 66, 11); tl.set(v, { plate: 0, roll: -1 }, 77.05)
    beat('.proof', 74, 82)
    // 5 印樣縮成紙上的一張畫，旁邊是登入
    tl.to(v, { frame: 1, duration: 9, ease: 'power3.inOut' }, 83).to(v, { quiet: 0, duration: 4 }, 84)
    tl.to('.caption', { opacity: 1, duration: 2.5 }, 91).fromTo('.login-wrap', { opacity: 0, x: isSmall() ? 0 : 28, y: isSmall() ? 24 : 0 }, { opacity: 1, x: 0, y: 0, duration: 3.5, ease: 'power2.out' }, 90)
    tl.set({}, {}, 96)
    fg = () => { const t = tl.time(), dark = v.plate > 0.5 && (t < 13 ? v.roll < 0.5 : v.roll < 0.5); root.style.setProperty('--fg', dark ? '#F3EEE1' : '#1F1A16')
      const on = v.plate > 0 && v.roll > -0.1 && v.roll < 1.1; roll.style.visibility = on ? 'visible' : 'hidden'; if (on) roll.style.transform = `translateX(${v.roll * W - 66}px)` }
    tl.eventCallback('onUpdate', fg); fg()
    st = ScrollTrigger.create({ trigger: '.track', start: 'top top', end: 'bottom bottom', animation: tl, scrub: 0.8, onUpdate: (s) => quick.active || login.setOpen(s.progress > 0.965) })
    root.style.setProperty('--print', `${(isSmall() ? 78 : 96) + strip() + 30}px`)
  }
  gsap.ticker.add((_, dt) => { if (!document.hidden) draw(dt) })
  addEventListener('pointermove', (e) => { if (e.pointerType === 'mouse') { pointer.tx = (e.clientX / W) * 2 - 1; pointer.ty = (e.clientY / H) * 2 - 1 } }, { passive: true })

  const q = new URLSearchParams(location.search)
  if (!q.has('login') && !q.has('error')) { // 開場：由左到右刻出來
    Object.assign(intro, { edge: 0, l1: 0, l2: 0, l3: 0, sky: 0, back: 1 })
    const t = gsap.timeline().to(intro, { edge: 1, duration: 2.4, ease: 'power1.inOut' }, 0.1).to(intro, { l1: 1, duration: 2.4, ease: 'power1.inOut' }, 0.7).to(intro, { sky: 1, duration: 2.4, ease: 'power1.inOut' }, 1).to(intro, { l2: 1, duration: 2.2, ease: 'power1.inOut' }, 1.2).to(intro, { l3: 1, duration: 2.2, ease: 'power1.inOut' }, 1.6)
      .to(intro, { back: 0, duration: 4.2, ease: 'power2.out' }, 0).from('.hero > *', { opacity: 0, y: 16, duration: 1.2, stagger: 0.18, ease: 'power3.out' }, 1.3).from('.cue span', { opacity: 0, duration: 1 }, 3.2)
    intro.done = () => t.progress() < 1 && gsap.to(t, { progress: 1, duration: 0.35 })
    addEventListener('scroll', () => t.progress() < 1 && gsap.to(t, { progress: 1, duration: 0.35 }), { once: true, passive: true })
  }
  addEventListener('resize', () => {
    if (innerWidth === w0 && isSmall()) return
    quick.rebuild(() => { w0 = innerWidth; const p = st.progress; st.kill(); tl.kill(); gsap.set('.beat, .login-wrap', { clearProps: 'all' })
    Object.assign(v, { edge: 1, l1: 1, l2: 1, l3: 1, sky: 1, chalk: 0, plate: 0, roll: -1, quiet: 1, push: 0, frame: 0 }); size(); build(); ScrollTrigger.refresh(); scrollTo(0, p * st.end); tl.progress(p) })
  })
  addEventListener('pageshow', (e) => e.persisted && location.reload())
}
