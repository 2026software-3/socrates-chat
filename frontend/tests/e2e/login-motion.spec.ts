import type { Page } from '@playwright/test'
import { expect, expectNoA11yViolations, FIXED_NOW, test } from './fixtures'

const account = (page: Page) => page.getByLabel('學號或電子郵件')

// 動態版由捲動推進，畫面每一格都在變，不做截圖比對；這裡檢查操作的結果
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

    // 用到一半才開啟減少動態：換成靜態版，填好的內容還在
    await page.emulateMedia({ reducedMotion: 'reduce' })
    await expect(entry(page)).toHaveAttribute('data-motion', 'still')
    await expect(account(page)).toHaveValue('student@example.com')
    await expect(account(page)).toBeInViewport()
  })
})

test('只能用 CPU 算圖時改用靜態版，表單直接可用', async ({ page }) => {
  await page.goto('/login') // 測試用的 Chromium 沒有顯示卡，由 SwiftShader 算圖
  await expect(page.locator('.entry')).toHaveAttribute('data-motion', 'still')
  await account(page).fill('student@example.com')
})
