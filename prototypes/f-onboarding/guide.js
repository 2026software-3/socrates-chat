// 首次使用指引的呈現層：遮罩開洞、紅粉筆框、字卡、鍵盤與焦點。不認識任何頁面，只吃 resolve() 給的步驟。
const PAD = 6, GAP = 14, EDGE = 16, CARD_W = 360, MOVE_MS = 320
const FOCUSABLE = 'a[href],button:not([disabled]),input:not([disabled]),textarea:not([disabled])'
const ease = (t) => 1 - Math.pow(1 - t, 3)

const union = (els) => {
  const r = els.map((e) => e.getBoundingClientRect())
  const x = Math.min(...r.map((q) => q.left)), y = Math.min(...r.map((q) => q.top))
  return { x: x - PAD, y: y - PAD, w: Math.max(...r.map((q) => q.right)) - x + PAD * 2, h: Math.max(...r.map((q) => q.bottom)) - y + PAD * 2 }
}
const clip = (r, { top, bottom, left = 0, right = innerWidth }) => {
  const x = Math.max(left + 2, r.x), y = Math.max(top, r.y)
  return { x, y, w: Math.max(0, Math.min(right - 2, r.x + r.w) - x), h: Math.max(0, Math.min(bottom, r.y + r.h) - y) }
}

export function createGuide({ copy, icon, total, reduced, onSkip, onDone }) {
  const root = document.createElement('div')
  root.className = 'guide'
  root.hidden = true
  root.innerHTML = `<div class="guide-scrim"></div>
    <svg class="guide-rim" aria-hidden="true"><rect pathLength="1"/></svg>
    <section class="guide-card" role="dialog" aria-labelledby="guide-title" aria-describedby="guide-body" tabindex="-1"></section>`
  document.body.append(root)
  const scrim = root.querySelector('.guide-scrim'), rim = root.querySelector('rect'), card = root.querySelector('.guide-card')
  let step = null, from = null, now = null, startedAt = 0, raf = 0

  const targets = () => step.targets.filter((e) => e.isConnected)

  function render() {
    const c = copy(), t = c[step.text]
    card.innerHTML = `
      <div class="guide-progress"><span class="type-note">${c.progress(step.index, total)}</span>
        <span class="guide-ticks" aria-hidden="true">${Array.from({ length: total }, (_, i) => `<i class="${i < step.index ? 'on' : ''}"></i>`).join('')}</span></div>
      <h2 id="guide-title" class="type-h3">${t.title}</h2>
      <p id="guide-body" class="type-body">${t.body}</p>
      <div class="guide-actions">
        ${step.last ? '' : `<button class="btn ghost" data-act="skip">${c.skip}</button>`}
        <span class="grow"></span>
        ${step.back ? `<button class="btn quiet" data-act="back">${icon('arrow-left')}${c.back}</button>` : ''}
        ${step.next ? `<button class="btn primary" data-act="next">${c.next}${icon('arrow-right')}</button>` : ''}
        ${step.last ? `<button class="btn primary" data-act="done">${c.done}</button>` : ''}
      </div>`
  }

  // 手機字卡固定貼底（目標在下半部就放目標上方）；平板以上放在目標旁邊，依序試右、下、上、左。
  function place(rect) {
    const phone = innerWidth < 768
    const w = phone ? innerWidth - EDGE * 2 : CARD_W
    card.style.width = `${w}px`
    const h = card.offsetHeight
    if (!phone) {
      const cx = (x) => Math.min(Math.max(EDGE, x), innerWidth - w - EDGE)
      const cy = (y) => Math.min(Math.max(EDGE, y), innerHeight - h - EDGE)
      const spots = [
        ['right', rect.x + rect.w + GAP, cy(rect.y), rect.x + rect.w + GAP + w <= innerWidth - EDGE],
        ['below', cx(rect.x), rect.y + rect.h + GAP, rect.y + rect.h + GAP + h <= innerHeight - EDGE],
        ['above', cx(rect.x), rect.y - GAP - h, rect.y - GAP - h >= EDGE],
        ['left', rect.x - GAP - w, cy(rect.y), rect.x - GAP - w >= EDGE],
      ]
      const s = spots.find((q) => q[3])
      if (s) return { side: s[0], x: s[1], y: s[2], top: 0, bottom: innerHeight }
    }
    if (!phone && innerHeight < 560) {
      // 手機橫放：上下都放不下，字卡靠邊站，讓開主要按鈕那一側
      const act = step.focus?.getBoundingClientRect()
      const onLeft = act && act.left + act.width / 2 > innerWidth / 2
      const x = onLeft ? EDGE : innerWidth - w - EDGE
      return { side: 'edge', x, y: Math.max(EDGE, innerHeight - h - EDGE), top: 0, bottom: innerHeight, ...(onLeft ? { left: x + w + GAP } : { right: x - GAP }) }
    }
    const x = phone ? EDGE : innerWidth - w - EDGE
    const low = rect.y > innerHeight / 2
    const y = low ? Math.max(EDGE, rect.y - GAP - h) : innerHeight - h - EDGE
    return { side: 'dock', x, y, top: 0, bottom: low ? innerHeight : y - GAP }
  }

  function frame(time) {
    if (!step) return
    const els = targets()
    if (els.length === 0) return hide() // 目標消失：立刻收掉遮罩，不把人卡住
    const main = union(els)
    const spot = place(main)
    const goal = [clip(main, spot), ...step.also.filter((e) => e.isConnected).map((e) => clip(union([e]), spot))]
    const p = reduced() || !from ? 1 : Math.min(1, (time - startedAt) / MOVE_MS)
    const k = ease(p)
    now = goal.map((g, i) => { const a = from?.[i] ?? g; return { x: a.x + (g.x - a.x) * k, y: a.y + (g.y - a.y) * k, w: a.w + (g.w - a.w) * k, h: a.h + (g.h - a.h) * k } })
    const hole = now.map((r) => `M${r.x} ${r.y}h${r.w}v${r.h}h${-r.w}z`).join('')
    scrim.style.clipPath = `path(evenodd, "M0 0H${innerWidth}V${innerHeight}H0z${hole}")`
    for (const [a, v] of [['x', now[0].x], ['y', now[0].y], ['width', now[0].w], ['height', now[0].h]]) rim.setAttribute(a, Math.max(0, v))
    card.style.translate = `${Math.round(spot.x)}px ${Math.round(spot.y)}px`
    card.dataset.side = spot.side
    raf = requestAnimationFrame(frame)
  }

  function reveal() {
    // 先捲到看得見：字卡佔掉的高度要扣掉，主要按鈕一定要露出來
    const all = union(targets()), spot = place(all), bar = step.topInset
    const room = spot.bottom - bar
    const main = all.h > room ? union([targets()[0]]) : all // 整組放不下時，至少第一個要完整
    if (main.y >= bar && main.y + main.h <= spot.bottom) return
    const act = step.focus?.getBoundingClientRect()
    let by = main.y - bar - 8
    if (main.h > room && act && act.bottom - by > spot.bottom - 8) by = act.bottom - spot.bottom + 16
    scrollBy({ top: by, behavior: 'instant' })
  }

  // 字型載入或轉向會改變字卡高度，要重新讓出目標
  new ResizeObserver(() => { if (step) reveal() }).observe(card)

  function show(next) {
    from = null
    step = next
    document.querySelectorAll('[data-shell]').forEach((e) => { e.inert = !step.targets.some((t) => e.contains(t)) })
    render()
    root.hidden = false
    reveal()
    cancelAnimationFrame(raf)
    startedAt = performance.now()
    root.classList.remove('in'); void root.offsetWidth; root.classList.add('in')
    frame(startedAt)
    card.focus({ preventScroll: true })
  }

  function hide(focus) {
    step = null
    cancelAnimationFrame(raf)
    root.hidden = true
    root.classList.remove('in')
    document.querySelectorAll('[data-shell]').forEach((e) => { e.inert = false })
    focus?.focus({ preventScroll: true })
  }

  function skip() { const f = step.focus; hide(f); onSkip() }
  function done() { const f = step.focus; hide(f); onDone() }

  card.addEventListener('click', (e) => {
    const act = e.target.closest('[data-act]')?.dataset.act
    if (act === 'skip') skip()
    else if (act === 'done') done()
    else if (act === 'next') step.next()
    else if (act === 'back') step.back()
  })

  scrim.addEventListener('pointerdown', (e) => e.preventDefault()) // 點暗處沒有作用，焦點也留在字卡

  document.addEventListener('keydown', (e) => {
    if (!step || e.isComposing) return
    if (e.key === 'Escape') { e.preventDefault(); step.last ? done() : skip(); return }
    if (e.key !== 'Tab') return
    // Tab 在「字卡按鈕 → 亮起來的目標」之間循環，兩邊都用得到
    const ring = [card, ...step.targets].flatMap((el, i) => [...(i && el.matches(FOCUSABLE) ? [el] : []), ...el.querySelectorAll(FOCUSABLE)])
    const at = ring.indexOf(document.activeElement)
    e.preventDefault()
    const to = ring[at < 0 ? (e.shiftKey ? ring.length - 1 : 0) : (at + (e.shiftKey ? -1 : 1) + ring.length) % ring.length]
    to.focus({ preventScroll: true })
    const r = to.getBoundingClientRect(), floor = card.dataset.side === 'dock' && !card.contains(to) && card.getBoundingClientRect().top > innerHeight / 3 ? card.getBoundingClientRect().top - GAP : innerHeight
    if (!card.contains(to) && step.scrolls && (r.top < step.topInset || r.bottom > floor)) scrollBy({ top: r.bottom - floor + 24, behavior: 'instant' })
  })

  return { show, hide, done, relabel: () => step && render(), get step() { return step } }
}
