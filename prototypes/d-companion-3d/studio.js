import { catalog, defaults } from './model/companion.js'
import { createView } from './view.js'

const canvas = document.querySelector('canvas')
const form = document.querySelector('form')
const reset = document.querySelector('#reset')
const save = document.querySelector('#export')
const loading = document.querySelector('#loading')
const fallback = document.querySelector('#fallback')
const status = document.querySelector('#status')
const names = { clothes: '衣服', shoes: '鞋子', accessory: '配件', hat: '帽子' }
let view,
  pendingFrame,
  angle = 0

// Only the fixed, local catalogue supplies the markup.
for (const [key, items] of Object.entries(catalog)) {
  const note = key === 'accessory' ? '限戴一件' : key === 'hat' ? '僅預留掛載點' : ''
  const section = document.createElement('fieldset')
  section.disabled = true
  section.name = key
  section.innerHTML = `
    <legend><svg><use href="#${key}"/></svg>${names[key]}<span></span><small>${note}</small></legend>
    <div class="options">${items
      .map(
        ({ id, name, temporary }) => `
      <label>
        <input type="radio" name="${key}" value="${id ?? ''}" aria-label="${name}${temporary ? '（暫代）' : ''}"
          ${defaults[key] === id ? 'checked' : ''}>
        ${id ? `<img alt="" src="./images/${id}.webp">` : '<svg class="empty"><use href="#empty"/></svg>'}
        <span>${name}${temporary ? '<small>暫代</small>' : ''}</span>
        <svg class="check"><use href="#check"/></svg>
      </label>`,
      )
      .join('')}</div>`
  form.append(section)
}

function draw() {
  pendingFrame = null
  const scale = Math.min(window.devicePixelRatio, 1.5)
  view.draw(Math.round(canvas.clientWidth * scale), Math.round(canvas.clientHeight * scale), angle)
}
function schedule() {
  if (!fallback.hidden || pendingFrame != null) return
  pendingFrame = requestAnimationFrame(draw)
}
function rotate(value) {
  angle = ((Math.round(value) % 360) + 360) % 360
  document.querySelector('#degrees').value = angle + '°'
  for (const button of document.querySelectorAll('[data-view]')) {
    button.setAttribute('aria-pressed', Number(button.dataset.view) === angle)
  }
  schedule()
}

function enable(active) {
  loading.hidden = true
  if (!active) {
    const print = document.querySelector('.stage').dataset.print === 'vedute'
    fallback.querySelector('img').src = print ? './images/vedute.webp' : './images/default.webp'
  }
  fallback.hidden = active
  canvas.hidden = !active
  for (const section of form.querySelectorAll('fieldset')) {
    section.disabled = !active || section.name === 'hat'
  }
  for (const button of document.querySelectorAll('button')) button.disabled = !active
}

const params = new URLSearchParams(location.search)
const finishes = document.querySelectorAll('[data-finish]')
function showFinish(name) {
  for (const button of finishes) button.setAttribute('aria-pressed', button.dataset.finish === name)
  document.querySelector('.stage').dataset.print = name
}
for (const button of finishes)
  button.onclick = () => {
    const name = button.dataset.finish
    view.setFinish(name)
    showFinish(name)
    const url = new URL(location.href)
    url.searchParams.set('finish', name)
    history.replaceState(null, '', url)
    schedule()
  }
try {
  const initial = params.get('finish') === 'vedute' ? 'vedute' : 'original'
  showFinish(initial)
  view = createView(canvas, initial)
  draw()
  enable(true)
  canvas.dataset.ready = ''
  requestAnimationFrame(() => requestAnimationFrame(() => performance.mark('companion-visible')))
  const observer = new ResizeObserver(schedule)
  observer.observe(canvas)
  window.addEventListener('pagehide', (event) => {
    if (event.persisted) return
    observer.disconnect()
    cancelAnimationFrame(pendingFrame)
    view.dispose()
  })
} catch (error) {
  console.warn(error)
  enable(false)
}
canvas.addEventListener('webglcontextlost', (event) => {
  event.preventDefault()
  cancelAnimationFrame(pendingFrame)
  pendingFrame = null
  enable(false)
})
canvas.addEventListener('webglcontextrestored', () => {
  enable(true)
  schedule()
})

document.querySelector('select').onchange = (event) => {
  document.querySelector('.stage').dataset.style = event.target.value
}
form.onchange = ({ target }) => {
  view.model.equip(target.name, target.value || null)
  schedule()
}
reset.onclick = () => {
  form.reset()
  for (const [key, id] of Object.entries(defaults)) view.model.equip(key, id)
  rotate(0)
}

let drag
canvas.onpointerdown = (event) => {
  if (!event.isPrimary || event.button !== 0) return
  canvas.setPointerCapture(event.pointerId)
  drag = { start: event.clientX, angle }
}
canvas.onpointermove = (event) => {
  if (drag && canvas.hasPointerCapture(event.pointerId)) {
    rotate(drag.angle - ((event.clientX - drag.start) * 360) / canvas.clientWidth)
  }
}
canvas.onlostpointercapture = () => {
  drag = null
}
canvas.onkeydown = (event) => {
  if (event.key === 'ArrowLeft' || event.key === 'ArrowRight') {
    event.preventDefault()
    rotate(angle + (event.key === 'ArrowLeft' ? -15 : 15))
  }
}
for (const button of document.querySelectorAll('nav button')) {
  button.onclick = () =>
    rotate(
      button.hasAttribute('data-step') ? angle + Number(button.dataset.step) : Number(button.dataset.view),
    )
}

save.onclick = async () => {
  save.disabled = true
  status.textContent = ''
  try {
    if (pendingFrame != null) {
      cancelAnimationFrame(pendingFrame)
      draw()
    }
    const capturedAngle = angle
    const image = await view.thumbnail()
    const link = document.createElement('a')
    link.href = URL.createObjectURL(image)
    link.download = 'socrates-' + capturedAngle + '.webp'
    link.click()
    setTimeout(() => URL.revokeObjectURL(link.href), 1000)
  } catch {
    status.textContent = '無法匯出，請確認瀏覽器支援 WebP 編碼。'
  } finally {
    save.disabled = !fallback.hidden
  }
}
