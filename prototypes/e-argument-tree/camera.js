// D 橄欖樹・鏡頭版：一次只長出目前這個想法的下一層，其餘枝條只留輪廓。鏡頭就是可捲動的容器，所以手指拖曳、滾輪、鍵盤都照常能用。
window.CAMERA = (() => {
const { f, rnd, limb, stack, leaves, leaf, sprig, mark, buds, hillock } = window.PLANS.parts
let last = null // 上一個畫面：每張卡在螢幕上的位置，用來接續鏡頭
const calm = () => matchMedia('(prefers-reduced-motion:reduce)').matches
function fly(view, x, y) {
  cancelAnimationFrame(fly.id); const x0 = view.scrollLeft, y0 = view.scrollTop, d = Math.hypot(x - x0, y - y0)
  fly.on = false; if (calm() || d < 2) return view.scrollTo(x, y)
  fly.on = true
  const T = Math.min(900, 420 + d * .5), t0 = performance.now(), stop = () => { cancelAnimationFrame(fly.id); fly.on = false }
  for (const e of ['pointerdown', 'wheel', 'touchstart']) view.addEventListener(e, stop, { once: true, passive: true }) // 使用者一動手，鏡頭就讓開
  const step = n => { const t = Math.min(1, (n - t0) / T), k = t < .5 ? 4 * t ** 3 : 1 - (2 - 2 * t) ** 3 / 2; view.scrollTo(x0 + (x - x0) * k, y0 + (y - y0) * k); if (t < 1) fly.id = requestAnimationFrame(step); else fly.on = false }
  fly.id = requestAnimationFrame(step)
}
function camera(host, k) {
  document.body.classList.add('cammode') // 先套版面再量尺寸
  const { tree, t } = k, { now, first } = tree.roots, focus = tree.by[k.focus] || now, W = host.clientWidth
  const path = []; if (!focus.turn) for (let m = focus; m; m = tree.by[m.parent]) path.unshift(m)
  const root = path[0], dir = root === first ? 1 : -1, onPath = new Set(path), up = r => r === first ? '↓' : '↑'
  const cols = W >= 880 ? 4 : 2, gx = 14, gut = W < 600 ? 13 : 22, cw = Math.min(cols > 2 ? 212 : 250, (W - (W < 600 ? 20 : 60) - gut * 2 - (cols - 2) * gx) / cols), big = Math.min(W - 24, 400), mid = Math.min(big, 250)
  const inside = n => { let c = 0; const go = m => m.children.forEach(x => { if (k.hit(x)) c++; go(x) }); go(n); return c }
  const more = (n, r) => { const c = n.children.length; if (!c || n === focus) return ''
    const h = k.lens === 'all' ? 0 : inside(n); return `<span class="more">${onPath.has(n) ? t.others(c - 1) : `${up(r)} ${t.grow(c)}`}${h ? `・${t.inside(h)}` : ''}</span>` }
  // 路徑上每一層的兄弟都先量好尺寸但不顯示，展開前後位置才不會跳
  const cell = (n, r, ghost) => `<div class="cell ${n === focus ? 'focal' : ''} ${ghost ? 'ghost' : ''}" data-c="${n.id}" style="width:${n === focus ? (n.turn ? mid : big) : n === now || n === first || onPath.has(n) ? mid : n.turn ? Math.min(210, W / 2 - 34) : tree.by[n.parent]?.children.length === 1 ? mid : cw}px">${k.card(n, { extra: n.turn ? '' : more(n, r) })}${n === focus && k.sel === n.id ? k.quote(n, 'inline') : ''}</div>`
  const li = (n, r) => { const i = path.indexOf(n), nxt = path[i + 1]; return `<li>${cell(n, r)}${i >= 0 && n.children.length ? `<ul>${n.children.map(c => c === nxt ? li(c, r) : `<li>${cell(c, r, !!nxt)}</li>`).join('')}</ul>` : ''}</li>` }
  const par = tree.by[focus.parent], arrow = dir < 0 ? 'down' : 'up'
  const back = focus.turn ? ['up', now.id, t.backTo(t.now)] : par ? [arrow, par.id, t.backTo(`${k.name(par)}・${t.round(par.source_round)}`)] : root === first ? ['up', now.id, t.backTo(t.now)] : first ? ['down', first.id, t.seeFirst] : null
  const stops = k.lens === 'all' ? [] : k.stops, at = stops.indexOf(focus.id)
  host.innerHTML = `<div class="cam olive"><div class="view" tabindex="0" role="group" aria-label="${t.camLabel}"><div class="world"><svg class="w" aria-hidden="true"></svg><ul>${li(now, now)}${first ? `<li>${cell(tree.turn)}</li>${li(first, first)}` : ''}</ul></div></div>
   <div class="cambar">${back ? `<button class="btn" data-cam="${back[1]}">${k.ico(back[0])}<span>${back[2]}</span></button>` : '<span></span>'}${stops.length ? `<div class="tour" role="group" aria-label="${t.lens}"><button class="icon" data-cam="${stops[(at < 1 ? stops.length : at) - 1]}" aria-label="${t.prev}">${k.ico('back')}</button><span>${at < 0 ? '–' : at + 1}／${stops.length}</span><button class="icon" data-cam="${stops[(at + 1) % stops.length]}" aria-label="${t.nxt}">${k.ico('next')}</button></div>` : ''}</div>
   <p class="sr" role="status">${focus.turn ? '' : focus.children.length ? t.grew(focus.children.length) : t.leaf}</p></div>`
  const view = host.querySelector('.view'), world = view.firstChild, el = {}, P = {}
  world.querySelectorAll('.cell').forEach(e => { el[e.dataset.c] = e })
  const H = view.clientHeight, G = H < 460 ? 54 : 72, bq = el[focus.id].querySelector('blockquote')
  if (bq && focus.children.length && H < 560 && !k.full) { el[focus.id].classList.add('brief'); if (bq.scrollHeight > bq.clientHeight + 2) el[focus.id].querySelector('[data-close]').insertAdjacentHTML('beforebegin', `<button class="swap" data-full>${t.full}</button>`) }
  const put = (n, cx, near, d) => { const e = el[n.id], w = e.offsetWidth, h = e.offsetHeight; return P[n.id] = { x: cx - w / 2, y: d < 0 ? near - h : near, w, h, cx, near, far: near + d * h } }
  const fan = (n, d) => { const p = P[n.id], K = n.children; if (!K.length || !onPath.has(n)) return
    let edge = p.far; const slots = m => cols === 2 ? [0, 1] : m === 1 ? [1] : m === 2 ? [1, 2] : m === 3 ? [1, 2, 3] : [0, 1, 2, 3], off = i => cols === 2 ? (i ? 1 : -1) * (cw / 2 + gut) : [-(cw * 1.5 + gut + gx), -(cw / 2 + gut), cw / 2 + gut, cw * 1.5 + gut + gx][i]
    if (K.length === 1) put(K[0], p.cx, edge + d * G, d)
    else for (let i = 0; i < K.length; i += cols) { const row = K.slice(i, i + cols), s = slots(row.length); let far = edge; row.forEach((c, j) => { const o = s[j], q = put(c, p.cx + off(o), edge + d * (G + (cols === 2 ? o * 26 : [30, 0, 14, 40][o])), d); far = d < 0 ? Math.min(far, q.far) : Math.max(far, q.far) }); edge = far }
    const nx = K.find(c => onPath.has(c)); if (nx) fan(nx, d) }
  put(now, 0, 0, -1); fan(now, -1)
  let gy = 120
  if (first) { const e = el.turn; gy = Math.max(150, e.offsetHeight + 74); P.turn = { x: 46, y: 26, w: e.offsetWidth, h: e.offsetHeight, cx: 46 + e.offsetWidth / 2, near: 26, far: 26 + e.offsetHeight }; put(first, 0, gy + 84, 1); fan(first, 1) }
  // 世界的範圍：四周留空，鏡頭才能把任何一張卡放到中間
  const A = Object.values(P), x0 = Math.min(...A.map(p => p.x)) - W / 2, x1 = Math.max(...A.map(p => p.x + p.w)) + W / 2, y0 = Math.min(...A.map(p => p.y)) - Math.max(90, H * .3), y1 = Math.max(gy + 70, ...A.map(p => p.y + p.h)) + Math.max(90, H * .3)
  world.style.cssText = `width:${x1 - x0}px;height:${y1 - y0}px`
  for (const id in P) { el[id].style.left = P[id].x - x0 + 'px'; el[id].style.top = P[id].y - y0 + 'px' }

  // ---- 畫枝幹 ----
  const L = [], fresh = []; let marks = '', green = '', under = ''
  const moved = !last || last.focus !== focus.id || last.tree !== tree.key
  const grow = (n, d) => { if (!onPath.has(n) || !n.children.length) return
    const p = P[n.id], K = n.children, nx = K.find(c => onPath.has(c)), out = n === focus && moved ? fresh : L, isRoot = !n.parent, w0 = isRoot ? 44 : 20, cls = d > 0 ? 'root ' : ''
    if (K.length > 1) { const q = P[K.at(-1).id], q2 = P[K.at(-2).id], end = d < 0 ? Math.min(q.near, K.length % cols === 1 ? q.near : q2.near) + 44 : Math.max(q.near, q2.near) - 44; out.push(limb([[p.cx, p.far - d * 8], [p.cx + 5, p.far + (end - p.far) * .35], [p.cx - 5, p.far + (end - p.far) * .7], [p.cx, end]], w0, 5, 'st' + n.id, cls)) }
    K.forEach(c => { const q = P[c.id], ghost = nx && c !== nx, s = (ghost ? 'dim ' : '') + (c === focus ? 'on ' : '') + cls + c.relation, thin = c.kind === 'precision' ? .55 : 1
      const b = K.length === 1 ? [[p.cx, p.far - d * 8], [p.cx + 6, p.far + d * G * .33], [p.cx - 6, p.far + d * G * .66], [q.cx, q.near + d * 12]] : [[p.cx, q.near - d * 50], [p.cx + (q.cx - p.cx) * .3, q.near - d * 34], [q.cx, q.near - d * 40], [q.cx, q.near + d * 12]]
      const l = limb(b, (K.length === 1 ? w0 : 13) * thin, 7 * thin, c.id, s); out.push(l); if (!ghost) marks += mark(c, q.cx, q.near - d * 7, l)
      if (d < 0) { const bare = c.kind === 'rebuttal' || c.kind === 'opposing_proposition'
        if (!bare) green += leaves(l, c.id, .35, .85, .3, .7, ghost ? 'dim' : '')
        if (ghost) { if (!bare) green += sprig({ x: q.cx - 34, y: q.near, w: 68, h: 1 }, c.id, 'dim', 1) }
        else if (c === focus ? !c.children.length : !onPath.has(c)) green += c.kind === 'independent_judgment' ? buds(q.cx, q.y, c.id) : bare ? '' : sprig(q, c.id, '', .7) }
      else if (!ghost && !onPath.has(c)) marks += `<path class="fine" d="M${f(q.cx - 18)} ${f(q.far)}q-6 12-16 18M${f(q.cx)} ${f(q.far)}q4 12-3 24M${f(q.cx + 20)} ${f(q.far)}q4 10 14 15"/>`
      if (!ghost && !onPath.has(c) && c.children.length) for (let i = 0, m = Math.min(3, c.children.length); i < m; i++) { const x = q.cx + (i - (m - 1) / 2) * 34; out.push(limb([[x, q.far - d * 5], [x, q.far + d * 10], [x + (i - (m - 1) / 2) * 6, q.far + d * 20], [x + (i - (m - 1) / 2) * 12, q.far + d * 32]], 8, 3, c.id + i, cls)) } })
    if (nx) grow(nx, d) }
  grow(now, -1); if (first) grow(first, 1)
  L.push(limb([[0, gy + 4], [0, gy * .55], [6, 40], [0, -8]], 74, 46, 'trunk'))
  for (const [z, l, w] of [[-1, 92, 20], [1, 98, 22], [-1, 58, 22], [1, 62, 22]]) L.push(limb([[z * 14, gy - 48], [z * 30, gy - 20], [z * 40, gy - 3], [z * l, gy + 5]], w, 3, 'foot' + z + l))
  if (!now.children.length || focus !== now && !onPath.has(now)) green += sprig(P[now.id], 'crown', '', 1)
  if (first) { const q = P[first.id], mx = q.w / 2 + 26, my = q.h / 2 + 30, sy = q.y + q.h / 2; L.push(limb([[0, sy - my + 6], [5, sy - my - 12], [0, gy + 26], [0, gy + 2]], 9, 74, 'shoot'))
    under = `<path class="seed" d="M0 ${f(sy - my)}C${f(mx * .8)} ${f(sy - my)} ${f(mx)} ${f(sy - my * .5)} ${f(mx)} ${f(sy)}C${f(mx)} ${f(sy + my * .7)} ${f(mx * .6)} ${f(sy + my)} 0 ${f(sy + my)}C${f(-mx * .6)} ${f(sy + my)} ${f(-mx)} ${f(sy + my * .7)} ${f(-mx)} ${f(sy)}C${f(-mx)} ${f(sy - my * .5)} ${f(-mx * .8)} ${f(sy - my)} 0 ${f(sy - my)}Z"/>` }
  world.querySelector('svg').style.cssText = `width:${x1 - x0}px;height:${y1 - y0}px`
  world.querySelector('svg').innerHTML = `<g transform="translate(${f(-x0)} ${f(-y0)})"><rect class="earth" x="${f(x0)}" y="${gy}" width="${f(x1 - x0)}" height="${f(y1 - gy)}"/><g transform="translate(${f(x0)} 0)">${hillock(x1 - x0, gy, 'cam')}</g>${under}${stack(L)}<g class="${moved ? 'sprout ' + (dir < 0 ? 'u' : 'd') : ''}">${stack(fresh)}${marks}${green}</g></g>`

  // ---- 鏡頭 ----
  const c = P[focus.id], S = [c, ...(focus.turn ? [] : focus.children.map(m => P[m.id]))], top = Math.min(...S.map(p => p.y)) - 34, bot = Math.max(...S.map(p => p.y + p.h)) + 34
  let ty = bot - top <= H ? (top + bot - H) / 2 : dir < 0 || focus.turn ? bot - H : top
  if (!focus.turn && focus.children.length) ty = dir < 0 ? Math.min(ty, c.y - G - 44) : Math.max(ty, c.y + c.h + G + 44 - H) // 一定露出一截下一層
  else if (c.h > H - 40) ty = c.y - 16 // 原句比畫面長：從頭讀起
  const tx = c.cx - W / 2, was = last && last.tree === tree.key && last.at[focus.id]
  if (was) view.scrollTo(P[focus.id].cx - x0 - was[0], P[focus.id].near - y0 - was[1]); else view.scrollTo(tx - x0, ty - y0 + (last ? 0 : 60))
  if (moved && !focus.turn) focus.children.forEach((m, i) => { el[m.id].classList.add('new'); el[m.id].style.animationDelay = Math.min(i, 8) * 60 + 180 + 'ms' })
  const go = moved || last.sel !== k.sel || last.W !== W || last.H !== H || fly.on; if (!go) view.scrollTo(last.x - x0, last.y - y0)
  const save = () => { last = { focus: focus.id, tree: tree.key, sel: k.sel, W, H, x: view.scrollLeft + x0, y: view.scrollTop + y0, at: Object.fromEntries(Object.entries(P).map(([id, p]) => [id, [p.cx - x0 - view.scrollLeft, p.near - y0 - view.scrollTop]])) } }
  save(); view.addEventListener('scroll', save, { passive: true }); if (go) fly(view, tx - x0, ty - y0)
  return 'camera'
}
return camera
})()
