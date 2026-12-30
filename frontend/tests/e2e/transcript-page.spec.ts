import type { Locator, Page } from '@playwright/test'
import { LONG_NAME, ROSTER_ROOM, ROSTER_STUDENT } from '../../src/test/e2e-classroom-roster-data'
import {
  TRANSCRIPT_ID, TRANSCRIPT_MESSAGES, TRANSCRIPT_SCENARIO, TRANSCRIPT_TITLE,
} from '../../src/test/e2e-transcript-data'
import { expect, expectNoA11yViolations, expectScreenshot, test } from './fixtures'

const classroom = `/teacher/classrooms/${ROSTER_ROOM}`
const student = `${classroom}/students/${ROSTER_STUDENT}`
const transcript = `${classroom}/conversations/${TRANSCRIPT_ID}`
const apiPath = `/api/summaries/${TRANSCRIPT_ID}/messages`
// Figma E23：標題「學生｜活動」的學生名稱連回學生頁
const studentReturn = (page: Page) => page.getByRole('main').getByRole('heading', { level: 1 }).getByRole('link', { name: LONG_NAME })
const messages = (page: Page) => page.getByRole('list', { name: '對話原文' })
const bodies = (list: Locator) => list.getByRole('listitem').locator('.vedute-dialogue-text > p')

async function open(page: Page, path = transcript, scenario = 'transcript') {
  await page.evaluate(({ key, value }) => sessionStorage.setItem(key, value), { key: TRANSCRIPT_SCENARIO, value: scenario })
  await page.goto(path)
}

async function expect44(target: Locator) {
  await expect(target).toBeVisible()
  const bounds = await target.boundingBox()
  expect(bounds?.width).toBeGreaterThanOrEqual(44)
  expect(bounds?.height).toBeGreaterThanOrEqual(44)
}

async function expectWrap(target: Locator) {
  const metrics = await target.evaluate((element) => {
    const range = document.createRange()
    range.selectNodeContents(element)
    return {
      lines: new Set(Array.from(range.getClientRects(), (rect) => rect.top)).size,
      overflow: element.scrollWidth - element.clientWidth,
    }
  })
  expect(metrics.lines).toBeGreaterThan(1)
  expect(metrics.overflow).toBeLessThanOrEqual(0)
}

for (const [lang, title] of [['zh-TW', '對話原文'], ['en', 'Transcript'], ['es', 'Transcripción']] as const) {
  test(`transcript separates labels and aligns message bodies in ${lang}`, async ({ page, loginAs }) => {
    await loginAs('teacher')
    await page.evaluate(value => sessionStorage.setItem('e2e-transcript-locale', value), lang)
    await open(page, transcript, 'alignment')
    const rounds = { 'zh-TW': '回合：1', en: 'Turns: 1', es: 'Turno: 1' }
    await expect(page.getByText(rounds[lang], { exact: true })).toBeVisible()
    const list = page.getByRole('list', { name: title })
    const entries = list.getByRole('listitem')
    await expect(entries).toHaveCount(4)
    await page.evaluate(() => document.fonts.ready)
    for (const [index, text] of ['你同意嗎？', '我同意。', '為什麼？', '我同意。\n但理由不同。'].entries()) {
      const item = entries.nth(index)
      const student = index % 2 === 1
      const body = item.getByText(text, { exact: index < 3 })
      const metrics = await body.evaluate(el => {
        const surface = el.parentElement!
        const label = el.previousElementSibling ?? surface.previousElementSibling!
        const row = el.closest('li')!.getBoundingClientRect()
        const box = surface.getBoundingClientRect()
        const range = document.createRange()
        range.selectNodeContents(el)
        const lines = [...range.getClientRects()].filter(r => r.width > 0)
        const starts = lines.map(r => r.left)
        return {
          left: box.left - row.left, right: row.right - box.right,
          width: box.width, limit: Math.min(560, row.width * 0.84),
          separate: label.getBoundingClientRect().bottom <= box.top && !surface.contains(label),
          align: getComputedStyle(el).textAlign,
          background: getComputedStyle(surface).backgroundColor,
          overflow: surface.scrollWidth - surface.clientWidth,
          lines: lines.length, offset: Math.max(...starts) - Math.min(...starts),
        }
      })
      expect.soft(student ? metrics.right : metrics.left).toBeCloseTo(0, 0)
      expect.soft(metrics.width).toBeLessThanOrEqual(metrics.limit + 1)
      expect.soft(metrics.separate).toBe(true)
      expect.soft(metrics.align).toMatch(/^(left|start)$/)
      expect.soft(metrics.background).not.toBe('rgba(0, 0, 0, 0)')
      expect.soft(metrics.overflow).toBeLessThanOrEqual(0)
      expect.soft(metrics.offset).toBeLessThan(1)
      if (index < 3) {
        expect.soft(metrics.lines).toBe(1)
        expect.soft(metrics.width).toBeLessThan(metrics.limit)
      }
      else expect.soft(metrics.lines).toBeGreaterThan(3)
    }
    const summary = page.getByRole('region', { name: { 'zh-TW': '對話摘要', en: 'Conversation summary', es: 'Resumen de la conversación' }[lang] })
    await expect(summary).toContainText('合成最終主張')
    await expect(page.getByText('合成理由：規則可能被不同方式理解。')).toBeVisible()
    await expect(list.getByRole('button')).toHaveCount(0)
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true)
    await expectNoA11yViolations(page)
  })
}

test('teacher transcript stays readable, keyboard-accessible and read-only at every width', async ({ page, loginAs }, info) => {
  await loginAs('teacher')
  await open(page)
  const content = page.getByRole('main')
  await expect(content.getByRole('heading', { level: 1 })).toContainText(TRANSCRIPT_TITLE)
  await expect(page.getByRole('banner')).toContainText('對話原文')
  await expect(content.getByText('結束於 2026 年 11 月 1 日')).toBeVisible()
  await expect(content.getByRole('heading', { level: 1 }).getByRole('button', { name: '唯讀', exact: true })).toBeVisible()
  const list = messages(page)
  const entries = list.getByRole('listitem')
  await expect(entries).toHaveCount(TRANSCRIPT_MESSAGES.length)
  const texts = bodies(list)
  expect(await texts.allTextContents()).toEqual([...TRANSCRIPT_MESSAGES])
  for (let index = 0; index < TRANSCRIPT_MESSAGES.length; index += 1) {
    await expect(entries.nth(index).getByText(index % 2 ? LONG_NAME : '蘇格拉底', { exact: true })).toBeVisible()
  }
  await expect(list.getByText(/／|^文字$|語音轉文字/u)).toHaveCount(0)
  const ai = await entries.first().locator(':scope > div').boundingBox()
  const studentMessage = await entries.nth(1).locator(':scope > div').boundingBox()
  const row = await entries.first().boundingBox()
  expect(ai?.x).toBe(row?.x)
  expect(studentMessage!.x).toBeGreaterThan(row!.x)
  expect(studentMessage!.x + studentMessage!.width).toBeCloseTo(row!.x + row!.width, 0)
  await expect(texts.nth(1)).toHaveCSS('white-space', 'pre-wrap')
  await expectWrap(texts.nth(1))
  if (info.project.name === 'mobile') await expectWrap(entries.nth(1).getByText(LONG_NAME, { exact: true }))
  expect(await page.locator('html').evaluate((element) => element.scrollWidth - element.clientWidth)).toBeLessThanOrEqual(0)
  expect(await list.evaluate((element) => element.scrollWidth - element.clientWidth)).toBeLessThanOrEqual(0)

  await expect(content.getByRole('textbox')).toHaveCount(0)
  for (const role of ['button', 'link'] as const) {
    await expect(content.getByRole(role, { name: /傳送|送出|編輯|刪除|錄音|結束對話/u })).toHaveCount(0)
  }
  const back = page.getByRole('banner').getByRole('link', { name: '返回教室' })
  const crumb = studentReturn(page)
  await expect(back).toHaveAttribute('href', classroom)
  for (const target of [back, crumb]) await expect44(target)
  await crumb.press('Shift+Tab')
  await page.keyboard.press('Tab')
  await expect(crumb).toBeFocused()
  await expect(crumb).toHaveCSS('outline-style', 'solid')
  await expect(content.getByRole('region', { name: '對話摘要' })).toContainText('合成最終主張')
  await expect(content.getByRole('region', { name: '思考脈絡' })).toContainText('合成理由')
  await expectNoA11yViolations(page)
  await page.mouse.move(0, 0)
  await crumb.evaluate((element) => { element.blur(); window.scrollTo(0, 0) })
  await expectScreenshot(page, 'transcript.png')

  if (info.project.name === 'mobile') {
    // The transcript uses the focus shell. Verify the final message can be reached without a work-area dock.
    await expect(page.getByRole('navigation', { name: '主要區域' })).toHaveCount(0)
    await texts.last().scrollIntoViewIfNeeded()
    await expect(texts.last()).toBeInViewport({ ratio: 1 })
    expect(await page.evaluate(() => window.scrollY)).toBeGreaterThan(0)
    await expect(back).toBeInViewport()
  }
})

test('teachers can explore saved trees and return to the transcript', async ({ page, loginAs }) => {
  await loginAs('teacher')
  await open(page)
  const link = page.getByRole('link', { name: '查看邏輯樹' })
  await link.click()
  const list = page.getByRole('button', { name: '改看清單' })
  await expect(list).toBeVisible()
  await expect(page.locator('button[data-card]').first()).toBeVisible()
  await page.mouse.move(0, 0)
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'teacher-tree.png')
  await list.click()
  await page.getByText('公平需要考量個別差異', { exact: true }).click()
  await expect(page.getByText('學生在第 2 回合說')).toBeVisible()
  await expect(page.getByRole('link', { name: /回到第/ })).toHaveCount(0)
  await page.getByRole('link', { name: '返回對話原文' }).click()
  await expect(page).toHaveURL(transcript)
  await open(page, transcript, 'tree-missing')
  await link.click()
  await expect(page.getByText('學生尚未產生邏輯樹。')).toBeVisible()
})

test.describe('transcript flows independent of viewport', () => {
  test.skip(({ viewport }) => viewport?.width !== 1440, 'Functional flows use the desktop project')

  test('follows the existing summary entry, reloads the deep link and returns through the student roster', async ({ page, loginAs }) => {
    await loginAs('teacher')
    await open(page, student)
    const link = page.getByRole('link', { name: '查看完整對話' })
    await expect(link).toHaveAttribute('href', transcript)
    const requested = page.waitForRequest((request) => {
      const url = new URL(request.url())
      return url.pathname === apiPath && url.searchParams.get('language') === 'zh-TW'
    })
    await link.click()
    await requested
    await expect(page).toHaveURL(transcript)
    await expect(messages(page).getByRole('listitem')).toHaveCount(TRANSCRIPT_MESSAGES.length)
    await page.reload()
    await expect(messages(page).getByRole('listitem')).toHaveCount(TRANSCRIPT_MESSAGES.length)
    await studentReturn(page).press('Enter')
    await expect(page).toHaveURL(student)
    await expect(link).toBeVisible()
    await page.getByRole('navigation', { name: 'breadcrumb' }).getByRole('link', { name: '學生名單' }).click()
    await expect(page).toHaveURL(`${classroom}/students`)
    await expect(page.getByRole('tab', { name: '學生名單', selected: true })).toBeVisible()
  })

  test('keeps every administrator message masked', async ({ page, loginAs }) => {
    await loginAs('admin')
    await open(page, transcript.replace('/teacher/', '/admin/'))
    await expect(page.getByRole('link', { name: '查看邏輯樹' })).toHaveCount(0)
    await expect(messages(page).getByText('message', { exact: true })).toHaveCount(TRANSCRIPT_MESSAGES.length)
    expect(await bodies(messages(page)).allTextContents()).toEqual(TRANSCRIPT_MESSAGES.map(() => 'message'))
    await expect(page.getByRole('main').getByText('message', { exact: true })).toHaveCount(TRANSCRIPT_MESSAGES.length + 3)
    await expect(page.getByText(/合成主張|合成最終主張|合成理由/u)).toHaveCount(0)
    await expect(studentReturn(page)).toHaveAttribute('href', student.replace('/teacher/', '/admin/'))
  })

  test('retries insights without reloading the transcript and omits absent claims', async ({ page, loginAs }) => {
    await loginAs('teacher')
    const reads: string[] = []
    page.on('request', request => {
      if (new URL(request.url()).pathname === apiPath) reads.push(request.url())
    })
    await open(page, transcript, 'insights-retry')
    const alert = page.getByRole('alert').filter({ hasText: 'e2e-insights' })
    const retry = alert.getByRole('button', { name: '重試' })
    await expect44(retry)
    await expect(messages(page)).toBeVisible()
    const count = reads.length
    await page.evaluate(() => sessionStorage.setItem('e2e-insights-retry', 'yes'))
    await retry.press('Enter')
    await expect(page.getByText('最終主張', { exact: true })).toBeVisible()
    expect(reads).toHaveLength(count)
    await open(page, transcript, 'legacy')
    await expect(page.getByText('主要立場', { exact: true })).toBeVisible()
    await expect(page.getByText('最終主張', { exact: true })).toHaveCount(0)
    await expectNoA11yViolations(page)
  })

  test('rejects student access to both staff routes before requesting a transcript', async ({ page, loginAs }) => {
    await loginAs('student')
    const requests: string[] = []
    page.on('request', (request) => {
      const path = new URL(request.url()).pathname
      if (path === apiPath || path === `/api/summaries/${TRANSCRIPT_ID}/insights`) requests.push(request.url())
    })
    for (const path of [transcript, transcript.replace('/teacher/', '/admin/')]) {
      await open(page, path)
      await expect(page.getByRole('heading', { name: '你沒有權限執行這個操作。' })).toBeVisible()
      await expect(messages(page)).toHaveCount(0)
    }
    expect(requests).toEqual([])
  })

  test('shows a skeleton, retries the same request and preserves navigation when empty', async ({ page, loginAs }) => {
    await loginAs('teacher')
    const reads: string[] = []
    page.on('request', (request) => {
      const url = new URL(request.url())
      if (url.pathname === apiPath) reads.push(url.pathname + url.search)
    })
    await open(page, transcript, 'retry')
    await expect(page.locator('[aria-busy="true"] .vedute-skeleton').first()).toBeVisible()
    await page.evaluate(() => {
      sessionStorage.setItem('e2e-transcript-read', 'released')
      window.dispatchEvent(new Event('e2e-transcript-release'))
    })
    const alert = page.getByRole('alert').filter({ hasText: '系統發生錯誤' })
    const retry = alert.getByRole('button', { name: '重試' })
    await expect(alert).toHaveClass(/vedute-alert/)
    await expect(alert).toContainText('e2e-transcript')
    await expect44(retry)
    await retry.press('Shift+Tab')
    await page.keyboard.press('Tab')
    await expect(retry).toBeFocused()
    await expect(retry).toHaveCSS('outline-style', 'solid')
    await page.evaluate(() => sessionStorage.setItem('e2e-transcript-read', 'retry'))
    await retry.press('Enter')
    await expect(messages(page).getByRole('listitem')).toHaveCount(TRANSCRIPT_MESSAGES.length)
    expect(reads.length).toBeGreaterThanOrEqual(2)
    expect(new Set(reads)).toEqual(new Set([`${apiPath}?language=zh-TW`]))
    await open(page, transcript, 'empty')
    await expect(page.getByText('回合：0', { exact: true })).toBeVisible()
    await expect(page.getByText('這場對話沒有訊息。')).toBeVisible()
    await expect(page.getByRole('button', { name: '唯讀', exact: true })).toBeVisible()
    await expect(studentReturn(page)).toHaveAttribute('href', student)
  })
})
