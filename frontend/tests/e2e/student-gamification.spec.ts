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
  await expect(daily.getByRole('article')).toHaveCount(3)
  await expect(weekly.getByRole('article')).toHaveCount(5)
  await expect(daily.getByRole('progressbar')).toHaveAttribute('value', '1')
  await expect(page.getByRole('tab')).toHaveCount(0)

  const claim = daily.getByRole('button', { name: '領取獎勵', exact: true }).first()
  const claimBounds = await claim.boundingBox()
  expect(claimBounds?.height).toBeGreaterThanOrEqual(44)
  expect(claimBounds?.width).toBeGreaterThanOrEqual(44)
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'student-tasks.png')

  const claimRequest = page.waitForRequest((request) => request.method() === 'POST' && request.url().endsWith('/api/tasks/daily_dialogue/claim'))
  await claim.focus()
  await page.keyboard.press('Enter')
  expect((await claimRequest).postDataJSON()).toEqual({ period_start: '2026-11-02' })
  await expect(daily.getByText('已領取', { exact: true })).toHaveCount(1)
  await expect(page.getByRole('status').filter({ hasText: '已領取獎勵，獲得 5 點。' })).toBeAttached()
  if (testInfo.project.name === 'mobile') {
    await expect(page.getByText('思辨點數 133')).toBeVisible()
  } else {
    await expect(page.getByRole('banner').getByText('133', { exact: true })).toBeVisible()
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

test('opens the shop directly while the companion screens are hidden', async ({ page, loginAs }, testInfo) => {
  await loginAs('student')
  await openArea(page, testInfo.project.name, '我的蘇格拉底')
  await expect(page).toHaveURL(/\/parts$/)
  await expect(page.getByRole('tab')).toHaveCount(0)
  await expect(page.getByRole('link', { name: '換裝' })).toHaveCount(0)
})
