import type { Page } from '@playwright/test'
import { expect, expectNoA11yViolations, expectScreenshot, test } from './fixtures'

const SCENARIO = 'socrates:e2e-student-tasks'
const bypasses = new WeakMap<Page, string[]>()

test.beforeEach(({ page }) => {
  const routes: string[] = []
  bypasses.set(page, routes)
  page.on('response', (response) => {
    const path = new URL(response.url()).pathname
    if (path.startsWith('/api/') && !response.fromServiceWorker()) routes.push(path)
  })
  page.context().on('request', (request) => {
    const path = new URL(request.url()).pathname
    if (path.startsWith('/api/') && request.serviceWorker()) routes.push(path)
  })
})

test.afterEach(({ page }) => {
  expect(bypasses.get(page), 'API responses that bypassed the MSW service worker').toEqual([])
})

async function openArea(page: Page, project: string, name: string, scenario = 'tasks') {
  await page.evaluate(({ key, value }) => localStorage.setItem(key, value), { key: SCENARIO, value: scenario })
  if (project === 'mobile') {
    await page.getByRole('banner').getByRole('button', { name: /目前位置/ }).click()
    await page.getByRole('dialog', { name: /Pianta del Foro/i }).getByRole('link', { name }).click()
  } else if (project === 'tablet') {
    await page.getByRole('button', { name: '開啟導覽' }).click()
    await page.getByRole('dialog', { name: '主導覽' }).getByRole('link', { name }).click()
  } else {
    await page.getByRole('navigation', { name: '主導覽' }).getByRole('link', { name }).click()
  }
  await page.mouse.move(0, 0)
}

test('renders the responsive tasks screen and claims a reward with the keyboard', async ({ page, loginAs }, testInfo) => {
  await loginAs('student')
  await openArea(page, testInfo.project.name, '點數與任務')

  await expect(page.getByRole('heading', { name: '點數與任務' })).toBeVisible()
  const daily = page.getByRole('region', { name: '每日任務' })
  const weekly = page.getByRole('region', { name: '每週任務' })
  await expect(daily.getByRole('article')).toHaveCount(5)
  await expect(weekly.getByRole('article')).toHaveCount(5)
  await expect(daily.getByRole('progressbar')).toHaveAttribute('value', '3')
  await expect(page.getByRole('tab', { name: '任務' })).toHaveAttribute('aria-selected', 'true')
  await expect(page.getByRole('tab', { name: '成就' })).toBeEnabled()
  await expect(page.getByRole('tab', { name: '紀錄' })).toBeEnabled()

  const columns = { mobile: 2, tablet: 3, desktop: 5 }
  const cardGrid = daily.getByRole('article').first().locator('..')
  const trackCount = await cardGrid.evaluate((grid) => getComputedStyle(grid).gridTemplateColumns.split(' ').length)
  expect(trackCount).toBe(columns[testInfo.project.name as keyof typeof columns])
  const claim = daily.getByRole('button', { name: '領取獎勵', exact: true }).first()
  const claimBounds = await claim.boundingBox()
  expect(claimBounds?.height).toBeGreaterThanOrEqual(44)
  expect(claimBounds?.width).toBeGreaterThanOrEqual(44)
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'student-tasks.png')

  const claimRequest = page.waitForRequest((request) => request.method() === 'POST' && request.url().endsWith('/api/tasks/daily-0/claim'))
  await page.getByRole('tab', { name: '任務' }).focus()
  await page.keyboard.press('Tab')
  await expect(page.getByRole('tabpanel')).toBeFocused()
  await page.keyboard.press('Tab')
  await expect(claim).toBeFocused()
  await page.keyboard.press('Enter')
  expect((await claimRequest).postDataJSON()).toEqual({ period_start: '2026-11-02' })
  await expect(daily.getByText('已領取', { exact: true })).toHaveCount(3)
  await expect(page.getByRole('status').filter({ hasText: '已領取獎勵，獲得 10 點。' })).toBeAttached()
  if (testInfo.project.name === 'mobile') {
    await expect(page.getByText('思辨點數 138')).toBeVisible()
  } else {
    await expect(page.getByRole('banner').getByText('138', { exact: true })).toBeVisible()
  }
})

test('shows the read error and recovers to the empty state via retry', async ({ page, loginAs }, testInfo) => {
  await loginAs('student')
  await openArea(page, testInfo.project.name, '點數與任務', 'error')
  const retry = page.getByRole('alert').getByRole('button', { name: '重試' })
  await expect(retry).toBeVisible()
  await expectNoA11yViolations(page)
  await page.evaluate((key) => localStorage.setItem(key, 'empty'), SCENARIO)
  await retry.click()
  await expect(page.getByText('目前沒有任務。')).toBeVisible()
  await expect(page.getByRole('button', { name: '領取獎勵', exact: true })).toHaveCount(0)
  await expectNoA11yViolations(page)
})

test('opens the achievement collection and its unavailable state', async ({ page, loginAs }, testInfo) => {
  await loginAs('student')
  await openArea(page, testInfo.project.name, '點數與任務')
  await page.getByRole('tab', { name: '成就' }).click()
  await expect(page.getByRole('heading', { name: '成就圖鑑' })).toBeVisible()
  await expect(page.getByText('目前無法顯示個人成就。')).toBeVisible()
  await page.mouse.move(0, 0)
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'student-achievements.png')
})

test('shows the real balance and history controls without exposing transactions', async ({ page, loginAs }, testInfo) => {
  await loginAs('student')
  await openArea(page, testInfo.project.name, '點數與任務')
  await page.getByRole('tab', { name: '紀錄' }).click()
  const panel = page.getByRole('tabpanel')
  await expect(panel.getByText('128', { exact: true })).toBeVisible()
  await expect(panel.getByRole('img', { name: '近七天點數走勢' })).toBeVisible()
  await expect(panel.getByRole('heading', { name: /今天/ })).toBeVisible()
  await page.mouse.move(0, 0)
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'student-points-history.png')
  await panel.getByRole('button', { name: '獲得' }).click()
  await expect(panel.getByRole('button', { name: '獲得' })).toHaveAttribute('aria-pressed', 'true')
  await expect(panel.getByText('目前無法顯示點數收支紀錄。')).toBeVisible()
})

test('previews Socrates and retains navigation to the existing shop', async ({ page, loginAs }, testInfo) => {
  await loginAs('student')
  await openArea(page, testInfo.project.name, '我的蘇格拉底')
  await expect(page.getByRole('heading', { name: '我的蘇格拉底' })).toBeVisible()
  const preview = page.getByRole('img', { name: '蘇格拉底預設造型' })
  await expect(preview).toBeVisible()
  expect(await preview.evaluate((element: HTMLImageElement) => element.naturalWidth)).toBeGreaterThan(0)
  await expect(page.getByRole('button', { name: '分享我的蘇格拉底' })).toBeDisabled()
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'student-companion.png')
  await page.getByRole('tab', { name: '造型 2' }).click()
  await expect(page.getByRole('tab', { name: '造型 2' })).toHaveAttribute('aria-selected', 'true')
  await page.getByRole('link', { name: '商店' }).click()
  await expect(page).toHaveURL(/\/parts$/)
})

test('opens the dressing preview and changes a category without persisting an outfit', async ({ page, loginAs }, testInfo) => {
  await loginAs('student')
  await openArea(page, testInfo.project.name, '我的蘇格拉底')
  await page.getByRole('link', { name: '編輯' }).click()
  await expect(page).toHaveURL(/\/companion\/dress$/)
  await expect(page.getByRole('button', { name: '儲存' })).toBeDisabled()
  await expect(page.getByRole('button', { name: '配戴' })).toBeDisabled()
  await page.mouse.move(0, 0)
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'student-dressing.png')
  await page.getByRole('tab', { name: '鞋子' }).click()
  await expect(page.getByRole('tab', { name: '鞋子' })).toHaveAttribute('aria-selected', 'true')
  await page.getByRole('link', { name: '退出' }).click()
  await expect(page).toHaveURL(/\/companion$/)
})
