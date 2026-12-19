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
  await expect(page.getByRole('button', { name: '語音輸入' })).toBeFocused()
  await expect(page.getByRole('button', { name: '語音輸入' })).toHaveAttribute('aria-pressed', 'false')
  // 預設文字模式：輸入框空白時，送出鈕的位置是「切換到語音對話」；沒有頁籤（#1025）
  await expect(page.getByRole('tablist')).toHaveCount(0)
  await expect(page.getByRole('button', { name: '送出' })).toHaveCount(0)
  await page.keyboard.press('Tab')
  await expect(page.getByRole('button', { name: '切換到語音對話' })).toBeFocused()
  await expect(page.getByText('教師可以看到你在活動中的對話內容與學習總結；個人練習不會被看到。')).toHaveCount(0)
  for (const button of [page.getByRole('button', { name: '語音輸入' }), page.getByRole('button', { name: '切換到語音對話' }), page.getByRole('button', { name: '結束討論' }), page.getByRole('button', { name: '隱私說明' }), page.getByRole('button', { name: '更多操作' })]) {
    const box = await button.boundingBox()
    expect(box?.width ?? 0).toBeGreaterThanOrEqual(44)
    expect(box?.height ?? 0).toBeGreaterThanOrEqual(44)
  }
  await page.getByRole('button', { name: '切換到語音對話' }).blur()
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'conversation.png')
})

/**
 * 單行時字形離框上下緣的距離：textarea 裡的字無法用 Range 量，改用 CSS 的半行距與字型度量算出字形位置。
 * frame 是看得到的外框；沒有外框時用輸入框本身，底部扣掉底線。
 */
function glyphGaps(page: Page, text: string, frameSelector?: string) {
  return page.getByRole('textbox', { name: '訊息輸入' }).evaluate(async (element, [sample, selector]) => {
    await document.fonts.ready
    const style = getComputedStyle(element)
    const context = document.createElement('canvas').getContext('2d')!
    context.font = style.font
    const metrics = context.measureText(sample)
    const box = element.getBoundingClientRect()
    const contentTop = box.top + parseFloat(style.paddingTop) + parseFloat(style.borderTopWidth)
    const baseline = contentTop + (parseFloat(style.lineHeight) - metrics.fontBoundingBoxAscent - metrics.fontBoundingBoxDescent) / 2
      + metrics.fontBoundingBoxAscent
    const frame = selector ? element.closest(selector)!.getBoundingClientRect() : box
    const rule = selector ? 0 : parseFloat(style.getPropertyValue('--vedute-field-rule'))
    return {
      top: baseline - metrics.actualBoundingBoxAscent - frame.top,
      bottom: frame.bottom - rule - (baseline + metrics.actualBoundingBoxDescent),
    }
  }, [text, frameSelector] as const)
}

async function expectCentered(page: Page, frameSelector?: string) {
  const input = page.getByRole('textbox', { name: '訊息輸入' })
  for (const text of ['輸入你的想法…', '我認為應該扳動拉桿']) {
    await input.fill(text === '輸入你的想法…' ? '' : text)
    const { top, bottom } = await glyphGaps(page, text, frameSelector)
    expect(Math.abs(top - bottom), `top ${top}, bottom ${bottom}`).toBeLessThanOrEqual(2)
  }
  const single = (await input.boundingBox())!.height
  await input.fill('第一行\n第二行\n第三行')
  expect((await input.boundingBox())!.height).toBeGreaterThan(single)
  await input.fill('')
}

test('a single line sits in the vertical middle of the message input', async ({ page }) => {
  await page.goto('/conversations/dialogue-normal')
  await expectCentered(page)
})

test('the input area is a single row in text and voice mode (#1025)', async ({ page }, testInfo) => {
  // 語音對話需要瀏覽器語音辨識：放一個不會結束的假辨識器
  await page.addInitScript(() => {
    class FakeRecognition extends EventTarget {
      lang = ''
      continuous = false
      interimResults = false
      onstart: (() => void) | null = null
      start() { setTimeout(() => this.onstart?.(), 0) }
      stop() {}
      abort() {}
    }
    Object.assign(window, { SpeechRecognition: FakeRecognition, webkitSpeechRecognition: FakeRecognition })
  })
  await page.goto('/conversations/dialogue-normal')
  const area = page.getByTestId('composer-area')
  await expect(page.getByRole('textbox', { name: '訊息輸入' })).toBeVisible()
  const limit = testInfo.project.name === 'desktop' ? Number.POSITIVE_INFINITY : 64
  const text = (await area.boundingBox())!
  expect(text.height).toBeLessThanOrEqual(limit)
  await page.getByRole('button', { name: '切換到語音對話' }).click()
  await expect(page.getByTestId('voice-row')).toBeVisible()
  const voice = (await area.boundingBox())!
  expect(voice.height).toBeLessThanOrEqual(limit)
  for (const name of ['語音設定', '切換到文字']) {
    const box = (await page.getByRole('button', { name }).boundingBox())!
    expect(box.width).toBeGreaterThanOrEqual(44)
    expect(box.height).toBeGreaterThanOrEqual(44)
  }
  console.log(`[${testInfo.project.name}] composer height: text ${text.height}px, voice ${voice.height}px`)
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'conversation-voice.png')
  await page.getByRole('button', { name: '語音設定' }).click()
  await expect(page.getByRole('button', { name: /^自動送出/ })).toBeVisible()
  // 小卡比照「更多」選單的紙條與列；內容離內側版痕線至少 12px，字不貼邊（#1025）
  const gaps = await page.locator('.vedute-menu-content').evaluate((card) => {
    const frame = card.getBoundingClientRect()
    const inset = 2 + 1 // ::before inset-0.5 加 1px 線
    const items = [...card.querySelectorAll('.vedute-menu-item > span:not(.sr-only), li svg')].map((el) => el.getBoundingClientRect())
    return {
      left: Math.min(...items.map((r) => r.left - frame.left - inset)),
      right: Math.min(...items.map((r) => frame.right - inset - r.right)),
      top: Math.min(...items.map((r) => r.top - frame.top - inset)),
      bottom: Math.min(...items.map((r) => frame.bottom - inset - r.bottom)),
    }
  })
  console.log(`[${testInfo.project.name}] popover gaps`, gaps)
  for (const gap of Object.values(gaps)) expect(gap).toBeGreaterThanOrEqual(12)
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'conversation-voice-settings.png')
  // 點自動送出：小卡從右側滑入換成開／關
  await page.getByRole('button', { name: /^自動送出/ }).click()
  await expect(page.getByRole('radio', { name: '開' })).toHaveAttribute('aria-checked', 'true')
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'conversation-voice-auto-send.png')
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
