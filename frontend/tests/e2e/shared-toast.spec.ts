import type { Page } from '@playwright/test'
import { ACTIVITY_ROOM } from '../../src/test/e2e-classroom-activities-data'
import { expect, expectNoA11yViolations, expectScreenshot, test } from './fixtures'

const toast = (page: Page) => page.locator('.vedute-toast')
const close = (page: Page) => toast(page).getByRole('button', { name: '關閉通知' })

/** 其他 AI 工作的完成／失敗通知：先登記成進行中，再改成結果。 */
async function finishJob(page: Page, status: 'ready' | 'failed') {
  const set = async (value: string) => {
    const answered = page.waitForResponse('**/api/ai-jobs/active')
    await page.evaluate((state) => {
      const now = new Date().toISOString()
      sessionStorage.setItem('e2e-ai-jobs', JSON.stringify([{
        id: 'job-1', kind: 'argument_tree', status: state, label_key: 'jobs.argument_tree',
        scope: { conversation_id: 'dialogue-tree-trolley' }, started_at: now,
        finished_at: state === 'pending' ? null : now, retryable: state === 'failed',
      }]))
      window.dispatchEvent(new Event('ai-jobs-wake'))
    }, value)
    await answered
  }
  await set('pending')
  await expect(page.getByText(/AI 工作中/).first()).toBeAttached()
  await set(status)
}

async function box(page: Page) {
  const value = await toast(page).boundingBox()
  expect(value).not.toBeNull()
  return value!
}

test('stays clear of the bottom tab bar, survives a page change and is cleared on logout', async ({ page, loginAs }, testInfo) => {
  await loginAs('student')
  await page.evaluate(() => sessionStorage.setItem('socrates:e2e-conversation-list', 'list'))
  await page.goto('/conversations')
  await expect(page.getByRole('heading', { name: '勇氣是一種知識嗎？' })).toBeVisible()
  await finishJob(page, 'failed')
  await expect(toast(page)).toContainText('邏輯樹失敗')
  await expect(page.getByRole('alert')).toContainText('邏輯樹失敗')
  const area = await box(page)
  expect(area.x).toBeGreaterThanOrEqual(0)
  expect(area.x + area.width).toBeLessThanOrEqual(page.viewportSize()!.width)
  if (testInfo.project.name === 'mobile') {
    const tabs = await page.getByRole('navigation').last().boundingBox()
    expect(area.y + area.height).toBeLessThanOrEqual(tabs!.y)
  }
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'shared-toast-page.png', { fullPage: false })

  await page.getByRole('tab', { name: '已封存' }).click()
  await expect(toast(page)).toContainText('邏輯樹失敗')
  await page.getByRole('button', { name: /合成學生/ }).click()
  await page.getByText('登出', { exact: true }).last().click()
  await expect(page).toHaveURL(/\/login|\/$/)
  await expect(toast(page)).toHaveCount(0)
})

test('sits above the composer without covering it', async ({ page, loginAs }) => {
  await loginAs('student')
  await page.goto('/conversations/dialogue-normal')
  const input = page.getByPlaceholder(/輸入你的想法/)
  await expect(input).toBeVisible()
  await finishJob(page, 'failed')
  await expect(toast(page)).toContainText('邏輯樹失敗')
  const [area, field] = [await box(page), (await input.boundingBox())!]
  expect(area.y + area.height).toBeLessThanOrEqual(field.y)
  await expectScreenshot(page, 'shared-toast-composer.png', { fullPage: false })
  await close(page).click()
  await expect(toast(page)).toHaveCount(0)
})

test('can be read and closed while a dialog is open, without closing the dialog', async ({ page, loginAs }) => {
  await loginAs('teacher')
  await page.evaluate(() => sessionStorage.setItem('e2e-activities-scenario', 'management'))
  await page.goto(`/teacher/classrooms/${ACTIVITY_ROOM}`)
  await page.getByRole('button', { name: '+ 建立活動' }).click()
  const dialog = page.getByRole('dialog', { name: '建立討論活動' })
  await dialog.getByRole('textbox').first().fill('還沒存的活動')
  await finishJob(page, 'failed')
  await expect(dialog.locator('.vedute-toast')).toContainText('邏輯樹失敗')
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'shared-toast-dialog.png', { fullPage: false, settle: dialog })
  await dialog.getByRole('button', { name: '發布活動' }).scrollIntoViewIfNeeded()
  await dialog.getByRole('button', { name: '發布活動' }).click({ trial: true })

  // 鍵盤走得到關閉鈕，而且關閉通知不會連視窗一起關掉
  await close(page).focus()
  await expect(close(page)).toBeFocused()
  await page.keyboard.press('Enter')
  await expect(toast(page)).toHaveCount(0)
  await expect(dialog.getByRole('textbox').first()).toHaveValue('還沒存的活動')
})

test('stays above the fixed buttons of the topic form', async ({ page, loginAs }) => {
  await loginAs('teacher')
  await page.goto('/teacher/topics')
  await page.getByRole('button', { name: /新增題目/ }).first().click()
  const dialog = page.getByRole('dialog', { name: '新增題目' })
  await expect(dialog).toBeVisible()
  await finishJob(page, 'failed')
  await expect(dialog.locator('.vedute-toast')).toContainText('邏輯樹失敗')
  const [area, cancel] = [await box(page), (await dialog.getByRole('button', { name: '取消' }).boundingBox())!]
  expect(area.y + area.height).toBeLessThanOrEqual(cancel.y)
  await close(page).click()
  await expect(dialog).toBeVisible()
  await expect(toast(page)).toHaveCount(0)
})
