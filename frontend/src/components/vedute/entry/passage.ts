/**
 * 登入後的轉場：入口的地圖縮進內頁的平面圖；側欄收起的寬度，縮進打開平面圖的按鈕。
 * 內頁照常立刻掛上，這裡只在上面疊一層碰不到的圖。只動 transform 與 opacity，內頁正忙著載入時也不會卡。
 */

/** 從入口的畫布剪下來的一塊，位置是畫面上的像素 */
export type Cutout = { picture: HTMLCanvasElement; left: number; top: number; width: number; height: number }
export type Print = {
  /** 縮進平面圖的地圖，剪成圓形，不含黑圈 */
  flying: Cutout
  /** 圈住地圖的黑圈：外緣的半徑與線寬 */
  ring: { x: number; y: number; r: number; rim: number }
  /** 平面圖的中心與大小 */
  map: { x: number; y: number; width: number; height: number }
}

const FLIGHT = 640
/** 地圖停定後，換成內頁的平面圖 */
const HANDOVER = 160
const FADE = 260
/** 內頁沒有接手時，最多留多久 */
const PATIENCE = 1500

let arriving = false
let waiting: { layer: HTMLElement; print: Print; sheets: HTMLElement[]; hoop: HTMLElement } | null = null

/** 把當下的入口留在畫面上。print 是 null（靜態版、3D 還沒畫好）時不留，直接進內頁 */
export function leave(entry: HTMLElement | null, print: Print | null) {
  clear()
  arriving = true
  if (!entry || !print) return

  const sheet = entry.cloneNode(true) as HTMLElement
  for (const part of sheet.querySelectorAll('.entry-view, .entry-track, .entry-places')) part.remove()
  for (const part of sheet.querySelectorAll('[id]')) part.removeAttribute('id')
  // 複製的欄位連內容一起帶著；密碼換成一樣長的圓點，正在顯示的也一樣
  for (const field of sheet.querySelectorAll<HTMLInputElement>('.vedute-password')) {
    field.type = 'password'
    field.value = '•'.repeat(field.value.length)
  }

  // 地圖夾在中間：底下是入口的紙，上面是頁首與表單，縮小時才不會蓋過它們
  const front = sheet.cloneNode(true) as HTMLElement
  front.querySelector('.entry-stage')?.remove()
  front.querySelector('.entry-plate')?.remove()
  front.style.background = 'none'
  for (const part of sheet.querySelectorAll('.entry-top, .entry-login')) part.remove()

  const { flying, ring, map } = print
  place(flying).style.transformOrigin = `${map.x - flying.left}px ${map.y - flying.top}px`

  const hoop = document.createElement('div')
  hoop.className = 'entry-hoop'
  Object.assign(hoop.style, {
    left: `${ring.x - ring.r}px`, top: `${ring.y - ring.r}px`, width: `${ring.r * 2}px`, height: `${ring.r * 2}px`, borderWidth: `${ring.rim}px`,
    transformOrigin: `${map.x - ring.x + ring.r}px ${map.y - ring.y + ring.r}px`,
  })

  const layer = document.createElement('div')
  layer.className = 'entry-passage'
  layer.setAttribute('aria-hidden', 'true')
  layer.inert = true
  layer.append(sheet, flying.picture, hoop, front)
  document.body.append(layer)
  waiting = { layer, print, sheets: [sheet, front], hoop }
  window.setTimeout(() => { if (waiting?.layer === layer) clear() }, PATIENCE)
}

/** 內頁掛上了：焦點交給主內容，地圖飛到平面圖的位置 */
export function arrive(main: HTMLElement | null) {
  if (!arriving) return
  arriving = false
  window.scrollTo(0, 0) // 靜態版的登入表單在頁面下方，內頁不沿用那時的捲動位置
  if (document.activeElement === document.body) main?.focus({ preventScroll: true })
  if (!waiting) return

  const { layer, print: { flying: { picture }, map }, sheets, hoop } = waiting
  const target = [...document.querySelectorAll<SVGElement>('[data-passage]')].find((spot) => spot.getClientRects().length > 0)
  if (!target) return clear()
  waiting = null

  const spot = target.getBoundingClientRect()
  const plan = target.dataset.passage === 'plan'
  const wide = spot.width / map.width, high = plan ? spot.height / map.height : wide // 入口的鏡頭略帶俯角，地圖比較扁，落在平面圖上時一起拉平
  const x = spot.left + spot.width / 2 - map.x, y = spot.top + spot.height / 2 - map.y
  for (const sheet of sheets) sheet.animate({ opacity: [1, 0] }, { duration: FADE, easing: 'ease-out', fill: 'forwards' })
  const flight = { duration: FLIGHT, easing: 'cubic-bezier(.5, 0, .15, 1)', fill: 'forwards' } as const
  picture.animate({ transform: ['none', `translate(${x}px, ${y}px) scale(${wide}, ${high})`] }, flight)
  hoop.animate({ transform: ['none', `translate(${x}px, ${y}px) scale(${wide})`] }, flight) // 黑圈一直是正圓，路上就淡掉
  hoop.animate({ opacity: [1, 0] }, { delay: 70, duration: FLIGHT * 0.45, fill: 'forwards' })
  const handover = picture.animate({ opacity: [1, 0] }, { delay: FLIGHT, duration: HANDOVER, fill: 'forwards' })
  handover.finished.catch(() => undefined).finally(() => layer.remove())

  if (plan) { // 平面圖等地圖到了才出現，接著描出現在所在的建築
    target.animate({ opacity: [0, 1] }, { delay: FLIGHT * 0.95, duration: HANDOVER * 0.6, fill: 'backwards' })
    target.querySelector('.is-here .vedute-plan-rim')?.animate(
      { strokeDashoffset: [400, 0] }, { delay: FLIGHT + HANDOVER * 0.5, duration: 700, easing: 'cubic-bezier(.2, .7, .2, 1)', fill: 'backwards' },
    )
  } else target.animate({ scale: [1, 1.3, 1] }, { delay: FLIGHT * 0.8, duration: 360, easing: 'ease-out' })
}

function place({ picture, left, top, width, height }: Cutout) {
  picture.className = 'entry-print'
  Object.assign(picture.style, { left: `${left}px`, top: `${top}px`, width: `${width}px`, height: `${height}px` })
  return picture
}

function clear() {
  waiting?.layer.remove()
  waiting = null
}
