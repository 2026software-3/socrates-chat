import { expect, expectNoA11yViolations, expectScreenshot, test } from './fixtures'

test.describe('student AI learning summary (Vedute)', () => {
  test('renders Vedute summary layout, claim, icon rows, Caeruleum AI note, and passes a11y', async ({ page, loginAs }) => {
    await page.addInitScript(() => sessionStorage.setItem('e2e-summary-scenario', 'ready'))
    await loginAs('student')
    await page.goto('/conversations/e2e-summary-conv')

    const region = page.getByRole('region', { name: 'AI 學習總結' })
    await expect(region).toBeVisible({ timeout: 15_000 })
    await expect(region.getByText('TAV.')).toHaveCount(0)
    await expect(region.getByText('合成主張：正義應兼顧社群全體福祉，而非僅服務掌權者')).toBeVisible()
    await expect(region.getByText('合成立場：反對色拉敘馬霍斯的強權即正義論')).toBeVisible()
    await expect(region.getByText('這份總結由 AI 產生，你無法編輯。')).toBeVisible()
    await expect(region.getByText('它整理立場脈絡，不是成績或正誤評判。')).toBeVisible()
    // 返回動作在摘要主體外，由結束區塊統一排列。
    const back = page.getByRole('link', { name: '回到我的對話' })
    await expect(back).toHaveAttribute('href', '/conversations')
    await expect(region.getByRole('link', { name: '回到我的對話' })).toHaveCount(0)

    await expectNoA11yViolations(page)
    await expectScreenshot(page, 'student-summary.png')
  })

  test('renders Vedute skeleton while summary is generating and passes a11y', async ({ page, loginAs }) => {
    await page.addInitScript(() => sessionStorage.setItem('e2e-summary-scenario', 'pending'))
    await loginAs('student')
    await page.goto('/conversations/e2e-summary-conv')

    const region = page.getByRole('region', { name: 'AI 學習總結' })
    await expect(region.locator('[aria-busy="true"]')).toBeVisible({ timeout: 15_000 })
    await expect(region.locator('.vedute-skeleton').first()).toBeVisible()
    await expect(region.locator('.animate-spin')).toHaveCount(0)

    await expectNoA11yViolations(page)
  })

  test('renders Vedute error alert when summary generation fails and passes a11y', async ({ page, loginAs }) => {
    await page.addInitScript(() => sessionStorage.setItem('e2e-summary-scenario', 'failed'))
    await loginAs('student')
    await page.goto('/conversations/e2e-summary-conv')

    const region = page.getByRole('region', { name: 'AI 學習總結' })
    const alert = region.getByRole('alert')
    await expect(alert).toBeVisible({ timeout: 15_000 })
    await expect(alert).toHaveClass(/vedute-alert/)
    await expect(alert.getByRole('button', { name: '重新產生總結' })).toBeVisible()

    await expectNoA11yViolations(page)
  })
})

for (const [scenario, label, review] of [
  ['result', '查看摘要', '回顧完整對話'],
  ['en', 'View summary', 'Review full conversation'],
  ['es', 'Ver resumen', 'Revisar la conversación completa'],
] as const) {
  test(`ended results fit long text and actions in ${scenario}`, async ({ page, loginAs }) => {
    await loginAs('student')
    const id = `dialogue-${scenario}`
    await page.evaluate((key) => sessionStorage.setItem(key, 'ended'), id)
    await page.goto(`/conversations/${id}`)
    const results = page.getByRole('region', { name: label, exact: true })
    await expect(results.getByRole('button', { name: review })).toBeVisible()
    await expect(results.getByTestId('radar-chart')).toHaveCount(1)
    await expect(results.getByRole('article')).toHaveCount(1)
    await expect(results.getByText('當結果難以預料時，你會如何判斷自己的責任？')).toBeVisible()
    await results.locator('[data-vedute-claim] p').last().evaluate((el) => { el.textContent = 'Responsabilidad'.repeat(30) })
    await results.getByRole('article').getByRole('heading').evaluate((el) => { el.textContent = 'Transcontinental'.repeat(24) })
    expect(await results.evaluate((el) => el.scrollWidth <= el.clientWidth && document.documentElement.scrollWidth <= innerWidth)).toBe(true)
    await expectNoA11yViolations(page)
  })
}
