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
    // 主要動作放在整頁最後、靠右，在推薦書單與其他區塊之後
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
