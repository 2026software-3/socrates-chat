import { expect, expectNoA11yViolations, expectScreenshot, test } from './fixtures'

test.beforeEach(async ({ loginAs }) => { await loginAs('student') })

test('a saved argument tree has its own page, survives a reload and leads back to the conversation', async ({ page }) => {
  await page.goto('/conversations/dialogue-shift/argument-tree')
  await expect(page.getByRole('heading', { level: 1, name: '電車難題' })).toBeVisible()
  await expect(page.getByText('目前主張不拉桿')).toBeVisible()
  await expectNoA11yViolations(page)
  await page.reload()
  await expect(page.getByText('目前主張不拉桿')).toBeVisible()
  await page.getByRole('link', { name: '返回對話' }).click()
  await expect(page).toHaveURL(/\/conversations\/dialogue-shift$/)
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
