import { expect, expectNoA11yViolations, expectScreenshot, test } from './fixtures'

test('shows progress and confirms deletion from edit mode', async ({ page, loginAs }, testInfo) => {
  await loginAs('student')
  await page.evaluate(() => sessionStorage.setItem('socrates:e2e-conversation-list', 'list'))
  await page.goto('/conversations')
  const row = page.getByRole('listitem').filter({ has: page.getByRole('heading', { name: '勇氣是一種知識嗎？' }) })
  await expect(row.getByRole('img', { name: 'TAV. 14' })).toContainText('XIV')
  await expect(page.getByRole('img', { name: 'TAV. 3' })).toContainText('III')
  const stage = row.getByRole('list', { name: '追問階段' })
  await expect(stage.getByText('論證')).toBeVisible()
  await page.evaluate(() => document.fonts.ready)
  const progressBox = await stage.boundingBox()
  const continueBox = await row.getByRole('link', { name: /繼續對話/ }).boundingBox()
  expect(progressBox!.y).toBeLessThan(continueBox!.y + continueBox!.height)
  expect(continueBox!.y).toBeLessThan(progressBox!.y + progressBox!.height)
  if (testInfo.project.name === 'mobile') {
    // 印章 64，和標題＋資訊那一塊垂直置中（按鈕列在下一行，不算）
    const [stamp, block] = await Promise.all([
      row.locator('[data-vedute-stamp]').boundingBox(), row.locator('.type-h3').locator('xpath=..').boundingBox(),
    ])
    expect(stamp!.height).toBe(64)
    expect(Math.abs(stamp!.y + stamp!.height / 2 - (block!.y + block!.height / 2))).toBeLessThanOrEqual(1)
  }
  // 階段刻度兩短一長：平常展開目前階段，滑到別段就換展開那段，總寬不變
  const steps = stage.getByRole('listitem')
  const width = (index: number) => steps.nth(index).evaluate((step) => step.firstElementChild!.getBoundingClientRect().width)
  await expect.poll(() => Promise.all([0, 1, 2].map(width))).toEqual([20, 72, 20])
  await steps.nth(2).hover()
  await expect.poll(() => Promise.all([0, 1, 2].map(width))).toEqual([20, 20, 72])
  await expect(stage.getByText('挑戰')).toHaveCSS('opacity', '1')
  expect((await stage.boundingBox())!.width).toBe(progressBox!.width)
  await page.mouse.move(0, 0)
  await expect.poll(() => Promise.all([0, 1, 2].map(width))).toEqual([20, 72, 20])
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
  test(`keeps the stage scale and row action on one line in ${lang}`, async ({ page, loginAs }) => {
    await loginAs('student')
    await page.evaluate(() => sessionStorage.setItem('socrates:e2e-conversation-list', 'list'))
    await page.goto('/conversations')
    await page.getByRole('button', { name: '合成學生' }).click()
    await page.getByLabel('語言').selectOption(lang)
    await page.keyboard.press('Escape')
    const row = page.getByRole('listitem').filter({ has: page.getByRole('heading', { name: '勇氣是一種知識嗎？' }) })
    await expect(row.getByText(clarify)).toBeVisible()
    await page.evaluate(() => document.fonts.ready)
    const [stage, action] = await Promise.all([
      row.locator('[data-vedute-stage-scale]').boundingBox(),
      row.getByRole('link', { name: `${resume}: 勇氣是一種知識嗎？` }).boundingBox(),
    ])
    expect(action!.y).toBeLessThan(stage!.y + stage!.height)
    expect(stage!.y).toBeLessThan(action!.y + action!.height)
  })
}

test('animates the stage scale unless reduced motion is requested', async ({ page, loginAs }) => {
  await loginAs('student')
  await page.evaluate(() => sessionStorage.setItem('socrates:e2e-conversation-list', 'list'))
  await page.goto('/conversations')
  const step = page.getByRole('list', { name: '追問階段' }).first().getByRole('listitem').first()
  await expect(step).toHaveCSS('transition-property', 'none')
  await page.emulateMedia({ reducedMotion: 'no-preference' })
  await expect(step).toHaveCSS('transition-property', 'width')
  await expect(step).toHaveCSS('transition-duration', '0.32s')
})
