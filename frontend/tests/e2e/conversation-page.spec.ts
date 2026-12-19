import { expect, expectNoA11yViolations, expectScreenshot, test } from './fixtures'
import type { Page } from '@playwright/test'

const replyStart = '如果交換位置，你還會採用同一個判斷標準嗎？'
const replyEnd = '哪個理由最能支持你的選擇？'

function advance(page: Page, step: 'first' | 'finish') {
  return page.evaluate((detail) => { window.dispatchEvent(new CustomEvent('dialogue-e2e-advance', { detail })) }, step)
}

async function sendWithKeyboard(page: Page, text: string) {
  const input = page.getByRole('textbox', { name: '訊息輸入' })
  await input.fill(text)
  const response = page.waitForResponse((result) => result.request().method() === 'POST' && result.url().endsWith('/messages'))
  await input.press('Enter')
  await response
}

test.beforeEach(async ({ loginAs }) => loginAs('student'))

test('normal conversation shows the responsive workspace and keyboard controls', async ({ page }, testInfo) => {
  await page.goto('/conversations/dialogue-normal')
  const log = page.getByRole('log')
  await expect(log).toHaveCSS('scrollbar-width', 'none')
  await expect(page.getByRole('banner').getByText('對話', { exact: true })).toBeVisible()
  await expect(page.getByRole('heading', { name: '電車難題' })).toHaveCount(1)
  await expect(log.getByText('待回答')).toHaveCount(1)
  const desktop = testInfo.project.name === 'desktop'
  const scale = page.locator(`[data-vedute-stage-scale][data-variant="${desktop ? 'full' : 'compact'}"]`)
  await expect(scale).toBeVisible()
  if (!desktop) {
    const round = (await page.getByText(/^回合：/).boundingBox())!
    const stage = (await scale.getByText('釐清').boundingBox())!
    expect(Math.abs(round.y + round.height / 2 - stage.y - stage.height / 2)).toBeLessThanOrEqual(0.5)
  }
  await expect(page.getByRole('button', { name: '搜尋', exact: true })).toHaveCount(0)
  await expect(page.getByRole('button', { name: /思考脈絡/ })).toHaveCount(0)
  await expect(page.getByRole('button', { name: '結束討論' })).toBeVisible()
  const input = page.getByRole('textbox', { name: '訊息輸入' })
  await input.focus()
  await page.keyboard.press('Tab')
  await expect(page.getByRole('button', { name: '語音對話' })).toBeFocused()
  await expect(page.getByRole('button', { name: '語音對話' })).toHaveAttribute('aria-pressed', 'false')
  await expect(page.getByText('教師可以看到你在活動中的對話內容與學習總結；個人練習不會被看到。')).toHaveCount(0)
  for (const button of [page.getByRole('button', { name: '語音對話' }), page.getByRole('button', { name: '送出' }), page.getByRole('button', { name: '結束討論' }), page.getByRole('button', { name: '隱私說明' })]) {
    const box = await button.boundingBox()
    expect(box?.width ?? 0).toBeGreaterThanOrEqual(44)
    expect(box?.height ?? 0).toBeGreaterThanOrEqual(44)
  }
  await page.getByRole('button', { name: '語音對話' }).blur()
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'conversation.png')
})

test('the privacy notice opens from the lock icon on tap', async ({ page }) => {
  await page.goto('/conversations/dialogue-normal')
  const lock = page.getByRole('button', { name: '隱私說明' })
  await lock.click()
  await expect(page.getByRole('tooltip')).toHaveText('教師可以看到你在活動中的對話內容與學習總結；個人練習不會被看到。')
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'conversation-privacy.png')
  await page.keyboard.press('Escape')
  await expect(page.getByRole('tooltip')).toHaveCount(0)
})

for (const [width, height] of [[1440, 900], [1366, 768], [1280, 600]]) {
  test(`desktop sidebar fits a long topic at ${width}×${height}`, async ({ page }, testInfo) => {
    test.skip(testInfo.project.name !== 'desktop', 'desktop layout only')
    await page.setViewportSize({ width, height })
    await page.goto('/conversations/dialogue-long')
    const topic = page.getByRole('heading', { level: 1, name: /合成主題/ })
    const sidebar = page.locator('.dialogue-aside')
    const image = sidebar.locator('img')
    await expect(sidebar).toHaveCSS('overflow-y', 'visible')
    const frame = (await sidebar.boundingBox())!
    for (const target of [topic, image]) {
      await expect(target).toBeInViewport({ ratio: 1 })
    }
    const box = (await image.boundingBox())!
    expect(box.height).toBeGreaterThan(0)
    expect(box.width).toBeLessThanOrEqual(176)
    expect(box.height).toBeLessThanOrEqual(331)
    expect(Math.abs(box.width / box.height - 351 / 659)).toBeLessThan(0.02)
    expect(box.y + box.height).toBeLessThanOrEqual(frame.y + frame.height + 1)
    expect(await sidebar.evaluate((element) => element.scrollHeight - element.clientHeight)).toBeLessThanOrEqual(1)
    await expect(page.getByRole('log')).toHaveCSS('scrollbar-width', 'none')
    await expectScreenshot(page, `sidebar-${width}x${height}.png`)
  })
}

test('waiting, incremental reply and completion keep the input and live region in sync', async ({ page }) => {
  await page.goto('/conversations/dialogue-stream?manual-stream')
  const input = page.getByRole('textbox', { name: '訊息輸入' })
  await sendWithKeyboard(page, '這個判斷能一體適用嗎？')
  const answer = page.getByRole('log').locator('[data-role="ai"]').last()
  await expect(answer).toContainText('正在想下一個問題')
  await expect(answer.locator('.dialogue-thinking')).toHaveCSS('animation-name', 'none')
  const id = await answer.getAttribute('data-message-id')
  await expect(input).toBeDisabled()
  await advance(page, 'first')
  await expect(answer).toContainText(replyStart)
  await expect(answer).toHaveAttribute('data-message-id', id ?? '')
  await expect(answer).toHaveAttribute('aria-busy', 'true')
  await expect(answer.locator('.dialogue-caret')).toBeVisible()
  await expect(answer.locator('.dialogue-caret')).toHaveCSS('animation-name', 'none')
  await expect(input).toBeDisabled()
  await expect(page.getByRole('status').filter({ hasText: replyStart })).toHaveCount(0)
  await advance(page, 'finish')
  await expect(answer).toContainText(replyEnd)
  await expect(answer.getByText('待回答')).toBeVisible()
  await expect(answer.locator('.dialogue-caret')).toHaveCount(0)
  await expect(input).toBeEnabled()
  await expect(page.getByRole('status').filter({ hasText: replyStart })).toHaveCount(1)
  await expectNoA11yViolations(page)
})

test('normal motion uses the sweep, ink fade and blinking caret', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'no-preference' })
  await page.goto('/conversations/dialogue-stream?manual-stream')
  const input = page.getByRole('textbox', { name: '訊息輸入' })
  await sendWithKeyboard(page, '我想比較這兩項原則')
  const log = page.getByRole('log')
  await expect(log.locator('.dialogue-thinking')).toHaveCSS('animation-duration', '1.6s')
  await advance(page, 'first')
  await expect(log.locator('.dialogue-ink-in').first()).toHaveCSS('animation-duration', '0.12s')
  await expect(log.locator('.dialogue-caret')).toHaveCSS('animation-duration', '1s')
  await expect(log.locator('.dialogue-caret')).toHaveCSS('width', '2px')
  await advance(page, 'finish')
  await expect(input).toBeEnabled()
})

test('the fifteenth turn shows the saved challenge stage and wrap-up action', async ({ page }) => {
  await page.goto('/conversations/dialogue-wrap')
  await expect(page.getByText('回合：15', { exact: true })).toBeVisible()
  await expect(page.locator('[data-vedute-stage-scale][data-stage="3"]').filter({ visible: true })).toBeVisible()
  await page.getByRole('button', { name: '結束討論' }).click()
  await expect(page.getByRole('alertdialog')).toBeVisible()
  await page.keyboard.press('Escape')
  await expect(page.getByRole('alertdialog')).toHaveCount(0)
})

test('interrupted reply retains text and retries through the existing stream endpoint', async ({ page }) => {
  await page.goto('/conversations/dialogue-error')
  const input = page.getByRole('textbox', { name: '訊息輸入' })
  await input.fill('我想重新檢視這個原則')
  await page.getByRole('button', { name: '送出' }).click()
  await expect(page.getByRole('alert').filter({ hasText: '回覆中斷' })).toBeVisible()
  await expect(page.getByRole('log').getByText(replyStart)).toBeVisible()
  await expect(input).toBeDisabled()
  await expectNoA11yViolations(page)
  const resumed = page.waitForRequest((request) => request.method() === 'GET' && request.url().endsWith('/dialogue-error/stream'))
  await page.getByRole('button', { name: '重試' }).click()
  await resumed
  await expect(page.getByRole('log').getByText(replyEnd, { exact: false })).toBeVisible()
  await expect(page.getByRole('log').getByText('我想重新檢視這個原則')).toHaveCount(1)
  await expect(page.getByRole('alert').filter({ hasText: '回覆中斷' })).toHaveCount(0)
  await expect(input).toBeEnabled()
})

test('a long title and transcript fit, and a new reply does not steal scroll', async ({ page }) => {
  await page.goto('/conversations/dialogue-long?manual-stream')
  await expect(page.getByRole('heading', { level: 1, name: /合成主題/ })).toBeVisible()
  const log = page.getByRole('log')
  await log.evaluate((element) => { element.scrollTop = element.scrollHeight })
  await sendWithKeyboard(page, '這是一段用來驗證窄版長文字折行的合成訊息。'.repeat(12))
  await expect(log.getByText('正在想下一個問題')).toBeVisible()
  await log.focus()
  await page.keyboard.press('Home')
  await expect.poll(() => log.evaluate((element) => element.scrollTop)).toBe(0)
  await advance(page, 'first')
  const newReply = page.getByRole('button', { name: '新回覆' })
  await expect(newReply).toBeVisible()
  expect(await log.evaluate((element) => element.scrollTop)).toBe(0)
  await newReply.click()
  await expect(log).toBeFocused()
  await expect(newReply).toHaveCount(0)
  await advance(page, 'finish')
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(await page.evaluate(() => innerWidth))
})

test('loading, empty and read error have separate accessible states', async ({ page }) => {
  await page.goto('/conversations/dialogue-loading')
  await expect(page.getByRole('status').filter({ hasText: '載入中' })).toBeVisible()
  await expect(page.locator('[aria-busy="true"] .vedute-skeleton').first()).toBeVisible()
  await expect(page.getByRole('log')).toBeVisible()
  await page.goto('/conversations/dialogue-empty')
  await expect(page.getByRole('log').getByText('說說你對這個題目的第一個想法吧。')).toBeVisible()
  await expect(page.getByRole('textbox', { name: '訊息輸入' })).toBeEnabled()
  await page.goto('/conversations/dialogue-read-error')
  await expect(page.getByRole('alert').filter({ hasText: '系統發生錯誤' })).toBeVisible()
  await expect(page.getByRole('button', { name: '重試' })).toBeEnabled()
  await expectNoA11yViolations(page)
})

for (const [lang, topic, awaiting, inputLabel] of [
  ['en', 'The trolley problem', 'Awaiting your answer', 'Message input'],
  ['es', 'El dilema del tranvía', 'Pendiente de respuesta', 'Escribir mensaje'],
] as const) {
  test(`dialogue labels follow ${lang}`, async ({ page }) => {
    await page.goto(`/conversations/dialogue-${lang}`)
    await expect(page.getByRole('heading', { name: topic })).toBeVisible()
    await expect(page.getByRole('log').getByText(awaiting)).toBeVisible()
    await expect(page.getByRole('textbox', { name: inputLabel })).toBeEnabled()
  })
}
