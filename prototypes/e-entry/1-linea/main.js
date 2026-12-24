import gsap from 'gsap'
import { ScrollTrigger } from 'gsap/ScrollTrigger'
import { still, isSmall, setupLogin } from '../shared/entry.js'
import { createLine } from './line.js'

gsap.registerPlugin(ScrollTrigger)
const $ = (s) => document.querySelector(s)

// 示意對話（合成內容）：最後一問刻意沒有答案
const TALK = [
  ['s', '勇敢，就是不害怕。'],
  ['q', '不知道有危險的人，也算勇敢嗎？'],
  ['s', '不算，他得先知道危險。'],
  ['q', '知道、也害怕，還是去做的人呢？'],
  ['s', '那才是勇敢。'],
  ['q', '那麼，勇敢和害怕是相反的嗎？'],
]
$('.lines').innerHTML = TALK.map(([who, t]) => `<li class="${who}">${who === 'q' ? 'AI 問：' : '你：'}${t}</li>`).join('')

const S0 = 3.5 // 第一句寫在第幾圈（圈頂）
const S_END = S0 + TALK.length - 1 + 0.42
const RIDGES = 16.5 // 指紋從核心到邊緣有幾道

// 所有畫面都由這些數值決定；捲動只改數值，不碰版面
const INITIAL = {
  cx: 0, cy: 0, pitch: 8, turns: 0, face: 1, yaw: -0.42, edge: 1, dot: 0, inv: 0,
  w: 0.05, finger: 0, fill: 0, flat: 0, keep: 0, tone: 0, text: 0, minPx: 0.55, flow: 1, exit: 0,
}
const v = { ...INITIAL }
let W = 0, H = 0, L = {}
const layout = () => {
  W = innerWidth; H = innerHeight
  const s = isSmall()
  L = {
    s,
    hero: s ? { cx: W * 0.56, cy: H * 0.31, pitch: Math.min(W, H * 0.5) / 74 } : { cx: W * 0.665, cy: H * 0.5, pitch: Math.min(H / 118, W / 170) },
    heroTurns: s ? 46 : 84,
    faceTurns: s ? 84 : 134,
    ask: s ? { cx: W * 0.5, cy: H * 0.33 } : { cx: W * 0.7, cy: H * 0.52 },
    focus: s ? Math.min(W * 0.66, H * 0.36) : Math.min(H * 0.44, W * 0.32),
    talk: s ? { cx: W * 0.5, cy: H * 0.6 } : { cx: W * 0.5, cy: H * 0.61 },
    print: s ? { cx: W * 0.5, cy: H * 0.33, r: Math.min(W * 0.52, H * 0.25) } : { cx: W * 0.7, cy: H * 0.52, r: Math.min(H * 0.4, W * 0.27) },
    font: s ? Math.min(20, W * 0.05) : Math.max(24, Math.min(38, W * 0.0245)),
  }
}
layout()

let line = null
try {
  if (!document.documentElement.classList.contains('no-gl')) line = await createLine($('#line'), $('#ink'), { TALK, S0, RIDGES })
} catch (e) {
  console.info('主視覺載入失敗，改用靜態圖', e)
  document.documentElement.classList.add('no-gl')
}

const open = { turns: 1e4, face: 1 } // 開場描線的進度，和捲動的數值分開，兩者同時發生也不會打架
const pointer = { x: 0, y: 0, tx: 0, ty: 0 }
addEventListener('pointermove', (e) => {
  if (e.pointerType !== 'mouse') return
  pointer.tx = (e.clientX / W) * 2 - 1; pointer.ty = (e.clientY / H) * 2 - 1
}, { passive: true })

// 登入欄位的底線由畫布畫：量出兩條底線的位置，最後那兩條線就停在這裡
let anchor = null
const measure = () => {
  const r = document.querySelectorAll('.login .rule')
  const a = r[0].getBoundingClientRect(), b = r[1].getBoundingClientRect()
  anchor = { x: a.left + a.width / 2, y: a.top + a.height / 2, gap: b.top - a.top }
}

let time = 0
const draw = (dt = 16) => {
  time += Math.min(dt, 50) / 1000
  pointer.x += (pointer.tx - pointer.x) * 0.05; pointer.y += (pointer.ty - pointer.y) * 0.05
  line?.render({ v: v.inv ? v : { ...v, turns: Math.min(v.turns, open.turns), face: v.face * open.face }, L, time, pointer, anchor })
}

if (still) {
  const paint = () => { layout(); Object.assign(v, L.hero, { turns: L.heroTurns }); line?.resize(W, H); draw() }
  paint(); addEventListener('resize', paint)
  setupLogin({})
} else start()

function start() {
  let tl, st
  const login = setupLogin({
    jump(instant) {
      build()
      scrollTo(0, st.end)
      ScrollTrigger.update()
      if (instant) { st.getTween()?.progress(1); tl.progress(1) }
    },
    leave(done) {
      gsap.to('.login-wrap', { opacity: 0, duration: 0.35 })
      gsap.to(v, { exit: 1, duration: 0.95, ease: 'power3.inOut', onComplete: done })
    },
  })

  function build() {
    if (tl) return
    measure()
    const h = L.hero, t = L.talk, p = L.print
    Object.assign(v, h, { turns: L.heroTurns })
    tl = gsap.timeline({ defaults: { ease: 'none' }, paused: true })
    const beat = (el, a, b) => {
      tl.fromTo(el, { opacity: 0, y: 46 }, { opacity: 1, y: 0, duration: 3.4, ease: 'power2.out' }, a)
      tl.to(el, { opacity: 0, y: -46, duration: 2.6, ease: 'power2.in' }, b)
    }
    // 1 肖像 → 提問者
    tl.to('.hero', { opacity: 0, y: -70, duration: 5, ease: 'power1.in' }, 0.6)
    tl.to(v, { yaw: 0.1, duration: 13, ease: 'sine.inOut' }, 0)
    tl.to(v, { cx: L.ask.cx, cy: L.ask.cy, pitch: h.pitch * (L.s ? 1.14 : 1.16), duration: 13, ease: 'sine.inOut' }, 0)
    beat('.ask', 6.5, 15.5)
    // 2 潛進線裡：從中心一直放大，直到起筆的那個點蓋滿畫面
    tl.to(v, { cx: t.cx, cy: H * 0.5, duration: 9, ease: 'power2.inOut' }, 15)
    tl.to(v, { pitch: h.pitch * 150, duration: 11, ease: 'expo.in' }, 15)
    tl.to(v, { edge: 0, duration: 5 }, 17)
    tl.to(v, { dot: Math.hypot(W, H) * 0.62, duration: 5, ease: 'power3.in' }, 22)
    tl.set(v, { inv: 1, face: 0, dot: 0, turns: 0, pitch: L.focus / S0, cx: t.cx, cy: H * 0.5, w: 0.02, flow: 0, minPx: 0.8, text: 1 }, 27)
    // 3 念頭 → 對話：線頭一邊繞、一邊寫字，鏡頭跟著往後退
    beat('.seed', 26.6, 30.6)
    tl.to(v, { cy: t.cy, duration: 8, ease: 'power2.inOut' }, 33)
    tl.to(v, { turns: S0 - 0.6, duration: 7, ease: 'power1.in' }, 31)
    tl.to(v, { turns: S_END, duration: 33 }, 38)
    tl.fromTo('.tag', { opacity: 0 }, { opacity: 0.85, duration: 2 }, 35).to('.tag', { opacity: 0, duration: 2 }, 70)
    // 4 對話疊成指紋：紙色的線變粗，剩下的縫變成紋路，底色翻回紙
    tl.to(v, { turns: 60, duration: 9, ease: 'power2.in' }, 71)
    tl.to(v, { pitch: p.r / RIDGES, cx: p.cx, cy: p.cy, duration: 11, ease: 'power2.inOut' }, 71)
    tl.to(v, { text: 0, duration: 5 }, 73)
    tl.to(v, { finger: 1, duration: 9, ease: 'power2.inOut' }, 74)
    tl.to(v, { fill: 1, duration: 9, ease: 'power2.inOut' }, 75)
    tl.to(v, { tone: 1, duration: 6 }, 77)
    beat('.print', 82, 92)
    // 5 紋路拉直：只留下兩條，就是登入的欄位
    tl.to(v, { finger: 0, fill: 0, tone: 0, duration: 7, ease: 'power2.inOut' }, 92.5)
    tl.to(v, { w: 0.9, duration: 5, ease: 'power1.inOut' }, 92.5)
    tl.to(v, { flat: 1, duration: 11, ease: 'power2.inOut' }, 92.5)
    tl.to(v, { keep: 1, duration: 4, ease: 'power1.inOut' }, 100.5)
    tl.fromTo('.login-wrap', { opacity: 0 }, { opacity: 1, duration: 3.5, ease: 'power1.out' }, 101.5)
    tl.set({}, {}, 106)

    st = ScrollTrigger.create({
      trigger: '.track', start: 'top top', end: 'bottom bottom', animation: tl, scrub: 0.9,
      onUpdate: (s) => login.setOpen(s.progress > 0.965),
    })
  }

  layout(); line?.resize(W, H); build()
  document.fonts.ready.then(measure)

  // 開場：一條線從中心一路繞出來，長成臉。還沒播完就捲動時立刻補完
  const params = new URLSearchParams(location.search)
  if (!params.has('login') && !params.has('error')) {
    open.turns = 0; open.face = 0
    const intro = gsap.timeline()
      .to(open, { turns: L.heroTurns, duration: 3.2, ease: 'power2.inOut' }, 0.1)
      .to(open, { face: 1, duration: 2.6, ease: 'power2.inOut' }, 1)
      .from('.top', { opacity: 0, duration: 0.8 }, 0.3)
      .from('.hero .l > span', { yPercent: 108, duration: 1.3, stagger: 0.12, ease: 'expo.out' }, 1.1)
      .from('.hero p', { opacity: 0, y: 14, duration: 1.1, ease: 'power3.out' }, 1.9)
    addEventListener('scroll', () => intro.progress() < 1 && gsap.to(intro, { progress: 1, duration: 0.25, overwrite: true }), { once: true, passive: true })
  }

  gsap.ticker.add((_, dt) => {
    const dark = v.inv === 1 && v.fill < 0.45
    document.documentElement.style.setProperty('--fg', dark ? 'var(--paper)' : 'var(--ink)')
    draw(dt)
  })

  let lastW = W
  addEventListener('resize', () => {
    // 手機網址列伸縮只改高度：不重建時間軸，避免跳動
    if (innerWidth === lastW && isSmall()) { W = innerWidth; H = innerHeight; line?.resize(W, H); measure(); return }
    lastW = innerWidth
    const progress = st.progress
    st.kill(); tl.kill(); tl = null
    gsap.set('.beat, .login-wrap', { clearProps: 'opacity,transform' })
    layout(); Object.assign(v, INITIAL); line?.resize(W, H); build()
    ScrollTrigger.refresh(); scrollTo(0, progress * st.end); tl.progress(progress)
  })
}

