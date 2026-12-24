import gsap from 'gsap'
import { ScrollTrigger } from 'gsap/ScrollTrigger'
import { still, isSmall, setupLogin } from '../shared/entry.js'
import { quickLogin } from '../shared/quick.js'
import { buildDrawing, paintBust } from './drawing.js'

gsap.registerPlugin(ScrollTrigger)
const $ = (s) => document.querySelector(s)
const HOME = '../../c-interior/index.html#home', INK = '#1F1A16', CHALK = '#A9442B'
const root = document.documentElement, canvas = $('#view'), ctx = canvas.getContext('2d')
let W, H, D, dpr, U, time = 0, form = null
const v = { pen: 0, cam: 0, gy: 0, ask: 0, form: 0, formA: 1, wash: 0, fade: 0, zoom: 1 }
const clamp = gsap.utils.clamp, sm = (a, b, x) => { const t = clamp(0, 1, (x - a) / (b - a)); return t * t * (3 - 2 * t) }

const size = () => {
  W = innerWidth; H = innerHeight; dpr = Math.min(2, devicePixelRatio || 1); canvas.width = W * dpr; canvas.height = H * dpr
  const s = isSmall(); U = s ? Math.min(W * 0.62, H * 0.33) : Math.min(H * 0.41, W * 0.34)
  const base = s ? 18 : 34, step = 16, ent = s ? 20 : 38, hw = s ? W / 2 - 34 : 214, cw = s ? 15 : 46
  const ped = clamp(s ? 24 : 30, s ? 56 : 110, H * (s ? 0.07 : 0.12)), hc = Math.max(s ? 0 : 570, Math.min(640, H - base - step - ent * 1.25 - ped - (s ? 66 : 54))) // 視窗太矮時只留兩根柱子，表單不能擠出門外
  D = buildDrawing(U, { hw, cw, hc, ent, ped, step }); D.base = base; D.bust = paintBust(D.M.bust0.S, s ? 3 : 3.7, dpr)
  root.style.setProperty('--door-top', `${Math.max(64, H - base - step - hc + 8)}px`); root.style.setProperty('--door-base', `${base + step + 6}px`)
}
const ground = () => H * (isSmall() ? 0.8 : 0.83)
// 收尾那條線：從門檻進來，畫帳號的底線，繞下來，畫密碼的底線
const measure = () => { const r = [...document.querySelectorAll('.login .rule')].map((e) => e.getBoundingClientRect()); if (!r[1]?.width) return null
  const [a, b] = r, k = (b.top - a.top) / 2, y0 = H - D.base - 16, x0 = a.left - (isSmall() ? 22 : 40), P = []
  for (let i = 0; i <= 30; i++) { const t = i / 30; P.push([x0 + (a.left - x0) * sm(0.55, 1, t), y0 + (a.top - y0) * sm(0, 0.94, t)]) }
  P.cuts = [P.length]; for (let x = a.left; x < a.right; x += 6) P.push([x, a.top]); P.cuts.push(P.length); for (let i = 0; i <= 24; i++) { const t = i / 24 * Math.PI; P.push([a.right + Math.sin(t) * Math.min(k, isSmall() ? 16 : 34), a.top + k - Math.cos(t) * k]) } P.cuts.push(P.length)
  for (let x = b.right; x > b.left; x -= 6) P.push([x, b.top]); P.push([b.left, b.top]); return P }

function draw(dt = 16) {
  time += Math.min(dt, 50) / 1000
  const { x, y, len, hatch, wash, M } = D, s = isSmall(), lw = s ? 2.1 : 3, ox = W / 2 - v.cam
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0); ctx.clearRect(0, 0, W, H); ctx.globalAlpha = 1 - v.fade
  ctx.translate(W / 2, H * 0.6); ctx.scale(v.zoom, v.zoom); ctx.translate(-W / 2, -H * 0.6); ctx.translate(ox, v.gy); ctx.lineCap = 'round'; ctx.lineJoin = 'round'
  const l = -ox - 40, r = -ox + W + 40
  if (v.wash > 0) { ctx.save(); ctx.globalCompositeOperation = 'multiply'; for (const [p, c] of wash) { if (p[0][0] > r + U * 3 || p[0][0] < l - U * 3) continue; ctx.globalAlpha = (1 - v.fade) * v.wash; ctx.fillStyle = c; ctx.beginPath(); for (const q of p) ctx.lineTo(q[0], q[1]); ctx.fill() } ctx.restore() }
  // 排線
  const pen = v.pen; ctx.strokeStyle = INK
  const by = new Map(); for (const h of hatch) { if (h[5] >= pen || Math.max(h[0], h[2]) < l || Math.min(h[0], h[2]) > r) continue; const k = clamp(0, 1, (pen - h[5]) / h[6]); let p = by.get(h[4]); if (!p) by.set(h[4], p = new Path2D()); p.moveTo(h[0], h[1]); p.lineTo(h[0] + (h[2] - h[0]) * k, h[1] + (h[3] - h[1]) * k) }
  for (const [w, p] of by) { ctx.lineWidth = w * (s ? 0.72 : 1); ctx.stroke(p) }
  { const b = M.bust0, k = clamp(0, 1.4, (pen - b.at - (b.to - b.at) * 0.25) / ((b.to - b.at) * 0.62)), { c, w, h } = D.bust, X = b.x - w / 2, Y = b.y - b.S * 1.03
    if (k > 0 && X < r && X + w > l) { if (k >= 1.4) ctx.drawImage(c, X, Y, w, h); else { const n = 45, sh = c.height / n; for (let i = 0; i < n; i++) { const q = clamp(0, 1, k * 1.0 - i / n * 0.4 + 0.0) ; if (q > 0) ctx.drawImage(c, 0, i * sh, c.width * q, sh, X, Y + i * h / n, w * q, h / n) } } } }
  // 主線：粗細隨速度微變
  let hi = len.length - 1, lo = 0; while (lo < hi) { const m = (lo + hi) >> 1; len[m] < pen ? lo = m + 1 : hi = m } const n = lo
  for (let i = 0; i < n;) { while (i < n && (x[i] < l || x[i] > r)) i++; if (i >= n) break; ctx.lineWidth = lw * (0.82 + 0.3 * Math.sin(len[i] * 0.011) ** 2); ctx.beginPath(); ctx.moveTo(x[i], y[i]); let c = 0; while (i < n - 1 && c++ < 26 && x[i] >= l && x[i] <= r) { i++; ctx.lineTo(x[i], y[i]) } ctx.stroke(); if (i >= n - 1) break; if (c < 2) i++ }
  const k = n ? (pen - len[n - 1]) / Math.max(1e-6, len[n] - len[n - 1]) : 0, tx = n ? x[n - 1] + (x[n] - x[n - 1]) * clamp(0, 1, k) : x[0], ty = n ? y[n - 1] + (y[n] - y[n - 1]) * clamp(0, 1, k) : y[0]
  if (n) { ctx.lineWidth = lw; ctx.beginPath(); ctx.moveTo(x[n - 1], y[n - 1]); ctx.lineTo(tx, ty); ctx.stroke() }
  // 還沒畫下去的線：在前面飄；蘇格拉底發問時變成紅粉筆，打一個圈
  const loose = 1 - sm(M.end - U * 2.4, M.end - U * 0.6, pen)
  if (loose > 0 && pen < M.end) {
    const R = U * (s ? 0.26 : 0.24), at = U * 0.62, P = []; for (let q = 0; q <= r - tx + 60; q += 5) { const g = sm(at - R * 1.6, at + R * 1.6, q) * Math.PI * 2, amp = sm(0, U * 0.9, q)
      P.push([tx + q + Math.sin(g) * R * 1.5 * v.ask, ty * (1 - sm(0, U * 0.7, q)) - amp * U * (0.05 + 0.055 * Math.sin(q / U * 2.6 - time * 0.9) + 0.02 * Math.sin(q / U * 7 + time * 1.3)) * (1 - v.ask * 0.6) - (1 - Math.cos(g)) * R * v.ask]) }
    const line = (o) => { ctx.beginPath(); P.forEach(([a, b], i) => ctx.lineTo(a + (o ? Math.sin(i * 1.7 + o * 9) * o : 0), b + (o ? Math.cos(i * 2.3 + o * 5) * o : 0))); ctx.stroke() }
    ctx.globalAlpha = (1 - v.fade) * loose * (1 - v.ask); ctx.lineWidth = lw * 0.62; if (v.ask < 1) line(0)
    if (v.ask > 0) { ctx.strokeStyle = CHALK; ctx.globalAlpha = (1 - v.fade) * v.ask * 0.9; ctx.lineWidth = lw * 1.5; line(0); ctx.globalAlpha *= 0.5; ctx.lineWidth = 1; ctx.setLineDash([3, 2, 1, 4]); line(1.8); line(2.6); ctx.setLineDash([]); ctx.strokeStyle = INK }
    ctx.globalAlpha = 1 - v.fade; ctx.fillStyle = v.ask > 0.5 ? CHALK : INK; ctx.beginPath(); ctx.arc(tx, ty, lw * 1.7, 0, 7); ctx.fill()
  }
  if (v.form > 0 && v.formA > 0 && form) { ctx.setTransform(dpr, 0, 0, dpr, 0, 0); ctx.globalAlpha = v.formA * (1 - v.fade); const c = Math.floor(form.length * v.form), seg = (a, b, w) => { ctx.lineWidth = lw * w; ctx.beginPath(); for (let i = a; i < Math.min(b + 1, c); i++) ctx.lineTo(form[i][0], form[i][1]); ctx.stroke() }, [a, b, d] = form.cuts // 底線粗，牽過去的線細
    seg(0, a, 0.34); seg(a, b, 0.72); seg(b, d, 0.34); seg(d, form.length, 0.72) }
}

if (still) {
  const paint = () => { size(); v.pen = 1e9; v.cam = D.M.temple; v.gy = H * 0.9; draw() }
  paint(); addEventListener('resize', paint); setupLogin({ home: HOME }); $('#login-title').dataset.latin = 'Cvria'
} else start()

function start() {
  let opening = null, tl, st, w0 = innerWidth
  const quick = quickLogin({
    story: () => ({ st, tl }),
    onOpen: () => opening?.pause(), onBack: () => opening?.play(),
    scene(t) { // 眼前的線往左抽走，換成門：一筆畫完門，再畫出兩條欄位底線
      const side = Math.min(W * 0.5, 620)
      t.to(v, { cam: `+=${side}`, duration: 0.34, ease: 'power2.in' }, 0).to(v, { fade: 1, duration: 0.3, ease: 'power1.in' }, 0.02)
        .set(v, { cam: D.M.doorX - side, pen: D.M.portal, gy: H - D.base, ask: 0, formA: 1 }, 0.35)
        .to(v, { fade: 0, duration: 0.14 }, 0.36).to(v, { cam: D.M.doorX, duration: 0.5, ease: 'power3.out' }, 0.36).to(v, { pen: D.M.end, duration: 0.8, ease: 'power1.inOut' }, 0.36)
        .to('.login-wrap', { opacity: 1, duration: 0.4, ease: 'power1.out' }, 0.72).call(() => { form = measure() }, null, 0.36).to(v, { form: 1, duration: 0.55, ease: 'power1.inOut' }, 0.78)
    },
  })
  const login = setupLogin({
    home: HOME, quick,
    leave(done) { gsap.timeline({ onComplete: done }).to(v, { wash: 1, duration: 0.9, ease: 'power1.inOut' }, 0).to('.login-wrap', { opacity: 0, duration: 0.4 }, 0.5).to(v, { formA: 0, duration: 0.3 }, 0.5).to(v, { zoom: isSmall() ? 1.9 : 3.4, duration: 1.3, ease: 'power3.in' }, 0.7).to(v, { fade: 1, duration: 0.5 }, 1.5) },
  })
  $('#login-title').dataset.latin = 'Cvria'
  size(); build()

  function build() {
    const { M } = D, s = isSmall(), hero = s ? U * 0.02 : 0.02 * U; v.pen = M.hero; v.cam = hero; v.gy = ground()
    form = null; tl = gsap.timeline({ defaults: { ease: 'none' }, paused: true })
    const beat = (el, a, b, y = 18) => { tl.fromTo(el, { opacity: 0, y }, { opacity: 1, y: 0, duration: 2, ease: 'power2.out' }, a); if (b) tl.to(el, { opacity: 0, y: -y, duration: 1.4, ease: 'power2.in' }, b) }
    const go = (pen, cam, t, d, ease = 'sine.inOut') => { tl.to(v, { pen, duration: d, ease }, t); tl.to(v, { cam, duration: d, ease }, t + 0.4) }
    const [y1, a1, y2, a2, y3, a3] = gsap.utils.toArray('.talk .sky')
    gsap.set('.hero, .cue', { opacity: 1 })
    tl.to('.hero', { opacity: 0, y: -30, duration: 3, ease: 'power1.in' }, 1).to('.cue', { opacity: 0, duration: 1.5 }, 0.5)
    tl.fromTo('.tag', { opacity: 0 }, { opacity: 1, duration: 1.5 }, 6).to('.tag', { opacity: 0, duration: 1.5 }, 66)
    const lean = s ? 0.12 * U : 0.3 * U // 鏡頭略往前，留位置給飄著的線
    go(M.one, M.gap1 + lean, 1, 11); beat(y1, 6, 14)
    tl.to(v, { ask: 1, duration: 3, ease: 'power2.inOut' }, 13.5); beat(a1, 15.5, 22); tl.to(v, { ask: 0, duration: 2.4, ease: 'power2.inOut' }, 21.5)
    go(M.two, M.gap2 + lean, 22, 12); beat(y2, 24.5, 34)
    tl.to(v, { ask: 1, duration: 3, ease: 'power2.inOut' }, 33.5); beat(a2, 35.5, 42); tl.to(v, { ask: 0, duration: 2.4, ease: 'power2.inOut' }, 41.5)
    go(M.three, M.gap3 - (s ? 0.9 : 1.1) * U, 42, 13); beat(y3, 44.5, 55)
    go(M.bust, M.bustX, 53.5, 10); beat(a3, 60, 68)
    beat('.last', 69.5, 76)
    tl.to(v, { pen: M.end, duration: 14, ease: 'sine.inOut' }, 76).to(v, { cam: M.doorX, duration: 10, ease: 'power2.inOut' }, 75).to(v, { gy: H - D.base, duration: 9, ease: 'power2.inOut' }, 75.5)
    tl.fromTo('.login-wrap', { opacity: 0 }, { opacity: 1, duration: 3, ease: 'power1.out' }, 89)
    tl.fromTo(v, { form: 0 }, { form: 1, duration: 6, ease: 'power1.inOut' }, 88.5).set({}, {}, 96)
    const wrap = $('.login-wrap'); wrap.classList.add('one-line')
    tl.eventCallback('onUpdate', () => { if (!form && tl.time() > 80) form = measure() })
    st = ScrollTrigger.create({ trigger: '.track', start: 'top top', end: 'bottom bottom', animation: tl, scrub: 0.8, onUpdate: (x) => quick.active || login.setOpen(x.progress > 0.965) })
  }
  // 出現錯誤訊息時欄位會往下移，改由表單自己的底線接手
  new MutationObserver(() => { if ($('.form-error').textContent) { $('.login-wrap').classList.remove('one-line'); gsap.to(v, { formA: 0, duration: 0.25 }) } }).observe($('.form-error'), { childList: true })
  $('.login-wrap').addEventListener('scroll', () => { $('.login-wrap').classList.remove('one-line'); gsap.to(v, { formA: 0, duration: 0.2 }) }, { passive: true })
  gsap.ticker.add((_, dt) => { if (!document.hidden) draw(dt) })

  const q = new URLSearchParams(location.search)
  if (!q.has('login') && !q.has('error')) { // 開場：線從左邊進來，一筆畫完拱廊
    const full = D.M.hero; v.pen = U * 3.6
    opening = gsap.timeline().to(v, { pen: full, duration: 3.6, ease: 'power2.inOut' }, 0.15).from('.hero > *', { opacity: 0, y: 16, duration: 1.1, stagger: 0.16, ease: 'power3.out' }, 0.9).from('.cue span', { opacity: 0, duration: 1 }, 3)
    opening.eventCallback('onComplete', () => { opening = null })
    addEventListener('scroll', () => { if (opening) { opening.progress(1); tl.progress(tl.progress()) } }, { once: true, passive: true })
  }
  addEventListener('resize', () => {
    if (innerWidth === w0 && isSmall()) return
    quick.rebuild(() => { w0 = innerWidth; const p = st.progress; st.kill(); tl.kill(); gsap.set('.beat, .login-wrap', { clearProps: 'all' })
    Object.assign(v, { ask: 0, form: 0, formA: 1 }); size(); build(); ScrollTrigger.refresh(); scrollTo(0, p * st.end); tl.progress(p) })
  })
  addEventListener('pageshow', (e) => e.persisted && location.reload())
}
