import type { Page } from '@playwright/test'
import { expect, expectNoA11yViolations, expectScreenshot, test } from './fixtures'

test.beforeEach(async ({ loginAs }) => { await loginAs('admin') })

const areas = (page: Page) => page.getByRole('region', { name: '維運區域' })
const useScenario = (page: Page, name: string) => page.evaluate((value) => sessionStorage.setItem('e2e-admin-overview', value), name)
const ROOM = '/admin/classrooms/room-a'

const AREAS = [
  ['教室管理', '/admin/classrooms'],
  ['教師管理', '/admin/teachers'],
  ['共用書庫', '/admin/books'],
  ['題目庫', '/admin/topics'],
  ['系統設定', '/admin/system-ai'],
  ['執行日誌', '/admin/diagnostics'],
] as const

test('the overview leads to all six areas', async ({ page }) => {
  await page.goto('/admin')
  for (const [title, href] of AREAS) {
    const link = areas(page).getByRole('link', { name: `前往${title}`, exact: true })
    await expect(link).toHaveAttribute('href', href)
    expect((await link.boundingBox())!.height).toBeGreaterThanOrEqual(44)
  }
  await expect(areas(page).getByText('啟用題目數')).toBeVisible()
  await expect(areas(page).getByText('–')).toHaveCount(0)
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'admin-overview.png')
  await areas(page).getByRole('link', { name: '前往教師管理', exact: true }).click()
  await expect(page).toHaveURL(/\/admin\/teachers$/)
})

test('the failure count on the log card names the chosen period', async ({ page }) => {
  await page.goto('/admin')
  await expect(areas(page).getByText('AI 失敗（最近 24 小時）')).toBeVisible()
  await page.getByRole('button', { name: '最近 7 天' }).click()
  await expect(areas(page).getByText('AI 失敗（最近 7 天）')).toBeVisible()
})

test('a count that cannot be read becomes a dash and its area stays reachable', async ({ page }) => {
  await useScenario(page, 'error')
  await page.goto('/admin')
  await expect(areas(page).getByText('–')).toHaveCount(1)
  await expect(areas(page).getByRole('link', { name: '前往共用書庫', exact: true })).toBeVisible()
})

test('an admin sees the class size but no participation while it is masked', async ({ page }) => {
  await useScenario(page, 'masked')
  await page.goto(`${ROOM}?tab=distribution`)
  await expect(page.getByText('教室學生總數')).toBeVisible()
  await expect(page.getByText('參與學生總數')).toHaveCount(0)
  await expect(page.getByRole('tab', { name: '參與概況' })).toHaveCount(0)
  await expect(page.getByRole('tab', { name: '討論活動' })).toHaveAttribute('aria-selected', 'true')
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'admin-classroom-masked.png')
})

test('unmasked participation shows a bar per topic and no claims', async ({ page }) => {
  await useScenario(page, 'participation')
  await page.goto(ROOM)
  await page.getByRole('tab', { name: '參與概況' }).click()
  const panel = page.getByRole('tabpanel')
  await expect(panel.getByText('12 / 30 人')).toBeVisible()
  await expect(panel.getByText('6 / 30 人')).toBeVisible()
  await expect(panel.getByRole('link')).toHaveCount(0)
  expect(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth)).toBeLessThanOrEqual(0)
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'admin-participation.png')
})
