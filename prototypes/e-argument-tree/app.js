(() => {
const P = { claim:'<path d="M5 22V3h14l-3 5 3 5H5"/>', premise:'<path d="M15 14c.2-1 .7-1.7 1.5-2.5 1-.9 1.5-2.2 1.5-3.5A6 6 0 0 0 6 8c0 1 .2 2.2 1.5 3.5.7.7 1.3 1.5 1.5 2.5M9 18h6M10 22h4"/>',
 rebuttal:'<path d="M8 3 4 7l4 4M4 7h16M16 21l4-4-4-4M20 17H4"/>', boundary:'<path d="M3 7V5a2 2 0 0 1 2-2h2M17 3h2a2 2 0 0 1 2 2v2M21 17v2a2 2 0 0 1-2 2h-2M7 21H5a2 2 0 0 1-2-2v-2"/>',
 precision:'<path d="M22 17a2 2 0 0 1-2 2H6.828a2 2 0 0 0-1.414.586l-2.202 2.202A.71.71 0 0 1 2 21.286V5a2 2 0 0 1 2-2h16a2 2 0 0 1 2 2zM12 8v6M9 11h6"/>',
 independent_judgment:'<circle cx="12" cy="12" r="10"/><path d="M9.09 9a3 3 0 0 1 5.83 1c0 2-3 3-3 3M12 17h.01"/>', opposing_proposition:'<path d="M12 3l2 7 7 2-7 2-2 7-2-7-7-2 7-2z"/>',
 back:'<path d="m12 19-7-7 7-7M19 12H5"/>', next:'<path d="M5 12h14M12 5l7 7-7 7"/>', x:'<path d="M18 6 6 18M6 6l12 12"/>', retry:'<path d="M21 12a9 9 0 1 1-9-9c2.52 0 4.93 1 6.74 2.74L21 8M21 3v5h-5"/>', down:'<path d="M12 5v14M19 12l-7 7-7-7"/>', up:'<path d="M12 19V5M5 12l7-7 7 7"/>', archive:'<rect width="20" height="5" x="2" y="3" rx="1"/><path d="M4 8v11a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8M10 12h4"/>' }
const ico = k => `<svg class="i" viewBox="0 0 24 24" aria-hidden="true">${P[k]}</svg>`
const esc = s => String(s).replace(/[&<>"]/g, c => ({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;'}[c]))
const app = document.getElementById('app')
let q, t, tree, sel, lens, tab, focus, talk, open, asList = false, reveal = true

/** API 的 tree → 畫面用的形狀。節點 ID 由模型產生、可含任何字元，所以畫面另編自己的鍵 */
function fromApi(api, messages) {
  const by = {}; let i = 0
  const add = (n, parent) => { const m = { ...n, id: 'n' + i++, parent }; by[m.id] = m; m.children = n.children.map(c => add(c, m.id)); m.past = !!parent && m.children.some(c => c.relation === 'attack' && c.source_round > n.source_round); return m }
  const roots = { now: Object.assign(add(api.root, null), { now: true }) }, tr = api.transitions?.[0] // 舊資料沒有 transitions
  let turn
  if (api.original_root) roots.first = Object.assign(add(api.original_root, null), { first: true })
  if (roots.first) turn = by.turn = { id: 'turn', turn: true, kind: 'rebuttal', label: tr.label, source_round: tr.source_round, evidence: tr.evidence, children: [] }
  return { roots, turn, by, title: api.title, messages, key: q.data + q.state }
}
/** 分析輪次：和後端 parse_transcript 同一套規則。AI 訊息先收著；連續的學生發言併成同一輪 */
function roundsOf(messages) { const out = []; let ai = [], user = false
  for (const m of messages) if (m.role === 'ai') { ai.push(m.content); user = false } else if (user) out.at(-1).user.push(m.content); else { out.push({ ai, user: [m.content] }); ai = []; user = true }
  return out }
window.roundsOf = roundsOf

// 範例 → 現行 API 的形狀。正式前端直接用 API 的 root／original_root／transitions，不需要這段。
function build() {
  const api = window.TREES?.[q.state === 'one' ? 'one' : q.data]
  if (api) return fromApi(api.tree, api.messages)
  const nodes = structuredClone(window.SAMPLE.nodes)
  for (const n of nodes) if (n.label.startsWith('【已放棄】')) { n.past = true; n.label = n.label.slice(5) }
  if (q.data === 'long') nodes.forEach((n, i) => { n.label += i % 3 ? '，而且這個想法在不同情況下可能需要重新考慮，不能只看單一案子就下結論' : '（Constitutional Court Judgment 113-Hsien-Pan-8, proportionality）'; n.evidence = Array(4).fill(n.evidence).join('') })
  if (q.data === 'many') for (const k of [1, 2]) for (const n of window.SAMPLE.nodes.slice(2, 16)) {
    const local = window.SAMPLE.nodes.slice(2, 16).some(m => m.id === n.parent)
    nodes.push({ ...n, label: n.label.replace('【已放棄】', ''), id: n.id + '-' + k, parent: local ? n.parent + '-' + k : k === 1 ? (n.parent === 'T2-R1' ? 'T2-J1' : 'T2-J2') : n.parent })
  }
  const by = Object.fromEntries(nodes.map(n => [n.id, n]))
  const now = by['T2-C0'], old = by['T2-R1']
  if (q.data !== 'single') { old.parent = old.relation = null; old.kind = 'claim'; old.past = false; old.first = true }
  now.now = true
  if (q.state === 'one') return { roots: { now }, by: { [now.id]: Object.assign(now, { children: [] }) } }
  nodes.forEach(n => n.children = nodes.filter(m => m.parent === n.id))
  const roots = { now }
  let turn
  if (old.first) { roots.first = old; turn = { id: 'turn', turn: true, kind: 'rebuttal', label: '改成先暫緩執行，等配套與社會共識', source_round: now.source_round, evidence: now.evidence, children: [] }; by.turn = turn }
  return { roots, turn, by }
}
const walk = (n, f, d = 0) => { f(n, d); n.children.forEach(c => walk(c, f, d + 1)) }
const depth = n => { let m = 0; walk(n, (_, d) => m = Math.max(m, d)); return m }
function inLens(n) {
  if (lens === 'all') return true
  if (lens === 'open') return n.kind === 'independent_judgment'
  if (lens === 'change') return !!(n.turn || n.first || n.now || n.past || n.kind === 'rebuttal')
  let m = n; while (m && !m.now) { if (m.kind !== 'premise' && m.kind !== 'claim') return false; m = tree.by[m.parent] } return !!m
}
const name = n => n.turn ? t.turn : n.now ? t.now : n.first ? t.first : t.kind[n.kind]
const lensStops = () => { const a = []; for (const r of [tree.roots.now, tree.turn, tree.roots.first]) if (r) walk(r, n => { if (inLens(n)) a.push(n.id) }); return a }
const relText = n => n.parent ? t.to(t.rel[n.relation], tree.by[n.parent].label) : ''
function card(n, { tag = 'button', rel = false, act = 'sel', extra = '' } = {}) {
  const cls = ['node', n.kind, n.now && 'now', n.first && 'first', n.past && 'past', n.turn && 'turn', sel === n.id && act === 'sel' && 'sel', !inLens(n) && 'dim'].filter(Boolean).join(' ')
  const h = `<span class="h">${ico(n.turn ? 'down' : n.kind)}<span>${name(n)}</span>${n.past ? `<span class="pt">${t.past}</span>` : ''}<span class="r">${t.round(n.source_round)}</span></span><span class="l">${esc(n.label)}</span>${rel && n.parent ? `<span class="p">${esc(relText(n))}</span>` : n.parent ? `<span class="sr">${esc(relText(n))}</span>` : ''}${extra}`
  return tag === 'div' ? `<div class="${cls}">${h}</div>` : `<button class="${cls}" data-${act}="${n.id}" ${act === 'sel' ? `aria-expanded="${sel === n.id}"` : ''}>${h}</button>`
}
function quote(n, cls) {
  const ai = n.kind === 'opposing_proposition'
  return `<div class="quote ${cls} ${ai ? 'ai' : ''}" id="quote" role="region" tabindex="-1" aria-label="${ai ? t.ai_said(n.source_round) : t.said(n.source_round)}"><div><p class="note">${ai ? t.ai_said(n.source_round) : t.said(n.source_round)}</p><blockquote>${esc(n.evidence)}</blockquote></div><div class="act"><button class="btn" data-go="${n.source_round}">${t.go(n.source_round)}${ico('next')}</button>${cls === 'climbq' ? '' : `<button class="icon" data-close aria-label="${t.close}">${ico('x')}</button>`}</div></div>`
}
const listOf = (n, f) => `<li>${f(n)}${n.children.length ? `<ul>${n.children.map(c => listOf(c, f)).join('')}</ul>` : ''}</li>`

// ---------- 版面 ----------
function edge(a, b, rel, on, dim, vertical) { // a=子 b=父
  const [x1, y1] = a, [x2, y2] = b, d = vertical ? `M${x1} ${y1}C${x1} ${(y1 + y2) / 2} ${x2} ${(y1 + y2) / 2} ${x2} ${y2}` : `M${x1} ${y1}C${(x1 + x2) / 2} ${y1} ${(x1 + x2) / 2} ${y2} ${x2} ${y2}`
  const c = (on ? ' on' : '') + (dim ? ' dim' : '')
  return `<path class="edge ${rel}${c}" d="${d}"/>` + (rel === 'qualify' ? `<path class="edge qualify2${c}" d="${d}"/>` : '')
}
const EL = (g, id) => g.querySelector(`[data-sel="${id}"]`)
const put = (g, id, x, y, w) => { const e = EL(g, id); e.style.left = x + 'px'; e.style.top = y + 'px'; return e.pos = { x, y, w, h: e.offsetHeight } }
const edgeState = n => [sel === n.id || sel === n.parent, !inLens(n) || !inLens(tree.by[n.parent])]

/** 橫向的樹：dir=1 往右長，-1 往左長；root 位置由外面決定。回傳高度。 */
function sideways(g, root, x0, y0, w, gap, dir, skipRoot, topAlign) {
  const H = {}, size = n => H[n.id] = Math.max(n === root && skipRoot ? 0 : EL(g, n.id).offsetHeight, n.children.reduce((s, c) => s + size(c) + 14, -14))
  size(root)
  const place = (n, d, y) => { const h = EL(g, n.id).offsetHeight
    if (!(n === root && skipRoot)) put(g, n.id, x0 + dir * d * (w + gap), topAlign ? y : y + (H[n.id] - h) / 2, w)
    let cy = topAlign ? y : y + (H[n.id] - (n.children.reduce((s, c) => s + H[c.id] + 14, -14))) / 2
    n.children.forEach(c => { place(c, d + 1, cy); cy += H[c.id] + 14 }) }
  place(root, 0, y0); return H[root.id]
}
function drawSide(g, roots) {
  let s = ''
  roots.forEach(r => walk(r, n => { if (!n.parent) return
    const a = EL(g, n.id).pos, b = EL(g, n.parent).pos, right = a.x > b.x, i = tree.by[n.parent].children.indexOf(n), k = tree.by[n.parent].children.length
    const py = b.y + b.h * (i + 1) / (k + 1)
    s += edge([right ? a.x : a.x + a.w, a.y + a.h / 2], [right ? b.x + b.w : b.x, py], n.relation, ...edgeState(n)) }))
  return s
}
const setW = (g, w) => g.querySelectorAll('.node').forEach(e => e.style.width = w + 'px')

function planB(host) {
  const W = host.clientWidth, { now, first } = tree.roots
  const cols = depth(now) + (first ? depth(first) + 1 : 1), gap = 40, w = Math.min(280, (W - (cols - 1) * gap) / cols)
  if (W >= 1000 && first && w >= 170) { // 對開：左頁起初、右頁目前
    host.innerHTML = `<div class="graph"><svg class="w" aria-hidden="true"></svg><ul>${listOf(first, card)}<li>${card(tree.turn)}</li>${listOf(now, card)}</ul></div>`
    const g = host.firstChild; setW(g, w); g.style.height = '10px'
    const cx = (W - (cols * w + (cols - 1) * gap)) / 2 + depth(first) * (w + gap)
    const sum = r => { const f = n => Math.max(n === r ? 0 : EL(g, n.id).offsetHeight, n.children.reduce((s, c) => s + f(c) + 14, -14)); return f(r) }
    const h1 = sum(first), h2 = sum(now), hs = [first.id, 'turn', now.id].map(i => EL(g, i).offsetHeight), hc = hs[0] + hs[1] + hs[2] + 72, H = Math.max(h1, h2, hc)
    sideways(g, first, cx, (H - h1) / 2, w, gap, -1, true); sideways(g, now, cx, (H - h2) / 2, w, gap, 1, true)
    let y = (H - hc) / 2; const a = put(g, first.id, cx, y, w); y += hs[0] + 36; const m = put(g, 'turn', cx, y, w); y += hs[1] + 36; const b = put(g, now.id, cx, y, w)
    const mid = cx + w / 2
    g.style.height = H + 'px'
    g.querySelector('svg').innerHTML = drawSide(g, [first, now]) + `<path class="edge turn" d="M${mid} ${a.y + a.h}V${m.y}M${mid} ${m.y + m.h}V${b.y - 2}M${mid - 6} ${b.y - 10}l6 8 6-8"/>`
    return 'dock'
  }
  const cur = first && tab === 'first' ? first : now, cw = Math.min(300, (W - depth(cur) * 36) / (depth(cur) + 1))
  if (W >= 640 && cw >= 160) { // 平板：一次一頁
    host.innerHTML = tabs() + `<div class="graph"><svg class="w" aria-hidden="true"></svg><ul>${listOf(cur, card)}</ul></div>` + (first ? `<div class="turnbox" style="margin-top:16px">${card(tree.turn)}</div>` : '')
    const g = host.querySelector('.graph'); setW(g, cw); g.style.height = sideways(g, cur, 0, 0, cw, 36, 1, false, true) + 'px'; g.querySelector('svg').innerHTML = drawSide(g, [cur]); return 'dock'
  }
  return outline(host)
}
const tabs = () => tree.roots.first ? `<div class="tabs" role="group" aria-label="${t.title}">${['now', 'first'].map(k => `<button data-tab="${k}" aria-pressed="${(tab || 'now') === k}">${t[k]}</button>`).join('')}</div>` : ''

function outline(host) {
  const total = Object.keys(tree.by).length
  const item = (n, d) => { const fold = total > 24 && d >= 1 && n.children.length && !open.has(n.id)
    return `<li data-rel="${n.relation || ''}" data-n="${n.id}">${card(n, { rel: d > 5 })}${sel === n.id ? quote(n, 'inline') : ''}${fold ? `<button class="fold" data-fold="${n.id}" aria-expanded="false">＋ ${t.more(count(n))}</button>` : n.children.length ? `<ul>${n.children.map(c => item(c, d + 1)).join('')}</ul>` : ''}</li>` }
  const { now, first } = tree.roots
  host.innerHTML = `<div class="outline"><ul style="padding:0;margin:0">${item(now, 0)}</ul>${first ? `<div class="turnbox">${card(tree.turn)}${sel === 'turn' ? quote(tree.turn, 'inline') : ''}</div><ul style="padding:0;margin:0">${item(first, 0)}</ul>` : ''}</div>`
  rails(host); return 'inline'
}
const count = n => { let c = -1; walk(n, () => c++); return c }
function rails(host) { // 每個子節點一條自己的線，畫出關係的線型
  host.querySelectorAll('.outline ul ul > li').forEach(li => { const n = tree.by[li.dataset.n], deep = getComputedStyle(li.parentNode).paddingInlineStart === '0px'
    if (deep) return
    const prev = li.previousElementSibling, up = prev ? prev.offsetHeight + 10 : 0
    li.insertAdjacentHTML('afterbegin', `<svg class="rail" height="40" aria-hidden="true"><path class="edge" style="stroke:var(--ink-faint);stroke-width:1" d="M6 ${prev ? -up + 24 : 0}V24"/>${edge([18, 24], [6, 24], n.relation, ...edgeState(n))}</svg>`) })
}

function planA(host) {
  const W = host.clientWidth, { now, first } = tree.roots
  if (W < 700) return climb(host)
  const roots = first ? [first, now] : [now], w = 156, gx = 14, gy = 56, g0 = 90
  host.innerHTML = `<p class="note" id="pan" hidden>${t.pan}</p><div class="pan" tabindex="0" role="group" aria-label="${t.title}"><div class="graph"><svg class="w" aria-hidden="true"></svg><ul>${roots.map((r, i) => listOf(r, card) + (first && !i ? `<li>${card(tree.turn)}</li>` : '')).join('')}</ul></div></div>`
  const g = host.querySelector('.graph'); setW(g, w)
  const rows = []; roots.forEach(r => walk(r, (n, d) => rows[d] = Math.max(rows[d] || 0, EL(g, n.id).offsetHeight)))
  const yOf = d => { let y = 0; for (let i = rows.length - 1; i > d; i--) y += rows[i] + gy; return y }
  const S = {}, size = n => S[n.id] = Math.max(w, n.children.reduce((s, c) => s + size(c) + gx, -gx))
  let x = 0; const place = (n, d, x) => { const h = EL(g, n.id).offsetHeight; put(g, n.id, x + (S[n.id] - w) / 2, yOf(d) + (d ? rows[d] - h : 0), w); let cx = x + (S[n.id] - n.children.reduce((s, c) => s + S[c.id] + gx, -gx)) / 2; n.children.forEach(c => { place(c, d + 1, cx); cx += S[c.id] + gx }) }
  roots.forEach((r, i) => { size(r); place(r, 0, x); x += S[r.id] + (i < roots.length - 1 ? g0 : 0) })
  let s = ''; roots.forEach(r => walk(r, n => { if (!n.parent) return; const a = EL(g, n.id).pos, b = EL(g, n.parent).pos, k = tree.by[n.parent].children; s += edge([a.x + w / 2, a.y + a.h], [b.x + w * (k.indexOf(n) + 1) / (k.length + 1), b.y], n.relation, ...edgeState(n), true) }))
  if (first) { const a = EL(g, first.id).pos, b = EL(g, now.id).pos, y = yOf(0) + 30, mx = (a.x + w + b.x) / 2; const m = put(g, 'turn', mx - w / 2, y + 8, w); s += `<path class="edge turn" d="M${a.x + w} ${y}H${b.x - 2}M${b.x - 10} ${y - 6}l8 6-8 6"/>`; rows[0] = Math.max(rows[0], m.h + 40) }
  g.style.width = x + 'px'; g.style.height = yOf(0) + rows[0] + 'px'; g.querySelector('svg').innerHTML = s
  const pan = host.querySelector('.pan'); if (x > W) { document.getElementById('pan').hidden = false; pan.scrollLeft = pan.keep ?? EL(g, sel || now.id).pos.x - W / 2 + w / 2 } else g.style.margin = 'auto'
  return 'dock'
}
function climb(host) {
  const root = tree.roots.first && tab === 'first' ? tree.roots.first : tree.roots.now
  let n = tree.by[focus] || root; { let m = n; while (m.parent) m = tree.by[m.parent]; if (m !== root) n = root }
  const path = []; for (let m = tree.by[n.parent]; m; m = tree.by[m.parent]) path.unshift(m)
  host.innerHTML = tabs() + `<div class="climb">${n.children.length ? `<p class="note">${t.up} ${t.more(n.children.length)}</p><ul class="above">${n.children.map(c => `<li>${card(c, { act: 'focus', extra: c.children.length ? `<span class="p">↑ ${t.more(c.children.length)}</span>` : '' })}</li>`).join('')}</ul>` : `<p class="note">${t.leaf}</p>`}
   <svg class="stem" viewBox="0 0 20 24" aria-hidden="true"><path class="edge" d="M10 24V2M4 8l6-6 6 6"/></svg>
   <div class="focus" id="focus" tabindex="-1">${card(n, { tag: 'div', rel: true })}${quote(n, 'climbq inline')}</div>
   ${path.length ? `<nav class="crumb" aria-label="${t.path}">${path.map(m => `<button data-focus="${m.id}">↓ ${name(m)}・${t.round(m.source_round)}</button>`).join('')}</nav>` : ''}</div>`
  return 'inline'
}

function planC(host) {
  const all = Object.values(tree.by).filter(n => n !== tree.turn), rounds = [...new Set(all.map(n => n.source_round))].sort((a, b) => a - b), wide = host.clientWidth >= 900
  host.innerHTML = `<ol class="c-list" ${host.clientWidth >= 600 && !wide ? 'style="padding-inline-start:120px"' : ''}><svg class="w" aria-hidden="true"></svg>${rounds.map(r => `<li><h2>${t.round(r)}</h2><ul>${all.filter(n => n.source_round === r).map(n => `<li>${n.now && tree.turn ? card(tree.turn) + (!wide && sel === 'turn' ? quote(tree.turn, 'inline') : '') : ''}${card(n, { rel: true })}${!wide && sel === n.id ? quote(n, 'inline') : ''}</li>`).join('')}</ul></li>`).join('')}</ol>`
  const list = host.firstChild, L = list.getBoundingClientRect(), gut = parseFloat(getComputedStyle(list).paddingInlineStart), Y = id => { const r = EL(list, id).getBoundingClientRect(); return r.top - L.top + Math.min(r.height / 2, 24) }
  let s = ''; all.forEach(n => { if (!n.parent) return; const [on, dim] = edgeState(n); if (gut < 60 && !on) return
    const k = tree.by[n.parent].children.indexOf(n), a = Y(n.id), b = Y(n.parent) + (k - tree.by[n.parent].children.length / 2) * 3, r = Math.min(gut - 8, 14 + Math.abs(a - b) * .11), d = `M${gut} ${a}C${gut - r * 1.3} ${a} ${gut - r * 1.3} ${b} ${gut} ${b}`, c = (on ? ' on' : '') + (dim ? ' dim' : '')
    s += `<path class="edge ${n.relation}${c}" d="${d}"/>` + (n.relation === 'qualify' ? `<path class="edge qualify2${c}" d="${d}"/>` : '') })
  list.querySelector('svg').innerHTML = s
  return wide ? 'dock' : 'inline'
}

// D、E 用到的共用函式
const kit = () => ({ full: open.has('q' + sel), t, ico, name, lens, focus, asList, hit: inLens, stops: lensStops(), tree, sel, card, quote, list: n => listOf(n, card), on: n => sel === n.id || (n.parent && sel === n.parent), dim: n => !inLens(n) })
const art = s => window.PLANS.art[q.plan]?.[s] || ''

// ---------- 頁面 ----------
const legend = () => `<details class="legend" ${open.has('legend') ? 'open' : ''}><summary>${t.legend}</summary><ul>${[['premise', 'support'], ['rebuttal', 'attack'], ['boundary', 'qualify'], ['precision', 'precision'], ['independent_judgment', 'reflect']].map(([k, r]) => `<li><svg class="ln" aria-hidden="true">${edge([2, 6], [42, 6], r)}</svg>${ico(k)}${t.kind[k]}</li>`).join('')}</ul></details>`
const top = (b, title) => `<header class="top"><button class="link" ${talk ? 'data-back' : ''} aria-label="${b}">${ico('back')}<span>${b}</span></button><b>${title}</b><div class="pin"><i>III</i><span>${t.place}</span></div></header>`
const stateBox = (k, i, btn, bi, pic) => `<div class="state">${pic || ico(i)}<h2>${t[k + '_t']}</h2><p>${t[k + '_b']}</p><button class="btn primary">${btn}${ico(bi)}</button></div>`

function render() {
  document.body.classList.remove('cammode')
  document.documentElement.lang = { zh: 'zh-Hant', en: 'en', es: 'es' }[q.lang]
  if (talk) return renderTalk()
  const st = q.state, head = `<h1>${t.topic}</h1>`
  let body
  if (st === 'empty') body = head + stateBox('empty', 'claim', t.toList, 'next', art('empty'))
  else if (st === 'archived') body = head + stateBox('arch', 'archive', t.talk, 'next')
  else if (st === 'pending') body = head + `<div class="pend" role="status"><b>${t.pend_t}</b><p>${t.pend_b}</p></div><div class="skel" aria-hidden="true">${(innerWidth < 768 ? [[0, 0, 100], [8, 92, 92], [8, 184, 92], [16, 276, 84]] : [[38, 125, 24], [70, 0, 24], [70, 84, 24], [70, 168, 24], [70, 252, 24], [6, 40, 24], [6, 125, 24], [6, 210, 24]]).map(([l, y, w]) => `<div class="sk" style="left:${l}%;top:${y}px;width:${w}%;height:68px"></div>`).join('')}</div>`
  else if (st === 'slow') body = head + `<div class="alert info" role="status"><h2>${t.slow_t}</h2><p>${t.slow_b}</p><button class="btn">${ico('retry')}${t.check}</button></div>`
  else if (st === 'failed') body = head + `<div class="alert" role="alert"><h2>${t.fail_t}</h2><p>${t.fail_b}</p><button class="btn" data-retry>${ico('retry')}${t.retry}</button></div>`
  else if (st === 'quota') body = head + `<div class="alert info" role="status"><h2>${t.quota_t}</h2><p>${t.quota_b}</p></div>`
  else {
    const one = st === 'one'
    body = head + (q.lang === 'zh' && !one && q.data !== 'many' ? `<p>${esc(tree.title || window.SAMPLE.title)}</p>` : '') + (one ? '' : `<div class="bar"><div class="lens" role="group" aria-label="${t.lens}">${['all', 'support', 'change', 'open'].map(k => `<button data-lens="${k}" aria-pressed="${lens === k}">${t['l_' + k]}</button>`).join('')}</div>${q.plan === 'd' ? `<select class="lens-s" aria-label="${t.lens}">${['all', 'support', 'change', 'open'].map(k => `<option value="${k}" ${lens === k ? 'selected' : ''}>${t['l_' + k]}</option>`).join('')}</select><button class="swap" data-list>${asList ? t.asTree : t.asList}</button>` : ''}${q.plan < 'd' ? legend() : ''}</div>${q.plan > 'c' ? `<p class="note how">${t['how_' + q.plan]}</p>` : ''}<a class="skip" href="#after" data-skip>${t.skip}</a><p class="sr">${t.keys}</p>`) + `<div id="host" class="${reveal ? 'reveal' : ''}"></div><div id="dock"></div><div id="after" tabindex="-1"></div><p class="ai-note">${ico('opposing_proposition')}<span>${t.note}</span></p>`
  }
  app.innerHTML = top(t.back, t.title) + `<main>${body}</main>`
  const host = document.getElementById('host'); if (!host) return
  let mode
  if (st === 'one') { host.innerHTML = `<div class="solo">${art('one')}${card(tree.roots.now)}${sel ? quote(tree.roots.now, 'inline') : ''}<p>${t.one}</p><button class="btn">${t.talk}${ico('next')}</button></div>`; mode = 'inline' }
  else mode = ({ a: planA, b: planB, c: planC }[q.plan] || (h => window.PLANS[q.plan](h, kit())))(host)
  document.body.classList.toggle('cammode', mode === 'camera')
  if (mode === 'camera') { const n = document.querySelector('.ai-note span'); n.textContent = t.noteShort }
  if (mode === 'dock' && sel) document.getElementById('dock').outerHTML = quote(tree.by[sel], 'dock')
  if (reveal) setTimeout(() => host.classList.remove('reveal'), 1300); reveal = false
}
function renderTalk() {
  if (tree.messages) { app.innerHTML = top(t.backTree, t.conv) + `<main><div class="talk"><h1>${t.topic}</h1>${roundsOf(tree.messages).map((r, i) => `<section class="${i + 1 === talk ? 'hit' : ''}"><h2 id="r${i + 1}" tabindex="-1">${t.round(i + 1)}</h2>${r.ai.length ? `<p class="msg s"><span class="note">${t.soc}</span><br>${esc(r.ai.join('\n'))}</p>` : ''}${r.user.map(u => `<p class="msg u"><span class="note">${t.you}</span><br>${esc(u)}</p>`).join('')}</section>`).join('')}</div></main>`
    const h = document.getElementById('r' + talk); h.scrollIntoView({ block: 'start' }); h.focus({ preventScroll: true }); return }
  const by = {}; Object.values(tree.by).forEach(n => { if (!n.turn && !n.id.match(/-\d$/)) (by[n.source_round] ||= new Set).add(n.evidence) })
  app.innerHTML = top(t.backTree, t.conv) + `<main><div class="talk"><h1>${t.topic}</h1>${Object.keys(by).map(r => `<section class="${+r === talk ? 'hit' : ''}"><h2 id="r${r}" tabindex="-1">${t.round(r)}</h2><p class="msg s"><span class="note">${t.soc}</span><br>${t.mock}</p><p class="msg u"><span class="note">${t.you}</span><br>${[...by[r]].map(esc).join('<br>')}</p></section>`).join('')}</div></main>`
  const h = document.getElementById('r' + talk); h.scrollIntoView({ block: 'start' }); h.focus({ preventScroll: true })
}
function keep(f, focusSel) { const y = scrollY, pan = document.querySelector('.pan')?.scrollLeft; f(); render(); scrollTo(0, y); const p = document.querySelector('.pan'); if (p && pan != null) p.scrollLeft = pan; if (focusSel) document.querySelector(focusSel)?.focus({ preventScroll: true }) }
const closeQuote = () => { const s = sel; keep(() => sel = null, `[data-sel="${s}"]`) }

app.addEventListener('click', e => {
  const b = e.target.closest('button,a'); if (!b) return; const d = b.dataset
  if ('cam' in d || ('sel' in d && document.querySelector('.cam'))) { const id = d.cam || d.sel, same = focus === id || (!focus && id === tree.roots.now.id)
    keep(() => { sel = d.sel && same && sel === id || d.cam && !tree.by[id].parent && !tree.by[id].turn && lens === 'all' ? null : id; focus = id }, 'cam' in d && b.closest('.tour') ? `.tour [aria-label="${b.getAttribute('aria-label')}"]` : `[data-sel="${id}"]`) }
  else if ('full' in d) keep(() => open.add('q' + sel), `[data-sel="${sel}"]`)
  else if ('list' in d) keep(() => { asList = !asList; sel = null }, '[data-list]')
  else if ('sel' in d) { if (sel === d.sel) return closeQuote(); keep(() => sel = d.sel, `[data-sel="${d.sel}"]`)
    const dock = document.querySelector('.dock'), c = document.querySelector(`[data-sel="${d.sel}"]`)
    if (dock) { const over = c.getBoundingClientRect().bottom + 12 - dock.getBoundingClientRect().top; if (over > 0) scrollBy(0, over); if (e.detail === 0) dock.focus({ preventScroll: true }) } }
  else if ('focus' in d) { keep(() => focus = d.focus); const f = document.getElementById('focus'); f.focus({ preventScroll: true }); document.querySelector('.tabs,.climb').scrollIntoView({ block: 'nearest' }); f.scrollIntoView({ block: 'nearest' }) }
  else if ('lens' in d) keep(() => setLens(d.lens), `[data-lens="${d.lens}"]`)
  else if ('tab' in d) keep(() => { tab = d.tab; focus = sel = null }, `[data-tab="${d.tab}"]`)
  else if ('fold' in d) keep(() => open.add(d.fold), `[data-sel="${tree.by[d.fold].children[0].id}"]`)
  else if ('close' in d) closeQuote()
  else if ('go' in d) { back = scrollY; talk = +d.go; render() }
  else if ('back' in d) { talk = null; render(); scrollTo(0, back); document.querySelector('[data-go]')?.focus({ preventScroll: true }) }
  else if ('skip' in d) { e.preventDefault(); document.getElementById('after').focus() }
  else if ('retry' in d) { q.state = 'pending'; render() }
})
let back = 0
// 鏡頭版選了問題，就飛到第一個符合的想法
function setLens(v) { lens = v; if (!document.querySelector('.cam')) return; focus = v === 'all' ? null : lensStops()[0] || null; sel = v === 'all' ? null : focus }
app.addEventListener('change', e => { if (e.target.matches('.lens-s')) keep(() => setLens(e.target.value), '.lens-s') })
app.addEventListener('toggle', e => { if (e.target.matches('.legend')) open[e.target.open ? 'add' : 'delete']('legend') }, true)
app.addEventListener('keydown', e => {
  if (e.key === 'Escape' && document.querySelector('.cam')) { const b = document.querySelector('.cambar [data-cam]'); return sel && !tree.by[sel].parent ? closeQuote() : focus && tree.by[focus].parent && b.click() }
  if (e.key === 'Escape' && sel) return closeQuote()
  const c = e.target.closest('.node'), v = { ArrowUp: [0, -1], ArrowDown: [0, 1], ArrowLeft: [-1, 0], ArrowRight: [1, 0] }[e.key]; if (!c || !v) return
  e.preventDefault(); const a = c.getBoundingClientRect(), ax = a.x + a.width / 2, ay = a.y + a.height / 2; let best, bd = 1e9
  document.querySelectorAll('button.node').forEach(o => { if (o === c) return; const r = o.getBoundingClientRect(), dx = r.x + r.width / 2 - ax, dy = r.y + r.height / 2 - ay, f = dx * v[0] + dy * v[1], s = Math.abs(dx * v[1]) + Math.abs(dy * v[0]); if (f < 8) return; const m = f + s * 2; if (m < bd) { bd = m; best = o } })
  if (best) { best.focus(); best.scrollIntoView({ block: 'nearest', inline: 'nearest' }) }
})
function load() { const p = q; q = { plan: 'b', state: 'ready', data: 'dual', lang: 'zh', ...Object.fromEntries(new URLSearchParams(location.hash.slice(1))) }; t = window.T[q.lang]
  if (!p || p.plan !== q.plan || p.data !== q.data || p.state !== q.state) { sel = null; focus = null; talk = null; lens = 'all'; tab = 'now'; open = new Set; asList = q.list === '1'; reveal = true; scrollTo(0, 0) }
  tree = build(); render() }
addEventListener('hashchange', load)
let w = innerWidth; addEventListener('resize', () => { if (innerWidth !== w) { w = innerWidth; keep(() => {}) } })
document.fonts?.ready.then(() => !talk && keep(() => {}))
load()
})()
