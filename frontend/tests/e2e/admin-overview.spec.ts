import type { Page } from '@playwright/test'
import { expect, expectNoA11yViolations, expectScreenshot, test } from './fixtures'

test.beforeEach(async ({ loginAs }) => { await loginAs('admin') })

const areas = (page: Page) => page.getByRole('navigation', { name: '維運區域' })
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

const area = (page: Page, title: string) => areas(page).getByRole('link', { name: new RegExp(`^${title}`) })
const noSidewaysScroll = async (page: Page) =>
  expect(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth)).toBeLessThanOrEqual(0)

test('the overview leads to all six areas', async ({ page }) => {
  await page.goto('/admin')
  for (const [title, href] of AREAS) {
    await expect(area(page, title)).toHaveAttribute('href', href)
    expect((await area(page, title).boundingBox())!.height).toBeGreaterThanOrEqual(44)
  }
  await expect(areas(page).getByText('啟用題目數')).toBeVisible()
  await expect(areas(page).getByText('–')).toHaveCount(0)
  await expect(page.getByText('沒有需要處理的事')).toBeVisible()
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'admin-overview.png')
  await area(page, '教師管理').click()
  await expect(page).toHaveURL(/\/admin\/teachers$/)
})

test('a degraded system says why and leads to each thing to handle', async ({ page }) => {
  await useScenario(page, 'busy')
  await page.goto('/admin')
  const overall = page.getByRole('region', { name: '整體狀態' })
  await expect(overall.getByTestId('overall-status')).toHaveText('降級')
  await expect(overall.getByText('4 個周邊服務中有 1 個異常')).toBeVisible()
  await expect(overall.getByRole('link')).toHaveCount(7)
  await expect(page.getByText('近期錯誤')).toBeVisible()
  await noSidewaysScroll(page)
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'admin-overview-busy.png')
  await overall.getByRole('link', { name: /未處理客訴/ }).click()
  await expect(page).toHaveURL(/\/admin\/complaints\?status=open$/)
})

test('each status reads as working, failing or unknown', async ({ page }) => {
  await page.goto('/admin')
  const fact = (label: string) => page.getByRole('region', { name: '整體狀態' }).locator('[data-fact-state]').filter({ hasText: label })
  await expect(fact('服務')).toHaveAttribute('data-fact-state', 'ok')
  await fact('服務').hover()
  await expect(page.locator('[data-vedute-icon-tooltip]')).toHaveText('正常')

  await useScenario(page, 'down')
  await page.reload()
  await expect(fact('資料庫')).toHaveAttribute('data-fact-state', 'error')
  await expect(fact('資料庫').getByText('異常')).toBeVisible()
  await expect(fact('AI 狀態').getByText('有失敗')).toBeVisible()
  await expectNoA11yViolations(page)

  await useScenario(page, 'unreadable')
  await page.reload()
  await expect(fact('服務').getByText('無法確認')).toBeVisible()
  await expect(fact('服務')).toHaveAttribute('data-fact-state', 'unknown')
  await expect(fact('資料庫').getByText('異常')).toBeVisible()
  await expectNoA11yViolations(page)
})

test('the unparseable output note opens on its own and the rest of the row still leads on', async ({ page }) => {
  await useScenario(page, 'busy')
  await page.goto('/admin')
  const row = page.getByRole('region', { name: '整體狀態' }).getByRole('listitem').filter({ has: page.getByRole('link', { name: /AI 輸出無法解析/ }) })
  const hint = row.getByRole('button', { name: 'AI 輸出無法解析說明' })
  // 捲動會關掉提示；手機上圖示可能在底部導覽列後面，click() 會自己再捲一次。先捲到中央，等捲動事件送完再點
  await hint.evaluate((el) => new Promise<void>((done) => {
    el.scrollIntoView({ block: 'center' })
    requestAnimationFrame(() => requestAnimationFrame(() => done()))
  }))
  const box = (await hint.boundingBox())!
  expect(Math.min(box.width, box.height)).toBeGreaterThanOrEqual(44)

  await hint.click()
  await expect(page.getByRole('tooltip')).toContainText('供應商正常回應')
  await expect(page).toHaveURL(/\/admin$/)
  await page.keyboard.press('Escape')
  await expect(page.getByRole('tooltip')).toHaveCount(0)

  await row.getByRole('link').focus()
  await page.keyboard.press('Tab')
  await expect(hint).toBeFocused()
  await expect(page.getByRole('tooltip')).toContainText('供應商正常回應')
  await page.keyboard.press('Escape')

  const area = (await row.boundingBox())!
  await page.mouse.click(area.x + area.width - 12, area.y + area.height / 2)
  await expect(page).toHaveURL(/failure_class=invalid_output/)
})

for (const lang of ['en', 'es']) {
  test(`the status card fits in ${lang}`, async ({ page }) => {
    await page.evaluate((value) => sessionStorage.setItem('e2e-admin-overview-locale', value), lang)
    for (const name of ['busy', 'down', 'unreadable']) {
      await useScenario(page, name)
      await page.goto('/admin')
      await expect(page.locator('[data-fact-state]').first()).toBeVisible()
      await expect(page.locator('html')).toHaveAttribute('lang', lang)
      await noSidewaysScroll(page)
    }
  })
}

test('the request chart is readable by keyboard and by tap', async ({ page }) => {
  await useScenario(page, 'busy')
  await page.goto('/admin')
  const chart = page.getByRole('slider', { name: '請求與延遲趨勢' })
  await chart.press('Home')
  await expect(chart).toHaveAttribute('aria-valuetext', /171 次請求/)
  await chart.press('ArrowRight')
  await expect(chart).toHaveAttribute('aria-valuetext', /122 次請求/)
  const box = (await chart.boundingBox())!
  await chart.click({ position: { x: box.width - 10, y: 80 } })
  await expect(chart).toHaveAttribute('aria-valuetext', /186 次請求/)
})

test('the week can be read as a table and the system details open', async ({ page }) => {
  await useScenario(page, 'busy')
  await page.goto('/admin')
  await page.getByRole('button', { name: '最近 7 天' }).click()
  await expect(page.getByRole('slider', { name: '請求與延遲趨勢' })).toHaveAttribute('aria-valuemax', '168')
  await page.getByRole('button', { name: '看表格' }).click()
  await expect(page.getByRole('table', { name: '請求與延遲趨勢' }).getByRole('row')).toHaveCount(169)
  await page.getByText('系統細節').click()
  await expect(page.getByText('使用中 4／閒置 3／上限 10')).toBeVisible()
  await noSidewaysScroll(page)
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'admin-overview-open.png')
})

test('the refresh interval fits its menu in full', async ({ page }) => {
  await page.goto('/admin')
  const trigger = page.getByRole('combobox', { name: '自動更新頻率' })
  for (const option of ['每 60 秒', '手動更新']) {
    await trigger.click()
    await page.getByRole('option', { name: option }).click()
    await expect(trigger).toHaveText(option)
    const [text, icon] = await Promise.all([trigger.locator('[data-slot="select-value"]').boundingBox(), trigger.locator('svg').boundingBox()])
    expect(text!.x + text!.width).toBeLessThanOrEqual(icon!.x)
    expect(await trigger.locator('[data-slot="select-value"]').evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true)
  }
})

test('a count that cannot be read becomes a dash and its area stays reachable', async ({ page }) => {
  await useScenario(page, 'error')
  await page.goto('/admin')
  await expect(areas(page).getByText('–')).toHaveCount(1)
  await expect(area(page, '共用書庫')).toBeVisible()
})

test('a classroom without activities shows zero participants and says so', async ({ page }) => {
  await useScenario(page, 'no-activities')
  await page.goto(`${ROOM}?tab=distribution`)
  await expect(page.getByText('完成過對話的學生')).toBeVisible()
  await expect(page.getByRole('tab', { name: '參與概況' })).toHaveAttribute('aria-selected', 'true')
  await expect(page.getByRole('tabpanel').getByText('這間教室還沒有活動。')).toBeVisible()
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'admin-participation-empty.png')
})

test('participation shows a bar per topic and no claims', async ({ page }) => {
  await useScenario(page, 'participation')
  await page.goto(ROOM)
  for (const [label, value] of [['學生人數', '28'], ['已加入', '20'], ['尚未登入', '8'], ['完成過對話的學生', '12']] as const) {
    const card = page.locator('[data-vedute-stat-card]').filter({ hasText: label })
    await expect(card.getByText(value, { exact: true })).toBeVisible()
  }
  await page.getByRole('tab', { name: '參與概況' }).click()
  const panel = page.getByRole('tabpanel')
  await expect(panel.getByText('12 / 30 人')).toBeVisible()
  await expect(panel.getByText('6 / 30 人')).toBeVisible()
  await expect(panel.getByRole('link')).toHaveCount(0)
  await noSidewaysScroll(page)
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'admin-participation.png')
})
