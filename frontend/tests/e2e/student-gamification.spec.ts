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
  await expect(page.getByRole('tab')).toHaveText(['任務', '成就', '紀錄'])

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

test('plays the claim effect without blocking the page and skips it on the next press', async ({ page, loginAs }, testInfo) => {
  await page.emulateMedia({ reducedMotion: 'no-preference' })
  await loginAs('student')
  await openArea(page, testInfo.project.name, '點數與任務')
  await page.getByRole('region', { name: '每日任務' }).getByRole('button', { name: '領取獎勵', exact: true }).first().click()
  await expect(page.locator('.vedute-claim-effect')).toBeAttached()
  expect(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth)).toBeLessThanOrEqual(0)

  const history = page.getByRole('tab', { name: '紀錄' })
  await history.click()
  await expect(history).toHaveAttribute('aria-selected', 'true')
  await expect(page.locator('.vedute-claim-effect')).toHaveCount(0)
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

test('shows the points history, filters it and loads older entries', async ({ page, loginAs }, testInfo) => {
  await loginAs('student')
  await openArea(page, testInfo.project.name, '點數與任務')
  await page.getByRole('tab', { name: '紀錄' }).click()
  const panel = page.getByRole('tabpanel')
  await expect(panel.getByText('128', { exact: true })).toBeVisible()
  await expect(panel.getByRole('list', { name: '近七天點數走勢' }).getByRole('listitem')).toHaveCount(7)
  await expect(panel.getByRole('region', { name: /^今天/ }).getByRole('listitem')).toHaveCount(1)
  await expect(panel.getByRole('region', { name: /^昨天/ }).getByRole('listitem')).toHaveCount(3)
  await page.mouse.move(0, 0)
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'student-points-history.png')

  await panel.getByRole('button', { name: '載入更多' }).click()
  await expect(panel.getByRole('region').last().getByRole('listitem')).toHaveCount(2)
  await expect(panel.getByRole('button', { name: '載入更多' })).toHaveCount(0)

  const spent = panel.getByRole('button', { name: '花費' })
  expect((await spent.boundingBox())?.height).toBeGreaterThanOrEqual(44)
  await spent.click()
  await expect(spent).toHaveAttribute('aria-pressed', 'true')
  await expect(panel.getByText('商店兌換')).toBeVisible()
  await expect(panel.getByText('完成對話')).toHaveCount(0)
})

test('recovers the points history from an error to its empty state', async ({ page, loginAs }, testInfo) => {
  await loginAs('student')
  await openArea(page, testInfo.project.name, '點數與任務', 'history-error')
  await page.getByRole('tab', { name: '紀錄' }).click()
  const panel = page.getByRole('tabpanel')
  await expect(panel.getByRole('alert')).toHaveCount(2)
  await page.mouse.move(0, 0)
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'student-points-history-error.png')

  await page.evaluate((key) => localStorage.setItem(key, 'empty'), SCENARIO)
  await panel.getByRole('alert').last().getByRole('button', { name: '重試' }).click()
  await expect(panel.getByRole('alert')).toHaveCount(1)
  await panel.getByRole('alert').getByRole('button', { name: '重試' }).click()
  await expect(panel.getByRole('alert')).toHaveCount(0)
  await expect(panel.getByText('還沒有點數紀錄。完成一場對話就會獲得點數。')).toBeVisible()
  await expect(panel.getByRole('region')).toHaveCount(0)
  await page.mouse.move(0, 0)
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'student-points-history-empty.png')
})

test('shows the unlocked and locked achievements with their levels', async ({ page, loginAs }, testInfo) => {
  await loginAs('student')
  await openArea(page, testInfo.project.name, '點數與任務')
  await page.getByRole('tab', { name: '成就' }).click()
  const panel = page.getByRole('tabpanel')
  await expect(panel.getByRole('article')).toHaveCount(12)
  await expect(panel.getByRole('progressbar', { name: '已解鎖徽章' })).toHaveAttribute('value', '10')
  const path = panel.getByRole('article').filter({ has: page.getByRole('heading', { name: '思辨之路' }) })
  await expect(path.getByText('銀・23/50')).toBeVisible()
  await expect.poll(() => panel.locator('img').evaluateAll((images) =>
    images.every((image) => (image as HTMLImageElement).naturalWidth > 0))).toBe(true)
  expect(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth)).toBeLessThanOrEqual(0)
  await page.mouse.move(0, 0)
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'student-achievements.png')

  await path.click()
  const details = page.getByRole('dialog', { name: '思辨之路' })
  await expect(details.getByRole('listitem')).toHaveCount(3)
  await expect(details.getByText('未解鎖・進度 23/50 場')).toBeVisible()
  await page.mouse.move(0, 0)
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'student-achievement-details.png')
  await page.keyboard.press('Escape')
  await expect(details).toHaveCount(0)
  await expect(path.getByRole('button', { name: '思辨之路' })).toBeFocused()
})

test('colours newly unlocked badges once without blocking the page', async ({ page, loginAs }, testInfo) => {
  await page.emulateMedia({ reducedMotion: 'no-preference' })
  await loginAs('student')
  await openArea(page, testInfo.project.name, '點數與任務')
  const achievements = page.getByRole('tab', { name: '成就' })
  await achievements.click()
  const panel = page.getByRole('tabpanel')
  await expect(panel.locator('[data-unlocking="playing"]').first()).toBeAttached()
  expect(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth)).toBeLessThanOrEqual(0)

  await page.getByRole('tab', { name: '任務' }).click()
  await expect(panel.getByRole('region', { name: '每日任務' })).toBeVisible()
  await achievements.click()
  await expect(panel.getByRole('article')).toHaveCount(12)
  await expect(panel.locator('[data-unlocking]')).toHaveCount(0)
})

test('recovers the achievements from an error to their empty state', async ({ page, loginAs }, testInfo) => {
  await loginAs('student')
  await openArea(page, testInfo.project.name, '點數與任務', 'achievements-error')
  await page.getByRole('tab', { name: '成就' }).click()
  const panel = page.getByRole('tabpanel')
  await expect(panel.getByRole('alert')).toBeVisible()
  await page.mouse.move(0, 0)
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'student-achievements-error.png')

  await page.evaluate((key) => localStorage.setItem(key, 'empty'), SCENARIO)
  await panel.getByRole('button', { name: '重試' }).click()
  await expect(panel.getByText('目前沒有成就。')).toBeVisible()
  await expect(panel.getByRole('alert')).toHaveCount(0)
  await page.mouse.move(0, 0)
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'student-achievements-empty.png')
})
