import type { Locator, Page } from '@playwright/test'
import { LONG_FORM_QUESTIONS, LONG_TOPIC_TITLE, RELEASE_TOPIC_BANK_READ, TOPIC_BANK_RETRY_READY, TOPIC_BANK_SCENARIO, TOPIC_TITLES } from '../../src/test/e2e-topic-bank-data'
import { expect, expectNoA11yViolations, expectScreenshot, test } from './fixtures'

const path = (role: 'teacher' | 'admin') => `/${role}/topics`
const list = (page: Page) => page.getByRole('list', { name: '題目清單' })
const row = (page: Page, title: string) => list(page).getByRole('listitem').filter({ has: page.getByText(title, { exact: true }) })
const search = (page: Page) => page.getByRole('searchbox', { name: '搜尋題目' })
const status = (page: Page) => page.getByRole('combobox', { name: '題目狀態' })
const pagination = (page: Page) => page.getByRole('navigation', { name: '題目分頁' })
const more = (entry: Locator) => entry.getByRole('button', { name: /更多操作/ })

async function open(page: Page, role: 'teacher' | 'admin' = 'teacher', scenario = 'list') {
  await page.evaluate(([key, value]) => sessionStorage.setItem(key, value), [TOPIC_BANK_SCENARIO, scenario] as const)
  await page.goto(path(role))
}

async function expect44(control: Locator) {
  await expect(control).toBeVisible()
  // Measure the CSS layout box without the menu's animated transform.
  const size = await control.evaluate((element) => {
    const { width, height } = getComputedStyle(element)
    return { width: Number.parseFloat(width), height: Number.parseFloat(height) }
  })
  expect(size.width).toBeGreaterThanOrEqual(44)
  expect(size.height).toBeGreaterThanOrEqual(44)
}

async function selectStatus(page: Page, name: string) {
  await status(page).press('Enter')
  const option = page.getByRole('option', { name, exact: true })
  await expect44(option)
  await option.focus()
  await page.keyboard.press('Enter')
  await expect(status(page)).toHaveText(name)
}

for (const role of ['teacher', 'admin'] as const) {
  test(`${role} E41 layout, accessible controls and responsive screenshot`, async ({ page, loginAs }, info) => {
    await loginAs(role)
    await open(page, role)
    await expect(page).toHaveURL(path(role))
    await expect(page.getByRole('heading', { level: 1, name: '題目庫' })).toBeVisible()
    const rows = list(page).getByRole('listitem')
    await expect(rows).toHaveCount(10)
    await expect(rows.first().locator('[data-vedute-directory-row]')).toHaveAttribute('data-tone', 'topic')
    await expect(rows.nth(1).locator('[data-vedute-directory-row]')).toHaveAttribute('data-tone', 'inactive')
    await expect(rows.first().getByText('啟用', { exact: true })).toBeVisible()
    await expect(rows.nth(1).getByText('已停用', { exact: true })).toBeVisible()
    const stamp = rows.first().locator('[data-vedute-stamp]')
    await expect(stamp).toContainText('ΖΗΤ.')
    await expect(stamp).toHaveCSS('width', '64px')
    await expect(stamp).toHaveCSS('height', '64px')

    const title = row(page, LONG_TOPIC_TITLE).getByText(LONG_TOPIC_TITLE, { exact: true })
    const titleMetrics = await title.evaluate((element) => {
      const range = document.createRange()
      range.selectNodeContents(element)
      return {
        lines: new Set(Array.from(range.getClientRects(), (box) => box.top)).size,
        overflow: element.scrollWidth - element.clientWidth,
      }
    })
    expect(titleMetrics.lines).toBeGreaterThan(1)
    expect(titleMetrics.overflow).toBeLessThanOrEqual(0)
    const longRow = row(page, LONG_TOPIC_TITLE)
    const titleBounds = (await title.boundingBox())!
    for (const button of await longRow.getByRole('button').all()) {
      const bounds = (await button.boundingBox())!
      const overlaps = bounds.x < titleBounds.x + titleBounds.width && bounds.x + bounds.width > titleBounds.x &&
        bounds.y < titleBounds.y + titleBounds.height && bounds.y + bounds.height > titleBounds.y
      expect(overlaps).toBe(false)
    }
    expect(await page.locator('html').evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(0)

    const create = page.getByRole('button', { name: '+ 新增題目' })
    const pager = pagination(page)
    // 下拉的文字與箭頭不貼底線兩端
    await expect(status(page)).toHaveCSS('padding-left', '8px')
    await expect(status(page)).toHaveCSS('padding-right', '8px')
    for (const target of [create, search(page), status(page), ...await rows.first().getByRole('button').all(), ...await pager.getByRole('button').all()]) {
      await expect44(target)
    }
    if (info.project.name === 'mobile') {
      const searchBox = (await search(page).boundingBox())!
      const filterBox = (await status(page).boundingBox())!
      expect(filterBox.y).toBeGreaterThanOrEqual(searchBox.y + searchBox.height)
      await expect(page.getByText(/停用後.*已經開始的對話/)).toBeHidden()
    }

    const edit = rows.first().getByRole('button', { name: /編輯/ })
    await edit.press('Shift+Tab')
    await page.keyboard.press('Tab')
    await expect(edit).toBeFocused()
    await expect(edit).toHaveCSS('outline-style', 'solid')
    await page.keyboard.press('Tab')
    await page.keyboard.press('Tab')
    const menu = more(rows.first())
    await expect(menu).toBeFocused()
    await page.keyboard.press('Enter')
    const menuItem = page.getByRole('menuitem', { name: '預設書單' })
    await expect44(menuItem)
    await expect(menuItem).toBeFocused()
    await page.keyboard.press('ArrowDown')
    await expect(page.getByRole('menuitem', { name: '雷達維度' })).toBeFocused()
    await page.keyboard.press('Escape')
    await expect(menu).toBeFocused()

    await expectNoA11yViolations(page)
    await page.mouse.move(0, 0)
    await menu.evaluate((el) => { el.blur(); window.scrollTo(0, 0) })
    await expectScreenshot(page, `topic-bank-${role}.png`)

    if (info.project.name === 'mobile') {
      const bottomNav = page.getByRole('navigation', { name: '主要區域' })
      // Trial clicks check hit testing against the fixed navigation without changing any data.
      const controls = [...await rows.getByRole('button').all(), pager.getByRole('button', { name: '下一頁' })]
      for (const target of controls) {
        await target.evaluate((el) => el.scrollIntoView({ block: 'center' }))
        await target.click({ trial: true })
        const targetBox = (await target.boundingBox())!
        const dockBox = (await bottomNav.boundingBox())!
        expect(targetBox.y + targetBox.height).toBeLessThanOrEqual(dockBox.y)
      }
      expect(await page.evaluate(() => window.scrollY)).toBeGreaterThan(0)
    }
  })
}

/** 整個按鈕都在可見範圍內，而且沒有被別的東西蓋住。 */
async function expectReachable(page: Page, control: Locator, visibleHeight = page.viewportSize()!.height) {
  await expect44(control)
  await expect(async () => {
    const box = (await control.boundingBox())!
    expect(box.y).toBeGreaterThanOrEqual(0)
    expect(box.y + box.height).toBeLessThanOrEqual(visibleHeight)
    expect(box.x).toBeGreaterThanOrEqual(0)
    expect(box.x + box.width).toBeLessThanOrEqual(page.viewportSize()!.width)
  }).toPass()
  // 沒有變更時「儲存」停用，只檢查位置
  if (await control.isEnabled()) await control.click({ trial: true })
}

/** 存檔會先試瀏覽器內建翻譯，最久等 5 秒；測試裡一律當作沒有這項功能，由後端翻譯。 */
const withoutBrowserTranslator = (page: Page) => page.addInitScript(() => Reflect.deleteProperty(window, 'Translator'))

async function openLongForm(page: Page) {
  await open(page, 'teacher', 'long-form')
  const opener = row(page, TOPIC_TITLES[0]!).getByRole('button', { name: /編輯/ })
  await opener.click()
  const dialog = page.getByRole('dialog', { name: '編輯題目' })
  await expect(dialog).toBeVisible()
  return { dialog, opener }
}

async function expectScrollableForm(page: Page, dialog: Locator) {
  const actions = [dialog.getByRole('button', { name: '儲存' }), dialog.getByRole('button', { name: '取消' })]
  for (const action of actions) await expectReachable(page, action)
  const box = (await dialog.boundingBox())!
  // 內容再長，視窗上下也留白，不填滿整個螢幕
  const margin = page.viewportSize()!.width < 768 ? 24 : 48
  expect(box.y).toBeGreaterThanOrEqual(margin)
  expect(box.y + box.height).toBeLessThanOrEqual(page.viewportSize()!.height - margin)
  expect(await dialog.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(0)

  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2)
  await page.mouse.wheel(0, 10_000)
  const last = dialog.getByRole('textbox', { name: `Español — ${LONG_FORM_QUESTIONS.at(-1)}` })
  await expect(last).toBeInViewport({ ratio: 1 })
  const lastBox = (await last.boundingBox())!
  expect(lastBox.y + lastBox.height).toBeLessThanOrEqual((await actions[0]!.boundingBox())!.y)
  for (const action of actions) await expectReachable(page, action)
}

test('a long topic form scrolls to its end and keeps save and cancel reachable', async ({ page, loginAs }, info) => {
  await withoutBrowserTranslator(page)
  await loginAs('teacher')
  const { dialog, opener } = await openLongForm(page)
  await expectScrollableForm(page, dialog)
  for (const button of await dialog.getByRole('button').all()) await expect44(button)
  // 多行欄位跟著內容長高，文字不會被截掉
  for (const box of await dialog.locator('textarea').all()) {
    expect(await box.evaluate((el) => el.scrollHeight - el.clientHeight)).toBeLessThanOrEqual(0)
  }
  await expectNoA11yViolations(page)

  if (info.project.name === 'desktop') {
    expect((await dialog.boundingBox())!.width).toBeGreaterThanOrEqual(640)
    await page.setViewportSize({ width: 1280, height: 620 })
    await dialog.evaluate((el) => el.scrollTo(0, 0))
    await expectScrollableForm(page, dialog)
  }
  await dialog.evaluate((el) => el.scrollTo(0, 0))
  await page.mouse.move(0, 0)
  await expectScreenshot(page, 'topic-edit-dialog.png')

  await dialog.getByRole('button', { name: '取消' }).click()
  await expect(dialog).toHaveCount(0)
  await expect(opener).toBeFocused()
  await opener.press('Enter')
  await expect(dialog).toBeVisible()
  await page.keyboard.press('Escape')
  await expect(dialog).toHaveCount(0)
  await expect(opener).toBeFocused()

  await opener.click()
  const title = dialog.getByRole('textbox', { name: '題目名稱' })
  await title.fill('公平與正義（修訂）')
  await dialog.getByRole('button', { name: '儲存' }).click()
  await expect(dialog).toHaveCount(0)
  await expect(row(page, '公平與正義（修訂）')).toBeVisible()
})

test('tabbing through the topic form never lands behind the fixed actions', async ({ page, loginAs }, info) => {
  // 視窗越矮，按 Tab 時欄位越容易停在固定按鈕列的後面
  if (info.project.name === 'mobile') await page.setViewportSize({ width: 320, height: 568 })
  if (info.project.name === 'desktop') await page.setViewportSize({ width: 1280, height: 620 })
  await loginAs('teacher')
  const { dialog } = await openLongForm(page)
  const cancel = dialog.getByRole('button', { name: '取消' })
  const footerTop = (await cancel.boundingBox())!.y
  const last = dialog.getByRole('textbox', { name: `Español — ${LONG_FORM_QUESTIONS.at(-1)}` })
  await expect(dialog.getByRole('textbox', { name: '題目名稱' })).toBeFocused()
  // 只用 Tab：focus() 會把整個欄位捲進來，瀏覽器對 Tab 停到的多行欄位只保證游標看得到
  for (let stops = 0; stops < 60; stops += 1) {
    const focused = dialog.locator(':focus')
    const box = (await focused.boundingBox())!
    const name = await focused.evaluate((el) => el.id || el.getAttribute('aria-label'))
    expect(box.y, `${name} top`).toBeGreaterThanOrEqual(0)
    expect(box.y + box.height, `${name} bottom`).toBeLessThanOrEqual(footerTop)
    if (await last.evaluate((el) => el === document.activeElement)) break
    await page.keyboard.press('Tab')
  }
  await expect(last).toBeFocused()
  await page.keyboard.press('Tab')
  await expect(cancel).toBeFocused()
})

test('the topic form stays above an open phone keyboard', async ({ page, loginAs }, info) => {
  test.skip(info.project.name !== 'mobile', 'Only phones open an on-screen keyboard')
  await loginAs('teacher')
  const { dialog } = await openLongForm(page)
  const last = dialog.getByRole('textbox', { name: `Español — ${LONG_FORM_QUESTIONS.at(-1)}` })
  await last.focus()
  // 手機鍵盤只縮小 visual viewport，版面高度不變；桌機瀏覽器沒有鍵盤，直接模擬這個變化。
  const setKeyboard = (visible: number | null) => page.evaluate((height) => {
    const viewport = window.visualViewport!
    if (height === null) Reflect.deleteProperty(viewport, 'height')
    else Object.defineProperty(viewport, 'height', { configurable: true, get: () => height })
    viewport.dispatchEvent(new Event('resize'))
  }, visible)
  await last.press('End')
  await last.pressSequentially('!')
  await setKeyboard(460)
  const save = dialog.getByRole('button', { name: '儲存' })
  await expect(save).toBeEnabled()
  await expectReachable(page, save, 460)
  await expectReachable(page, dialog.getByRole('button', { name: '取消' }), 460)
  const box = (await last.boundingBox())!
  expect(box.y).toBeGreaterThanOrEqual(0)
  expect(box.y + box.height).toBeLessThanOrEqual((await save.boundingBox())!.y)

  await setKeyboard(null)
  await expect.poll(async () => (await dialog.boundingBox())!.height).toBeGreaterThan(700)
})

test('a failed save shows a toast above the actions and keeps the edit', async ({ page, loginAs }) => {
  await withoutBrowserTranslator(page)
  await loginAs('teacher')
  const { dialog } = await openLongForm(page)
  const save = dialog.getByRole('button', { name: '儲存' })
  await expect(save).toBeDisabled()
  const title = dialog.getByRole('textbox', { name: '題目名稱' })
  await title.fill('公平與正義（修訂）')
  await page.evaluate(() => {
    const send = window.fetch
    window.fetch = (input, init) => (input instanceof Request ? input.method : init?.method) === 'PATCH'
      ? Promise.reject(new TypeError('offline')) : send(input, init)
  })
  await save.click()
  const toast = dialog.locator('.vedute-toast')
  await expect(toast).toBeVisible()
  await expect.poll(async () => {
    const box = (await toast.boundingBox())!
    return box.y >= 0 && box.y + box.height <= (await save.boundingBox())!.y
  }).toBe(true)
  await expectNoA11yViolations(page)
  await expect(title).toHaveValue('公平與正義（修訂）')
  await toast.getByRole('button', { name: '關閉通知' }).click()
  await expect(toast).toHaveCount(0)
  await expect(dialog).toBeVisible()
  await expect(save).toBeEnabled()
})

test('a new topic with five guiding questions can be created', async ({ page, loginAs }) => {
  await withoutBrowserTranslator(page)
  await loginAs('teacher')
  await open(page)
  await page.getByRole('button', { name: '+ 新增題目' }).click()
  const dialog = page.getByRole('dialog', { name: '新增題目' })
  await dialog.getByRole('textbox', { name: '題目名稱' }).fill('合成題目')
  for (const [i, question] of LONG_FORM_QUESTIONS.entries()) {
    await dialog.getByRole('button', { name: '新增引導問題' }).click()
    await dialog.getByRole('textbox', { name: `引導問題 ${i + 1}` }).fill(question)
  }
  await expectReachable(page, dialog.getByRole('button', { name: '取消' }))
  const submit = dialog.getByRole('button', { name: '新增題目', exact: true })
  await expectReachable(page, submit)
  await submit.click()
  await expect(dialog).toHaveCount(0)
  await expect(page.locator('.vedute-toast')).toContainText('合成題目')
})

async function openDimensions(page: Page, scenario: 'dimensions' | 'dimensions-locked') {
  await open(page, 'teacher', scenario)
  await more(row(page, TOPIC_TITLES[0]!)).click()
  await page.getByRole('menuitem', { name: '雷達維度' }).click()
  const dialog = page.getByRole('dialog', { name: /雷達維度/ })
  await expect(dialog.getByRole('group', { name: /^維度 \d$/ })).toHaveCount(6)
  return dialog
}

test('radar dimensions can be edited per language in the shared dialog', async ({ page, loginAs }) => {
  await loginAs('teacher')
  const dialog = await openDimensions(page, 'dimensions')
  const save = dialog.getByRole('button', { name: '儲存' })
  await expectReachable(page, save)
  await expectReachable(page, dialog.getByRole('button', { name: '關閉', exact: true }))
  expect(await dialog.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(0)
  for (const control of [...await dialog.getByRole('button').all(), dialog.locator('summary').first()]) await expect44(control)
  await expectNoA11yViolations(page)
  await dialog.evaluate((el) => el.scrollTo(0, 0))
  await page.mouse.move(0, 0)
  await expectScreenshot(page, 'topic-dimensions-dialog.png')

  await dialog.getByRole('textbox', { name: '維度名稱' }).first().fill('修訂後的維度')
  await dialog.locator('summary').first().press('Enter')
  await dialog.getByRole('textbox', { name: '-2 分' }).first().fill('修訂後的準則')
  await expectReachable(page, save)
  await save.click()
  const toast = dialog.locator('.vedute-toast')
  await expect(toast).toContainText('已儲存維度。')
  await expectReachable(page, toast.getByRole('button', { name: '關閉通知' }))
  await expect(save).toBeDisabled()
  await expect(dialog.getByRole('textbox', { name: '維度名稱' }).first()).toHaveValue('修訂後的維度')

  await dialog.getByRole('combobox', { name: '編輯語言' }).press('Enter')
  await page.getByRole('option', { name: 'Español' }).press('Enter')
  await expect(dialog.getByText('此語言的翻譯尚待完成，目前顯示原文。')).toBeVisible()
  await dialog.getByRole('button', { name: '重新翻譯' }).click()
  await expect(toast).toBeVisible()
  await expectNoA11yViolations(page)

  await dialog.getByRole('button', { name: '關閉', exact: true }).click()
  await expect(dialog).toHaveCount(0)
})

test('locked radar dimensions keep the scoring criteria read-only', async ({ page, loginAs }) => {
  await loginAs('teacher')
  const dialog = await openDimensions(page, 'dimensions-locked')
  await expect(dialog.getByText('已有對話，評分準則已鎖定。')).toBeVisible()
  await dialog.locator('summary').first().press('Enter')
  await expect(dialog.getByRole('textbox', { name: '-2 分' }).first()).not.toBeEditable()
  await expect(dialog.getByRole('textbox', { name: '維度名稱' }).first()).toBeEditable()
})

test.describe('topic bank behavior', () => {
  test.skip(({ viewport }) => viewport?.width !== 1440, 'Functional flows run on desktop')

  test('search and status share the fetched data with ten-topic pages and bounded navigation', async ({ page, loginAs }) => {
    await loginAs('teacher')
    const reads: string[] = []
    page.on('request', (request) => {
      if (request.method() === 'GET' && new URL(request.url()).pathname === '/api/topics') reads.push(request.url())
    })
    await open(page)
    const pager = pagination(page)
    await expect(list(page).getByRole('listitem')).toHaveCount(10)
    // React StrictMode can issue two initial reads. Changes within the list must add none.
    const initialReads = [...reads]
    expect(initialReads.length).toBeGreaterThan(0)
    await expect(page.getByText('共 12 個題目')).toBeVisible()
    await expect(page.getByText('顯示第 1–10 筆')).toBeVisible()
    await expect(pager.getByRole('button', { name: '上一頁' })).toBeDisabled()
    const second = pager.getByRole('button', { name: '第 2 頁' })
    await second.press('Shift+Tab')
    await page.keyboard.press('Tab')
    await expect(second).toBeFocused()
    await expect(second).toHaveCSS('outline-style', 'solid')
    await page.keyboard.press('Enter')
    await expect(second).toHaveAttribute('aria-current', 'page')
    await expect(pager.getByRole('button', { name: '下一頁' })).toBeDisabled()
    await expect(list(page).getByRole('listitem')).toHaveCount(2)
    await expect(page.getByText('顯示第 11–12 筆')).toBeVisible()
    await search(page).fill(' 公平 ')
    await expect(list(page).getByRole('listitem')).toHaveCount(2)
    await status(page).press('Shift+Tab')
    await page.keyboard.press('Tab')
    await expect(status(page)).toBeFocused()
    await expect(status(page)).toHaveCSS('background-size', /^100% /)
    await selectStatus(page, '已停用')
    await expect(row(page, TOPIC_TITLES[1]!)).toBeVisible()
    await expect(row(page, TOPIC_TITLES[0]!)).toHaveCount(0)
    await expect(page.getByText('顯示 1 / 12 個題目')).toBeVisible()
    await expect(pager).toHaveCount(0)
    await search(page).fill('不存在的題目')
    await expect(page.getByText('沒有符合條件的題目。')).toBeVisible()
    expect(reads).toEqual(initialReads)
    expect(reads.map((url) => new URL(url).search)).toEqual(initialReads.map(() => ''))
  })

  test('existing forms, cancellation, state updates and menu destinations remain reachable', async ({ page, loginAs }) => {
    await loginAs('teacher')
    await open(page)
    const entry = row(page, TOPIC_TITLES[0]!)
    await page.getByRole('button', { name: '+ 新增題目' }).click()
    await expect(page.getByRole('dialog', { name: '新增題目' })).toBeVisible()
    await page.keyboard.press('Escape')
    await entry.getByRole('button', { name: /編輯/ }).click()
    await expect(page.getByRole('dialog').getByLabel('題目名稱')).toHaveValue(TOPIC_TITLES[0]!)
    await page.getByRole('dialog').getByRole('button', { name: '取消' }).click()

    const stateButton = (action: string) => entry.getByRole('button', { name: new RegExp(`^${action}「`) })
    const dialog = page.getByRole('alertdialog')
    await stateButton('停用').click()
    await dialog.getByRole('button', { name: '取消' }).click()
    await expect(stateButton('停用')).toBeVisible()
    for (const action of ['停用', '啟用']) {
      await stateButton(action).click()
      await dialog.getByRole('button', { name: `${action}題目` }).click()
      await expect(dialog).toHaveCount(0)
      await expect(stateButton(action === '停用' ? '啟用' : '停用')).toBeVisible()
    }

    await more(entry).click()
    await page.getByRole('menuitem', { name: '預設書單' }).click()
    await expect(page.getByRole('dialog', { name: `「${TOPIC_TITLES[0]!}」書單` })).toBeVisible()
    await page.keyboard.press('Escape')
    await more(entry).click()
    await page.getByRole('menuitem', { name: '雷達維度' }).click()
    await expect(page.getByRole('dialog', { name: /雷達維度/ })).toBeVisible()
  })

  test('failed PATCH rolls back the status', async ({ page, loginAs }) => {
    await loginAs('admin')
    await open(page, 'admin', 'patch-error')
    const entry = row(page, TOPIC_TITLES[0]!)
    await entry.getByRole('button', { name: /停用「/ }).click()
    await page.getByRole('alertdialog').getByRole('button', { name: '停用題目' }).click()
    await expect(page.locator('.vedute-toast')).toContainText('系統發生錯誤，請稍後再試。')
    await expect(page.locator('.vedute-alert')).toHaveCount(0)
    await expect(entry.getByRole('button', { name: /停用「/ })).toBeEnabled()
  })

  test('student cannot access either staff route or request the topic list', async ({ page, loginAs }) => {
    await loginAs('student')
    const reads: string[] = []
    page.on('request', (request) => {
      if (new URL(request.url()).pathname === '/api/topics') reads.push(request.url())
    })
    for (const role of ['teacher', 'admin'] as const) {
      await open(page, role)
      await expect(page.getByRole('heading', { name: '你沒有權限執行這個操作。' })).toBeVisible()
      await expect(list(page)).toHaveCount(0)
    }
    expect(reads).toEqual([])
  })

  test('shows row skeletons, a retryable read error and the distinct empty library', async ({ page, loginAs }) => {
    await loginAs('teacher')
    await open(page, 'teacher', 'retry')
    await expect(page.locator('[aria-busy="true"] .vedute-skeleton').first()).toBeVisible()
    await page.evaluate((type) => window.dispatchEvent(new Event(type)), RELEASE_TOPIC_BANK_READ)
    const alert = page.locator('.vedute-alert')
    await expect(alert).toHaveAttribute('data-kind', 'error')
    await expect(alert).toContainText('系統發生錯誤，請稍後再試。')
    const retry = alert.getByRole('button', { name: '重試' })
    await expect44(retry)
    await page.evaluate((key) => sessionStorage.setItem(key, 'true'), TOPIC_BANK_RETRY_READY)
    await retry.click()
    await expect(page.getByText('題目庫還沒有題目。請按右上角新增。')).toBeVisible()
    await expect(alert).toHaveCount(0)
    await expectNoA11yViolations(page)
  })
})
