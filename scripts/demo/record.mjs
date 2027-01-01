// 前置：服務已啟動並跑過 scripts/seed-demo.sh（使用其示範帳號，全部是合成資料）。
// 學生對話會真的呼叫 AI，會產生少量費用，每次 AI 回覆內容也不同。
// 也要先以管理者在「系統 AI」設定供應商、模型與 key。
// 每次錄製前重跑 seed-demo.sh，讓現場示範的活動回到沒有人開始的狀態。
// 用法（在 scripts/demo/）：
//   npm install && npx playwright install chromium
//   npm run record
// 可用環境變數：
//   BASE_URL     前端網址，預設 http://localhost:5173
//   CHROME_PATH  改用指定的 Chrome / Chromium 執行檔（Playwright 無法下載瀏覽器時使用）
//   OUT_DIR      輸出目錄，預設 ../../docs/demo
import { execFileSync } from 'node:child_process'
import { mkdirSync, readdirSync, renameSync, rmSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { chromium } from 'playwright'

const here = dirname(fileURLToPath(import.meta.url))
const BASE_URL = process.env.BASE_URL ?? 'http://localhost:5173'
const OUT_DIR = resolve(process.env.OUT_DIR ?? join(here, '../../docs/demo'))
const RAW_DIR = join(here, '.raw')
const SIZE = { width: 1280, height: 800 }

const STUDENT = { email: '11500001A', password: 'Student-Demo-2026' }
const TEACHER = { email: 'demo.teacher@example.com', password: 'Teacher-Demo-2026' }
const CLASSROOM = '哲學導論 週一班'
// seed-demo.sh 留給現場示範的活動，還沒有人開始；重錄前要重跑一次 seed-demo.sh
const LIVE_ACTIVITY = '自由意志（現場示範）'
const LIVE_TOPIC = '自由意志是幻覺嗎？'
const LIVE_TOPIC_ID = '00000000-0000-4000-8000-000000000104'
const REVIEW_ACTIVITY = '電車難題：第一週'
const TURNS = [
  '我覺得自由意志不是幻覺，因為我每天都在做選擇，像今天要不要來上課就是我自己決定的。',
  '就算我的選擇受到習慣和環境影響，只要是我想過理由才做的，就還是我的選擇。',
  '如果有人是被威脅才做的，他就不用負全部的責任，因為他沒辦法照自己的理由行動。',
]

// 影片看不到滑鼠，注入一個跟著滑鼠移動的圓點，讓觀眾知道點了哪裡
const cursorScript = () => {
  window.addEventListener('DOMContentLoaded', () => {
    const dot = document.createElement('div')
    dot.style.cssText =
      'position:fixed;z-index:2147483647;width:18px;height:18px;margin:-9px 0 0 -9px;border-radius:50%;' +
      'background:rgba(239,68,68,.55);border:2px solid #fff;pointer-events:none;left:-40px;top:-40px;transition:transform .1s'
    document.body.appendChild(dot)
    document.addEventListener('mousemove', (e) => {
      dot.style.left = `${e.clientX}px`
      dot.style.top = `${e.clientY}px`
    })
    document.addEventListener('mousedown', () => (dot.style.transform = 'scale(.7)'))
    document.addEventListener('mouseup', () => (dot.style.transform = ''))
  })
}

const pause = (page, ms) => page.waitForTimeout(ms)

async function click(page, locator) {
  await locator.scrollIntoViewIfNeeded()
  const box = await locator.boundingBox()
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2, { steps: 15 })
  await pause(page, 250)
  await locator.click()
}

async function type(page, locator, text) {
  await click(page, locator)
  await locator.pressSequentially(text, { delay: 60 })
}

// 捲動：內頁有自己的捲動區，用滑鼠滾輪捲滑鼠所在的那一區
async function wheel(page, distance, step = 40) {
  for (let moved = 0; moved < distance; moved += step) {
    await page.mouse.wheel(0, step)
    await pause(page, 30)
  }
  await pause(page, 600)
}

async function login(page, { email, password }) {
  await page.goto(`${BASE_URL}/login`)
  await pause(page, 1200)
  await type(page, page.getByLabel('學號或電子郵件'), email)
  await type(page, page.getByRole('textbox', { name: '密碼' }), password)
  await click(page, page.getByRole('button', { name: '登入', exact: true }))
  await page.getByRole('heading', { level: 1, name: '我的教室' }).waitFor()
  await pause(page, 1800)
}

// 播種的題目沒有分析維度，總結頁會畫不出雷達圖；開錄前先以教師身分產生好
async function prepareRadar(browser) {
  const context = await browser.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { origin: new URL(BASE_URL).origin } })
  const api = context.request
  const path = `/api/topics/${LIVE_TOPIC_ID}/dimensions`
  const ready = async () => {
    const res = await api.get(path)
    if (!res.ok()) throw new Error(`讀取分析維度失敗：${res.status()}`)
    return Boolean((await res.json()).dimensions)
  }
  const signIn = await api.post('/api/auth/login', { data: { account: TEACHER.email, password: TEACHER.password } })
  if (!signIn.ok()) throw new Error(`教師登入失敗：${signIn.status()}`)
  if (!(await ready())) {
    const retry = await api.post(`${path}/retry`)
    if (!retry.ok()) throw new Error(`產生分析維度失敗：${retry.status()}`)
    for (let i = 0; !(await ready()); i++) {
      if (i >= 60) throw new Error('分析維度兩分鐘內沒有產生，請確認系統 AI 設定')
      await new Promise((done) => setTimeout(done, 2000))
    }
  }
  await context.close()
}

async function studentFlow(page) {
  await login(page, STUDENT)
  await click(page, page.getByRole('link', { name: `進入教室：${CLASSROOM}` }))
  await pause(page, 1500)
  await click(page, page.getByRole('button', { name: new RegExp(`開始討論.*(${LIVE_ACTIVITY}|${LIVE_TOPIC})`) }).first())
  await page.waitForURL('**/conversations/*')
  await pause(page, 2000)

  const input = page.getByRole('textbox', { name: '訊息輸入' })
  const replies = page.locator('[data-role="ai"]')
  for (const text of TURNS) {
    const before = await replies.count()
    await type(page, input, text)
    await pause(page, 400)
    await click(page, page.getByRole('button', { name: '送出' }))
    const reply = replies.nth(before)
    await reply.waitFor({ timeout: 60_000 })
    await page.locator('[data-role="ai"][aria-busy="true"]').waitFor({ state: 'detached', timeout: 90_000 })
    // 回覆失敗也會結束忙碌狀態，不要把錯誤畫面錄進去
    if (await reply.getByRole('alert').count()) throw new Error('AI 回覆失敗，請確認系統 AI 設定後重錄')
    await pause(page, 3000)
  }

  await click(page, page.getByRole('button', { name: '結束討論', exact: true }))
  await pause(page, 1200)
  await click(page, page.getByRole('button', { name: '結束並產生總結' }))
  await click(page, page.getByRole('dialog').getByRole('button', { name: '查看摘要' }))
  // 有思考軌跡時不另外列最終主張
  await page.getByText(/^(你的思考軌跡|你的最終主張)$/).first().waitFor({ timeout: 120_000 })
  await pause(page, 2000)
  await page.getByTestId('radar-chart').waitFor({ timeout: 120_000 })
  await pause(page, 3000)
  await wheel(page, 1400)
  await pause(page, 2000)
}

async function teacherFlow(page) {
  await page.context().clearCookies() // 換帳號，不錄登出過程
  await login(page, TEACHER)
  await click(page, page.getByRole('article').filter({ hasText: CLASSROOM }).getByRole('link').first())
  await pause(page, 2000)
  await click(page, page.getByRole('tab', { name: '論點分佈' }))
  await pause(page, 2000)
  await click(page, page.getByRole('link', { name: new RegExp(REVIEW_ACTIVITY) }).first())
  await page.getByTestId('claim-group').first().waitFor()
  await pause(page, 3000)
  await wheel(page, 600)
  await pause(page, 1500)
  await click(page, page.getByRole('link', { name: '查看完整對話' }).first())
  await page.getByRole('list', { name: '對話原文' }).waitFor()
  await pause(page, 1500)
  await wheel(page, 500)
  await pause(page, 2500)
}

/** lead：開頭還沒載入的空白秒數，兩個輸出都裁掉 */
function convert(webm, lead) {
  mkdirSync(OUT_DIR, { recursive: true })
  const mp4 = join(OUT_DIR, 'demo.mp4')
  const gif = join(OUT_DIR, 'demo.gif')
  const ff = (args) => execFileSync('ffmpeg', ['-y', '-loglevel', 'error', ...args], { stdio: 'inherit' })
  ff(['-ss', lead, '-i', webm, '-c:v', 'libx264', '-pix_fmt', 'yuv420p', '-crf', '26', '-movflags', '+faststart', mp4])
  // 從 mp4 轉：原始錄影的雜訊會讓 GIF 大一倍以上
  ff([
    '-i', mp4,
    '-vf', 'setpts=PTS/1.5,fps=10,scale=960:-1:flags=lanczos,split[a][b];[a]palettegen=max_colors=128[p];[b][p]paletteuse=dither=none:diff_mode=rectangle',
    gif,
  ])
  console.log(`輸出：\n  ${mp4}\n  ${gif}`)
}

rmSync(RAW_DIR, { recursive: true, force: true })
const browser = await chromium.launch({ executablePath: process.env.CHROME_PATH || undefined })
await prepareRadar(browser)
const context = await browser.newContext({
  viewport: SIZE,
  locale: 'zh-TW',
  recordVideo: { dir: RAW_DIR, size: SIZE },
})
await context.addInitScript(cursorScript)
const recordingSince = Date.now()
const page = await context.newPage()
let lead = 0
try {
  await page.goto(`${BASE_URL}/login`)
  await page.getByLabel('學號或電子郵件').waitFor()
  lead = (Date.now() - recordingSince) / 1000
  await studentFlow(page)
  await teacherFlow(page)
} finally {
  await context.close()
  await browser.close()
}
const webm = join(RAW_DIR, readdirSync(RAW_DIR).find((f) => f.endsWith('.webm')))
renameSync(webm, join(RAW_DIR, 'demo.webm'))
convert(join(RAW_DIR, 'demo.webm'), lead.toFixed(2))
rmSync(RAW_DIR, { recursive: true, force: true })
