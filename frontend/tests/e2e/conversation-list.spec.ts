import { expect, expectNoA11yViolations, expectScreenshot, test } from './fixtures'

test('shows progress and confirms deletion from edit mode', async ({ page, loginAs }, testInfo) => {
  await loginAs('student')
  await page.evaluate(() => sessionStorage.setItem('socrates:e2e-conversation-list', 'list'))
  await page.goto('/conversations')
  const row = page.getByRole('listitem').filter({ has: page.getByRole('heading', { name: '勇氣是一種知識嗎？' }) })
  const stage = row.getByRole('list', { name: '追問階段' })
  await expect(stage.getByText('論證')).toBeVisible()
  await page.evaluate(() => document.fonts.ready)
  const progressBox = await stage.boundingBox()
  const continueBox = await row.getByRole('link', { name: /繼續對話/ }).boundingBox()
  expect(progressBox!.y).toBeLessThan(continueBox!.y + continueBox!.height)
  expect(continueBox!.y).toBeLessThan(progressBox!.y + progressBox!.height)
  if (testInfo.project.name === 'mobile') {
    // 標題一行：印章對齊標題＋第一行資訊
    const [stamp, heading, source] = await Promise.all([
      row.locator('[data-vedute-stamp]').boundingBox(), row.locator('.type-h3').boundingBox(),
      row.getByText('個人練習', { exact: true }).boundingBox(),
    ])
    expect(heading!.height).toBe(27)
    const center = (heading!.y + source!.y + source!.height) / 2
    expect(Math.abs(stamp!.y + stamp!.height / 2 - center)).toBeLessThanOrEqual(1)
  }
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'conversation-list.png')

  const edit = page.getByRole('button', { name: '編輯對話' })
  expect((await edit.boundingBox())?.height).toBeGreaterThanOrEqual(44)
  await edit.focus()
  await page.keyboard.press('Enter')
  const remove = row.getByRole('button', { name: /刪除對話/ })
  await expect(remove).toBeVisible()
  expect((await remove.boundingBox())?.height).toBeGreaterThanOrEqual(44)
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'conversation-list-edit.png')

  await remove.click()
  const dialog = page.getByRole('alertdialog')
  await expect(dialog.getByRole('button', { name: '取消' })).toBeFocused()
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'conversation-list-delete.png', { fullPage: false })
  await page.keyboard.press('Escape')
  await expect(remove).toBeFocused()
  await remove.click()
  await dialog.getByRole('button', { name: '刪除', exact: true }).click()
  await expect(dialog).toBeHidden()
  await expect(row).toHaveCount(0)
  await expect(page.getByRole('button', { name: '完成編輯' })).toBeFocused()
  await expect(page.getByRole('heading', { name: '什麼是公平？' })).toBeVisible()
})

test('archives a conversation and restores it from the archived view', async ({ page, loginAs }) => {
  await loginAs('student')
  await page.evaluate(() => sessionStorage.setItem('socrates:e2e-conversation-list', 'list'))
  await page.goto('/conversations')
  const heading = page.getByRole('heading', { name: '勇氣是一種知識嗎？' })
  await page.getByRole('button', { name: '編輯對話' }).click()
  await page.getByRole('button', { name: '封存 勇氣是一種知識嗎？' }).click()
  await expect(heading).toHaveCount(0)
  await page.getByRole('tab', { name: '已封存' }).click()
  await expect(page).toHaveURL(/archived=true/)
  await expect(heading).toBeVisible()
  await page.getByRole('button', { name: '編輯對話' }).click()
  await page.getByRole('button', { name: '復原 勇氣是一種知識嗎？' }).click()
  await expect(heading).toHaveCount(0)
  await page.getByRole('tab', { name: '使用中' }).click()
  await expect(heading).toBeVisible()
})

test('shows an empty list and recovers from a read error', async ({ page, loginAs }) => {
  await loginAs('student')
  await page.evaluate(() => sessionStorage.setItem('socrates:e2e-conversation-list', 'empty'))
  await page.goto('/conversations')
  await expect(page.getByText('你還沒有任何對話。')).toBeVisible()
  await expect(page.getByRole('link', { name: '選擇題目開始討論' })).toHaveAttribute('href', '/')
  await expectNoA11yViolations(page)

  await page.evaluate(() => sessionStorage.setItem('socrates:e2e-conversation-list', 'retry'))
  await page.reload()
  await expect(page.getByRole('alert')).toContainText('系統發生錯誤')
  await page.evaluate(() => sessionStorage.setItem('socrates:e2e-conversation-list', 'list'))
  await page.getByRole('button', { name: '重試' }).click()
  await expect(page.getByRole('heading', { name: '勇氣是一種知識嗎？' })).toBeVisible()
})
