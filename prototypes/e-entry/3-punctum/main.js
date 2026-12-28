import gsap from 'gsap'
import { ScrollTrigger } from 'gsap/ScrollTrigger'
import { still, isSmall, setupLogin } from '../shared/entry.js'

gsap.registerPlugin(ScrollTrigger)
const $ = (s) => document.querySelector(s), $$ = (s) => [...document.querySelectorAll(s)]
const RED = '#A9442B', INK = '#1F1A16', LIT = '#F3EEE1'

// 每一稿都沿用前一稿的字：字會移動、插入、變重，不是換一句新的
const DRAFTS = [
  { w: 200, wide: ['說謊是錯的。'], tall: ['說謊', '是錯的。'] },
  { w: 400, wide: ['說謊多半是錯的。'], tall: ['說謊', '多半', '是錯的。'] },
  { w: 640, wide: ['說謊多半是錯的，', '因為它傷害信任。'], tall: ['說謊多半', '是錯的，', '因為它', '傷害信任。'] },
  { w: 900, wide: ['說謊是錯的，', '因為它傷害信任；', '要例外，先問自己', '敢不敢說出來。'], tall: ['說謊', '是錯的，', '因為它', '傷害信任；', '要例外，', '先問自己', '敢不敢', '說出來。'] },
]
const POOL = ['說', '謊', '多', '半', '是', '錯', '的', '，', '因', '為', '它', '傷', '害', '信', '任', '；', '要', '例', '外', '，', '先', '問', '自', '己', '敢', '不', '敢', '說', '出', '來']

// 標點：同一條筆畫，展開是問號，捲起來是句號（四段三次曲線，直接內插）
const HOOK = [-52, -38, -52, -78, -28, -100, 4, -100, 38, -100, 60, -78, 60, -48, 60, -16, 34, -4, 18, 12, 6, 24, 2, 36, 2, 58]
const K = 55.23
const RING = [0, 100, -K, 100, -100, K, -100, 0, -100, -K, -K, -100, 0, -100, K, -100, 100, -K, 100, 0, 100, K, K, 100, 0, 100]
const DOT_Y = 100
const shape = (m) => { const p = HOOK.map((a, i) => +(a + (RING[i] * 0.72 - a) * m).toFixed(2)); return `M${p[0]} ${p[1]}C${p.slice(2).join(' ')}` }

$('.still-mark path').setAttribute('d', shape(0))
if (still) setupLogin({})
else start()

function start() {
  const path = $('.punct path'), dot = $('.punct circle'), red = $('.red'), stage = $('.stage'), box = $('.sentence')
  $$('.red .q i').forEach((i) => { i.innerHTML = `<svg viewBox="-62 -112 134 232"><path d="${shape(0)}" fill="none" stroke="currentColor" stroke-width="25"/><circle cx="2" cy="${DOT_Y - 2}" r="15" fill="currentColor"/></svg>` })
  $$('.red .q b').forEach((b) => b.childNodes.forEach((n) => { if (n.nodeType === 3) { const f = document.createDocumentFragment(); for (const c of n.data) { const s = document.createElement('span'); s.className = 'ch'; s.textContent = c; f.append(s) } n.replaceWith(f) } }))
  box.innerHTML = POOL.map((c) => `<span class="ch">${c}</span>`).join('')
  const chars = [...box.children]
  const heroChars = []
  $('.hero h1').setAttribute('aria-label', $('.hero h1').textContent)
  $$('.hero .l').forEach((l) => { const t = l.textContent; l.setAttribute('aria-hidden', 'true'); l.replaceChildren(...[...t].map((c) => { const s = document.createElement('span'); s.className = 'ch'; s.textContent = c; return s })); heroChars.push(...l.children) })

  let full, W, H, S, places, tl, st
  const p = { x: 0, y: 0, s: 1, m: 0, sw: 26, c: RED, dot: 1, swing: 1, draw: 1 } // 標點
  const c = { x: 0, y: 0, r: 0 } // 紅色圓：問題
  const bg = { c: LIT }

  // 每一稿的字該在哪裡；句號（標點本人）永遠在最後
  const arrange = () => {
    const s = isSmall()
    places = DRAFTS.map((d) => {
      const lines = s ? d.tall : d.wide, cols = Math.max(...lines.map((l) => l.length))
      const usable = W - 2 * parseFloat(getComputedStyle(document.documentElement).getPropertyValue('--g') || (s ? 20 : Math.min(56, W * 0.034)))
      const f = Math.min(usable / (cols - 0.35), (H * (s ? 0.76 : 0.72)) / (lines.length * 1.22), s ? 96 : 230)
      const x0 = s ? 20 : Math.min(56, Math.max(20, W * 0.034)), y0 = (H - lines.length * f * 1.22) / 2 + (s ? 6 : 0)
      const at = new Map(); let k = 0, end
      lines.forEach((l, row) => [...l].forEach((ch, col) => {
        const pos = { x: x0 + col * f, y: y0 + row * f * 1.22 + f * 0.11, f }
        if (ch === '。') { end = { x: pos.x + f * 0.34, y: pos.y + f * 0.52, r: f * 0.15, f }; return }
        while (POOL[k] !== ch || (ch === '，' && k === 19 && !at.has(16)) ) k++
        at.set(k++, pos)
      }))
      return { at, end, w: d.w }
    })
  }

  const login = setupLogin({
    jump(instant) { scrollTo(0, st.end); ScrollTrigger.update(); if (instant) { st.getTween()?.progress(1); tl.progress(1) } },
    leave(done) {
      gsap.to('.login-wrap', { opacity: 0, duration: 0.3 })
      gsap.to(p, { s: (Math.hypot(W, H) / 72) * 0.62, duration: 0.95, ease: 'power3.in', onComplete: done })
    },
  })

  function build() {
    W = innerWidth; H = innerHeight; S = isSmall()
    arrange()
    const F = Math.max(...places.map((q) => q.end.f)) // 用最大字級排字再縮小，放大時不糊
    gsap.set(chars, { fontSize: F, opacity: 0, x: 0, y: 0, scale: 0.4, '--w': 200 })
    const cover = Math.hypot(W, H) + 10
    const hero = S ? { x: W * 0.62, y: H * 0.29, s: Math.min(H * 0.17, W * 0.42) / 100 } : { x: W * 0.8, y: H * 0.43, s: (H * 0.3) / 100 }
    Object.assign(p, hero, { m: 0, sw: 25, c: RED, dot: 1, swing: 1 }); Object.assign(c, { x: 0, y: 0, r: 0 }); bg.c = LIT
    const ringScale = (e) => e.r / 72, ringStroke = (e) => (e.f * (0.018 + (0.055 * (e.w ?? 200)) / 900)) / (e.r / 72)

    tl = gsap.timeline({ defaults: { ease: 'none' }, paused: true })
    const place = (i, t, dur) => { // 換到第 i 稿
      const now = places[i], prev = places[i - 1]
      chars.forEach((el, k) => {
        const to = now.at.get(k), was = prev?.at.get(k)
        if (to && was) tl.to(el, { x: to.x, y: to.y, scale: to.f / F, '--w': now.w, snap: { '--w': 40 }, duration: dur, ease: 'power3.inOut' }, t)
        else if (to) {
          const lag = (k % 9) * 0.16
          tl.set(el, { x: to.x, y: to.y + to.f * 0.5, scale: to.f / F, '--w': 200 }, Math.max(0, t - 0.01))
          tl.to(el, { opacity: 1, y: to.y, '--w': now.w, snap: { '--w': 40 }, duration: dur * 0.7, ease: 'power3.out' }, t + dur * 0.35 + lag)
        } else if (was) tl.to(el, { opacity: 0, y: was.y - was.f * 0.3, duration: dur * 0.4, ease: 'power2.in' }, t)
      })
      const e = { ...now.end, w: now.w }
      tl.to(p, { x: e.x, y: e.y, s: ringScale(e), sw: ringStroke(e), duration: dur, ease: 'power3.inOut' }, t)
    }
    const note = $$('.note')
    const show = (el, a, b) => { tl.fromTo(el, { opacity: 0 }, { opacity: 1, duration: 1.2 }, a); tl.to(el, { opacity: 0, duration: 1 }, b) }

    // 1 問號捲成句號，落在第一句話的最後
    tl.to('.hero', { y: -H * 0.35, opacity: 0, duration: 5, ease: 'power2.in' }, 0)
    tl.to(p, { m: 1, swing: 0, duration: 6, ease: 'power2.inOut' }, 1)
    tl.to(p, { dot: 0, duration: 2, ease: 'power2.in' }, 2)
    tl.to(p, { c: INK, duration: 3 }, 4)
    place(0, 2.6, 6.4)
    show(note[0], 8, 14); tl.fromTo('.tag', { opacity: 0 }, { opacity: 1, duration: 1.5 }, 8).to('.tag', { opacity: 0, duration: 1.5 }, 78)

    // 2 三次追問：紅點從句號裡長出來蓋滿畫面，再收回問號的那一點，掉進句子裡
    $$('.red .q').forEach((q, i) => {
      const t = 14 + i * 21, from = places[i].end
      const b = q.querySelector('circle').getBoundingClientRect(), d = { x: b.left + b.width / 2, y: b.top + b.height / 2, r: b.width / 2 }
      const qs = q.querySelectorAll('.ch'), mark = q.querySelector('i')
      tl.set('.red .q', { visibility: 'hidden' }, t - 0.02).set(q, { visibility: 'visible', opacity: 1 }, t - 0.01)
      tl.set(c, { x: from.x, y: from.y, r: 0 }, t - 0.01)
      tl.to(c, { r: from.r * 0.62, duration: 1.2, ease: 'power2.out' }, t)
      tl.to(c, { r: cover, duration: 3.6, ease: 'power3.in' }, t + 1.2)
      tl.fromTo(qs, { yPercent: 55, opacity: 0, '--w': 200 }, { yPercent: 0, opacity: 1, '--w': 900, snap: { '--w': 50 }, duration: 2.6, stagger: 0.16, ease: 'power3.out' }, t + 3.4)
      tl.fromTo(mark, { opacity: 0, rotation: -28, transformOrigin: '50% 92%' }, { opacity: 1, rotation: 0, duration: 2.4, ease: 'back.out(1.6)' }, t + 4.9)
      tl.set(c, { x: d.x, y: d.y, r: cover }, t + 9.2)
      tl.to(c, { r: d.r * 1.15, duration: 3.8, ease: 'power3.out' }, t + 9.4)
      tl.to(q, { opacity: 0, duration: 1.1, ease: 'power1.in' }, t + 10.6)
      const next = places[i + 1], fresh = [...next.at].filter(([k]) => !places[i].at.has(k)), aim = fresh[0][1]
      tl.to(c, { x: aim.x + aim.f * 0.5, duration: 2.4, ease: 'power1.inOut' }, t + 13)
      tl.to(c, { y: aim.y + aim.f * 0.5, duration: 2.4, ease: 'power2.in' }, t + 13)
      tl.to(c, { r: 0, duration: 1.2, ease: 'power2.in' }, t + 15.2)
      place(i + 1, t + 13.6, 4.4)
      show(note[i + 1], t + 17, i < 2 ? t + 21 : t + 20.4)
    })
    tl.fromTo('.weight', { opacity: 0 }, { opacity: 1, duration: 1.5 }, 77).to('.weight', { opacity: 0, duration: 1 }, 83)

    // 3 你的句號變大，變成登入
    const fit = Math.min(H * 0.47, W * 0.42)
    full = fit < 360 // 圓裝不下表單時，直接開滿整個畫面
    const D = full ? Math.hypot(W, H) * 0.56 : fit
    tl.to(p, { x: W / 2, y: H / 2, duration: 8, ease: 'power3.inOut' }, 84)
    tl.to(p, { s: D / 72, sw: (full ? 4 : 5) / (D / 72), duration: 8, ease: 'power3.inOut' }, 84)
    chars.forEach((el) => { tl.to(el, { opacity: 0, duration: 2.4, ease: 'power1.in' }, 85.2 + gsap.utils.random(0, 1.6)) })
    tl.to(bg, { c: RED, duration: 4.5, ease: 'power1.inOut' }, 86)
    tl.fromTo('.login-wrap', { opacity: 0, y: 24 }, { opacity: 1, y: 0, duration: 3, ease: 'power2.out' }, 91.5)
    tl.set({}, {}, 96)

    st = ScrollTrigger.create({ trigger: '.track', start: 'top top', end: 'bottom bottom', animation: tl, scrub: 0.8, onUpdate: (s) => login.setOpen(s.progress > 0.965) })
  }

  // 每一幀只更新標點、紅色圓與開場字重
  let time = 0, mx = -1e4, my = 0, lastHero = ''
  addEventListener('pointermove', (e) => { if (e.pointerType === 'mouse') { mx = e.clientX; my = e.clientY } }, { passive: true })
  document.addEventListener('pointerleave', () => { mx = -1e4 })
  const weights = heroChars.map(() => 300)
  const frame = (_, dt) => {
    time += Math.min(dt, 50) / 1000
    const a = p.swing * Math.sin(time * 1.15) * 5
    path.setAttribute('d', shape(p.m)); path.setAttribute('stroke', p.c); path.setAttribute('stroke-width', p.sw)
    path.setAttribute('transform', `translate(${p.x} ${p.y}) scale(${p.s}) rotate(${a} 2 ${DOT_Y})`)
    path.setAttribute('pathLength', 1); path.setAttribute('stroke-dasharray', p.draw < 1 ? `${p.draw} 2` : 'none')
    path.setAttribute('fill', p.m === 1 && bg.c !== LIT ? LIT : 'none')
    dot.setAttribute('cx', p.x + 2 * p.s); dot.setAttribute('cy', p.y + (DOT_Y - 2) * p.s); dot.setAttribute('r', Math.max(0, 15 * p.s * p.dot)); dot.setAttribute('fill', RED)
    red.style.clipPath = `circle(${c.r.toFixed(1)}px at ${c.x.toFixed(1)}px ${c.y.toFixed(1)}px)`
    red.style.visibility = c.r > 0 ? 'visible' : 'hidden'
    stage.style.backgroundColor = bg.c
    const onRed = c.r > Math.hypot(c.x, c.y) || (bg.c !== LIT && tl.time() > 88 && !full)
    document.documentElement.style.setProperty('--fg', onRed ? LIT : INK)
    if (tl.time() < 5) heroChars.forEach((el, i) => { // 開場標題：游標靠近的字變重；沒有游標時，重量像呼吸一樣走過去
      const r = el.getBoundingClientRect(), near = mx > -1e3 ? Math.exp(-((Math.hypot(mx - r.left - r.width / 2, my - r.top - r.height / 2) / (r.width * 1.5)) ** 2)) : 0
      const wave = mx > -1e3 ? 0 : Math.max(0, Math.sin(time * 1.1 - i * 0.55)) ** 3
      weights[i] += (250 + 650 * Math.max(near, wave * 0.8) - weights[i]) * 0.12
      const w = Math.round(weights[i] / 10) * 10; if (el._w !== w) el.style.setProperty('--w', el._w = w)
    })
  }
  build()
  gsap.ticker.add(frame)

  const params = new URLSearchParams(location.search)
  if (!params.has('login') && !params.has('error')) {
    p.draw = 0
    const pop = { v: 0 }
    const intro = gsap.timeline()
      .to(p, { draw: 1, duration: 1.5, ease: 'power3.inOut' }, 0.1)
      .fromTo(pop, { v: 0 }, { v: 1, duration: 0.7, ease: 'back.out(2.4)', onUpdate: () => { if (tl.time() < 1) p.dot = pop.v } }, 1.25)
      .from('.top', { opacity: 0, duration: 0.8 }, 0.3)
      .from(heroChars, { yPercent: 40, opacity: 0, duration: 1, stagger: 0.05, ease: 'power3.out' }, 0.6)
      .from('.hero p', { opacity: 0, y: 14, duration: 1, ease: 'power3.out' }, 1.4)
    p.dot = 0
    addEventListener('scroll', () => intro.progress() < 1 && gsap.to(intro, { progress: 1, duration: 0.2 }), { once: true, passive: true })
  }
  let lastW = innerWidth
  addEventListener('resize', () => {
    if (innerWidth === lastW && isSmall()) return
    lastW = innerWidth
    const progress = st.progress; st.kill(); tl.kill()
    gsap.set('.beat, .login-wrap, .red .ch, .red i, .red .q', { clearProps: 'all' })
    build(); ScrollTrigger.refresh(); scrollTo(0, progress * st.end); tl.progress(progress)
  })
}
