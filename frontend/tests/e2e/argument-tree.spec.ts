import { expect, expectNoA11yViolations, expectScreenshot, test } from './fixtures'

test.beforeEach(async ({ loginAs }) => { await loginAs('student') })

test('a saved argument tree has its own page, survives a reload and leads back to the summary', async ({ page }) => {
  await page.goto('/conversations/dialogue-shift/argument-tree')
  await expect(page.getByRole('heading', { level: 1, name: '電車難題' })).toBeVisible()
  await expect(page.getByRole('region', { name: '目前的主張' }).getByText('目前主張不拉桿', { exact: true })).toBeVisible()
  await expect(page.getByRole('region', { name: '起初的主張' }).getByText('原本主張拉桿', { exact: true })).toBeVisible()
  await expect(page.getByText('後來反駁過')).toHaveCount(1)
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'list.png')
  await page.reload()
  await expect(page.getByText('從拉桿改為不拉桿')).toBeVisible()
  await page.getByRole('link', { name: '返回對話' }).click()
  await expect(page).toHaveURL(/\/conversations\/dialogue-shift#summary$/)
  await expect(page.getByRole('region', { name: '查看摘要' })).toBeFocused()
})

test('every thought can be reached and its quote opened with the keyboard', async ({ page }) => {
  await page.goto('/conversations/dialogue-shift/argument-tree')
  const cards = page.locator('details > summary')
  await expect(cards).toHaveCount(10)
  await cards.first().focus()
  for (let i = 0; i < 10; i++) {
    await expect(cards.nth(i)).toBeFocused()
    await page.keyboard.press('Enter')
    await expect(page.locator('details').nth(i).locator('blockquote')).toBeVisible()
    expect((await cards.nth(i).boundingBox())!.height).toBeGreaterThanOrEqual(44)
    await page.keyboard.press('Tab')
  }
  await expect(page.getByText('你在第 2 回合說').first()).toBeVisible()
  await expect(page.getByText('蘇格拉底在第 2 回合問')).toBeVisible()
  await expectNoA11yViolations(page)
  await page.evaluate(() => window.scrollTo(0, 0))
  await expectScreenshot(page, 'quotes.png')
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true)
})

test('choosing what to look at points out matching thoughts and keeps the rest', async ({ page }) => {
  await page.goto('/conversations/dialogue-shift/argument-tree')
  await page.getByRole('button', { name: '什麼支撐我的主張' }).click()
  await expect(page.getByText('符合的想法：2')).toBeVisible()
  await expect(page.getByText('不行動算不算一種選擇')).toBeVisible()
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'supports.png')
})

test('a lone claim shows a hint instead of an empty tree', async ({ page }) => {
  await page.goto('/conversations/dialogue-tree-single/argument-tree')
  await expect(page.getByText('盡量減少傷害')).toBeVisible()
  await expect(page.getByText(/只整理出一個主張/)).toBeVisible()
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'single.png')
})

test('generation in progress explains the wait and that leaving is fine', async ({ page }) => {
  await page.goto('/conversations/dialogue-tree-pending/argument-tree')
  await expect(page.getByText('正在整理你的想法')).toBeVisible()
  await expect(page.locator('[aria-busy="true"] .vedute-skeleton').first()).toBeVisible()
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'pending.png')
})

test('a failed attempt can be retried from the keyboard', async ({ page }) => {
  await page.goto('/conversations/dialogue-tree-failed/argument-tree')
  const retry = page.getByRole('alert').getByRole('button', { name: '重試' })
  await expect(retry).toBeVisible()
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'failed.png')
  await retry.press('Enter')
  await expect(page.getByText('正在整理你的想法')).toBeVisible()
})

test('a reached AI quota links back to the conversation instead of offering a retry', async ({ page }) => {
  await page.goto('/conversations/dialogue-tree-quota/argument-tree')
  await expect(page.getByText('AI 用量暫時已滿')).toBeVisible()
  await expect(page.getByRole('button', { name: '重試' })).toHaveCount(0)
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'quota.png')
  await page.getByRole('link', { name: '回顧對話' }).click()
  await expect(page).toHaveURL(/\/conversations\/dialogue-tree-quota$/)
})

test('a conversation without student messages shows an empty state', async ({ page }) => {
  await page.goto('/conversations/dialogue-tree-empty/argument-tree')
  await expect(page.getByText('還沒有可以整理的內容')).toBeVisible()
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'empty.png')
  await page.getByRole('link', { name: '回到我的對話' }).click()
  await expect(page).toHaveURL(/\/conversations$/)
})
