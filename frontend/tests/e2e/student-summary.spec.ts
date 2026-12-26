import { expect, expectNoA11yViolations, expectScreenshot, test } from './fixtures'

test.describe('student AI learning summary (Vedute)', () => {
  test('keeps a long Roman number inside the summary stamp', async ({ page, loginAs }) => {
    await loginAs('student')
    for (const [number, numeral] of [
      [30, 'XXX'], [1287, 'MCCLXXXVII'], [3000, 'MMM'], [3888, 'MMMDCCCLXXXVIII'], [2147483647, '2147483647'],
    ] as const) {
      await page.evaluate(n => sessionStorage.setItem('e2e-summary-scenario', `number-${n}`), number)
      await page.goto('/conversations/e2e-summary-conv')
      const stamp = page.getByRole('img', { name: `TAV. ${number}`, exact: true })
      await expect(stamp).toContainText(numeral)
      await page.evaluate(() => document.fonts.ready)
      expect(await stamp.evaluate(el => el.scrollWidth <= el.clientWidth && el.scrollHeight <= el.clientHeight)).toBe(true)
    }
  })

  test('renders Vedute summary layout, claim, icon rows, Caeruleum AI note, and passes a11y', async ({ page, loginAs }) => {
    await page.addInitScript(() => sessionStorage.setItem('e2e-summary-scenario', 'ready'))
    await loginAs('student')
    await page.goto('/conversations/e2e-summary-conv')

    const region = page.getByRole('region', { name: 'AI 學習總結' })
    await expect(region).toBeVisible({ timeout: 15_000 })
    await expect(region.getByText('TAV.')).toHaveCount(1)
    await expect(region.getByText('III', { exact: true })).toBeVisible()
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

for (const scenario of ['legacy', 'partial']) {
  test(`shows only available summary sections for ${scenario} data`, async ({ page, loginAs }) => {
    await loginAs('student')
    const id = `dialogue-${scenario}`
    await page.evaluate(key => sessionStorage.setItem(key, 'ended'), id)
    await page.goto(`/conversations/${id}`)
    const panel = page.getByRole('region', { name: 'AI 學習總結' })
    await expect(panel.getByText('你的最終主張')).toBeVisible()
    await expect(panel.getByText('你的思考軌跡')).toHaveCount(0)
    await expect(panel.getByText('帶走一個問題')).toHaveCount(scenario === 'partial' ? 1 : 0)
    await expect(page.getByTestId('radar-chart')).toBeVisible()
    await expect(page.getByRole('article')).toBeVisible()
    await expectScreenshot(page, `summary-${scenario}.png`)
    await expectNoA11yViolations(page)
  })
}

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
    const stamp = results.getByRole('img', { name: 'TAV. 3' })
    await expect(stamp).toContainText('III')
    await expect(stamp).toHaveCSS('width', page.viewportSize()!.width < 768 ? '48px' : '64px')
    const journey = results.getByRole('list', { name: /你的思考軌跡|Your thinking journey|Tu recorrido de pensamiento/ })
    await expect(journey.getByRole('listitem')).toHaveCount(3)
    await expect(journey.getByText('人數是唯一的判斷原則嗎？')).toBeVisible()
    await expect(results.getByText('如果選擇不行動，我們仍要為結果負責嗎？')).toBeVisible()
    await expect(results.getByTestId('radar-chart')).toHaveCount(1)
    await expect(results.getByRole('article')).toHaveCount(1)
    await expect(results.getByText('當結果難以預料時，你會如何判斷自己的責任？')).toBeVisible()
    if (scenario === 'result') await expectScreenshot(page, 'summary-trajectory.png')
    await journey.getByText('救下更多人是我最初的考量。').evaluate(el => { el.textContent = 'Responsabilidad'.repeat(30) })
    await expect(results.locator('[data-vedute-claim]')).toHaveCount(0)
    await journey.getByRole('listitem').last().locator('p').last().evaluate((el) => { el.textContent = 'Responsabilidad'.repeat(30) })
    await results.getByRole('article').getByRole('heading').evaluate((el) => { el.textContent = 'Transcontinental'.repeat(24) })
    expect(await results.evaluate((el) => el.scrollWidth <= el.clientWidth && document.documentElement.scrollWidth <= innerWidth)).toBe(true)
    await expectNoA11yViolations(page)
  })
}
