import type { Page } from '@playwright/test'
import { E2E_ACCOUNTS, E2E_PASSWORD } from '../../src/test/e2e-accounts'
import { expect, expectNoA11yViolations, FIXED_NOW, test } from './fixtures'

const account = (page: Page) => page.getByLabel('學號或電子郵件')

// 這裡檢查操作的結果
test.use({ reducedMotion: 'no-preference', launchOptions: { args: ['--enable-unsafe-swiftshader'] } })

test.describe('入口的動態版', () => {
  test.describe.configure({ timeout: 90_000 }) // CI 沒有顯示卡，WebGL 由 CPU 計算
  const entry = (page: Page) => page.locator('.entry')

  test.beforeEach(async ({ page }) => {
    await page.clock.install({ time: FIXED_NOW }) // 共用的 fixture 停住了時間，GSAP 要時間前進才會動
    // CI 沒有顯示卡，產品會改用靜態版；這裡假裝有顯示卡，才測得到動態版
    await page.addInitScript(() => {
      const original = HTMLCanvasElement.prototype.getContext as (this: HTMLCanvasElement, type: string, options?: object) => RenderingContext | null
      HTMLCanvasElement.prototype.getContext = function (this: HTMLCanvasElement, type: string, options?: object) {
        return original.call(this, type, { ...options, failIfMajorPerformanceCaveat: false })
      } as typeof HTMLCanvasElement.prototype.getContext
      const read = WebGL2RenderingContext.prototype.getParameter
      WebGL2RenderingContext.prototype.getParameter = function (name: number) {
        return name === 0x9246 ? 'Test GPU' : read.call(this, name) // UNMASKED_RENDERER_WEBGL
      }
    })
    await open(page)
  })

  async function open(page: Page) {
    await page.goto('/login')
    await expect(entry(page)).toHaveAttribute('data-drawn', '', { timeout: 60_000 })
    // 3D 已經畫得出來；接下來只看操作的結果，略過繪圖，測試快慢才不受 CPU 影響
    await page.evaluate(() => { WebGL2RenderingContext.prototype.drawElements = WebGL2RenderingContext.prototype.drawArrays = () => {} })
  }

  test('隨時按「登入」都直接進表單，按返回回到剛才的位置', async ({ page }) => {
    await page.evaluate(() => window.scrollTo(0, 3000))
    await expect(page.locator('.entry-login')).toHaveAttribute('inert')
    await page.getByRole('button', { name: '前往登入' }).click()
    await expect(entry(page)).toHaveAttribute('data-phase', 'login')
    await expect(page.locator('.entry-login')).toHaveCSS('opacity', '1', { timeout: 30_000 })
    await expect(page.getByRole('heading', { level: 1 })).toBeVisible()
    await account(page).fill('student@example.com')
    await expectNoA11yViolations(page)

    await page.keyboard.press('Escape')
    await expect(entry(page)).toHaveAttribute('data-phase', 'story')
    await expect(page.getByRole('button', { name: '前往登入' })).toBeFocused()
    expect(await page.evaluate(() => window.scrollY)).toBe(3000)
  })

  test('開頁就在登入的人按返回，圓收回問號的句點', async ({ page }) => {
    await page.addInitScript(() => {
      localStorage.setItem('logged-in-before', '1')
      // 圓畫在 WebGL 裡，從送進去的數值看它在哪裡：uDisc 是圓心，uHook 是問號，句點在鉤的下方 2.42 倍
      const names = new WeakMap<WebGLUniformLocation, string>(), gl = WebGL2RenderingContext.prototype
      const locate = gl.getUniformLocation, one = gl.uniform3f, many = gl.uniform3fv
      const now = { disc: [0, 0], dot: [0, 0] }, trail = { closing: [0, 0], dot: [0, 0] }
      const note = (at: WebGLUniformLocation | null, x: number, y: number, size: number) => {
        const name = at && names.get(at)
        if (name === 'uDisc') now.disc = [x, y]
        if (name === 'uHook') now.dot = [x, y + size * 2.42]
      }
      gl.getUniformLocation = function (program, name) {
        const at = locate.call(this, program, name)
        if (at) names.set(at, name)
        return at
      }
      gl.uniform3f = function (at, x, y, z) { note(at, x, y, z); one.call(this, at, x, y, z) }
      gl.uniform3fv = function (at, data, ...rest) {
        const [x = 0, y = 0, z = 0] = data
        note(at, x, y, z)
        many.call(this, at, data, ...rest)
      }
      const watch = () => {
        if (document.documentElement?.classList.contains('entry-held')) trail.closing = now.disc // 短動畫還在跑
        trail.dot = now.dot
        requestAnimationFrame(watch)
      }
      requestAnimationFrame(watch)
      Object.assign(window, { trail })
    })
    await open(page)
    const read = () => page.evaluate(() => (window as unknown as { trail: Record<'closing' | 'dot', [number, number]> }).trail)
    await expect.poll(async () => (await read()).dot[0], { timeout: 30_000 }).toBeGreaterThan(0) // 確定量得到，才不會兩邊都是 0 而通過
    await page.clock.pauseAt(await page.evaluate(() => Date.now() + 60_000)) // 每一格固定 16 毫秒，不受 CPU 影響

    const expectClosesOnDot = async () => {
      await page.getByRole('button', { name: '返回剛才的畫面' }).click()
      await page.clock.runFor(3000)
      await expect(page.locator('html')).not.toHaveClass(/entry-held/)
      const { closing, dot } = await read()
      expect(Math.hypot(closing[0] - dot[0], closing[1] - dot[1]), `圓收在 ${closing}，句點在 ${dot}`).toBeLessThan(8)
    }
    await expectClosesOnDot()

    // 停在登入時改變視窗大小，句點的位置跟著變
    await page.getByRole('button', { name: '前往登入' }).click()
    await page.clock.runFor(3000)
    const { width, height } = page.viewportSize()!
    await page.setViewportSize({ width: width - 40, height: height - 60 })
    await page.clock.runFor(1000)
    await expectClosesOnDot()
  })

  test('捲到最後就是登入表單', async ({ page }) => {
    await page.evaluate(() => window.scrollTo(0, document.documentElement.scrollHeight))
    await expect(entry(page)).toHaveAttribute('data-phase', 'end', { timeout: 60_000 })
    await account(page).fill('student@example.com')
    await expect(account(page)).toHaveValue('student@example.com')

    // 右上角的「返回」退回上一段，再捲到底，填好的內容還在
    await page.getByRole('button', { name: '返回剛才的畫面' }).click()
    await expect(entry(page)).toHaveAttribute('data-phase', 'story', { timeout: 30_000 })
    await expect(page.locator('.entry-full')).toHaveCSS('opacity', '1', { timeout: 30_000 })
    await expect(page.getByRole('button', { name: '前往登入' })).toBeFocused()
    await page.evaluate(() => window.scrollTo(0, document.documentElement.scrollHeight))
    await expect(entry(page)).toHaveAttribute('data-phase', 'end', { timeout: 60_000 })
    await expect(account(page)).toHaveValue('student@example.com')

    // 用到一半才開啟減少動態：換成靜態版，填好的內容還在
    await page.emulateMedia({ reducedMotion: 'reduce' })
    await expect(entry(page)).toHaveAttribute('data-motion', 'still')
    await expect(account(page)).toHaveValue('student@example.com')
    await expect(account(page)).toBeInViewport()
  })

  test('按箭頭一段一段往下，最後停在登入表單', async ({ page }) => {
    const down = page.getByRole('button', { name: '往下看下一段' })
    const lines = page.locator('.entry-say')
    await down.click()
    await expect(lines.nth(0)).toHaveCSS('opacity', '1', { timeout: 30_000 })
    await down.click()
    await expect(lines.nth(1)).toHaveCSS('opacity', '1', { timeout: 30_000 })
    await expect(lines.nth(0)).toHaveCSS('opacity', '0')

    for (let i = 0; i < 7; i++) await down.click() // 連按就接著往後
    await expect(entry(page)).toHaveAttribute('data-phase', 'end', { timeout: 30_000 })
    await expect(down).toBeHidden({ timeout: 30_000 })
    await expect(account(page)).toBeFocused({ timeout: 30_000 })
  })

  test('直放時對話不會頂到頁首，換語言後也一樣', async ({ page }, testInfo) => {
    test.skip(testInfo.project.name === 'desktop', '左右並排的版面，對話在畫面中間')
    const sizes = testInfo.project.name === 'mobile' ? [[320, 568], [540, 720]] as const : [[1032, 1376], [1000, 1000]] as const
    const room = () => page.evaluate(() => {
      const lines = [...document.querySelectorAll('.entry-say')].map((line) => line.getBoundingClientRect().top)
      return Math.min(...lines) - document.querySelector('.entry-top')!.getBoundingClientRect().bottom
    })
    for (const [width, height] of sizes) {
      await page.setViewportSize({ width, height })
      for (const language of ['en', 'es', 'zh-TW']) {
        await page.locator('.entry-lang select').selectOption(language)
        await expect(page.locator('html')).toHaveAttribute('lang', language)
        await expect.poll(room, { message: `${width}×${height} ${language}` }).toBeGreaterThanOrEqual(0)
      }
    }
  })

  test('裝置掉格、最後一段一格就捲到底時，焦點仍停在登入表單', async ({ page }) => {
    const down = page.getByRole('button', { name: '往下看下一段' })
    for (let i = 0; i < 8; i++) await down.click()
    await expect(page.locator('.entry-full')).toHaveCSS('opacity', '1', { timeout: 30_000 })
    await page.clock.fastForward(5_000) // 先停在倒數第二段

    await down.click()
    await page.clock.fastForward(5_000)
    await expect(entry(page)).toHaveAttribute('data-phase', 'end', { timeout: 30_000 })
    await expect(account(page)).toBeFocused()
  })

  test('句點跟著游標經過頁首時，頁首不會換成紙條', async ({ page }, testInfo) => {
    test.skip(testInfo.project.name !== 'desktop', '手機與平板沒有游標')
    await page.evaluate(() => {
      const root = document.querySelector('.entry')!
      new MutationObserver(() => root.setAttribute('data-stripped', '')).observe(root, { attributeFilter: ['data-strip'] })
    })
    for (let i = 0; i < 30; i++) { // 等開場寫完問號，句點再慢慢跟上游標
      await page.mouse.move(360 + (i % 2), 90)
      await page.clock.runFor(200)
    }
    await expect(entry(page)).not.toHaveAttribute('data-stripped')
  })

  test('填到一半往回捲：表單收起時焦點跟著離開，填好的內容還在', async ({ page }) => {
    const scrollTo = (part: number) => page.evaluate((k) => window.scrollTo(0, (document.documentElement.scrollHeight - window.innerHeight) * k), part)
    const login = page.locator('.entry-login')
    await scrollTo(1)
    await expect(login).toHaveCSS('opacity', '1', { timeout: 30_000 })
    await account(page).fill('student@example.com')

    await scrollTo(0.86)
    await expect(login).toHaveCSS('opacity', '0', { timeout: 30_000 })
    await expect(login).toHaveAttribute('inert')
    await expect(page.getByRole('button', { name: '前往登入' })).toBeFocused()

    await scrollTo(1)
    await expect(login).toHaveCSS('opacity', '1', { timeout: 30_000 })
    await expect(account(page)).toHaveValue('student@example.com')
  })

  test.describe('登入後的轉場', () => {
    const password = (page: Page) => page.getByLabel('密碼', { exact: true })
    const submit = (page: Page) => page.getByRole('button', { name: '登入', exact: true })

    test.beforeEach(async ({ page }) => {
      await page.getByRole('button', { name: '前往登入' }).click()
      await expect(page.locator('.entry-login')).toHaveCSS('opacity', '1', { timeout: 30_000 })
      // 轉場不到一秒就結束，先記下來，結束後再檢查
      await page.evaluate(() => {
        new MutationObserver((changes) => {
          for (const node of changes.flatMap((change) => [...change.addedNodes])) {
            if (!(node instanceof HTMLElement) || !node.matches('.entry-passage')) continue
            const typed = [...node.querySelectorAll<HTMLInputElement>('.vedute-password')].map((field) => `${field.type}:${field.value}`)
            document.documentElement.dataset.passageSeen = JSON.stringify({ hidden: node.ariaHidden, inert: node.inert, typed })
          }
        }).observe(document.body, { childList: true })
      })
    })

    test('地圖縮進內頁後自己消失，焦點落在主內容', async ({ page }) => {
      await account(page).fill(E2E_ACCOUNTS.student)
      await password(page).fill(E2E_PASSWORD)
      await submit(page).click()
      await expect(page.getByRole('heading', { level: 1, name: '我的教室' })).toBeVisible({ timeout: 30_000 })
      await expect(page).toHaveURL((url) => url.pathname === '/')
      const seen = JSON.parse((await page.locator('html').getAttribute('data-passage-seen'))!)
      expect(seen).toMatchObject({ hidden: 'true', inert: true })
      expect(seen.typed).toEqual([`password:${'•'.repeat(E2E_PASSWORD.length)}`]) // 複本不帶真的密碼
      await expect(page.locator('.entry-passage')).toHaveCount(0, { timeout: 30_000 })
      await expect(page.getByRole('main')).toBeFocused()
      await expectNoA11yViolations(page)
    })

    test('登入失敗時留在表單，改對後照常轉場', async ({ page }) => {
      await account(page).fill(E2E_ACCOUNTS.student)
      await password(page).fill('wrong-password')
      await submit(page).click()
      await expect(page.getByRole('alert')).toHaveText('學號、電子郵件或密碼錯誤。')
      await expect(page.locator('html')).not.toHaveAttribute('data-passage-seen')
      await expectNoA11yViolations(page)

      await password(page).fill(E2E_PASSWORD)
      await submit(page).click()
      await expect(page.getByRole('heading', { level: 1, name: '我的教室' })).toBeVisible({ timeout: 30_000 })
      await expect(page.locator('html')).toHaveAttribute('data-passage-seen')
      await expect(page.locator('.entry-passage')).toHaveCount(0, { timeout: 30_000 })
    })
  })

  test('密碼正確但讀不到帳號時留在表單，再按一次就照常轉場', async ({ page }) => {
    await page.getByRole('button', { name: '前往登入' }).click()
    const login = page.locator('.entry-login'), submit = page.getByRole('button', { name: '登入', exact: true })
    await expect(login).toHaveCSS('opacity', '1', { timeout: 30_000 })
    await account(page).fill(E2E_ACCOUNTS.student)
    await page.getByLabel('密碼', { exact: true }).fill(E2E_PASSWORD)
    await page.evaluate(() => localStorage.setItem('socrates:e2e-fail-once', '/api/me'))
    await submit.click()
    await expect(page.getByRole('alert')).toHaveText('系統發生錯誤，請稍後再試。')
    await expect(page.locator('.entry-passage')).toHaveCount(0) // 轉場還沒開始
    await expect(login).toHaveCSS('opacity', '1')
    await expectNoA11yViolations(page)

    await submit.click()
    await expect(page.getByRole('heading', { level: 1, name: '我的教室' })).toBeVisible({ timeout: 30_000 })
    await expect(page.locator('.entry-passage')).toHaveCount(0, { timeout: 30_000 })
    await expect(page.getByRole('main')).toBeFocused()
  })

  test('手機的登入表單不用捲動就看得完，出現錯誤訊息時也一樣', async ({ page }, testInfo) => {
    test.skip(testInfo.project.name !== 'mobile', '只有手機把地圖和表單疊成一欄')
    const login = page.locator('.entry-login')
    const spill = () => login.evaluate((form) => form.scrollHeight - form.clientHeight)
    await page.setViewportSize({ width: 360, height: 640 })
    await page.getByRole('button', { name: '前往登入' }).click()
    await expect(login).toHaveCSS('opacity', '1', { timeout: 30_000 })
    await expect.poll(spill).toBeLessThanOrEqual(0)

    await account(page).fill('student@example.com')
    await page.getByLabel('密碼', { exact: true }).fill('wrong-password')
    await page.getByRole('button', { name: '登入', exact: true }).click()
    await expect(page.getByRole('alert')).toBeVisible()
    await expect.poll(spill, { timeout: 30_000 }).toBeLessThanOrEqual(0)
  })

  test.describe('觸控', () => {
    test.use({ hasTouch: true })

    test('點建築顯示名稱，畫面靜止後過幾秒也會自己收起', async ({ page }, testInfo) => {
      test.skip(testInfo.project.name !== 'mobile', '點的位置照手機版面')
      await page.getByRole('button', { name: '前往登入' }).click()
      await expect(page.locator('.entry-login')).toHaveCSS('opacity', '1', { timeout: 30_000 })

      const tag = page.locator('.entry-tag')
      await page.clock.pauseAt(await page.evaluate(() => Date.now() + 60_000)) // 留足餘裕，電腦再忙也不會變成過去的時間
      await page.touchscreen.tap(200, 282)
      await page.clock.runFor(3000) // 超過 60 格沒有變化，已經停止重畫
      await expect(tag).toHaveAttribute('data-shown', '')
      await expect(tag).toContainText('南柱廊')
      await page.clock.runFor(1000)
      await expect(tag).not.toHaveAttribute('data-shown')
    })

    test('靠近頁首的建築，標籤不會被頁首蓋住', async ({ page }, testInfo) => {
      test.skip(testInfo.project.name !== 'mobile', '點的位置照手機版面')
      await page.getByRole('button', { name: '前往登入' }).click()
      await expect(page.locator('.entry-login')).toHaveCSS('opacity', '1', { timeout: 30_000 })
      const tag = page.locator('.entry-tag')
      await expect(async () => { // 地圖停定後才點得到
        await page.touchscreen.tap(107, 92)
        await expect(tag).toContainText('王者柱廊', { timeout: 1000 })
      }).toPass({ timeout: 30_000 })
      const [head, label] = await Promise.all([page.locator('.entry-top').boundingBox(), tag.boundingBox()])
      expect(label!.y).toBeGreaterThanOrEqual(head!.y + head!.height)
    })
  })
})

test('只能用 CPU 算圖時改用靜態版，表單直接可用', async ({ page }) => {
  await page.goto('/login') // 測試用的 Chromium 沒有顯示卡，由 SwiftShader 算圖
  await expect(page.locator('.entry')).toHaveAttribute('data-motion', 'still', { timeout: 30_000 })
  await account(page).fill('student@example.com')
})
