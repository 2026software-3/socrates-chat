import type { Locator } from '@playwright/test'
import { expect, expectNoA11yViolations, expectScreenshot, test } from './fixtures'

/** 頁面一捲動，說明卡就會收起；先捲到位、等捲動事件送完再點。 */
async function openInfo(info: Locator) {
  await info.evaluate((el) => new Promise<void>((done) => {
    el.scrollIntoView({ block: 'center', behavior: 'instant' })
    requestAnimationFrame(() => requestAnimationFrame(() => done()))
  }))
  await info.click()
}

for (const count of [0, 1, 2, 3, 9]) {
  test(`exploration with ${count} actual axes`, async ({ page, loginAs }) => {
    await loginAs('student')
    const loaded = page.waitForResponse((response) => new URL(response.url()).pathname === `/api/conversations/explore-${count}` && response.ok())
    await page.goto(`/conversations/explore-${count}`)
    await loaded
    const chart = page.getByTestId('exploration-view')
    await expect(chart).toBeVisible()
    await expect(chart.getByTestId('exploration-axis')).toHaveCount(count)
    await expect(page.getByTestId('exploration-radar')).toHaveCount(count === 3 ? 1 : 0)
    await expect(chart.getByText('探索成果', { exact: true })).toBeVisible()
    await expect(chart.getByText('完整主張與理由 1', { exact: true })).toHaveCount(count ? 1 : 0)
    await expect(chart.getByText('還可以想想：這個理由適用於哪些情況？', { exact: true })).toHaveCount(count ? 1 : 0)
    await expect(chart.getByText(/債務|實驗預覽|既有對話規則/)).toHaveCount(0)
    await page.getByRole('log').focus()
    await expect(page.getByRole('log')).toBeFocused()
    await expectNoA11yViolations(page)
    await page.evaluate(() => window.scrollTo(0, 0))
    await expectScreenshot(page, `exploration-${count}.png`)
  })
}

test('explanations stay behind the info icon', async ({ page, loginAs }) => {
  await loginAs('student')
  await page.goto('/conversations/explore-noted')
  const chart = page.getByTestId('exploration-view')
  await expect(chart.getByTestId('exploration-axis').first()).toHaveText('不可以讓 AI 直接生成完整答案: 185')
  await expect(chart.getByTestId('exploration-superseded')).toHaveText(['已修正'])
  await expect(chart.getByText(/分數上限|沒有涵蓋|改採其他立場/)).toHaveCount(0)
  const info = chart.getByRole('button', { name: '說明', exact: true })
  const box = (await info.boundingBox())!
  expect(Math.min(box.width, box.height)).toBeGreaterThanOrEqual(44)
  await openInfo(info)
  const tooltip = page.getByRole('tooltip')
  await expect(tooltip).toContainText('圖表畫到 185 分，這不是分數上限。')
  await expect(tooltip).toContainText('這份成果可能沒有涵蓋整場對話。')
  await expect(tooltip).toContainText('標示「已修正」的論點，是你後來改採其他立場，保留作紀錄。')
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'exploration-info.png')
  await page.keyboard.press('Escape')
  await expect(tooltip).toHaveCount(0)
  await info.blur()
  await info.focus()
  await expect(tooltip).toHaveCount(1)
})

test('a claim replaces a label that is only an internal identifier', async ({ page, loginAs }) => {
  await loginAs('student')
  await page.goto('/conversations/explore-identifier')
  const chart = page.getByTestId('exploration-view')
  await expect(chart.getByTestId('exploration-axis')).toHaveText([
    '就算選擇受到過去影響，人仍然要為自己的決定負責: 40 / 100',
    '能不能負責，要看當時有沒有別的選擇: 10 / 100',
    /^合成核心論點3: 20 \/ 100/,
  ])
  await expect(chart.getByText(/[a-z]_[a-z]/)).toHaveCount(0)
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true)
  await expectNoA11yViolations(page)
})

for (const [lang, name] of [['zh-TW', '說明'], ['en', 'Info'], ['es', 'Información']] as const) {
  test(`exploration info fits a 320px screen in ${lang}`, async ({ page, loginAs }) => {
    await page.setViewportSize({ width: 320, height: 640 })
    await loginAs('student')
    await page.goto(`/conversations/explore-${lang === 'zh-TW' ? 'noted' : lang}`)
    await openInfo(page.getByTestId('exploration-view').getByRole('button', { name, exact: true }))
    const card = page.locator('.vedute-info-hint-content')
    await expect(card).toBeVisible()
    const box = (await card.boundingBox())!
    expect(box.x).toBeGreaterThanOrEqual(0)
    expect(box.x + box.width).toBeLessThanOrEqual(320)
    expect(box.y).toBeGreaterThanOrEqual(0)
    expect(box.y + box.height).toBeLessThanOrEqual(640)
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true)
    await expectNoA11yViolations(page)
  })
}

test('exploration load failure can be retried', async ({ page, loginAs }) => {
  await loginAs('student')
  const loaded = page.waitForResponse((response) => new URL(response.url()).pathname === '/api/conversations/explore-error' && response.ok())
  await page.goto('/conversations/explore-error')
  await loaded
  const retry = page.getByRole('button', { name: '重試', exact: true })
  await expect(retry).toBeVisible()
  await expectNoA11yViolations(page)
  await page.evaluate(() => window.scrollTo(0, 0))
  await expectScreenshot(page, 'exploration-error.png')
  await retry.click()
  await expect(page.getByTestId('exploration-radar')).toBeVisible()
  await expect(page.getByTestId('exploration-axis')).toHaveCount(3)
  await expectNoA11yViolations(page)
})
