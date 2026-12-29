import { expect, expectNoA11yViolations, expectScreenshot, test } from './fixtures'

for (const count of [0, 1, 2, 3, 9]) {
  test(`exploration with ${count} actual axes`, async ({ page, loginAs }) => {
    await loginAs('student')
    const loaded = page.waitForResponse((response) => new URL(response.url()).pathname === `/api/conversations/explore-${count}` && response.ok())
    await page.goto(`/conversations/explore-${count}`)
    await loaded
    const chart = page.getByTestId('exploration-view')
    await expect(chart).toBeVisible()
    await expect(chart.getByTestId('exploration-axis')).toHaveCount(count)
    await expect(page.getByTestId('exploration-radar')).toHaveCount(count === 3 ? 1 : 0)
    await expect(chart.getByText('探索成果', { exact: true })).toBeVisible()
    await expect(chart.getByText('完整主張與理由 1', { exact: true })).toHaveCount(count ? 1 : 0)
    await expect(chart.getByText('還可以想想：這個理由適用於哪些情況？', { exact: true })).toHaveCount(count ? 1 : 0)
    await expect(chart.getByText(/債務|實驗預覽|既有對話規則/)).toHaveCount(0)
    await page.getByRole('log').focus()
    await expect(page.getByRole('log')).toBeFocused()
    await expectNoA11yViolations(page)
    await page.evaluate(() => window.scrollTo(0, 0))
    await expectScreenshot(page, `exploration-${count}.png`)
  })
}

test('a label that repeats the claim is shown once', async ({ page, loginAs }) => {
  await loginAs('student')
  await page.goto('/conversations/explore-repeated')
  const axes = page.getByTestId('exploration-axis')
  await expect(axes).toHaveText(['不可以讓 AI 直接生成完整答案: 0 / 100', '合成核心論點2: 10 / 100完整主張與理由 2'])
  await expectNoA11yViolations(page)
})

test('exploration load failure can be retried', async ({ page, loginAs }) => {
  await loginAs('student')
  const loaded = page.waitForResponse((response) => new URL(response.url()).pathname === '/api/conversations/explore-error' && response.ok())
  await page.goto('/conversations/explore-error')
  await loaded
  const retry = page.getByRole('button', { name: '重試', exact: true })
  await expect(retry).toBeVisible()
  await expectNoA11yViolations(page)
  await page.evaluate(() => window.scrollTo(0, 0))
  await expectScreenshot(page, 'exploration-error.png')
  await retry.click()
  await expect(page.getByTestId('exploration-radar')).toBeVisible()
  await expect(page.getByTestId('exploration-axis')).toHaveCount(3)
  await expectNoA11yViolations(page)
})
