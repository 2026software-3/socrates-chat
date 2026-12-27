import type { Locator } from '@playwright/test'
import { expect, expectNoA11yViolations, expectScreenshot, test } from './fixtures'

async function expectTarget(target: Locator) {
  const box = await target.boundingBox()
  expect(Math.min(box!.width, box!.height)).toBeGreaterThanOrEqual(44)
}

for (const scenario of ['ready', 'loading', 'empty', 'error', 'retry', 'on-demand'] as const) {
  test(`recommendations: ${scenario}`, async ({ page, loginAs }) => {
    test.setTimeout(90_000)
    await loginAs('student')
    await page.evaluate((state) => {
      sessionStorage.setItem('e2e-summary-scenario', 'ready')
      sessionStorage.setItem('e2e-recommendations', state)
    }, scenario)
    let reads = 0
    page.on('request', request => {
      if (request.method() === 'GET' && new URL(request.url()).pathname === '/api/conversations/e2e-summary-conv/recommendations') reads++
    })
    await page.goto('/conversations/e2e-summary-conv')
    const panel = page.getByRole('region', { name: '推薦書單', exact: true })
    const list = panel.getByRole('list', { name: '推薦書單' })
    const cards = list.getByRole('listitem')
    await expect(panel).toHaveCount(1, { timeout: 30_000 })

    if (scenario === 'ready' || scenario === 'loading') {
      const loading = scenario === 'loading'
      const items = loading ? panel.locator('[aria-busy="true"] > div') : cards
      await expect(items).toHaveCount(2)
      if (loading) {
        await expect(panel.getByRole('status')).toHaveText('正在產生推薦書單…')
      } else {
        await expect(panel.getByText('作者未提供')).toBeVisible()
        await expect(panel.getByText('教師推薦')).toBeVisible()
        const radar = page.getByTestId('radar-chart')
        await expect(radar).toBeVisible()
        const viewport = page.viewportSize()!.width
        const width = viewport === 1440 ? 1000 : viewport === 768 ? 720 : 343
        const summary = page.getByRole('region', { name: 'AI 學習總結' })
        const left = (await summary.boundingBox())!
        const books = (await panel.boundingBox())!
        expect(books.width).toBe(width)
        expect(books.x).toBe(left.x)
        // The list spans both columns, below the summary and the radar.
        expect(books.y).toBeGreaterThan(left.y + left.height)
        const radarBox = (await radar.boundingBox())!
        expect(books.y).toBeGreaterThan(radarBox.y + radarBox.height)
        const back = (await page.getByRole('link', { name: '回到我的對話' }).boundingBox())!
        expect(back.y).toBeGreaterThan(books.y + books.height)
        expect(Math.abs(back.x + back.width - books.x - books.width)).toBeLessThanOrEqual(1)
        expect((await cards.first().boundingBox())!.width).toBe(width === 343 ? width : (width - 16) / 2)
        await expectScreenshot(page, 'recommendations-ready.png')
        expect(reads).toBe(1)
        const link = panel.getByRole('link')
        await link.focus()
        await expect(link).toBeFocused()
        await expectTarget(link)
        await expect(link).toHaveAttribute('rel', 'noopener noreferrer')
        const cover = panel.locator('[data-vedute-book-cover]').first()
        const coverBox = (await cover.boundingBox())!
        expect(coverBox).toMatchObject({ width: 56, height: 78 })
        const linkText = await link.evaluate(el => el.getBoundingClientRect().x + parseFloat(getComputedStyle(el).paddingLeft) + parseFloat(getComputedStyle(el).borderLeftWidth))
        expect(Math.abs(linkText - coverBox.x)).toBeLessThanOrEqual(1)
      }
      await expectNoA11yViolations(page)
      if (!loading) {
        await cards.first().getByRole('heading').evaluate(el => { el.textContent = 'Responsabilidad'.repeat(30) })
        await cards.first().getByRole('link').evaluate(el => { el.textContent = 'Bibliografía'.repeat(24) })
      }
      // Keep the viewport fixed while varying the space offered by the parent.
      for (const width of [343, 376, 720, 880]) {
        await panel.evaluate((el, w) => { el.style.width = w + 'px' }, width)
        const [first, second] = await items.evaluateAll(elements => elements.map(el => el.getBoundingClientRect()))
        const columns = width >= 720 ? 2 : 1
        expect(first!.width).toBe((width - (columns - 1) * 16) / columns)
        expect(first!.y === second!.y).toBe(columns === 2)
        expect(await panel.evaluate(el => el.scrollWidth <= el.clientWidth)).toBe(true)
      }
    } else if (scenario === 'on-demand') {
      const start = panel.getByRole('button', { name: '生成個人化推薦' })
      await expect(start).toBeEnabled()
      await expect(panel.getByRole('region', { name: '教師參考書單' })).toBeVisible()
      await expectNoA11yViolations(page)
      await expectScreenshot(page, 'recommendations-on-demand.png')
      await start.click()
      await expect(cards).toHaveCount(2)
      await expect(start).toHaveCount(0)
    } else if (scenario === 'empty') {
      await expect(panel.getByText('仍可閱讀摘要與對話紀錄。')).toBeVisible()
      await expect(panel.getByRole('button')).toHaveCount(0)
      await expectNoA11yViolations(page)
    } else {
      const action = panel.getByRole('button', { name: scenario === 'error' ? '重新讀取推薦' : '重試推薦' })
      await expect(action).toBeEnabled()
      await expectTarget(action)
      await expectNoA11yViolations(page)
      if (scenario === 'error') await action.press('Enter')
      else await action.click()
      await expect(cards).toHaveCount(2)
      await expect(panel.getByRole('alert')).toHaveCount(0)
    }
  })
}
