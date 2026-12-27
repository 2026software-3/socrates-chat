// D 橄欖樹、E 神殿。版畫線條全部由資料即時算出，不用圖片。
window.PLANS = (() => {
const rnd = s => { let h = 2166136261; for (const c of String(s)) h = Math.imul(h ^ c.charCodeAt(0), 16777619); return () => { h = Math.imul(h ^ h >>> 15, 2246822507); h = Math.imul(h ^ h >>> 13, 3266489909); return ((h ^= h >>> 16) >>> 0) / 4294967296 } }
const f = n => n.toFixed(1)
/** 一段有粗細、有木紋的枝幹。b＝四個控制點，w0→w1 是頭尾寬度。line／wood／hatch 分層畫，枝幹接合處才不會有線 */
function limb(b, w0, w1, seed, cls = '') {
  const R = rnd(seed), at = t => { const u = 1 - t, k = [u * u * u, 3 * u * u * t, 3 * u * t * t, t * t * t]; return [0, 1].map(i => k.reduce((s, v, j) => s + v * b[j][i], 0)) }
  const len = Math.hypot(b[3][0] - b[0][0], b[3][1] - b[0][1]) * 1.15, N = Math.max(10, Math.round(len / 7)), pts = [], ph = R() * 6, ph2 = R() * 6
  for (let i = 0; i <= N; i++) { const t = i / N, p = at(t), q = at(Math.min(1, t + .01)), o = at(Math.max(0, t - .01)), dx = q[0] - o[0], dy = q[1] - o[1], m = Math.hypot(dx, dy) || 1, w = (w0 + (w1 - w0) * t ** .8) / 2, wob = 1 + (Math.sin(t * len / 17 + ph) * .07 + Math.sin(t * len / 41 + ph2) * .1) * Math.min(1, 5 * t, 5 * (1 - t))
    pts.push({ p, n: [-dy / m, dx / m], w: w * wob }) }
  const side = k => pts.map(({ p, n, w }) => `${f(p[0] + n[0] * w * k)} ${f(p[1] + n[1] * w * k)}`), d = `M${side(1).join('L')}L${side(-1).reverse().join('L')}Z`
  // 木紋順著枝走；右側（背光）較密
  let h = ''; const lanes = w0 > 40 ? [-.82, -.62, -.4, -.15, .12, .34, .52, .66, .78, .9] : w0 > 16 ? [-.6, -.1, .35, .6, .82] : w0 > 7 ? [.1, .6] : [.4]
  const right = pts[N >> 1].n[0] >= 0 ? 1 : -1
  for (const l of lanes) { const S = side(l * right); let i = Math.floor(R() * 4); while (i < N - 1) { const run = 3 + Math.floor(R() * (l > .3 ? 14 : 7)), e = Math.min(N - 1, i + run); if (e > i) h += 'M' + S.slice(i, e + 1).join('L'); i = e + 1 + Math.floor(R() * (l > .3 ? 2 : 7)) } }
  if (w0 > 40) { const c = pts[Math.round(N * .42)].p; h += `M${f(c[0] - 9)} ${f(c[1])}c0-13 15-13 15 0s-15 13-15 0m4 0c0-6 7-6 7 0s-7 6-7 0` }
  return { line: `<path class="bark ${cls}" d="${d}"/>`, wood: `<path class="wood ${cls}" d="${d}"/>`, hatch: `<path class="hatch ${cls}" d="${h}"/>`, at, len }
}
const stack = L => ['line', 'wood', 'hatch'].map(k => L.map(l => l[k]).join('')).join('')
const leaf = (x, y, a, s = 1, c = '') => `<g class="leaf ${c}" transform="translate(${f(x)} ${f(y)}) rotate(${f(a)}) scale(${f(s)})"><path d="M0 0C6-5 17-5 25 0C17 4 6 4 0 0Z"/><path d="M0 0H20M8 0l4 2M13 0l4 1.6"/></g>`
/** 枝上的葉：細枝帶幾片葉，越靠外越密 */
function leaves(L, seed, from, to, step, s = 1, c = '') { const R = rnd(seed + 'l'); let o = '', tw = ''; for (let t = from; t <= to; t += step * (1.2 - t * .6)) { const p = L.at(t), q = L.at(Math.min(1, t + .03)), a = Math.atan2(q[1] - p[1], q[0] - p[0]) * 57.3
    for (const d of [-1, 1]) { const g = (a + d * (30 + R() * 34)) / 57.3, l = (16 + R() * 20) * s, x = p[0] + Math.cos(g) * l, y = p[1] + Math.sin(g) * l; tw += `M${f(p[0])} ${f(p[1])}L${f(x)} ${f(y)}`; o += leaf(x, y, g * 57.3, s * (.8 + R() * .4), c) + leaf((p[0] + x) / 2, (p[1] + y) / 2, g * 57.3 + 48, s * (.65 + R() * .3), c) + leaf((p[0] + x) / 2, (p[1] + y) / 2, g * 57.3 - 48, s * (.65 + R() * .3), c) } } return `<path class="twig ${c}" d="${tw}"/>` + o }
/** 卡片背後長出的葉叢 */
function sprig(p, seed, c, k = 1) { const R = rnd(seed + 's'); let o = ''; const n = Math.round(p.w / 11 * k)
  for (let i = 0; i < n; i++) { const u = (i + .5) / n, x = p.x + p.w * u; o += leaf(x, p.y + 5, -90 + (u - .5) * 110 + (R() - .5) * 56, .95 + R() * .6, c); if (R() > .45) o += leaf(x, p.y - 12 - R() * 9, -90 + (u - .5) * 90 + (R() - .5) * 90, .75 + R() * .4, c) }
  for (const z of [0, 1]) for (let y = 8; y < p.h * .8; y += 13) if (R() < k) o += leaf(p.x + (z ? p.w - 4 : 4), p.y + y, (z ? -12 : -168) + (R() - .5) * 80, .75 + R() * .5, c); return o }
/** 類型的記號：畫在枝接到卡片的地方 */
function mark(n, x, y, L) {
  if (n.kind === 'rebuttal') return `<g class="mk"><ellipse cx="${f(x)}" cy="${f(y)}" rx="13" ry="6"/><ellipse cx="${f(x)}" cy="${f(y)}" rx="8" ry="3.4"/><ellipse cx="${f(x)}" cy="${f(y)}" rx="3" ry="1.2"/></g>`
  if (n.kind === 'boundary' && L) return `<g class="mk">${[.72, .76, .8, .84].map(t => { const p = L.at(t), q = L.at(t + .01), a = Math.atan2(q[1] - p[1], q[0] - p[0]) * 57.3 + 90; return `<path transform="translate(${f(p[0])} ${f(p[1])}) rotate(${f(a)})" d="M-10 0q10 6 20 0"/>` }).join('')}</g>`
  return ''
}
const buds = (x, y, seed) => { const R = rnd(seed + 'b'); return [-34, -17, 0, 16, 33].map(d => { const h = 13 + R() * 11; return `<path class="budstem" d="M${f(x + d * .6)} ${f(y)}q${f(d * .1)} ${f(-h * .6)} ${f(d * .4)} ${f(-h)}"/><path class="bud" d="M${f(x + d)} ${f(y - h + 1)}c-6-4-5-11 0-15c5 4 6 11 0 15zm0-1v-12"/>` }).join('') }
const hillock = (W, y, seed) => { const R = rnd(seed); let o = `M0 ${f(y)}`; const n = Math.round(W / 60), u = W / n; for (let i = 0; i < n; i++) o += `q${f(u / 2)} ${f((R() - .5) * 8)} ${f(u)} 0`; let g = ''; for (let x = 12; x < W; x += 34 + R() * 60) g += `M${f(x)} ${f(y)}q-2-7-6-11M${f(x)} ${f(y)}v-13M${f(x)} ${f(y)}q3-7 7-10`; let h = ''; for (let r = 0; r < 5; r++) for (let x = R() * 40; x < W - 40; x += 30 + R() * (40 + r * 30)) h += `M${f(x)} ${f(y + 8 + r * 7)}h${f(10 + R() * 26)}`; return `<path class="ground" d="${o}"/><path class="grass" d="${g}${h}"/>` }

function tree(host, k) {
  const W = host.clientWidth, { now, first } = k.tree.roots, gx = 22, rowGap = 62, kids = n => n.children
  const slots = n => kids(n).length ? kids(n).reduce((s, c) => s + slots(c), 0) : 1, S = Math.max(slots(now), first ? slots(first) : 1, 3), w = Math.min(212, (W - (S - 1) * gx) / S)
  if (k.asList) return trunk(host, k)
  if (W < 900 || w < 164) return window.CAMERA(host, k)
  const el = id => host.querySelector(`[data-sel="${id}"]`)
  host.innerHTML = `<div class="graph olive"><svg class="w" aria-hidden="true"></svg><ul>${k.list(now)}${first ? `<li>${k.card(k.tree.turn)}</li>${k.list(first)}` : ''}</ul></div>`
  const g = host.firstChild; g.querySelectorAll('.node').forEach(e => e.style.width = w + 'px')
  const big = Math.min(330, W / 3); for (const r of [now, first]) if (r) el(r.id).style.width = big + 'px'; if (first) el('turn').style.width = '250px'
  const H = id => el(id).offsetHeight, cx = W / 2, place = {}
  const rows = r => { const a = []; const go = (n, d) => { a[d] = Math.max(a[d] || 0, H(n.id)); kids(n).forEach(c => go(c, d + 1)) }; go(r, 0); return a }
  // dir -1 往上長（樹冠），1 往下長（根）。外側的枝壓低，形成樹冠的弧
  const grow = (root, y0, dir) => { const rs = rows(root), R = rnd(root.id), tot = slots(root), x0 = cx - (tot * (w + gx) - gx) / 2; let ext = y0
    const go = (n, d, s, edge, off) => { let c = s; for (const m of kids(n)) { const q = slots(m), x = x0 + c * (w + gx) + (q * (w + gx) - gx - w) / 2, e = d ? off + (R() - .5) * 14 : ((x + w / 2 - cx) / (W / 2)) ** 2 * 74 + (R() - .5) * 12, h = H(m.id); let y = edge - rowGap - (d ? 0 : 56) ; const yy = dir < 0 ? y0 - (y0 - y) + e - h : y0 + (y0 - y) - e; place[m.id] = { x, y: yy, w, h }; ext = dir < 0 ? Math.min(ext, yy) : Math.max(ext, yy + h); go(m, d + 1, c, y - rs[d + 1], e); c += q } }
    go(root, 0, 0, y0, 0); return ext }
  let top = grow(now, 0, -1); if (kids(now).length === 0) top = -40
  const ch = H(now.id), claimY = 46, soilY = claimY + ch + (first ? 150 : 90); place[now.id] = { x: cx - big / 2, y: claimY, w: big, h: ch }
  let bottom = soilY + 70
  if (first) { const th = H('turn'); place.turn = { x: cx + 84, y: soilY - th - 44, w: 250, h: th }; const sy = soilY + 74; place[first.id] = { x: cx - big / 2, y: sy, w: big, h: H(first.id) }; bottom = sy + H(first.id) + 40; if (kids(first).length) bottom = Math.max(bottom, grow(first, sy + H(first.id) + 26, 1)) }
  const pad = 40 - top, tot = bottom + pad + 40
  for (const id in place) { const p = place[id]; p.y += pad; const e = el(id); e.style.left = p.x + 'px'; e.style.top = p.y + 'px' }
  g.style.height = tot + 'px'
  const P = id => place[id], gy = soilY + pad, crotch = P(now.id).y - 26, base = 46 + Math.min(26, kids(now).length * 5)
  let s = first ? `<rect class="earth" x="0" y="${gy}" width="${W}" height="${tot - gy}"/>` : '', limbs = [], marks = '', green = ''
  const st = n => (k.on(n) ? 'on ' : '') + (k.dim(n) ? 'dim ' : '')
  const branch = (n, x, y, dir, wIn, d) => { kids(n).forEach((c, i) => { const p = P(c.id), up = dir < 0, x2 = p.x + p.w / 2, y2 = up ? p.y + p.h : p.y, m = kids(n).length, x1 = x + (i - (m - 1) / 2) * Math.min(12, wIn / m), dy = Math.abs(y2 - y), ww = Math.max(5, wIn * Math.sqrt((slots(c) + 1) / (slots(n) + 2)) * .8), thin = c.kind === 'precision' ? .5 : 1
      const L = limb([[x1, y], [x1 + (x2 - x1) * .12, y + dir * dy * .55], [x2 - (x2 - x1) * .1, y2 - dir * dy * .55], [x2, y2 + dir * 14]], ww * thin, Math.max(4, ww * .5) * thin, c.id, st(c) + (up ? '' : 'root ') + c.relation)
      limbs.push(L); marks += mark(c, x2, y2 - dir * 5, L)
      if (up && c.kind !== 'rebuttal' && c.kind !== 'opposing_proposition') green += leaves(L, c.id, d ? .15 : .34, .96, 46 / Math.max(90, L.len), .85, st(c))
      if (up && c.kind !== 'rebuttal' && c.kind !== 'opposing_proposition') green += (kids(c).length || c.kind === 'independent_judgment' ? sprig(p, c.id, st(c), .5) : sprig(p, c.id, st(c))) + (c.kind === 'independent_judgment' ? buds(x2, p.y, c.id) : '')
      if (!up) { const R = rnd(c.id + 'r'); for (let t = .25; t < .95; t += .17) { const q = L.at(t), z = R() > .5 ? 1 : -1; marks += `<path class="fine ${st(c)}" d="M${f(q[0])} ${f(q[1])}q${f(z * 12)} 4 ${f(z * (18 + R() * 16))} ${f(10 + R() * 14)}"/>` } if (!kids(c).length) marks += `<path class="fine ${st(c)}" d="M${f(x2 - 20)} ${f(p.y + p.h)}q-6 14-18 20M${f(x2)} ${f(p.y + p.h)}q4 14-3 28M${f(x2 + 22)} ${f(p.y + p.h)}q4 12 16 17"/>` }
      if (kids(c).length) branch(c, x2, up ? p.y + 8 : p.y + p.h - 8, dir, ww, d + 1) }) }
  // 樹幹：從地面一路到分枝處，主張掛在樹幹上；底部張開成板根
  limbs.push(limb([[cx, gy + 4], [cx, gy - 70], [cx + 10, crotch + 70], [cx, crotch - 14]], base * 1.5, base * 1.05, 'trunk'))
  for (const [z, l, r] of [[-1, 1.9, 22], [1, 2.1, 24], [-1, 1.15, 26], [1, 1.2, 26]]) limbs.push(limb([[cx + z * base * .3, gy - 58], [cx + z * base * .62, gy - 24], [cx + z * base * .8, gy - 4], [cx + z * base * l, gy + 5]], r, 3, 'foot' + z + l))
  if (first) { const q = P(first.id); limbs.push(limb([[cx, q.y - 22], [cx + 9, q.y - 40], [cx, gy + 34], [cx, gy + 2]], 8, base * 1.5, 'shoot')); const mx = q.w / 2 + 34, my = q.h / 2 + 26, sy = q.y + q.h / 2
    s += `<path class="seed" d="M${cx} ${sy - my}C${cx + mx * .8} ${sy - my} ${cx + mx} ${sy - my * .3} ${cx + mx} ${sy + 4}C${cx + mx} ${sy + my * .7} ${cx + mx * .6} ${sy + my} ${cx} ${sy + my}C${cx - mx * .6} ${sy + my} ${cx - mx} ${sy + my * .7} ${cx - mx} ${sy + 4}C${cx - mx} ${sy - my * .3} ${cx - mx * .8} ${sy - my} ${cx} ${sy - my}Z"/><path class="hatch" d="${Array.from({ length: 9 }, (_, i) => `M${f(cx + mx - 6 - i * 2.4)} ${f(sy - 26 + i * 7)}l-15 5M${f(cx - mx + 8 + i * 1.6)} ${f(sy - 18 + i * 6)}l9 3`).join('')}"/>`
    branch(first, cx, q.y + q.h + 16, 1, 34, 0) }
  branch(now, cx, crotch + 6, -1, base, 0)
  g.querySelector('svg').innerHTML = s + hillock(W, gy, 'soil') + stack(limbs) + marks + green
  g.querySelector('svg').style.cssText = `width:${W}px;height:${tot}px`
  return 'dock'
}
/** 窄螢幕：樹幹貼著左邊，一路從樹梢往下走到根 */
function trunk(host, k) {
  const { now, first } = k.tree.roots, item = n => `<li data-n="${n.id}">${k.card(n)}${k.sel === n.id ? k.quote(n, 'inline') : ''}${n.children.length ? `<ul>${n.children.map(item).join('')}</ul>` : ''}</li>`
  const big = n => `<div class="base" data-n="${n.id}">${k.card(n)}${k.sel === n.id ? k.quote(n, 'inline') : ''}</div>`
  host.innerHTML = `<div class="trunk olive"><svg class="w" aria-hidden="true"></svg><ul class="canopy">${now.children.map(item).join('')}</ul>${big(now)}${first ? `<div class="soil"><div class="base turnb" data-n="turn">${k.card(k.tree.turn)}${k.sel === 'turn' ? k.quote(k.tree.turn, 'inline') : ''}</div></div>${big(first)}<ul class="roots">${first.children.map(item).join('')}</ul>` : ''}</div>`
  const box = host.firstChild, B = box.getBoundingClientRect(), r = id => { const e = box.querySelector(`[data-sel="${id}"]`).getBoundingClientRect(); return { x: e.left - B.left, y: e.top - B.top, w: e.width, h: e.height } }
  const st = n => (k.on(n) ? 'on ' : '') + (k.dim(n) ? 'dim ' : ''), c = r(now.id), X = 20; let s = '', wood = '', green = ''; const limbs = []
  const soil = first ? box.querySelector('.soil').getBoundingClientRect().bottom - B.top : c.y + c.h + 30
  if (first) s += `<rect class="earth" x="-16" y="${soil}" width="${B.width + 32}" height="${B.height - soil + 20}"/>`
  const tw = (n, px, dir, w) => n.children.forEach(m => { const q = r(m.id), y = q.y + 20, L = limb([[px, y + (dir < 0 ? 34 : -34)], [px + 2, y + (dir < 0 ? 12 : -12)], [px + 6, y], [q.x + 6, y]], w, w * .55, m.id, st(m) + (dir > 0 ? 'root ' : '') + m.relation); limbs.push(L)
    if (dir < 0) green += ['independent_judgment', 'rebuttal', 'opposing_proposition'].includes(m.kind) ? '' : sprig({ ...q, x: q.x + q.w * .55, w: q.w * .45 }, m.id, st(m), .7); if (m.kind === 'independent_judgment' && dir < 0) green += `<g transform="translate(${f(q.x + q.w - 46)} ${f(q.y)}) scale(.7)">${buds(0, 0, m.id)}</g>`
    if (m.children.length) { const l = r(m.children.at(-1).id).y + 24; wood += `<path class="fine ${st(m)}" style="stroke-width:3" d="M${f(q.x + 9)} ${f(q.y + q.h - 2)}Q${f(q.x + 5)} ${f((q.y + q.h + l) / 2)} ${f(q.x + 9)} ${f(l - 20)}"/>`; tw(m, q.x + 9, 1, 6) } })
  const tip = now.children.length ? r(now.children[0].id).y - 4 : c.y - 20
  tw(now, X, -1, 11)
  limbs.push(limb([[X, soil + 4], [X - 8, (soil + tip) / 2 + 80], [X + 8, (soil + tip) / 2 - 80], [X, tip]], 30, 7, 'tt'))
  if (first) { const a = r(first.id); limbs.push(limb([[X, a.y + 10], [X + 5, a.y - 6], [X - 4, soil + 14], [X, soil]], 8, 26, 'sh')); if (first.children.length) { const e = r(first.children.at(-1).id); limbs.push(limb([[X, a.y + a.h - 6], [X + 5, a.y + a.h + 80], [X - 5, e.y - 60], [X + 2, e.y + 6]], 18, 4, 'rt', 'root')); tw(first, X, 1, 9) } }
  box.querySelector('svg').innerHTML = s + (first ? hillock(B.width, soil, 'soil') : '') + stack(limbs) + wood + green
  return 'inline'
}

// ---------- E 神殿 ----------
function temple(host, k) {
  const W = host.clientWidth, wide = W >= 700, { now, first } = k.tree.roots, dock = W >= 900
  const q = n => !dock && k.sel === n.id ? k.quote(n, 'inline') : ''
  // 一根柱：上面是理由，下面一節一節是連到它的想法
  const drum = (n, d) => `<li class="drum ${n.kind} ${k.dim(n) ? 'dimd' : ''}">${n.kind === 'rebuttal' ? '<svg class="crack" viewBox="0 0 100 40" preserveAspectRatio="none" aria-hidden="true"><path d="M0 9l7 5 3 9 8 4 2 12M100 6l-6 8 2 9-8 7-1 9"/></svg>' : ''}${k.card(n, { rel: d > 1 })}${q(n)}</li>` + n.children.map(c => drum(c, d + 1)).join('')
  const cap = `<svg class="cap" viewBox="0 0 200 26" preserveAspectRatio="none" aria-hidden="true"><path class="face" d="M4 1H196V11H4zM12 11C16 20 26 23 34 25H166C174 23 184 20 188 11z"/><path class="hatch" d="M150 12l-7 12M158 12l-7 12M166 12l-7 11M174 12l-7 10M182 12l-6 8M36 21H164M160 1v10M168 1v10M176 1v10M184 1v10"/></svg>`
  const col = n => { const bears = n.relation === 'support'; return `<li class="col ${bears ? 'bears' : 'free'}">${bears ? cap : ''}<ul>${drum(n, 1)}</ul><div class="shaft" aria-hidden="true"></div></li>` }
  const tw = Math.max(1, Math.min(Math.floor((W - 40) / 190), now.children.length || 1)), rows = []; for (let i = 0; i < now.children.length; i += tw) rows.push(now.children.slice(i, i + tw))
  const N = Math.max(9, Math.round(W / 74)), tri = Array.from({ length: N }, (_, i) => `<g transform="translate(${f((i + .5) * 1000 / N - 11)} 0)"><path d="M0 0h22v24H0zM7 0v21M15 0v21"/></g>`).join('')
  let rake = ''; for (let x = 60; x < 940; x += 13) { const y = 120 - (x < 500 ? x : 1000 - x) * .2; if (y < 96) rake += x > 500 ? `M${x} ${f(y + 13)}V106` : '' }
  const roof = `<svg class="roof" viewBox="0 0 1000 150" preserveAspectRatio="none" aria-hidden="true"><path class="face" d="M0 120L500 14L1000 120zM52 110H948L500 26z"/><path class="hatch" d="${rake}"/><path class="face" d="M0 118H1000V126H0z"/><g class="tri">${tri}</g></svg>`
  const steps = `<div class="steps" aria-hidden="true"><i></i><i></i><i></i></div>`
  const block = (n, d) => `<li class="ash ${k.dim(n) ? 'dimd' : ''}">${k.card(n, { rel: d > 1 })}${q(n)}</li>` + n.children.map(c => block(c, d + 1)).join('')
  host.innerHTML = `<div class="temple ${wide ? 'wide' : 'slim'}">${roof}<div class="beam">${k.card(now)}${q(now)}</div>
   ${rows.map((r, i) => `${i ? '<div class="beam2" aria-hidden="true"></div>' : ''}<ul class="cols" style="--n:${wide ? r.length : 1}">${r.map(col).join('')}</ul>`).join('')}${steps}
   ${first ? `<div class="grade"><svg class="ring" viewBox="0 0 300 90" preserveAspectRatio="none" aria-hidden="true"><path d="M30 52C22 20 96 6 166 8c74 2 122 18 118 42c-4 24-70 34-140 32C78 80 26 68 22 44"/></svg>${k.card(k.tree.turn)}${q(k.tree.turn)}</div>
   <div class="under"><div class="old">${k.card(first)}${q(first)}</div><ul class="stones" style="--n:${wide ? Math.min(first.children.length, Math.floor((W - 40) / 180)) || 1 : 1}">${first.children.map(n => `<li><ul>${block(n, 1)}</ul></li>`).join('')}</ul></div>` : ''}</div>`
  return dock ? 'dock' : 'inline'
}
const art = { // 沒有資料、只有主張時的小圖
  d: { empty: `<svg class="art" viewBox="0 0 240 130" aria-hidden="true">${hillock(240, 56, 'e')}<path class="seed" d="M120 76c20 0 27 9 27 17s-11 17-27 17s-27-9-27-17s7-17 27-17z"/><path class="hatch" d="M143 86l-9 3M145 92l-10 3M142 98l-9 3M136 104l-7 2"/></svg>`,
    one: `<svg class="art" viewBox="0 0 240 130" aria-hidden="true">${stack([limb([[120, 112], [114, 86], [126, 66], [120, 40]], 10, 4, 'o')])}${leaf(120, 42, -140, 1.5)}${leaf(120, 42, -40, 1.5)}${leaf(120, 66, -160, 1)}${leaf(121, 74, -18, 1)}${hillock(240, 112, 'o')}</svg>` },
  e: { empty: `<svg class="art" viewBox="0 0 240 130" aria-hidden="true"><path class="face" d="M40 78H200V88H40zM30 88H210V98H30zM20 98H220V108H20z"/><path class="hatch" d="M60 78c0-4 40-4 40 0M140 78c0-4 40-4 40 0M20 114h70M110 114h40M170 114h50M46 120h40M130 120h60"/></svg>`,
    one: `<svg class="art" viewBox="0 0 240 130" aria-hidden="true"><path class="face" d="M50 62L120 34L190 62zM50 62H190V76H50zM40 92H200V101H40zM30 101H210V110H30z"/><path class="hatch" d="M130 44v14M140 48v10M150 52v6M66 62v10M90 62v10M114 62v10M138 62v10M162 62v10M70 92v-7M170 92v-7"/></svg>` } }
return { d: tree, e: temple, art, parts: { f, rnd, limb, stack, leaves, leaf, sprig, mark, buds, hillock } }
})()
