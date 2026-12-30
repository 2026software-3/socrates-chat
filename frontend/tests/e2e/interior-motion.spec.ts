import type { Page } from '@playwright/test'
import { expect, test } from './fixtures'

test.use({ reducedMotion: 'no-preference' })

/** Names of the motions now running inside the main content; those started from code have none. */
const running = (page: Page, selector: string) => page.locator(selector).evaluateAll((elements) =>
  elements.flatMap((element) => element.getAnimations({ subtree: true }).map((animation) =>
    animation instanceof CSSAnimation ? animation.animationName : animation.id || 'moved')))

test('another period draws the admin chart again, a refresh does not', async ({ page, loginAs }) => {
  await loginAs('admin')
  await page.evaluate(() => sessionStorage.setItem('e2e-admin-overview', 'busy'))
  await page.goto('/admin')
  const chart = page.getByRole('slider', { name: '請求與延遲趨勢' })
  await expect(chart).toBeVisible()
  const bars = chart.locator('.vedute-chart-rise')
  await expect.poll(() => running(page, '.vedute-chart-rise')).toEqual([])

  await bars.first().evaluate((bar) => bar.setAttribute('data-kept', ''))
  const refreshed = page.waitForResponse((response) => response.url().includes('/api/admin/health/timeseries'))
  await page.getByRole('button', { name: '重新整理' }).click()
  await refreshed
  await expect(page.getByRole('button', { name: '重新整理' })).toBeEnabled()
  expect(await running(page, '.vedute-chart-rise')).toEqual([])
  await expect(bars.first()).toHaveAttribute('data-kept')

  await page.getByRole('button', { name: '最近 7 天' }).click()
  await expect(chart.locator('[data-kept]')).toHaveCount(0)
})

test('an explanation opens in height and stays usable from the keyboard', async ({ page, loginAs }) => {
  await loginAs('student')
  await page.goto('/conversations/stance-complete')
  const details = page.locator('details').filter({ hasText: '合成說明1' })
  const summary = details.locator('summary')
  await summary.click()
  await expect(details).toHaveJSProperty('open', true)
  await expect(details.getByText('合成說明1')).toBeVisible()
  await expect.poll(() => running(page, 'details')).toEqual([])
  await summary.focus()
  await page.keyboard.press('Enter')
  await expect(details).toHaveJSProperty('open', false)
})

test('filtering keeps the remaining topics usable while they move', async ({ page, loginAs }) => {
  await loginAs('student')
  await page.evaluate(() => sessionStorage.setItem('socrates:e2e-practice', 'list'))
  await page.goto('/practice')
  const rows = page.getByRole('list', { name: '個人練習' }).getByRole('listitem')
  await expect(rows.first()).toBeVisible()
  const total = await rows.count()
  const last = (await rows.last().getByRole('heading').textContent())!.trim()
  await page.getByRole('searchbox').fill(last)
  await expect(rows).toHaveCount(1)
  await expect.poll(async () => (await rows.first().evaluate((row) => getComputedStyle(row).transform))).toBe('none')
  await page.getByRole('searchbox').fill('')
  await expect(rows).toHaveCount(total)
})

test('the mark of the current page slides through the menu', async ({ page, loginAs }, testInfo) => {
  await loginAs('teacher')
  // The address changes before a page is there, and the arrival of the page closes an open drawer
  const arrived = (title: string) => expect(page.getByRole('heading', { level: 1, name: title })).toBeVisible({ timeout: 15_000 })
  await arrived('我的教室')
  const phone = testInfo.project.name === 'mobile'
  const drawer = testInfo.project.name === 'tablet'
  const openDrawer = () => page.getByRole('button', { name: '開啟導覽' }).click()
  if (drawer) await openDrawer()
  const menu = page.getByRole('navigation', { name: phone ? '主要區域' : '主導覽' })
  const topics = menu.getByRole('link', { name: /題目庫/ })
  await expect(topics).toBeVisible()
  await topics.click()
  await arrived('題目庫')
  // Choosing a page closes the drawer
  if (drawer) {
    await expect(menu).toHaveCount(0)
    await openDrawer()
  }
  await expect(topics).toHaveAttribute('aria-current', 'page')
  await expect(menu.locator('[data-nav-mark]')).toHaveCount(1)
  await expect.poll(() => running(page, '[data-nav-mark]')).toEqual([])
  const [mark, item] = await Promise.all([menu.locator('[data-nav-mark]').boundingBox(), topics.boundingBox()])
  expect(Math.abs(mark!.y - item!.y)).toBeLessThan(1)
})
