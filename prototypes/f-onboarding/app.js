// 模擬登入後的學生畫面（版面照 main 的元件與基準截圖，外觀用雅典版殼層），用來試首次使用指引。
import { GUIDE, UI } from './copy.js'
import { ICONS } from './icons.js'
import { createGuide } from './guide.js'

const q = new URLSearchParams(location.search)
const scene = q.get('scene') ?? 'first'
let lang = q.get('lang') ?? 'zh-TW'
const reduced = () => q.get('motion') === 'reduce' || matchMedia('(prefers-reduced-motion: reduce)').matches
document.documentElement.classList.toggle('rm', reduced())

const SEEN = 'proto-onboarding-seen'
const seen = { get: () => localStorage.getItem(SEEN) === '1', set: () => localStorage.setItem(SEEN, '1') }

const $ = (s, el = document) => el.querySelector(s)
const $$ = (s, el = document) => [...el.querySelectorAll(s)]
const icon = (n) => `<svg class="icon" viewBox="0 0 24 24" aria-hidden="true">${ICONS[n]}</svg>`
const u = () => UI[lang]
const app = $('#app')

const state = {
  touring: false,       // 這次瀏覽是否正在走指引
  started: scene === 'return', // 帳號是否已有對話（正式版：GET /api/conversations）
  via: 'classroom', topic: 0, messages: [], turns: 0,
}

const guide = createGuide({
  copy: () => GUIDE[lang], icon, total: 3, reduced,
  onSkip: () => { state.touring = false; seen.set(); toast(GUIDE[lang].skipped) },
  onDone: () => { state.touring = false; seen.set() },
})

/* ---------- 畫面 ---------- */
const NUM = ['Α', 'Β', 'Γ', 'Δ', 'Ε', 'ΣΤ']
const PATHS = ['#/', '#/practice', '#/conversations', '#/', '#/', '#/']
const PLACE = [['south', 'ΝΟΤΙΑ·ΣΤΟΑ'], ['tholos', 'ΘΟΛΟΣ']]

function shell(area, title, sub, body, crumb = '') {
  const t = u(), [img, greek] = PLACE[area]
  return `
  <header class="topbar" data-shell>
    <div class="brand"><button class="btn icon-btn tablet" aria-label="${t.plaza}">${icon('menu')}</button><b class="type-h3">${t.brand}</b><span class="greek wide" aria-hidden="true">ΣΩΚΡΑΤΟΥΣ ΔΙΑΤΡΙΒΗ</span></div>
    <div class="where"><i class="pin" aria-hidden="true">${NUM[area]}</i><span class="greek" aria-hidden="true">${greek}</span><span class="type-note wide">${t.areas[area]}</span></div>
    <div class="me"><span class="type-note points">${t.points} <b>0</b></span><button class="account"><i>${t.me[0]}</i><span class="type-body">${t.me}</span>${icon('chevron-down')}</button></div>
  </header>
  <div class="columns">
    <aside class="side" data-shell>
      <img src="assets/plan.png" alt="" width="184" height="125">
      <p class="type-note cap"><span class="greek" aria-hidden="true">ΑΓΟΡΑ</span><span>${t.here} ${NUM[area]}</span></p>
      <nav>${t.areas.map((a, i) => `<a href="${PATHS[i]}" ${i === area ? 'aria-current="page"' : ''}><i aria-hidden="true">${NUM[i]}</i><span><b class="type-body">${a}</b><small>${t.buildings[i]}</small></span></a>`).join('')}</nav>
    </aside>
    <div class="work">
      <main tabindex="-1">
        <div class="page-head"><picture><source media="(max-width:767px)" srcset="assets/${img}-sm.avif"><img src="assets/${img}-lg.avif" alt=""></picture><div class="fade"></div>
          <div class="head-text">${crumb && `<p class="type-note">${crumb}</p>`}<h1 class="type-h1">${title}</h1>${sub && `<p class="type-body sub">${sub}</p>`}</div></div>
        <div class="content">${body}</div>
      </main>
      <footer class="colophon" data-shell><div class="rule"></div><div class="row"><p><span class="greek" aria-hidden="true">ΣΩΚΡΑΤΟΥΣ ΔΙΑΤΡΙΒΗ · 2026</span></p>
        <nav><button class="type-note" data-guide-replay>${t.guide}</button><button class="type-note">${t.privacy}</button><button class="type-note">${t.report}</button><span class="type-note">${t.language}</span></nav></div></footer>
    </div>
  </div>
  <nav class="tabbar" data-shell>${[0, 1, 2].map((i) => `<a href="${PATHS[i]}" ${i === area ? 'aria-current="page"' : ''}><i aria-hidden="true">${NUM[i]}</i><span class="type-note">${t.areas[i]}</span></a>`).join('')}<a href="#/"><i aria-hidden="true">▦</i><span class="type-note">${t.plaza}</span></a></nav>`
}

const skeletonCards = () => `<div class="cards" aria-busy="true"><span class="sr" role="status">${u().loading}</span>${'<div class="card sk"><div class="sk-img"></div><div class="sk-line w60"></div><div class="sk-line w40"></div><div class="sk-btn"></div></div>'.repeat(2)}</div>`
const skeletonRows = () => `<div class="rows" aria-busy="true"><span class="sr" role="status">${u().loading}</span>${'<div class="dir sk"><div class="sk-stamp"></div><div class="grow"><div class="sk-line w60"></div><div class="sk-line w40"></div></div></div>'.repeat(3)}</div>`

function home(ready) {
  const t = u()
  let body
  if (!ready) body = skeletonCards()
  else if (scene === 'empty') body = `<div class="empty">${icon('book-open')}<h2 class="type-h3">${t.empty}</h2><a class="btn primary" href="#/practice" data-guide="practice-link">${t.goPractice}${icon('arrow-right')}</a></div>`
  else body = `<ul class="cards">${t.rooms.map((name, i) => `<li class="card" data-guide="classroom">
      <div class="plate"><img src="assets/south-sm.avif" alt=""><i></i><span class="tag" aria-hidden="true">ΤΑΞΙΣ ${i + 1}</span></div>
      <div class="card-body"><h2 class="type-h3">${name}</h2><p class="meta type-note"><span>${icon('list-checks')}${t.count(i ? 1 : 2)}</span>${i ? '' : `<span>${icon('calendar-clock')}${t.due}</span>`}</p>
      <a class="btn primary" href="#/classroom/${i}" aria-label="${t.enter}：${name}">${t.enter}${icon('arrow-right')}</a></div></li>`).join('')}</ul>`
  return shell(0, t.areas[0], t.scope, `<p class="type-body phone-sub">${t.scope}</p>${body}`)
}

const row = ({ stamp, n, tone, title, meta, chip, action, guide: g }) => `<li class="dir ${tone}" ${g ? `data-guide="${g}"` : ''}>
  <div class="stamp" aria-hidden="true"><small>${stamp}</small><b>${n}</b></div>
  <div class="dir-main"><h2 class="type-h3">${title}</h2><p class="meta type-note">${meta}</p></div>${chip ? `<span class="chip type-note">${chip}</span>` : ''}${action}</li>`

function classroom(id, ready) {
  const t = u(), closed = scene === 'closed'
  const go = (i) => state.started && i === 0
    ? `<a class="btn primary" href="#/conversations/1" data-topic="0">${t.resume}${icon('arrow-right')}</a>`
    : `<button class="btn primary" data-start="${i}" aria-label="${t.start}：${t.topics[i]}">${t.start}${icon('play')}</button>`
  const locked = `<button class="btn quiet" disabled>${icon('lock')}${t.upcoming}</button>`
  const rows = closed
    ? [row({ stamp: 'ΠΡΑΞ.', n: 1, tone: 'ended', title: t.topics[0], meta: `<span>${icon('calendar-clock')}${t.opens}</span>`, chip: t.upcoming, action: locked, guide: 'no-topic' })]
    : [row({ stamp: 'ΠΡΑΞ.', n: 1, tone: 'active', title: t.topics[0], meta: `<span>${icon('calendar-clock')}${t.in4}</span>`, chip: t.open, action: go(0) }),
      row({ stamp: 'ΠΡΑΞ.', n: 2, tone: 'active', title: t.topics[2], meta: `<span>${icon('calendar-clock')}${t.in11}</span>`, chip: t.open, action: go(2) })]
  return shell(0, t.activities, '', `
    <a class="btn quiet back-link" href="#/">${t.backRooms}</a>
    ${!ready ? skeletonRows() : `
    ${closed ? '' : `<section class="next" data-guide="topic"><p class="type-note meta"><span>${icon('timer')}${t.nextDue}</span></p><h2 class="type-h2">${t.topics[0]}</h2><p class="type-body">${t.desc}</p><p class="meta type-note"><span>${icon('calendar-clock')}${t.deadline}</span></p>${go(0)}</section>`}
    <div class="search type-control">${t.search}</div>
    <div class="tabs type-body"><b>${t.openTab(rows.length)}</b><span>${t.endedTab}</span></div>
    <ul class="rows">${rows.join('')}</ul>`}`, t.rooms[id])
}

function practice(ready) {
  const t = u()
  return shell(1, t.areas[1], t.practiceScope, `
    <p class="type-note phone-sub meta"><span>${icon('lock')}${t.practiceScope}</span></p>
    <div class="search type-control">${t.search}</div>
    ${!ready ? skeletonRows() : `<ul class="rows">${t.topics.map((title, i) => row({ stamp: 'ΖΗΤ.', n: i + 1, tone: 'topic', title, meta: `<span>${icon('book-open')}${t.books(i + 2)}</span>`, guide: 'topic', action: `<button class="btn primary" data-start="${i}" aria-label="${t.startPractice}：${title}">${t.startPractice}${icon('play')}</button>` })).join('')}</ul>`}`)
}

function conversation(ready) {
  const t = u()
  const bubble = (m, last) => m.who === 'me'
    ? `<div class="msg me"><p class="who type-note">${t.you}</p><p class="type-body text">${m.text}</p></div>`
    : `<div class="msg ${last ? 'current' : ''}" ${m.opening ? 'data-guide="opening"' : ''}><p class="who type-note">${t.socrates}${last ? ` <em>${t.waiting}</em>` : ''}</p><p class="type-body-strong text ${m.thinking ? 'thinking' : ''}">${m.text}</p></div>`
  const all = [{ text: t.opening, opening: true }, ...state.messages]
  const controls = `<div class="controls"><button class="btn icon-btn" aria-label="${t.lock}">${icon('lock')}</button><button class="btn icon-btn" aria-label="${t.more}">${icon('ellipsis')}</button><button class="btn quiet">${t.end}</button></div>`
  return `<div class="talk">
    <header class="talk-head" data-shell><a class="btn icon-btn" href="#/conversations" aria-label="${t.backTalk}">${icon('arrow-left')}</a><a class="wide back-text type-body" href="#/conversations">${t.backTalk}</a><i class="bar"></i><p class="type-h1">${t.talk}</p><span class="grow"></span><span class="wide">${controls}</span><i class="pin" aria-hidden="true">Γ</i><span class="type-note">${t.buildings[2]}</span></header>
    <main class="talk-main" tabindex="-1">
      <div class="talk-topic" data-shell><p class="type-note wide">${t.topicLabel}</p><h1>${t.topics[state.topic]}</h1><img class="wide" src="assets/companion.png" alt=""></div>
      <div class="talk-controls" data-shell>${controls}</div>
      <p class="talk-round type-note">${t.round(state.turns)}</p>
      <section class="thread"><div class="log" role="log" tabindex="0" aria-label="${t.history}">${ready ? all.map((m, i) => bubble(m, i === all.length - 1 && m.who !== 'me' && !m.thinking)).join('') : '<div class="sk"><div class="sk-line w60"></div><div class="sk-line w40"></div></div>'}</div>
        <form class="composer" ${ready ? 'data-guide="composer"' : ''}><textarea rows="1" class="type-body" aria-label="${t.placeholder}" placeholder="${t.placeholder}" ${ready ? '' : 'disabled'}></textarea><button type="button" class="round" aria-label="${t.mic}">${icon('mic')}</button><button class="round swap" type="button" aria-label="${t.voice}">${icon('audio-lines')}</button></form></section>
    </main></div>`
}

const gate = (title, body, extra) => `<div class="gate"><section role="alertdialog" aria-labelledby="gate-title"><h1 id="gate-title" class="type-h2">${title}</h1><p class="type-body">${body}</p>${extra}</section></div>`

/* ---------- 步驟：畫面上有什麼，就指什麼 ---------- */
function resolve() {
  const path = location.hash || '#/'
  const els = (n) => $$(`[data-guide="${n}"]`)
  const base = { also: [], topInset: 60, scrolls: true }
  if (path === '#/') {
    const rooms = els('classroom'), link = els('practice-link')
    const list = rooms.length ? rooms : link
    if (!list.length) return null
    const action = $('a.btn.primary', list[0]) ?? list[0]
    return { ...base, index: 1, text: rooms.length ? 'classroom' : 'noClassroom', targets: list, focus: action, next: () => action.click() }
  }
  if (path.startsWith('#/classroom/') || path === '#/practice') {
    const topics = els('topic'), none = els('no-topic')
    if (topics.length) return { ...base, index: 2, text: 'topic', targets: topics, focus: $('.btn.primary', topics[0]), back: () => { location.hash = '#/' } }
    if (none.length) return { ...base, index: 2, text: 'noTopic', targets: none, focus: null, back: () => { location.hash = '#/' }, next: () => { location.hash = '#/practice' } }
    return null
  }
  if (path.startsWith('#/conversations/')) {
    const box = els('composer')
    return box.length ? { ...base, index: 3, last: true, scrolls: false, text: 'reply', targets: box, also: els('opening'), focus: $('textarea', box[0]) } : null
  }
  return null // 其他頁面沒有步驟：不顯示
}

function tour() {
  if (!state.touring) return
  const step = resolve()
  if (step) guide.show(step)
}

/* ---------- 路由與載入 ---------- */
let load = 0
function draw(ready) {
  const path = location.hash || '#/'
  const m = path.match(/^#\/classroom\/(\d)/)
  app.innerHTML = m ? classroom(+m[1], ready) : path === '#/practice' ? practice(ready) : path.startsWith('#/conversations/') ? conversation(ready) : home(ready)
}
function go() {
  const ticket = ++load
  guide.hide()
  scrollTo(0, 0)
  if (location.hash === '#/conversations') { location.hash = '#/'; return }
  draw(false)
  $('main')?.focus({ preventScroll: true })
  setTimeout(() => {
    if (ticket !== load) return
    draw(true)
    requestAnimationFrame(tour)
  }, scene === 'slow' ? 2600 : 380)
}

app.addEventListener('click', (e) => {
  const start = e.target.closest('[data-start]')
  if (start) {
    state.topic = +start.dataset.start
    state.messages = []; state.turns = 0; state.started = true
    location.hash = `#/conversations/${Date.now() % 1000}`
  }
  if (e.target.closest('[data-topic]')) state.topic = 0
  if (e.target.closest('[data-guide-replay]')) replay()
})
// 直接在輸入框動手，就算完成第三步
app.addEventListener('pointerdown', (e) => { if (guide.step?.last && e.target.closest('.composer')) setTimeout(() => guide.step && guide.done(), 0) })
app.addEventListener('input', (e) => {
  if (!e.target.matches('.composer textarea')) return
  if (guide.step?.last) guide.done()
  const b = $('.composer .swap'), has = e.target.value.trim() !== ''
  b.classList.toggle('send', has); b.type = has ? 'submit' : 'button'
  b.innerHTML = icon(has ? 'arrow-up' : 'audio-lines'); b.setAttribute('aria-label', has ? u().send : u().voice)
})
app.addEventListener('keydown', (e) => { if (e.target.matches('.composer textarea') && e.key === 'Enter' && !e.shiftKey && !e.isComposing) { e.preventDefault(); send() } })
app.addEventListener('submit', (e) => { e.preventDefault(); send() })
function send() {
  const box = $('.composer textarea'), text = box?.value.trim()
  if (!text) return
  const safe = document.createElement('i'); safe.textContent = text
  state.messages.push({ who: 'me', text: safe.innerHTML }, { text: u().thinking, thinking: true }); state.turns++
  draw(true); $('.log').scrollTop = 1e6
  const ticket = load
  setTimeout(() => { if (ticket !== load) return; state.messages.splice(-1, 1, { text: u().reply }); draw(true); $('.log').scrollTop = 1e6; $('.composer textarea').focus() }, 1400)
}

function replay() {
  state.touring = true
  if ((location.hash || '#/') === '#/') { scrollTo(0, 0); tour() } else location.hash = '#/'
}

let toastTimer
function toast(text) {
  const el = $('#toast')
  el.innerHTML = `${icon('info')}<span class="type-body">${text}</span><button class="btn icon-btn" aria-label="${u().close}">${icon('x')}</button>`
  el.hidden = false
  clearTimeout(toastTimer)
  toastTimer = setTimeout(() => { el.hidden = true }, 4000)
  $('button', el).onclick = () => { el.hidden = true }
}

/* ---------- 開始 ---------- */
addEventListener('hashchange', go)
document.documentElement.lang = lang === 'zh-TW' ? 'zh-Hant' : lang
if (scene === 'pending') app.innerHTML = gate(u().pendingTitle, u().pendingBody, `<button class="btn primary">${u().recheck}</button><button class="btn quiet">${u().other}</button>`)
else if (scene === 'password') app.innerHTML = gate(u().pwTitle, u().pwIntro, `${u().pwFields.map((f) => `<label class="type-note">${f}<input type="password" class="type-control" autocomplete="off"></label>`).join('')}<button class="btn primary">${u().pwTitle}</button>`)
else {
  // 首次＝帳號還沒有任何對話，而且這個瀏覽器沒有略過過；只從首頁開始
  state.touring = !state.started && !seen.get() && (location.hash || '#/') === '#/'
  document.fonts.ready.then(go)
}
