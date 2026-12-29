import type { Locator, Page } from '@playwright/test'
import {
  ACCOUNT_CURSOR, ACCOUNT_NAME, ACCOUNT_NUMBER, ACCOUNT_PASSWORD, ACCOUNTS_RELEASE, ACCOUNTS_SCENARIO,
  ACTIVE_ROOM, ARCHIVED_ROOM, LONG_ACCOUNT_EMAIL, LONG_ACCOUNT_NAME,
} from '../../src/test/e2e-student-accounts-data'
import { expect, expectNoA11yViolations, expectScreenshot, test } from './fixtures'

const list = (page: Page) => page.getByRole('list', { name: '學生帳號管理' })
const more = (page: Page, name = ACCOUNT_NAME) => page.getByRole('button', { name: `${name}的更多操作` })
const search = (page: Page) => page.getByRole('searchbox', { name: '搜尋姓名、學號或電子郵件' })
const picker = (page: Page) => page.getByRole('combobox', { name: '教室' })
const rosterPath = (id: string) => `/api/classrooms/${id}/students`
const alertDialog = (page: Page) => page.getByRole('alertdialog')

async function open(page: Page, role: 'teacher' | 'admin', scenario = 'list') {
  await page.evaluate(([key, value]) => sessionStorage.setItem(key, value), [ACCOUNTS_SCENARIO, scenario] as const)
  await page.goto(`/${role}/roster`)
}

async function choose(page: Page, option: string, name = ACCOUNT_NAME) {
  await more(page, name).click()
  await page.getByRole('menuitem', { name: option, exact: true }).click()
}

async function expect44(control: Locator) {
  await expect(control).toBeVisible()
  await expect.poll(async () => {
    const box = await control.boundingBox()
    return box ? Math.min(box.width, box.height) : 0
  }).toBeGreaterThanOrEqual(44)
}

async function recordDialog(page: Page, dialog: Locator, name: string) {
  await expect(dialog).toBeVisible()
  await expect.soft.poll(() => dialog.evaluate((el) => el.contains(document.activeElement)), {
    message: `${name} should receive focus when opened`,
  }).toBe(true)
  await dialog.evaluate(async (element) => {
    await Promise.all(element.getAnimations().map((animation) => animation.finished.catch(() => undefined)))
  })
  const sizes = await dialog.getByRole('button').or(dialog.getByRole('textbox')).evaluateAll((controls) =>
    controls.filter((control) => !control.classList.contains('sr-only')).map((control) => {
      const { width, height } = control.getBoundingClientRect()
      return { label: control.textContent?.trim() || control.getAttribute('aria-label') || control.id, width, height }
    }),
  )
  expect(await dialog.evaluate((element) => element.scrollWidth - element.clientWidth)).toBeLessThanOrEqual(0)
  console.log('E71 dialog targets', name, JSON.stringify(sizes))
  await expectNoA11yViolations(page)
  await page.evaluate(() => document.fonts.ready)
  await page.screenshot({ path: test.info().outputPath(`834-visual-${name}.png`), animations: 'disabled' })
  for (const target of sizes) {
    expect.soft(target.width, `${name}: ${target.label} width`).toBeGreaterThanOrEqual(44)
    expect.soft(target.height, `${name}: ${target.label} height`).toBeGreaterThanOrEqual(44)
  }
}

for (const role of ['teacher', 'admin'] as const) {
  test(`${role} E71 responsive roster and accessible controls`, async ({ page, loginAs }, info) => {
    await loginAs(role)
    await open(page, role)
    await expect(page).toHaveURL(`/${role}/roster`)
    await expect(page.getByRole('heading', { name: '學生帳號管理' })).toBeVisible()
    await expect(page.getByText(/查看學生帳號、所屬教室與帳號狀態/)).toHaveCount(1)
    await expect(page.getByText('學生人數：4')).toBeVisible()
    const roster = list(page)
    // 下拉的文字與箭頭不貼底線兩端
    await expect(picker(page)).toHaveCSS('padding-left', '8px')
    await expect(picker(page)).toHaveCSS('padding-right', '8px')
    await expect(roster.getByRole('listitem')).toHaveCount(3)
    await expect(roster.getByText(ACCOUNT_NUMBER)).toBeVisible()
    await expect(roster.getByText('未提供電子郵件')).toBeVisible()
    await expect(roster.getByRole('link', { name: '12345678C' })).toBeVisible()
    await expect(roster.getByText('已停用')).toBeVisible()
    for (const value of [LONG_ACCOUNT_NAME, LONG_ACCOUNT_EMAIL]) {
      const text = roster.getByText(value, { exact: true })
      await expect(text).toBeVisible()
      expect(await text.evaluate((element) => element.scrollWidth - element.clientWidth)).toBeLessThanOrEqual(0)
    }
    expect(await page.locator('html').evaluate((element) => element.scrollWidth - element.clientWidth)).toBeLessThanOrEqual(0)

    const add = page.getByRole('button', { name: '新增學生' })
    const load = page.getByRole('button', { name: '載入更多' })
    const menu = more(page)
    const submitSearch = page.getByRole('button', { name: '搜尋', exact: true })
    const rowControls = roster.getByRole('button').or(roster.getByRole('link'))
    for (const target of [add, search(page), picker(page), submitSearch, load, ...await rowControls.all()]) {
      await expect44(target)
    }
    await menu.press('Shift+Tab')
    await page.keyboard.press('Tab')
    await expect(menu).toBeFocused()
    await expect(menu).toHaveCSS('outline-style', 'solid')
    await page.keyboard.press('Enter')
    await expect(page.getByRole('menuitem', { name: role === 'admin' ? '重設密碼' : '移除', exact: true })).toBeFocused()
    await expect(page.getByRole('menuitem', { name: '停用', exact: true })).toHaveCount(role === 'admin' ? 1 : 0)
    for (const item of await page.getByRole('menuitem').all()) await expect44(item)
    await page.keyboard.press('Escape')
    await expect(menu).toBeFocused()

    const mobile = info.project.name === 'mobile'
    const desktop = info.project.name === 'desktop'
    const correctionShortcut = page.getByRole('button', { name: `更正 ${ACCOUNT_NUMBER} 的學號` })
    if (desktop) {
      await expect44(correctionShortcut)
      await correctionShortcut.press('Enter')
    } else {
      await expect(correctionShortcut).toBeHidden()
      await menu.press('Enter')
      const correctionItem = page.getByRole('menuitem', { name: '更正學號' })
      await expect44(correctionItem)
      await correctionItem.focus()
      await page.keyboard.press('Enter')
    }
    const correctionDialog = page.getByRole('alertdialog', { name: '更正學生學號' })
    await expect(correctionDialog.getByRole('textbox', { name: '新學號' })).toHaveValue(ACCOUNT_NUMBER)
    await page.keyboard.press('Escape')
    await expect(correctionDialog).toBeHidden()
    await expect(desktop ? correctionShortcut : menu).toBeFocused()

    if (mobile) {
      await expect(page.getByText(/查看學生帳號、所屬教室與帳號狀態/)).toBeHidden()
      const field = (await search(page).boundingBox())!
      const select = (await picker(page).boundingBox())!
      expect(select.y).toBeGreaterThanOrEqual(field.y + field.height)
      const submit = (await submitSearch.boundingBox())!
      expect(Math.abs(select.y - submit.y)).toBeLessThan(2)
      expect(submit.x).toBeGreaterThanOrEqual(select.x + select.width)
      const dock = page.getByRole('navigation', { name: '主要區域' })
      for (const target of [more(page, '12345678C'), load]) {
        await target.evaluate((element) => element.scrollIntoView({ block: 'center' }))
        await target.click({ trial: true })
        const bounds = (await target.boundingBox())!
        expect(bounds.y + bounds.height).toBeLessThanOrEqual((await dock.boundingBox())!.y)
      }
      expect(await page.evaluate(() => window.scrollY)).toBeGreaterThan(0)
    } else {
      await expect(page.getByText(/查看學生帳號、所屬教室與帳號狀態/)).toBeVisible()
      const field = (await search(page).boundingBox())!
      const select = (await picker(page).boundingBox())!
      expect(Math.abs(select.y - field.y)).toBeLessThan(2)
    }
    await page.mouse.move(0, 0)
    await (desktop ? correctionShortcut : menu).evaluate((element) => { element.blur(); window.scrollTo(0, 0) })
    await expectNoA11yViolations(page)
    await expectScreenshot(page, `student-accounts-${role}.png`)
  })
}

test('roster requests use the selected classroom, server search and cursor and retry safely', async ({ page, loginAs }, info) => {
  test.skip(info.project.name !== 'desktop', 'Desktop covers viewport-independent requests')
  await loginAs('teacher')
  await open(page, 'teacher', 'page-error')
  const cursorRequest = page.waitForRequest((request) => new URL(request.url()).searchParams.get('cursor') === ACCOUNT_CURSOR)
  await page.getByRole('button', { name: '載入更多' }).press('Enter')
  expect(new URL((await cursorRequest).url()).pathname).toBe(rosterPath(ACTIVE_ROOM))
  await expect(page.getByRole('alert')).toContainText('系統發生錯誤')
  await expect(list(page).getByRole('listitem')).toHaveCount(3)
  await page.getByRole('button', { name: '重試' }).press('Enter')
  await expect(list(page).getByRole('listitem')).toHaveCount(4)
  const queried = page.waitForRequest((r) => new URL(r.url()).searchParams.get('q') === '找不到的合成學生')
  await search(page).fill('找不到的合成學生')
  await search(page).press('Enter')
  expect(new URL((await queried).url()).searchParams.has('cursor')).toBe(false)
  await expect(page.getByText('找不到符合搜尋條件的學生。')).toBeVisible()
  await picker(page).press('Enter')
  const archived = page.getByRole('option', { name: '合成封存教室' })
  await expect44(archived)
  await archived.focus()
  const selected = page.waitForRequest((r) => new URL(r.url()).pathname === rosterPath(ARCHIVED_ROOM))
  await page.keyboard.press('Enter')
  expect(new URL((await selected).url()).search).toBe('')
  await expect(page.getByText('學生人數：1')).toBeVisible()
  await expect(page.getByRole('button', { name: '新增學生' })).toHaveCount(0)
  await more(page).press('Enter')
  await expect(page.getByRole('menuitem', { name: '移除' })).toHaveAttribute('aria-disabled', 'true')
  await expect(page.getByRole('menuitem', { name: '更正學號' })).toHaveAttribute('aria-disabled', 'true')
})

test('initial skeleton, read retry and an empty classroom remain distinct', async ({ page, loginAs }, info) => {
  test.skip(info.project.name !== 'desktop', 'Desktop covers viewport-independent requests')
  await loginAs('teacher')
  await open(page, 'teacher', 'error')
  await expect(page.locator('[aria-busy="true"] .vedute-skeleton').first()).toBeVisible()
  await page.evaluate((type) => window.dispatchEvent(new Event(type)), ACCOUNTS_RELEASE)
  await expect(page.getByRole('alert')).toHaveAttribute('data-kind', 'error')
  await page.evaluate(() => sessionStorage.setItem('e2e-834-retry', 'ready'))
  await page.getByRole('button', { name: '重試' }).click()
  await expect(page.getByText('這間教室沒有學生。請選擇「新增學生」匯入名單。')).toBeVisible()
})

test('student cannot access either management route', async ({ page, loginAs }, info) => {
  test.skip(info.project.name !== 'desktop', 'Desktop covers viewport-independent permissions')
  await loginAs('student')
  const reads: string[] = []
  page.on('request', (r) => { if (/\/api\/classrooms\/[^/]+\/students/.test(r.url())) reads.push(r.url()) })
  for (const role of ['teacher', 'admin'] as const) {
    await open(page, role)
    await expect(page.getByRole('heading', { name: '你沒有權限執行這個操作。' })).toBeVisible()
    await expect(list(page)).toHaveCount(0)
  }
  expect(reads).toEqual([])
})

test('switching classrooms by keyboard keeps focus on the picker', async ({ page, loginAs }) => {
  await loginAs('teacher')
  await open(page, 'teacher')
  await picker(page).press('Enter')
  await expect(page.getByRole('option', { name: '合成開放教室' })).toBeFocused()
  await page.keyboard.press('ArrowDown')
  await expect(page.getByRole('option', { name: '合成封存教室' })).toBeFocused()
  await page.keyboard.press('Enter')
  await expect(page.getByRole('listbox')).toHaveCount(0)
  await expect(picker(page)).toContainText('合成封存教室')
  await expect(picker(page)).toBeFocused()
})

test('the no-classroom management link has a full touch target', async ({ page, loginAs }) => {
  await loginAs('teacher')
  await open(page, 'teacher', 'no-classrooms')
  const link = page.getByRole('link', { name: '前往教室管理' })
  await expect44(link)
  await expect(link).toHaveAttribute('href', '/teacher/classrooms')
})

test('one Escape closes the dialog even while a name tooltip is open, and none appears when focus returns', async ({ page, loginAs }) => {
  await loginAs('teacher')
  await open(page, 'teacher')
  const add = page.getByRole('button', { name: '新增學生' })
  await add.press('Enter')
  const dialog = page.getByRole('dialog', { name: '匯入學生名單' })
  const close = dialog.getByRole('button', { name: '關閉匯入學生名單' })
  const tooltip = page.locator('[data-vedute-icon-tooltip]')
  // 焦點在對話框內循環：離開關閉鈕再回來
  await expect(close).toBeFocused()
  await expect(tooltip).toHaveCount(0)
  await page.keyboard.press('Tab')
  await expect(close).not.toBeFocused()
  await page.keyboard.press('Shift+Tab')
  await expect(close).toBeFocused()
  await expect(tooltip).toHaveText('關閉匯入學生名單')
  await page.keyboard.press('Escape')
  await expect(dialog).toHaveCount(0)
  await expect(tooltip).toHaveCount(0)

  // 選單用鍵盤關閉，焦點回到按鈕時也不出現
  await more(page).press('Enter')
  await expect(page.getByRole('menu')).toBeVisible()
  await page.keyboard.press('Escape')
  await expect(more(page)).toBeFocused()
  await expect(tooltip).toHaveCount(0)
})

test('mobile teacher checks import, removal and permanent deletion confirmation', async ({ page, loginAs, context }, info) => {
  test.skip(info.project.name !== 'mobile', 'Mobile evidence for the shared dialogs')
  await context.grantPermissions(['clipboard-read', 'clipboard-write'])
  await loginAs('teacher')
  await open(page, 'teacher')
  const add = page.getByRole('button', { name: '新增學生' })
  await add.press('Enter')
  const imported = page.getByRole('dialog', { name: '匯入學生名單' })
  await expect(imported.getByLabel('名單（姓名,學號）')).toBeVisible()
  await recordDialog(page, imported, 'import-mobile')
  await imported.getByLabel('名單（姓名,學號）').fill(`${ACCOUNT_NAME},${ACCOUNT_NUMBER}`)
  await imported.getByRole('button', { name: '匯入', exact: true }).click()
  const copyAll = imported.getByRole('button', { name: '複製全部（CSV）' })
  await expect44(copyAll)
  await copyAll.press('Enter')
  await expect.poll(() => page.evaluate(() => navigator.clipboard.readText())).toBe(`${ACCOUNT_NUMBER},${ACCOUNT_PASSWORD}`)
  // 臨時密碼只顯示一次：Escape、點背景都先確認，取消後密碼還在
  const password = page.getByText(ACCOUNT_PASSWORD, { exact: true })
  const closing = page.getByRole('alertdialog', { name: '臨時密碼複製好了嗎？' })
  await page.keyboard.press('Escape')
  await expect(closing).toBeVisible()
  await recordDialog(page, closing, 'import-close-mobile')
  await closing.getByRole('button', { name: '取消' }).press('Enter')
  await expect(closing).toHaveCount(0)
  await expect(password).toBeVisible()
  await page.mouse.click(2, 2)
  await expect(closing).toBeVisible()
  await closing.getByRole('button', { name: '已複製，關閉' }).press('Enter')
  await expect(closing).toHaveCount(0)
  await expect(imported).toHaveCount(0)
  await expect(password).toHaveCount(0)
  await expect(add).toBeFocused()

  let removals = 0
  page.on('request', (r) => { if (r.method() === 'DELETE' && r.url().includes('/roster/')) removals += 1 })
  await choose(page, '移除')
  const dialog = alertDialog(page)
  await expect(dialog).toContainText('合成開放教室')
  await recordDialog(page, dialog, 'E72-remove-mobile')
  await dialog.getByRole('button', { name: '取消' }).press('Enter')
  await expect(dialog).toHaveCount(0)
  expect(removals).toBe(0)
  await expect(more(page)).toBeFocused()
  await choose(page, '移除')
  await dialog.getByRole('button', { name: '移除', exact: true }).click()
  await expect(more(page)).toHaveCount(0)
  expect(removals).toBe(1)

  await choose(page, '刪除帳號', '12345678C')
  const confirm = dialog.getByRole('button', { name: '永久刪除' })
  const id = dialog.getByRole('textbox', { name: /請輸入學生學號/ })
  await id.fill('student@example.test')
  await expect(confirm).toBeDisabled()
  await id.fill('12345678C')
  await expect(confirm).toBeEnabled()
  await recordDialog(page, dialog, 'E73-delete-mobile')
  await confirm.click()
  await expect(more(page, '12345678C')).toHaveCount(0)
})

test('admin checks disable, restore and one-time password result', async ({ page, loginAs, context }, info) => {
  await context.grantPermissions(['clipboard-read', 'clipboard-write'])
  await loginAs('admin')
  await open(page, 'admin')
  await choose(page, '停用')
  const dialog = alertDialog(page)
  await dialog.getByRole('textbox', { name: /原因/ }).fill('合成測試原因')
  await recordDialog(page, dialog, `E74-disable-${info.project.name}`)
  const disabling = page.waitForRequest((r) => r.method() === 'PUT' && r.url().endsWith('/status'))
  await dialog.getByRole('button', { name: '停用', exact: true }).click()
  expect((await disabling).postDataJSON()).toEqual({ disabled: true, reason: '合成測試原因' })
  await expect(dialog).toHaveCount(0)
  await choose(page, '復原')
  await expect(page.getByText('帳號已復原。')).toBeVisible()
  await expect(dialog).toHaveCount(0)

  await choose(page, '重設密碼')
  await recordDialog(page, dialog, `E76-reset-confirm-${info.project.name}`)
  await dialog.getByRole('button', { name: '重設密碼', exact: true }).click()
  await expect(dialog.getByLabel('臨時密碼')).toHaveValue(ACCOUNT_PASSWORD)
  await expect(dialog).not.toContainText(/寄送成功|已寄送密碼/)
  await recordDialog(page, dialog, `E77-reset-result-${info.project.name}`)
  const close = dialog.getByRole('button', { name: '我已記下，關閉' })
  const copy = dialog.getByRole('button', { name: '複製', exact: true })
  await expect.soft(close).toBeFocused()
  await close.press('Shift+Tab')
  await expect(copy).toBeFocused()
  await copy.press('Enter')
  await expect.poll(() => page.evaluate(() => navigator.clipboard.readText())).toBe(ACCOUNT_PASSWORD)
  await page.keyboard.press('Tab')
  await expect(close).toBeFocused()
  await page.keyboard.press('Enter')
  await expect(dialog).toHaveCount(0)
  await expect(page.getByLabel('臨時密碼')).toHaveCount(0)
  await expect(more(page)).toBeFocused()
})
