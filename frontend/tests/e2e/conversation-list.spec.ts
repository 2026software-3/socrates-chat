import { expect, expectNoA11yViolations, expectScreenshot, test } from './fixtures'

test('shows progress and confirms deletion from edit mode', async ({ page, loginAs }, testInfo) => {
  await loginAs('student')
  await page.evaluate(() => sessionStorage.setItem('socrates:e2e-conversation-list', 'list'))
  await page.goto('/conversations')
  const row = page.getByRole('listitem').filter({ has: page.getByRole('heading', { name: '勇氣是一種知識嗎？' }) })
  await expect(row.getByRole('img', { name: 'TAV. 14' })).toContainText('XIV')
  await expect(page.getByRole('img', { name: 'TAV. 3' })).toContainText('III')
  await expect(page.locator('[data-vedute-stage-scale]')).toHaveCount(0)
  await expect(row.getByRole('link', { name: /繼續對話/ })).toBeVisible()
  await page.evaluate(() => document.fonts.ready)
  if (testInfo.project.name === 'mobile') {
    // 印章 64，和標題＋資訊那一塊垂直置中（按鈕列在下一行，不算）
    const [stamp, block] = await Promise.all([
      row.locator('[data-vedute-stamp]').boundingBox(), row.locator('.type-h3').locator('xpath=..').boundingBox(),
    ])
    expect(stamp!.height).toBe(64)
    expect(Math.abs(stamp!.y + stamp!.height / 2 - (block!.y + block!.height / 2))).toBeLessThanOrEqual(1)
  }
  if (testInfo.project.name !== 'mobile') {
    // 平板與桌機：狀態標籤和右側按鈕同一條中線
    const [status, action] = await Promise.all([
      row.getByText('進行中', { exact: true }).boundingBox(), row.getByRole('link', { name: /繼續對話/ }).boundingBox(),
    ])
    expect(Math.abs(status!.y + status!.height / 2 - (action!.y + action!.height / 2))).toBeLessThanOrEqual(1)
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

for (const [lang, resume, clarify] of [['en', 'Continue', 'Clarify'], ['es', 'Continuar', 'Aclarar']] as const) {
  test(`shows the localized action without stages in ${lang}`, async ({ page, loginAs }) => {
    await loginAs('student')
    await page.evaluate(() => sessionStorage.setItem('socrates:e2e-conversation-list', 'list'))
    await page.goto('/conversations')
    await page.getByRole('button', { name: '合成學生' }).click()
    await page.getByLabel('語言').selectOption(lang)
    await page.keyboard.press('Escape')
    const row = page.getByRole('listitem').filter({ has: page.getByRole('heading', { name: '勇氣是一種知識嗎？' }) })
    await expect(row.getByRole('link', { name: `${resume}: 勇氣是一種知識嗎？` })).toBeVisible()
    await expect(row.getByText(clarify)).toHaveCount(0)
  })
}
