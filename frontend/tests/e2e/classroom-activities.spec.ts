import type { Locator, Page } from '@playwright/test'
import {
  ACTIVITY_CURSOR, ACTIVITY_ROOM, ACTIVITY_TITLES, ARCHIVED_ACTIVITY_ROOM, CLOSING_ACTIVITIES,
} from '../../src/test/e2e-classroom-activities-data'
import { expect, expectNoA11yViolations, expectScreenshot, test } from './fixtures'

const detail = `/teacher/classrooms/${ACTIVITY_ROOM}`
const draftId = '00000000-0000-4000-8000-000000000330'
const createdTitle = '合成新增討論'
const tab = (page: Page) => page.getByRole('tab', { name: '討論活動' })
const panel = (page: Page) => page.getByRole('tabpanel', { name: '討論活動' })
const row = (page: Page, title: string) => panel(page).locator('[data-vedute-directory-row]')
  .filter({ has: page.getByRole('link', { name: title, exact: true }) })
const button = (root: Page | Locator, name: string) => root.getByRole('button', { name, exact: true })
const viewTab = (page: Page, name: string) => panel(page).getByRole('tab', { name, exact: true })
const moreOf = (item: Locator) => item.getByRole('button', { name: /的更多操作$/ })

/** Figma E31：次要操作收在列右側的「更多」。 */
async function choose(page: Page, item: Locator, name: string) {
  await moreOf(item).click()
  await page.getByRole('menuitem', { name, exact: true }).click()
}

async function open(page: Page, url = detail, scenario = 'management') {
  await page.evaluate((value) => sessionStorage.setItem('e2e-activities-scenario', value), scenario)
  await page.goto(url)
  await expect(tab(page)).toHaveAttribute('aria-selected', 'true', { timeout: 15_000 })
}

async function expect44(target: Locator) {
  await expect(target).toBeVisible()
  const size = await target.boundingBox()
  expect(size?.width).toBeGreaterThanOrEqual(44)
  expect(size?.height).toBeGreaterThanOrEqual(44)
}

async function expectNoOverflow(root: Locator) {
  expect(await root.evaluate((element) => element.scrollWidth - element.clientWidth)).toBeLessThanOrEqual(0)
}

async function screenshot(page: Page, name: string, dialog?: Locator) {
  await page.mouse.move(0, 0)
  await expect(page.locator('button:hover')).toHaveCount(0)
  if (dialog) {
    // Keep focus within the modal while capturing the neutral button appearance.
    await dialog.evaluate((element: HTMLElement) => { element.scrollTop = 0; element.focus() })
    await expect(dialog.locator('button:focus-visible')).toHaveCount(0)
  }
  await expectScreenshot(page, `${name}.png`, { fullPage: !dialog })
}

async function chooseTopic(page: Page, form: Locator, title: string) {
  await form.getByRole('combobox', { name: '新增題目' }).press('ArrowDown')
  await page.getByRole('option', { name: title, exact: true }).click()
  await button(form, '加入題目').click()
}

test('E31 shows the activity states, opaque pagination and reachable controls', async ({ page, loginAs }, info) => {
  await loginAs('teacher')
  await open(page)
  const draft = row(page, ACTIVITY_TITLES.draft)
  const published = row(page, ACTIVITY_TITLES.published)
  const closed = row(page, ACTIVITY_TITLES.closed)
  await expect(draft.getByText('草稿', { exact: true })).toBeVisible()
  await expect(published.getByText('進行中', { exact: true })).toBeVisible()
  await expect(closed.getByText('已結束', { exact: true })).toBeVisible()
  for (const [item, action] of [[draft, '發布'], [published, null], [closed, '重新開放']] as const) {
    // 進行中的列只放「查看」與「更多」，停止開放在選單裡
    if (action) await expect44(button(item, action))
    await expect(item.getByRole('button', { name: /^(發布|停止開放|重新開放)$/ })).toHaveCount(action ? 1 : 0)
    await expect44(moreOf(item))
    expect(await item.locator('[data-vedute-stamp]').evaluate((stamp) => stamp.getBoundingClientRect().width))
      .toBe(64)
  }
  if (info.project.name === 'mobile') {
    // 標題兩行：印章和標題＋資訊那一塊垂直置中
    await page.evaluate(() => document.fonts.ready)
    const [stamp, heading, block] = await Promise.all([
      closed.locator('[data-vedute-stamp]').boundingBox(), closed.locator('.type-h3').boundingBox(),
      closed.locator('.type-h3').locator('xpath=..').boundingBox(),
    ])
    expect(heading!.height).toBe(54)
    expect(Math.abs(stamp!.y + stamp!.height / 2 - (block!.y + block!.height / 2))).toBeLessThanOrEqual(1)
  }
  // 有字的按鈕在最右，純圖示在它左邊
  const [publishBox, moreBox] = await Promise.all([button(draft, '發布').boundingBox(), moreOf(draft).boundingBox()])
  expect(moreBox!.x + moreBox!.width).toBeLessThanOrEqual(publishBox!.x)
  const titleLink = draft.getByRole('link', { name: ACTIVITY_TITLES.draft })
  await expect(titleLink).toHaveAttribute('href', `${detail}/activities/${draftId}`)
  await expect44(titleLink)
  // 標題平常沒有底線，滑鼠移上才出現紅粉筆底線
  await expect(titleLink).toHaveCSS('text-decoration-line', 'none')
  await titleLink.hover()
  await expect(titleLink).toHaveCSS('text-decoration-line', 'underline')
  await expect(titleLink).toHaveCSS('text-decoration-color', 'rgb(169, 68, 43)')
  await page.mouse.move(0, 0)
  // Figma E31：全部／進行中／草稿／已結束（＋已封存）頁籤；方向鍵在頁籤間移動，Tab 離開頁籤到建立活動
  const active = viewTab(page, '全部')
  const create = button(panel(page), '+ 建立活動')
  await active.focus()
  await page.keyboard.press('ArrowRight')
  await expect(viewTab(page, '進行中')).toBeFocused()
  const archived = viewTab(page, '已封存')
  await page.keyboard.press('ArrowLeft')
  await expect(active).toBeFocused()
  await page.keyboard.press('Tab')
  await expect(create).toBeFocused()
  await expect(create).toHaveCSS('outline-style', 'solid')
  await create.evaluate((element) => element.blur())
  if (info.project.name === 'mobile') {
    const archivePosition = await archived.boundingBox()
    const createPosition = await create.boundingBox()
    expect(createPosition!.y).toBeGreaterThanOrEqual(archivePosition!.y + archivePosition!.height)
  }
  await expect(draft.getByText('尚未發布', { exact: true })).toBeVisible()
  // Figma E31：參與比例長條 96×8；草稿不顯示
  await expect(published.getByText('22／28', { exact: true })).toBeVisible()
  await expect(closed.getByText('26／28', { exact: true })).toBeVisible()
  await expect(draft.getByRole('img', { name: /位已參與$/ })).toHaveCount(0)
  const bar = await published.getByRole('img', { name: '28 位學生中有 22 位已參與' }).boundingBox()
  expect([bar!.width, bar!.height]).toEqual([96, 8])
  const more = button(panel(page), '載入更多')
  for (const target of [button(panel(page), '+ 建立活動'), more, ...await draft.getByRole('button').all()]) await expect44(target)
  await expectNoOverflow(page.locator('html'))
  await expectNoA11yViolations(page)
  await screenshot(page, 'activities-list')

  const next = page.waitForRequest((request) => {
    const url = new URL(request.url())
    return url.pathname === '/api/activities' && url.searchParams.get('classroom_id') === ACTIVITY_ROOM &&
      url.searchParams.get('cursor') === ACTIVITY_CURSOR
  })
  await more.click()
  await next
  const long = row(page, ACTIVITY_TITLES.long)
  await expect(long).toBeVisible()
  await expect(long.getByRole('listitem')).toHaveCount(5)
  await expectNoOverflow(page.locator('html'))
  await expectNoOverflow(long)

  if (info.project.name === 'mobile') {
    const dock = page.getByRole('navigation', { name: '主要區域' })
    for (const control of [moreOf(long)]) {
      await control.evaluate((element) => element.scrollIntoView({ block: 'center' }))
      await expect.poll(async () => {
        const [target, navigation] = await Promise.all([control.boundingBox(), dock.boundingBox()])
        return Boolean(target && navigation && target.y >= 0 && target.y + target.height <= navigation.y)
      }).toBe(true)
      await control.click({ trial: true })
    }
  }
})

test('E31 lists the activities closing soon and extends one from the card', async ({ page, loginAs }) => {
  await loginAs('teacher')
  await open(page, detail, 'closing')
  const card = page.getByRole('region', { name: '待處理' })
  const titles = card.getByRole('heading', { level: 3 })
  const [first, second, third, fourth] = CLOSING_ACTIVITIES.map(([title]) => title)
  await expect(titles).toHaveText([first!, second!, third!])
  await expect(card.getByText('今天 上午 9:30 截止')).toBeVisible()
  await expect(card.getByText(/還有 3 天$/)).toBeVisible()
  const extend = button(card, `延長截止：${first}`)
  await expect(extend).toBeEnabled()
  for (const control of [extend, card.getByRole('link', { name: `查看活動：${first}` })]) await expect44(control)
  await expectNoA11yViolations(page)
  await screenshot(page, 'activities-closing-soon')
  const size = page.viewportSize()!
  await page.setViewportSize({ width: 320, height: size.height })
  await expectNoOverflow(page.locator('html'))
  await expectNoOverflow(card)
  await page.setViewportSize(size)

  await extend.click()
  const form = page.getByRole('dialog', { name: '編輯活動' })
  const end = form.getByLabel('結束時間（選填）')
  await expect(end).toBeFocused()
  await end.fill('2026-11-20T18:00')
  await button(form, '儲存').click()
  await expect(form).toHaveCount(0)
  await expect(titles).toHaveText([second!, third!, fourth!])
})

test('E31 status tabs load their own list and follow a status change', async ({ page, loginAs }) => {
  await loginAs('teacher')
  await open(page)
  await viewTab(page, '草稿').click()
  await expect(row(page, ACTIVITY_TITLES.published)).toHaveCount(0)
  await button(panel(page), '載入更多').click()
  await expect(row(page, ACTIVITY_TITLES.long)).toBeVisible()
  await expect(panel(page).locator('[data-vedute-directory-row]')).toHaveCount(2)
  await button(row(page, ACTIVITY_TITLES.draft), '發布').click()
  await button(page.getByRole('alertdialog'), '確認發布').click()
  await expect(row(page, ACTIVITY_TITLES.draft)).toHaveCount(0)
  await viewTab(page, '進行中').click()
  await expect(row(page, ACTIVITY_TITLES.draft).getByText('進行中', { exact: true })).toBeVisible()
  await expect(row(page, ACTIVITY_TITLES.published)).toBeVisible()
  await expectNoOverflow(page.locator('html'))
  await expectNoA11yViolations(page)
})

test('E32 creates an ordered draft and validates changes to its schedule', async ({ page, loginAs }) => {
  test.setTimeout(45_000)
  await loginAs('teacher')
  await open(page)
  await button(panel(page), '+ 建立活動').click()
  const form = page.getByRole('dialog', { name: '建立討論活動' })
  await form.getByLabel('活動標題').fill(createdTitle)
  await chooseTopic(page, form, '電車難題')
  await chooseTopic(page, form, '自由意志與責任')
  const move = button(form, '上移「自由意志與責任」')
  await expect44(move)
  await move.press('Enter')
  await expect(form.getByRole('listitem').first()).toContainText('自由意志與責任')
  await expect(button(form, '上移「自由意志與責任」')).toBeDisabled()
  const start = form.getByLabel('開始時間（選填）')
  const end = form.getByLabel('結束時間（選填）')
  await start.fill('2027-01-05T09:00')
  await end.fill('2027-01-05T10:00')
  for (const control of [start, end, form.getByLabel('活動標題'), form.getByRole('combobox'), button(form, '取消'), button(form, '儲存草稿')]) await expect44(control)
  await expectNoOverflow(form)
  await expectNoA11yViolations(page)
  await screenshot(page, 'activities-create', form)
  const created = page.waitForRequest((request) => new URL(request.url()).pathname === '/api/activities' && request.method() === 'POST')
  await button(form, '儲存草稿').click()
  expect((await created).postDataJSON()).toMatchObject({
    classroom_id: ACTIVITY_ROOM,
    topic_ids: ['00000000-0000-4000-8000-000000000321', '00000000-0000-4000-8000-000000000320'],
    opens_at: '2027-01-05T01:00:00.000Z', closes_at: '2027-01-05T02:00:00.000Z',
  })
  const item = row(page, createdTitle)
  await expect(item.getByText('草稿', { exact: true })).toBeVisible()
  await expect(page.locator('.vedute-toast').getByText('活動已建立（草稿）。', { exact: true })).toBeHidden({ timeout: 8000 })
  await choose(page, item, '編輯')
  const edit = page.getByRole('dialog', { name: '編輯活動' })
  await expect(edit.getByLabel('活動標題')).toHaveValue(createdTitle)
  await screenshot(page, 'activities-edit', edit)
  await edit.getByLabel('結束時間（選填）').fill('2027-01-05T09:00')
  await button(edit, '儲存').click()
  await expect(edit.getByRole('alert')).toContainText('結束時間必須晚於開始時間。')
  await edit.getByLabel('活動標題').fill('合成編輯完成')
  await edit.getByLabel('結束時間（選填）').fill('')
  await button(edit, '儲存').click()
  await expect(row(page, '合成編輯完成')).toBeVisible()
})

test('E32 keeps five topics and validation controls reachable on a short mobile viewport', async ({ page, loginAs }, info) => {
  test.skip(info.project.name !== 'mobile', 'Short viewport check runs in the mobile project')
  test.setTimeout(60_000)
  await page.setViewportSize({ width: 375, height: 568 })
  await loginAs('teacher')
  await open(page)
  await button(panel(page), '+ 建立活動').click()
  const form = page.getByRole('dialog', { name: '建立討論活動' })
  const title = form.getByLabel('活動標題')
  await title.fill(createdTitle)
  await form.getByLabel('說明（選填）').fill('短視窗的合成說明')
  for (const topic of ['電車難題', '自由意志與責任', '分配正義', '公共利益', '道德判斷']) {
    await chooseTopic(page, form, topic)
  }
  await expect(form.getByRole('listitem')).toHaveCount(5)
  await expect(form.getByRole('combobox')).toBeDisabled()
  await expect(button(form, '上移「電車難題」')).toBeDisabled()
  await expect(button(form, '下移「道德判斷」')).toBeDisabled()
  for (const name of ['下移「電車難題」', '上移「道德判斷」', '移除「道德判斷」']) {
    await expect44(button(form, name))
    await button(form, name).click({ trial: true })
  }
  await expectNoOverflow(form)
  const start = form.getByLabel('開始時間（選填）')
  const end = form.getByLabel('結束時間（選填）')
  await start.fill('2027-01-05T09:00')
  await end.fill('2027-01-05T09:00')
  const save = button(form, '儲存草稿')
  await save.click()
  const error = form.getByRole('alert')
  await expect(error).toContainText('結束時間必須晚於開始時間。')
  await expect(error).toBeInViewport()
  expect(await form.evaluate((element) => element.scrollTop)).toBeGreaterThan(0)
  await expectNoA11yViolations(page)
  await end.fill('2027-01-05T10:00')
  await expect44(save)
  await save.click()
  await expect(row(page, createdTitle)).toBeVisible()
})

for (const [screen, title, action, confirmation, file, status] of [
  ['E33', ACTIVITY_TITLES.draft, '發布', '確認發布', 'activities-publish', '進行中'],
  ['E34', ACTIVITY_TITLES.published, '停止開放', '確認停止開放', 'activities-close', '已結束'],
  ['E35', ACTIVITY_TITLES.closed, '重新開放', '確認重新開放', 'activities-reopen', '進行中'],
]) {
  test(`${screen} cancels and confirms the transition ${action}`, async ({ page, loginAs }) => {
    await loginAs('teacher')
    await open(page)
    const item = row(page, title!)
    const inMenu = action === '停止開放'
    const trigger = inMenu ? moreOf(item) : button(item, action!)
    const start = async () => {
      await trigger.press('Enter')
      if (inMenu) await page.getByRole('menuitem', { name: action }).press('Enter')
    }
    await start()
    const dialog = page.getByRole('alertdialog')
    const cancel = button(dialog, '取消')
    await expect(cancel).toBeFocused()
    await page.keyboard.press('Escape')
    await expect(dialog).toHaveCount(0)
    await expect(trigger).toBeEnabled()
    await start()
    await expectNoA11yViolations(page)
    await screenshot(page, file!, dialog)
    for (const control of [cancel, button(dialog, confirmation!)]) {
      const box = await control.boundingBox()
      await test.info().attach(`touch-${file}-${await control.textContent()}`, {
        body: JSON.stringify(box), contentType: 'application/json',
      })
    }
    await button(dialog, confirmation!).click()
    await expect(item.getByText(status!, { exact: true })).toBeVisible()
  })
}

test('checks the deadline again when confirming reopening and focuses the end time', async ({ page, loginAs }) => {
  await loginAs('teacher')
  await open(page, detail, 'expires')
  const closed = row(page, ACTIVITY_TITLES.closed)
  await button(closed, '重新開放').click()
  const confirm = button(page.getByRole('alertdialog'), '確認重新開放')
  await expect(confirm).toBeVisible()
  await page.clock.setFixedTime(new Date('2026-11-02T02:00:00Z'))
  await confirm.click()
  const warning = page.getByRole('alertdialog', { name: '截止時間已過' })
  await expect(button(warning, '取消')).toBeFocused()
  await expect(warning).toContainText('10:00')
  await expectNoOverflow(warning)
  await expectNoA11yViolations(page)
  await screenshot(page, 'activities-expired', warning)
  await button(warning, '取消').click()
  await button(closed, '重新開放').click()
  await button(warning, '修改時間').click()
  const editor = page.getByRole('dialog', { name: '編輯活動' })
  const end = editor.getByLabel('結束時間（選填）')
  await expect(end).toBeFocused()
  await end.fill('2026-11-09T18:00')
  await button(editor, '儲存').click()
  await expect(editor).toHaveCount(0)
  await button(closed, '重新開放').click()
  await confirm.click()
  await expect(closed.getByText('進行中', { exact: true })).toBeVisible()
})

test('asks for a new end time before opening an activity whose deadline has passed', async ({ page, loginAs }) => {
  await loginAs('teacher')
  await open(page)
  const draft = row(page, ACTIVITY_TITLES.draft)
  const editor = page.getByRole('dialog', { name: '編輯活動' })
  await choose(page, draft, '編輯')
  await editor.getByLabel('結束時間（選填）').fill('2026-11-02T10:00')
  await button(editor, '儲存').click()
  await expect(editor).toHaveCount(0)

  await page.clock.setFixedTime(new Date('2026-11-02T03:00:00Z'))
  await button(draft, '發布').click()
  const warning = page.getByRole('alertdialog', { name: '截止時間已過' })
  await expect(warning).toBeVisible()
  await expect(button(warning, '取消')).toBeFocused()
  await expectNoOverflow(warning)
  await expectNoA11yViolations(page)
  await button(warning, '修改時間').click()

  await expect(warning).toHaveCount(0)
  await expect(editor).toBeVisible()
  await expect(editor.getByLabel('結束時間（選填）')).toBeFocused()
  await editor.getByLabel('結束時間（選填）').fill('')
  await button(editor, '儲存').click()
  await expect(editor).toHaveCount(0)
  await button(draft, '發布').click()
  await button(page.getByRole('alertdialog', { name: '確認發布活動？' }), '確認發布').click()
  await expect(draft.getByText('進行中', { exact: true })).toBeVisible()
})

test('archives, restores and deletes according to the existing classroom rules', async ({ page, loginAs }) => {
  await loginAs('teacher')
  await open(page)
  const draft = row(page, ACTIVITY_TITLES.draft)
  await choose(page, draft, '封存')
  await button(page.getByRole('alertdialog'), '封存活動').click()
  await expect(draft).toHaveCount(0)
  await viewTab(page, '已封存').click()
  await expect(draft.getByText('已封存', { exact: true })).toBeVisible()
  await expect(draft.getByRole('button', { name: /^(發布|停止開放|重新開放)$/ })).toHaveCount(0)
  await expect(row(page, ACTIVITY_TITLES.archived)).toBeVisible()
  await choose(page, draft, '復原')
  await expect(draft).toHaveCount(0)
  await viewTab(page, '全部').click()
  await expect(button(draft, '發布')).toBeEnabled()

  await open(page, `/teacher/classrooms/${ARCHIVED_ACTIVITY_ROOM}`)
  await expect(button(draft, '發布')).toBeDisabled()
  await moreOf(draft).click()
  for (const label of ['編輯', '封存']) {
    await expect(page.getByRole('menuitem', { name: label, exact: true })).toHaveAttribute('aria-disabled', 'true')
  }
  await page.keyboard.press('Escape')
  await expect(moreOf(draft)).toBeFocused()
  await choose(page, draft, '刪除')
  const confirmation = page.getByRole('dialog', { name: '永久刪除活動？' })
  await expect(button(confirmation, '永久刪除')).toBeDisabled()
  await confirmation.getByRole('textbox').fill(ACTIVITY_TITLES.draft)
  await button(confirmation, '永久刪除').click()
  await expect(draft).toHaveCount(0)
})

test('keeps a failed initial publication as a draft that can be published again', async ({ page, loginAs }) => {
  await loginAs('teacher')
  await open(page, detail, 'publish-fails')
  await button(panel(page), '+ 建立活動').click()
  const form = page.getByRole('dialog', { name: '建立討論活動' })
  await form.getByLabel('活動標題').fill(createdTitle)
  await chooseTopic(page, form, '電車難題')
  await button(form, '發布活動').click()
  const draft = row(page, createdTitle)
  await expect(draft.getByRole('alert')).toContainText('系統發生錯誤')
  await expect(draft.getByText('草稿', { exact: true })).toBeVisible()
  await button(draft, '發布').click()
  await button(page.getByRole('alertdialog'), '確認發布').click()
  await expect(draft.getByText('進行中', { exact: true })).toBeVisible()
})

test('shows loading, error, retry and an empty list in order', async ({ page, loginAs }) => {
  await loginAs('teacher')
  const request = page.waitForRequest((req) => new URL(req.url()).searchParams.get('classroom_id') === ACTIVITY_ROOM &&
    new URL(req.url()).pathname === '/api/activities')
  await open(page, detail, 'error-then-empty')
  await request
  await expect(panel(page).locator('[aria-busy="true"]')).toBeVisible()
  await page.evaluate(() => {
    sessionStorage.setItem('e2e-activities-loading', 'complete')
    window.dispatchEvent(new Event('e2e-activities-resume'))
  })
  const alert = panel(page).getByRole('alert')
  await expect(alert).toContainText('系統發生錯誤')
  await expect44(button(alert, '重試'))
  await page.evaluate(() => sessionStorage.setItem('e2e-activities-retry', 'ready'))
  await button(alert, '重試').click()
  await expect(panel(page).getByText('還沒有任何討論活動，請先建立一個。')).toBeVisible()
  await expect(alert).toHaveCount(0)
})

test('administrator retains tabs, keyboard navigation, detail and return URLs', async ({ page, loginAs }) => {
  await loginAs('admin')
  const adminDetail = `/admin/classrooms/${ACTIVITY_ROOM}`
  await open(page, adminDetail)
  const tabs = page.getByRole('tablist').first()
  await expect(tabs.getByRole('tab')).toHaveCount(3)
  await tab(page).press('ArrowRight')
  await expect(tabs.getByRole('tab', { name: '參與概況' })).toBeFocused()
  await page.keyboard.press('ArrowRight')
  await expect(tabs.getByRole('tab', { name: '學生名單' })).toBeFocused()
  await page.keyboard.press('ArrowRight')
  await expect(tab(page)).toBeFocused()
  await page.keyboard.press('Enter')
  const link = row(page, ACTIVITY_TITLES.draft).getByRole('link', { name: ACTIVITY_TITLES.draft })
  await expect(link).toHaveAttribute('href', `${adminDetail}/activities/${draftId}`)
  await link.click()
  await expect(page).toHaveURL(`${adminDetail}/activities/${draftId}`)
  await page.getByRole('navigation', { name: 'breadcrumb' }).getByRole('link', { name: '合成討論活動班' }).click()
  await expect(page).toHaveURL(adminDetail)
  await moreOf(row(page, ACTIVITY_TITLES.draft)).click()
  await expect(page.getByRole('menuitem', { name: '編輯', exact: true })).not.toHaveAttribute('aria-disabled', 'true')
})

test('student cannot open the teacher activity route or fetch its list', async ({ page, loginAs }) => {
  await loginAs('student')
  const requests: string[] = []
  page.on('request', (request) => {
    if (new URL(request.url()).pathname === '/api/activities') requests.push(request.url())
  })
  await page.goto(`${detail}/activities/${draftId}`)
  await expect(page.getByRole('heading', { name: '你沒有權限執行這個操作。' })).toBeVisible()
  await expect(tab(page)).toHaveCount(0)
  expect(requests).toEqual([])
})
