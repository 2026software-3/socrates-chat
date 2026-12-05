import { expect, expectNoA11yViolations, expectScreenshot, test } from './fixtures'

const TRACE_ID = '4bf92f3577b34da6a3ce929d0e0e4736'

test.describe('admin trace screens (F-42.4)', () => {
  test('slow requests: list, filters, link to the waterfall, responsive layout, axe, and screenshots', async ({
    page,
    loginAs,
  }, testInfo) => {
    await loginAs('admin')
    await page.goto('/admin/traces')

    await expect(page.getByRole('heading', { level: 1, name: '慢請求與追蹤' })).toBeVisible()
    const traces =
      testInfo.project.name === 'desktop'
        ? page.getByRole('table', { name: '追蹤' })
        : page.getByRole('list', { name: '追蹤' })
    await expect(traces).toBeVisible()
    await expect(traces.getByText('/api/conversations/{id}/messages')).toBeVisible()
    await expect(traces.getByText('3.20 s')).toBeVisible()
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true)

    await expectNoA11yViolations(page)
    await expectScreenshot(page, 'admin-traces.png')

    await page.getByLabel('結果').selectOption('ok')
    await page.getByRole('button', { name: '查詢' }).click()
    await expect(traces.getByText('/api/catalog')).toBeVisible()
    await expect(traces.getByText('/api/conversations/{id}/messages')).toHaveCount(0)

    await page.getByLabel('結果').selectOption('error')
    await page.getByLabel('最短耗時（毫秒）').fill('9000')
    await page.getByRole('button', { name: '查詢' }).click()
    await expect(page.getByText('沒有符合條件的追蹤。')).toBeVisible()

    await page.getByRole('button', { name: '清除篩選' }).click()
    await traces.getByRole('link', { name: '查看瀑布圖' }).first().click()
    await expect(page).toHaveURL(new RegExp(`/admin/traces/${TRACE_ID}$`))
  })

  test('trace waterfall: nested spans, error and parallel markers, axe, and screenshots', async ({
    page,
    loginAs,
  }) => {
    await loginAs('admin')
    await page.goto(`/admin/traces/${TRACE_ID}`)

    await expect(page.getByRole('heading', { level: 1, name: '追蹤詳情' })).toBeVisible()
    const waterfall = page.getByRole('list', { name: 'Span 瀑布圖' })
    await expect(waterfall.getByRole('listitem')).toHaveCount(4)
    await expect(waterfall.getByText('ai.moderation')).toBeVisible()
    await expect(waterfall.getByText('ai · moderate · timeout')).toBeVisible()
    await expect(waterfall.getByText('並行')).toHaveCount(2)
    await expect(page.getByText('總耗時 3.20 s，共 4 個 span')).toBeVisible()
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true)

    await expectNoA11yViolations(page)
    await expectScreenshot(page, 'admin-trace-detail.png')

    await page.getByRole('link', { name: '相關診斷事件' }).click()
    await expect(page).toHaveURL(new RegExp(`/admin/diagnostics\\?trace_id=${TRACE_ID}$`))
  })

  test('trace waterfall: an unknown trace explains itself', async ({ page, loginAs }) => {
    await loginAs('admin')
    await page.goto('/admin/traces/ffffffffffffffffffffffffffffffff')

    await expect(page.getByText('找不到這條追蹤：可能沒有被取樣保存，或已超過 30 天。')).toBeVisible()
    await expectNoA11yViolations(page)
  })

  test('error fingerprints: counts, trend, period switch, link to the latest trace, axe, and screenshots', async ({
    page,
    loginAs,
  }) => {
    await loginAs('admin')
    await page.goto('/admin/diagnostics/fingerprints')

    await expect(page.getByRole('heading', { level: 1, name: '錯誤指紋' })).toBeVisible()
    const list = page.getByRole('list', { name: '錯誤指紋' })
    await expect(list.getByText('src/ai.rs:412')).toBeVisible()
    await expect(list.getByText('12 次')).toBeVisible()
    await expect(list.getByRole('img', { name: '逐小時趨勢，單小時最高 7 次' })).toBeVisible()
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true)

    await expectNoA11yViolations(page)
    await expectScreenshot(page, 'admin-error-fingerprints.png')

    await page.getByRole('button', { name: '最近 30 天' }).click()
    await expect(list.getByRole('img', { name: '逐日趨勢，單日最高 7 次' })).toBeVisible()

    await list.getByRole('link', { name: '查看最近一次追蹤' }).click()
    await expect(page).toHaveURL(new RegExp(`/admin/traces/${TRACE_ID}$`))
  })
})
