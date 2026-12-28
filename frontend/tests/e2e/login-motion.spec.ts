import type { Page } from '@playwright/test'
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
    await page.goto('/login')
    await expect(entry(page)).toHaveAttribute('data-drawn', '', { timeout: 60_000 })
    // 3D 已經畫得出來；接下來只看操作的結果，略過繪圖，測試快慢才不受 CPU 影響
    await page.evaluate(() => { WebGL2RenderingContext.prototype.drawElements = WebGL2RenderingContext.prototype.drawArrays = () => {} })
  })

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

  test.describe('觸控', () => {
    test.use({ hasTouch: true })

    test('點建築顯示名稱，畫面靜止後過幾秒也會自己收起', async ({ page }, testInfo) => {
      test.skip(testInfo.project.name !== 'mobile', '點的位置照手機版面')
      await page.getByRole('button', { name: '前往登入' }).click()
      await expect(page.locator('.entry-login')).toHaveCSS('opacity', '1', { timeout: 30_000 })

      const tag = page.locator('.entry-tag')
      await page.clock.pauseAt(await page.evaluate(() => Date.now() + 60_000)) // 留足餘裕，電腦再忙也不會變成過去的時間
      await page.touchscreen.tap(130, 280)
      await page.clock.runFor(3000) // 超過 60 格沒有變化，已經停止重畫
      await expect(tag).toHaveAttribute('data-shown', '')
      await expect(tag).toContainText('南柱廊')
      await page.clock.runFor(1000)
      await expect(tag).not.toHaveAttribute('data-shown')
    })
  })
})

test('只能用 CPU 算圖時改用靜態版，表單直接可用', async ({ page }) => {
  await page.goto('/login') // 測試用的 Chromium 沒有顯示卡，由 SwiftShader 算圖
  await expect(page.locator('.entry')).toHaveAttribute('data-motion', 'still', { timeout: 30_000 })
  await account(page).fill('student@example.com')
})
