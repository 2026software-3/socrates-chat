import type { Page } from '@playwright/test'
import { expect, expectNoA11yViolations, expectScreenshot, test } from './fixtures'

const heading = (page: Page) => page.getByRole('heading', { level: 1, name: '紀錄與隱私' })
const fitsWidth = (page: Page) => page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)

test('未登入也能看，重新整理後還在同一頁', async ({ page }) => {
  await page.goto('/privacy')
  await expect(heading(page)).toBeVisible({ timeout: 15_000 })
  await page.reload()
  await expect(heading(page)).toBeVisible({ timeout: 15_000 })
  expect(new URL(page.url()).pathname).toBe('/privacy')
  expect(await fitsWidth(page)).toBe(true)
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'privacy.png')

  await page.getByRole('link', { name: '返回' }).click()
  await expect(page).toHaveURL(/\/login$/)
})

test('從頁尾進來，返回與瀏覽器上一頁、下一頁都回得去', async ({ page, loginAs }) => {
  await page.setViewportSize({ width: 375, height: 400 }) // 畫面矮，頁尾要捲很遠才看得到
  await loginAs('student')
  await page.goto('/practice')
  const link = page.getByRole('contentinfo').getByRole('link', { name: '紀錄與隱私' })
  await link.click()
  await expect(heading(page)).toBeInViewport()
  await page.goBack()
  await expect(page).toHaveURL(/\/practice$/)
  await page.goForward()
  await expect(heading(page)).toBeVisible()
  await page.getByRole('link', { name: '返回' }).click()
  await expect(page).toHaveURL(/\/practice$/)
})

test('從登入表單進來，返回時直接看到表單', async ({ page }) => {
  await page.goto('/login')
  await page.getByRole('link', { name: '紀錄與隱私' }).click()
  await expect(heading(page)).toBeInViewport()
  await page.getByRole('link', { name: '返回' }).click()
  await expect(page.getByLabel('學號或電子郵件')).toBeInViewport()
})

for (const [lang, title] of [['zh-TW', '紀錄與隱私'], ['en', 'Records & privacy'], ['es', 'Registros y privacidad']] as const) {
  test(`${lang}：320 寬時文字不會超出畫面`, async ({ page }) => {
    await page.setViewportSize({ width: 320, height: 640 })
    await page.goto('/privacy')
    await page.getByRole('combobox', { name: '語言' }).selectOption(lang)
    await expect(page.getByRole('heading', { level: 1, name: title })).toBeVisible()
    expect(await fitsWidth(page)).toBe(true)
    await expectNoA11yViolations(page)
  })
}
