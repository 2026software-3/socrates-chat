import { expect, expectNoA11yViolations, expectScreenshot, test } from './fixtures'
import type { Page } from '@playwright/test'

const earlier = '我會嘗試減少受傷的人數。'
const later = '我也會考慮是誰做出了選擇。'

const studentMessage = (page: Page, text: string) =>
  page.getByRole('log').locator('[data-role="student"]').filter({ hasText: text })

test.beforeEach(async ({ loginAs }) => loginAs('student'))

test('editing an earlier message asks before deleting what follows, then streams a new reply', async ({ page }) => {
  await page.goto('/conversations/dialogue-normal')
  const edit = studentMessage(page, earlier).getByRole('button', { name: '編輯' })
  await expect(edit).toBeVisible({ timeout: 15_000 })
  await expect(page.locator('[data-role="student"]').getByRole('button', { name: '編輯' })).toHaveCount(2)
  const box = (await edit.boundingBox())!
  expect(box.width).toBeGreaterThanOrEqual(44)
  expect(box.height).toBeGreaterThanOrEqual(44)

  await edit.click()
  const input = page.getByRole('textbox', { name: '修改訊息' })
  await expect(input).toBeFocused()
  await expect(input).toHaveValue(earlier)
  // 輸入框隨內容長高：一行字時底線緊接在文字下方
  const line = Number.parseFloat(await input.evaluate((el) => getComputedStyle(el).lineHeight))
  expect((await input.boundingBox())!.height).toBeLessThan(line * 2)
  // 其他訊息的編輯鈕停用時仍是純圖示：不加框，圖示改淡墨
  const other = studentMessage(page, later).getByRole('button', { name: '編輯' })
  await expect(other).toBeDisabled()
  await expect(other).toHaveCSS('border-top-color', 'rgba(0, 0, 0, 0)')
  await expect(page.getByRole('alertdialog')).toHaveCount(0)
  await expect(page.getByRole('log').getByText(later)).toBeVisible()
  await input.fill('我會先問每個人是否同意。')
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'message-edit.png')

  await input.press('Enter')
  const dialog = page.getByRole('alertdialog', { name: '刪除之後的對話並送出？' })
  await expect(dialog).toBeVisible()
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'message-edit-confirm.png', { fullPage: false })

  await dialog.getByRole('button', { name: '取消' }).click()
  await expect(dialog).toHaveCount(0)
  await expect(input).toHaveValue('我會先問每個人是否同意。')
  await expect(page.getByRole('log').getByText(later)).toBeVisible()

  await input.press('Enter')
  const request = page.waitForRequest((r) => r.method() === 'POST' && r.url().endsWith('/messages/preview-2/edit'))
  await page.getByRole('alertdialog').getByRole('button', { name: '刪除並送出' }).click()
  expect((await request).postDataJSON()).toMatchObject({ content: '我會先問每個人是否同意。', last_message_id: 'preview-5' })
  await expect(page.getByRole('log').getByText('我會先問每個人是否同意。')).toBeVisible()
  await expect(page.getByRole('log').getByText(later)).toHaveCount(0)
  await expect(page.getByRole('log').getByText('哪個理由最能支持你的選擇？', { exact: false })).toBeVisible()
  await expect(page.getByText('回合：1', { exact: true })).toBeVisible()
})

test('cancelling with Escape leaves the conversation as it was and returns focus', async ({ page }) => {
  await page.goto('/conversations/dialogue-normal')
  const edit = studentMessage(page, later).getByRole('button', { name: '編輯' })
  await edit.click()
  const input = page.getByRole('textbox', { name: '修改訊息' })
  await input.fill('改到一半')
  await input.press('Escape')
  await expect(input).toHaveCount(0)
  await expect(page.getByRole('log').getByText(later)).toBeVisible()
  await expect(studentMessage(page, later).getByRole('button', { name: '編輯' })).toBeFocused()
})

test('a change from another tab asks to reload and deletes nothing', async ({ page }) => {
  await page.goto('/conversations/dialogue-changed')
  await studentMessage(page, earlier).getByRole('button', { name: '編輯' }).click()
  const input = page.getByRole('textbox', { name: '修改訊息' })
  await input.fill('另一種說法')
  await input.press('Enter')
  await page.getByRole('alertdialog').getByRole('button', { name: '刪除並送出' }).click()
  await expect(page.getByRole('alert').filter({ hasText: '對話已經更新，請重新載入頁面。' })).toBeVisible()
  await expect(page.getByRole('button', { name: '重新載入' })).toBeVisible()
  await expect(page.getByRole('log').getByText(later)).toBeVisible()
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'message-edit-changed.png')
})
