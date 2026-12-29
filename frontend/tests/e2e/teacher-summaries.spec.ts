import type { Page } from '@playwright/test'
import { LONG_EMAIL, LONG_NAME, ROSTER_ROOM, ROSTER_STUDENT, ROSTER_TITLE } from '../../src/test/e2e-classroom-roster-data'
import { TRANSCRIPT_ID, TRANSCRIPT_SCENARIO, TRANSCRIPT_TITLE } from '../../src/test/e2e-transcript-data'
import { expect, expectNoA11yViolations, expectScreenshot, test } from './fixtures'

const list = '/teacher/summaries'
const detail = `/teacher/classrooms/${ROSTER_ROOM}/students/${ROSTER_STUDENT}`

async function open(page: Page, scenario = 'summaries', lang = 'zh-TW') {
  await page.evaluate(({ key, scenario, lang }) => {
    sessionStorage.setItem(key, scenario)
    sessionStorage.setItem('e2e-transcript-locale', lang)
  }, { key: TRANSCRIPT_SCENARIO, scenario, lang })
  await page.goto(list)
}

async function checkLayout(page: Page) {
  await page.evaluate(() => document.fonts.ready)
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true)
  await expectNoA11yViolations(page)
}

test('teacher can read the summary and navigate with the keyboard', async ({ page, loginAs }) => {
  await loginAs('teacher')
  await open(page)
  const main = page.getByRole('main')
  const student = main.getByRole('link', { name: LONG_NAME })
  await expect(student).toHaveAttribute('href', detail)
  await expect(main.getByText('41147001')).toBeVisible()
  await expect(main.getByText('合成最終主張')).toBeVisible()
  await expect(main.getByText('合成理由：規則可能被不同方式理解。')).toBeVisible()
  for (const action of [student, main.getByRole('button', { name: '搜尋', exact: true }), main.getByRole('link', { name: '查看完整對話' })]) {
    const box = await action.boundingBox()
    expect(Math.min(box!.width, box!.height)).toBeGreaterThanOrEqual(44)
  }
  const email = main.getByText(LONG_EMAIL, { exact: true })
  expect((await student.boundingBox())!.x).toBeCloseTo((await email.boundingBox())!.x, 0)
  await checkLayout(page)
  const mobile = page.viewportSize()!.width < 768
  await expectScreenshot(page, 'teacher-summaries.png', { fullPage: !mobile })
  if (mobile) {
    // 手機固定導覽列會蓋住整頁截圖中的部分內容，分別驗證頁首與捲動後的卡片。
    await page.evaluate(() => window.scrollTo(0, document.documentElement.scrollHeight))
    await expect(main.getByRole('link', { name: '查看完整對話' })).toBeInViewport({ ratio: 1 })
    await expectScreenshot(page, 'teacher-summaries-scroll.png', { fullPage: false })
  }
  await student.press('Enter')
  await expect(page).toHaveURL(detail)
  await expect(main.getByRole('heading', { name: '學習總結', exact: true })).toBeVisible()
  const full = main.getByRole('link', { name: '查看完整對話' })
  await expect(full).toHaveAttribute('href', `/teacher/classrooms/${ROSTER_ROOM}/conversations/${TRANSCRIPT_ID}`)
  await checkLayout(page)
  await expectScreenshot(page, 'teacher-summary-detail.png')
  await main.getByRole('link', { name: '返回學生總結' }).press('Enter')
  await expect(page).toHaveURL(list)
  await expect(student).toBeVisible()
})

test('teacher combines both filters with search and clears the empty result', async ({ page, loginAs }) => {
  await loginAs('teacher')
  await open(page)
  const main = page.getByRole('main')
  for (const [label, name] of [['教室', ROSTER_TITLE], ['題目', TRANSCRIPT_TITLE]] as const) {
    const select = main.getByRole('combobox', { name: label })
    await expect(select).toBeVisible()
    expect((await select.boundingBox())!.height).toBeGreaterThanOrEqual(44)
    await select.press('Enter')
    await page.getByRole('option', { name, exact: true }).click()
  }
  const search = main.getByLabel('搜尋學生或題目')
  await search.fill('沒有這位學生')
  const request = page.waitForRequest(req => new URL(req.url()).searchParams.has('q'))
  await search.press('Enter')
  const params = new URL((await request).url()).searchParams
  expect(params.get('classroom_id')).toBe(ROSTER_ROOM)
  expect(params.get('topic')).toBe(TRANSCRIPT_TITLE)
  expect(params.get('q')).toBe('沒有這位學生')
  await expect(main.getByText('沒有符合的總結。')).toBeVisible()
  await checkLayout(page)
  await main.getByRole('button', { name: '清除條件' }).press('Enter')
  await expect(search).toHaveValue('')
  await expect(main.getByRole('link', { name: LONG_NAME })).toBeVisible()
})

test('empty list and failed reads remain accessible and retryable', async ({ page, loginAs }) => {
  await loginAs('teacher')
  await open(page, 'summaries-empty')
  await expect(page.getByText('還沒有學生完成對話。')).toBeVisible()
  await checkLayout(page)
  await open(page, 'summaries-error')
  const alert = page.getByRole('alert').filter({ hasText: 'e2e-summaries' })
  const retry = alert.getByRole('button', { name: '重試' })
  await expect(retry).toBeVisible()
  await checkLayout(page)
  await page.evaluate(() => sessionStorage.setItem('e2e-summary-retry', 'ready'))
  await retry.press('Enter')
  await expect(page.getByText('合成最終主張')).toBeVisible()
  await expect(alert).toHaveCount(0)
})

for (const [lang, heading] of [['en', 'Learning summary'], ['es', 'Resumen de aprendizaje']] as const) {
  test(`long summary labels fit in ${lang}`, async ({ page, loginAs }) => {
    await loginAs('teacher')
    await open(page, 'summaries', lang)
    await page.getByRole('link', { name: LONG_NAME }).click()
    await expect(page.getByRole('heading', { name: heading, exact: true })).toBeVisible()
    await checkLayout(page)
  })
}

test('administrator sees only masked contents on the student detail page', async ({ page, loginAs }) => {
  await loginAs('admin')
  await page.evaluate(key => sessionStorage.setItem(key, 'summaries'), TRANSCRIPT_SCENARIO)
  await page.goto(detail.replace('/teacher/', '/admin/'))
  await expect(page.getByText('message', { exact: true })).toHaveCount(3)
  await expect(page.getByText(/合成主張|合成理由|合成最終主張/u)).toHaveCount(0)
  await checkLayout(page)
})

for (const brand of ['Google Chrome', 'Microsoft Edge']) {
  test(`teacher switches between translated and original summaries in ${brand}`, async ({ page, loginAs }) => {
    await loginAs('teacher')
    await open(page, 'summaries', 'en')
    const main = page.getByRole('main')
    const claim = main.getByText('合成最終主張', { exact: true })
    await expect(claim).toBeVisible()
    await page.evaluate(browser => {
      Object.defineProperty(navigator, 'userAgentData', { value: { brands: [{ brand: browser }] } })
      const translations = new Map([
        ['合成最終主張', 'Fairness requires taking differences into account.'],
        ['合成主張：先了解不同情境。', 'Consider each situation first.'],
        ['合成理由：規則可能被不同方式理解。', 'People may interpret the same rule differently.'],
      ])
      Object.defineProperty(window, 'Translator', { value: {
        availability: async () => 'available',
        create: async () => ({ translate: async (text: string) => translations.get(text) ?? '' }),
      } })
    }, brand)
    await main.getByRole('button', { name: 'Translate to English' }).click()
    await expect(main.getByText('Consider each situation first.')).toBeVisible()
    await expect(main.getByText('People may interpret the same rule differently.')).toBeVisible()
    const translated = main.getByText('Fairness requires taking differences into account.')
    const original = main.getByText('Original', { exact: true })
    if (brand === 'Google Chrome') {
      await expect(translated).toBeVisible()
      await expect(original).toHaveCount(0)
    } else {
      await expect(original).toBeVisible()
      await expect(main.getByText('合成最終主張')).toBeVisible()
      await expect(translated).toHaveCount(0)
    }
    await checkLayout(page)
    const card = main.getByRole('listitem').filter({ hasText: 'Consider each situation first.' })
    await card.evaluate(element => element.scrollIntoView({ block: 'center', behavior: 'instant' }))
    await card.screenshot({ path: test.info().outputPath('summary-card.png') })
    await main.getByRole('button', { name: 'Show original' }).click()
    await expect(claim).toBeVisible()
    await expect(original).toHaveCount(0)
    await expect(main.getByText('合成主張：先了解不同情境。')).toBeVisible()
  })
}
