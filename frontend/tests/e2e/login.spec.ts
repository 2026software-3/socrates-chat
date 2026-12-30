import type { Page } from '@playwright/test'
import { expect, expectNoA11yViolations, expectScreenshot, test } from './fixtures'

const account = (page: Page) => page.getByLabel('學號或電子郵件')
const main = (page: Page) => page.getByRole('main')

test.describe('靜態版（減少動態或沒有 WebGL）', () => {
  test.beforeEach(async ({ page }) => {
    await page.goto('/login')
    await expect(page.getByRole('heading', { name: '問題是他的' })).toBeVisible()
  })

  test('整頁：主視覺、示意對話、地圖上的地方與登入表單', async ({ page }) => {
    await expect(main(page)).toHaveAttribute('data-start', 'story')
    await expect(page.getByRole('button', { name: '使用 Google 登入' })).toBeEnabled()
    await expectNoA11yViolations(page)
    await expectScreenshot(page, 'login-still.png')
  })

  test('頁首的「登入」直接帶到表單，鍵盤可以操作', async ({ page }) => {
    await page.getByRole('button', { name: '前往登入' }).focus()
    await page.keyboard.press('Enter')
    await expect(account(page)).toBeFocused()
    await expect(account(page)).toBeInViewport()
    await page.keyboard.press('Tab')
    await expect(page.getByLabel('密碼', { exact: true })).toBeFocused()
  })

  test('密碼錯誤時說明原因，留在原地可以重填', async ({ page }) => {
    await account(page).fill('student@example.com')
    await page.getByLabel('密碼', { exact: true }).fill('wrong-password')
    await page.getByRole('button', { name: '登入', exact: true }).click()
    await expect(page.getByRole('alert')).toHaveText('學號、電子郵件或密碼錯誤。')
    await expect(page.getByLabel('密碼', { exact: true })).toHaveAttribute('aria-invalid', 'true')
    await expect(page).toHaveURL(/\/login$/)
    await expectNoA11yViolations(page)
  })

  test('登入成功直接進內頁，沒有轉場，焦點落在主內容', async ({ page, loginAs }) => {
    await page.addInitScript(() => {
      new MutationObserver(() => {
        if (document.querySelector('.entry-passage')) document.documentElement.dataset.passageSeen = ''
      }).observe(document, { childList: true, subtree: true })
    })
    await loginAs('student')
    await expect(page.getByRole('heading', { level: 1, name: '我的教室' })).toBeVisible()
    await expect(main(page)).toBeFocused()
    await expect(page.locator('html')).not.toHaveAttribute('data-passage-seen')
  })

  test('登入表單在頁面下方，登入後內頁仍從最上面開始', async ({ page, loginAs }) => {
    await page.setViewportSize({ width: page.viewportSize()!.width, height: 480 }) // 內頁要比畫面高，才看得出有沒有捲動
    await loginAs('student')
    await expect(page.getByRole('heading', { level: 1, name: '我的教室' })).toBeVisible()
    expect(await page.evaluate(() => document.documentElement.scrollHeight - innerHeight)).toBeGreaterThan(0)
    expect(await page.evaluate(() => scrollY)).toBe(0)
  })

  test('眼睛按鈕切換顯示密碼，焦點留在欄位', async ({ page }) => {
    const password = page.getByLabel('密碼', { exact: true })
    await password.fill('synthetic-password')
    await page.getByRole('button', { name: '顯示密碼' }).click()
    await expect(password).toHaveAttribute('type', 'text')
    await expect(password).toBeFocused()
    await expectNoA11yViolations(page)
    await page.getByRole('button', { name: '隱藏密碼' }).click()
    await expect(password).toHaveAttribute('type', 'password')
  })
})

test('取消 Google 授權後回來，直接看到登入表單與原因', async ({ page }) => {
  await page.goto('/login?error=access_denied')
  await expect(page.getByRole('alert')).toHaveText('你取消了授權，尚未登入。')
  await expect(account(page)).toBeInViewport()
  await expectScreenshot(page, 'login-error.png', { fullPage: false })
})

test('最窄的手機：三種語言的頁首都不重疊、不超出畫面', async ({ page }) => {
  await page.setViewportSize({ width: 320, height: 640 })
  await page.goto('/login')
  for (const lang of ['zh-TW', 'en', 'es']) {
    await page.getByRole('combobox', { name: /語言|Language|Idioma/ }).selectOption(lang)
    await expect(page.locator('html')).toHaveAttribute('lang', new RegExp(lang.slice(0, 2)))
    const [brand, picker, toggle] = await Promise.all(['.entry-brand', '.entry-lang', '.entry-toggle'].map((name) => page.locator(name).boundingBox()))
    expect(brand!.x + brand!.width).toBeLessThanOrEqual(picker!.x)
    expect(picker!.x + picker!.width).toBeLessThanOrEqual(toggle!.x)
    expect(toggle!.x + toggle!.width).toBeLessThanOrEqual(320 - 14) // 不碰到版痕框
  }
})

for (const [lang, title] of [['en', 'The questions are his.'], ['es', 'Las preguntas son suyas.']] as const) {
  test(`${lang}：文字放得下，不會超出畫面`, async ({ page }) => {
    await page.goto('/login')
    await page.getByRole('combobox', { name: '語言' }).selectOption(lang)
    await expect(page.getByRole('heading', { name: title })).toBeVisible()
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true)
    const toggle = await page.locator('.entry-toggle').boundingBox()
    expect(toggle!.x + toggle!.width).toBeLessThanOrEqual(page.viewportSize()!.width)
    await expectScreenshot(page, `login-${lang}.png`, { fullPage: false })
  })
}
