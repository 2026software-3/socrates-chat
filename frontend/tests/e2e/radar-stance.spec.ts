import { expect, expectNoA11yViolations, expectScreenshot, test } from './fixtures'

for (const scenario of ['complete', 'partial', 'unknown'] as const) {
  test(`signed stance radar: ${scenario}`, async ({ page, loginAs }) => {
    await loginAs('student')
    await page.goto(`/conversations/stance-${scenario}`)
    const recommendations = page.getByRole('region', { name: '推薦書單', exact: true })
    // 推薦在總結成功後才載入；先等待頁面就緒，涵蓋 VM 上較慢的首次載入。
    await expect(recommendations.getByText('目前找不到可靠的資料', { exact: true })).toBeVisible({ timeout: 15_000 })
    await expect(recommendations.getByRole('button')).toHaveCount(0)
    await expect(page.getByTestId('radar-chart')).toBeVisible()
    if (scenario === 'complete') {
      const summary = page.getByRole('region', { name: 'AI 學習總結' })
      const radar = page.getByRole('region', { name: '單場雷達圖' })
      const back = page.getByRole('link', { name: '回到我的對話', exact: true })
      const width = page.viewportSize()!.width
      const desktop = width === 1440
      const column = desktop ? 376 : width === 768 ? 720 : 343
      await expect(summary).toHaveCSS('width', desktop ? '600px' : `${column}px`)
      await expect(radar).toHaveCSS('width', `${column}px`)
      await expect(recommendations).toHaveCSS('width', desktop ? '1000px' : `${column}px`)
      if (!desktop) await expect(back).toHaveCSS('width', `${column}px`)
      const left = (await summary.boundingBox())!
      const right = (await radar.boundingBox())!
      expect(right.x).toBe(desktop ? left.x + left.width + 24 : left.x)
      if (desktop) expect(right.y).toBe(left.y)
      else expect(right.y).toBeGreaterThanOrEqual(left.y + left.height)
      expect((await recommendations.boundingBox())!.y).toBeGreaterThanOrEqual(right.y + right.height)
    }
    const missing = scenario === 'unknown' ? 6 : scenario === 'partial' ? 2 : 0
    await expect(page.getByText('證據不足', { exact: true })).toHaveCount(missing)
    await expect(page.getByTestId('stance-point')).toHaveCount(scenario === 'unknown' ? 0 : scenario === 'partial' ? 4 : 6)
    // 全部證據不足時要說明，而不是只留一張空的蛛網
    await expect(page.getByText('這次討論沒有足夠的立場證據可以畫出圖形', { exact: false })).toHaveCount(scenario === 'unknown' ? 1 : 0)
    if (scenario !== 'unknown') {
      await expect(page.getByText('-2：強烈反對', { exact: true })).toBeVisible()
      await expect(page.getByText('0：無感／不在乎', { exact: true }).first()).toBeVisible()
    }
    await page.locator('summary').filter({ hasText: '合成傾向1' }).click()
    await expect(page.getByText('合成說明1', { exact: true })).toBeVisible()
    await page.getByRole('log').focus()
    await expect(page.getByRole('log')).toBeFocused()
    await page.getByTestId('radar-chart').scrollIntoViewIfNeeded()
    await expect(page.getByTestId('radar-chart')).toBeInViewport({ ratio: 1 })
    await expectNoA11yViolations(page)
    // 整頁截圖前回到頂端：focus 外殼是整頁捲動＋sticky 頂欄，捲動中截整頁會把頂欄畫在頁面中段
    await page.evaluate(() => window.scrollTo(0, 0))
    await expectScreenshot(page, `stance-${scenario}.png`)
  })
}
