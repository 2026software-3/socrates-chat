import type { Locator, Page } from '@playwright/test'
import {
  ARCHIVED_ROSTER_ROOM, ARCHIVED_ROSTER_TITLE, LONG_EMAIL, LONG_NAME,
  ROSTER_CURSOR, ROSTER_ROOM, ROSTER_STUDENT, ROSTER_TITLE,
} from '../../src/test/e2e-classroom-roster-data'
import { expect, expectNoA11yViolations, expectScreenshot, test } from './fixtures'

const detail = `/teacher/classrooms/${ROSTER_ROOM}`
const rosterApi = `/api/classrooms/${ROSTER_ROOM}/students`

async function open(page: Page, path: string, scenario: 'roster' | 'error-then-empty' = 'roster') {
  await page.evaluate((value) => {
    sessionStorage.setItem('e2e-classroom-roster-scenario', value)
    if (value === 'error-then-empty') sessionStorage.setItem('e2e-classroom-roster-loading', 'pending')
  }, scenario)
  await page.goto(path)
}

async function expect44(target: Locator) {
  await expect(target).toBeVisible()
  const { width, height } = await target.evaluate((element) => {
    const style = getComputedStyle(element)
    // 行內連結沒有 CSS 寬高，量實際範圍
    if (style.display === 'inline') return { width: element.getBoundingClientRect().width, height: element.getBoundingClientRect().height }
    return { width: Number.parseFloat(style.width), height: Number.parseFloat(style.height) }
  })
  expect(width).toBeGreaterThanOrEqual(44)
  expect(height).toBeGreaterThanOrEqual(44)
}

async function expectNoOverflow(page: Page) {
  expect(await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth)).toBeLessThanOrEqual(0)
}

test('opens the roster with the keyboard and fits long student data at every width', async ({ page, loginAs }, info) => {
  await loginAs('teacher')
  await open(page, detail)
  await expect(page.getByRole('heading', { level: 1, name: ROSTER_TITLE })).toBeVisible({ timeout: 15_000 })
  const tabs = page.getByRole('tablist', { name: ROSTER_TITLE })
  const activity = tabs.getByRole('tab', { name: '討論活動' })
  const distribution = tabs.getByRole('tab', { name: /論點分[布佈]/ })
  const roster = tabs.getByRole('tab', { name: '學生名單' })
  await expect(tabs.getByRole('tab')).toHaveCount(3)
  await expect(activity).toHaveAttribute('aria-selected', 'true')
  await activity.focus()
  await page.keyboard.press('ArrowRight')
  await expect(distribution).toBeFocused()
  await page.keyboard.press('ArrowRight')
  await expect(roster).toBeFocused()
  await expect(roster).toHaveCSS('outline-style', 'solid')
  await page.keyboard.press('Enter')
  await expect(roster).toHaveAttribute('aria-selected', 'true')
  await expect(roster).toBeFocused()
  await expect(page).toHaveURL(new RegExp(`${detail}/students$`))
  const panel = page.getByRole('tabpanel', { name: '學生名單' })
  // Figma E03：姓名連到學生頁，電子郵件是一項 Data/Meta
  const link = panel.getByRole('link', { name: LONG_NAME })
  const name = panel.getByText(LONG_EMAIL)
  const importButton = panel.getByRole('button', { name: '匯入學生名單' })
  await expect(name).toBeVisible()
  await expect(link).toHaveAttribute('href', `${detail}/students/${ROSTER_STUDENT}`)
  await expect(panel.getByText('pending@example.com')).toBeVisible()
  await expect(panel.getByRole('link', { name: 'pending@example.com' })).toHaveCount(0)

  for (const target of [
    activity, distribution, roster, panel.getByRole('searchbox'),
    link, panel.getByRole('button', { name: `${LONG_NAME}的更多操作` }),
    panel.getByRole('button', { name: '載入更多' }), importButton,
  ]) await expect44(target)
  // Figma E03：搜尋說明寫在 placeholder，沒有另外的搜尋鈕
  await expect(panel.getByRole('searchbox')).toHaveAttribute('placeholder', '搜尋姓名或電子郵件')
  await expect(panel.getByRole('button', { name: '搜尋' })).toHaveCount(0)

  for (const text of [name, link.locator('..')]) {
    expect(await text.evaluate((element) => element.scrollWidth - element.clientWidth)).toBeLessThanOrEqual(0)
  }
  for (const text of [panel.getByText('合成待加入學生'), panel.getByText('pending@example.com')]) {
    expect(await text.evaluate((element) => {
      const range = document.createRange()
      range.selectNodeContents(element)
      return range.getClientRects().length
    })).toBe(1)
  }
  await expectNoOverflow(page)
  await expectNoA11yViolations(page)
  // Focus is asserted above. Capture the standard selected tab without a transient focus ring.
  await roster.evaluate((element: HTMLElement) => element.blur())
  await expect(roster).not.toBeFocused()
  await expect(importButton).not.toBeFocused()
  await expect(importButton).not.toHaveCSS('outline-style', 'solid')
  await expectScreenshot(page, 'classroom-roster.png')

  // Figma E04：匯入在彈出視窗裡
  await importButton.click()
  const dialog = page.getByRole('dialog', { name: '匯入學生名單' })
  await expect(dialog).toBeVisible()
  for (const target of [
    dialog.getByRole('button', { name: '瀏覽檔案' }), dialog.getByRole('button', { name: '匯入', exact: true }),
  ]) await expect44(target)
  await expect(dialog.getByLabel('名單（姓名,學號）')).toBeEditable()
  await expectNoA11yViolations(page)
  // 手機上彈窗置中後落在半個像素，字往左或往右取整會隨環境差 1px；截圖前對齊整數像素
  const offset = () => dialog.evaluate((element) => {
    const { left, top } = element.getBoundingClientRect()
    return { x: Math.round(left) - left, y: Math.round(top) - top }
  })
  const { x, y } = await offset()
  await dialog.evaluate((element, by) => { element.style.margin = `${by.y}px 0 0 ${by.x}px` }, { x, y })
  const left = await offset()
  expect(Math.abs(left.x) + Math.abs(left.y)).toBeLessThan(0.01)
  await expectScreenshot(page, 'classroom-roster-import.png')
  await page.keyboard.press('Escape')
  await expect(dialog).toHaveCount(0)

  if (info.project.name === 'mobile') {
    const navigation = page.getByRole('navigation', { name: '主要區域' })
    await expect(navigation).toBeInViewport()
    for (const target of [link, panel.getByRole('button', { name: '載入更多' }), importButton]) {
      await target.evaluate((element) => element.scrollIntoView({ block: 'center' }))
      await expect.poll(async () => {
        const [control, dock] = await Promise.all([target.boundingBox(), navigation.boundingBox()])
        return Boolean(control && dock && control.y >= 0 && control.y + control.height <= dock.y)
      }).toBe(true)
      await target.click({ trial: true })
    }
  }
})

test('opens the existing roster URL, searches and paginates in the same classroom, and returns from a student', async ({ page, loginAs }) => {
  await loginAs('teacher')
  await open(page, `${detail}/students`)
  const roster = page.getByRole('tab', { name: '學生名單', selected: true })
  await expect(roster).toBeVisible()
  const panel = page.getByRole('tabpanel', { name: '學生名單' })
  const search = panel.getByRole('searchbox', { name: '搜尋電子郵件或姓名' })
  await expect(panel.getByRole('link', { name: LONG_NAME })).toBeVisible()
  await expect(panel.getByRole('link', { name: '合成第二頁學生' })).toHaveCount(0)
  await search.fill('合成')
  const searched = page.waitForRequest((request) => {
    const url = new URL(request.url())
    return url.pathname === rosterApi && url.searchParams.get('q') === '合成' && !url.searchParams.has('cursor')
  })
  await search.press('Enter')
  await searched

  const next = page.waitForRequest((request) => {
    const url = new URL(request.url())
    return url.pathname === rosterApi && url.searchParams.get('q') === '合成' && url.searchParams.get('cursor') === ROSTER_CURSOR
  })
  await panel.getByRole('button', { name: '載入更多' }).click()
  await next
  await expect(panel.getByRole('link', { name: '合成第二頁學生' })).toBeVisible()
  await panel.getByRole('link', { name: LONG_NAME }).click()
  await expect(page).toHaveURL(new RegExp(`${detail}/students/${ROSTER_STUDENT}$`))
  await page.getByRole('navigation', { name: 'breadcrumb' }).getByRole('link', { name: '學生名單' }).click()
  await expect(roster).toBeVisible()
  await page.getByRole('navigation', { name: 'breadcrumb' }).getByRole('link', { name: ROSTER_TITLE }).click()
  await expect(page.getByRole('tab', { name: '討論活動', selected: true })).toBeVisible()
  await expect(page).toHaveURL(new RegExp(`${detail}$`))
})

test('shows a skeleton, retries a read error and displays the empty roster', async ({ page, loginAs }) => {
  await loginAs('teacher')
  await open(page, `${detail}/students`, 'error-then-empty')
  const panel = page.getByRole('tabpanel', { name: '學生名單' })
  await expect(panel.locator('[aria-busy="true"]')).toBeVisible()
  await page.evaluate(() => {
    sessionStorage.removeItem('e2e-classroom-roster-loading')
    window.dispatchEvent(new Event('e2e-roster-resume'))
  })
  const alert = panel.getByRole('alert')
  await expect(alert).toContainText('系統發生錯誤')
  const retry = alert.getByRole('button', { name: '重試' })
  await expect44(retry)
  await page.evaluate(() => sessionStorage.setItem('e2e-classroom-roster-retry', 'ready'))
  await retry.click()
  await expect(panel.getByText(/名單是空的/)).toBeVisible()
  await expect(alert).toHaveCount(0)
  await expectNoOverflow(page)
  await expectNoA11yViolations(page)
})

test('keeps the archived roster readable and its membership controls disabled', async ({ page, loginAs }) => {
  await loginAs('teacher')
  await open(page, `/teacher/classrooms/${ARCHIVED_ROSTER_ROOM}/students`)
  await expect(page.getByRole('heading', { level: 1, name: ARCHIVED_ROSTER_TITLE })).toBeVisible()
  await expect(page.getByText('已封存（唯讀）', { exact: true })).toBeVisible()
  await expect(page.getByRole('link', { name: 'AI 模型設定' })).toHaveAttribute('href', `/teacher/classrooms/${ARCHIVED_ROSTER_ROOM}/ai`)
  const panel = page.getByRole('tabpanel', { name: '學生名單' })
  await expect(panel.getByRole('searchbox')).toBeEnabled()
  await expect(panel.getByRole('link', { name: LONG_NAME })).toHaveAttribute('href', new RegExp(`${ARCHIVED_ROSTER_ROOM}/students/${ROSTER_STUDENT}$`))
  await panel.getByRole('button', { name: `${LONG_NAME}的更多操作` }).click()
  await expect(page.getByRole('menuitem', { name: '移除' })).toHaveAttribute('aria-disabled', 'true')
  await page.keyboard.press('Escape')
  // 封存的教室唯讀：不提供匯入
  await expect(panel.getByRole('button', { name: '匯入學生名單' })).toHaveCount(0)
  await expect(panel.getByLabel('名單（姓名,學號）')).toHaveCount(0)
  await expectNoOverflow(page)
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'classroom-roster-archived.png')
})

test('an administrator uses the same roster with the admin return links', async ({ page, loginAs }) => {
  await loginAs('admin')
  const adminDetail = `/admin/classrooms/${ROSTER_ROOM}`
  await open(page, `${adminDetail}/students`)
  const panel = page.getByRole('tabpanel', { name: '學生名單' })
  await expect(panel.getByRole('link', { name: LONG_NAME })).toHaveAttribute('href', `${adminDetail}/students/${ROSTER_STUDENT}`, { timeout: 15_000 })
  await panel.getByRole('button', { name: `${LONG_NAME}的更多操作` }).click()
  await expect(page.getByRole('menuitem', { name: /重設.*密碼/ })).toBeVisible()
  await page.keyboard.press('Escape')
  await expect(page.getByRole('link', { name: '查看診斷紀錄' })).toHaveAttribute('href', `/admin/diagnostics?classroom_id=${ROSTER_ROOM}`)
  await expectNoOverflow(page)
  await expectNoA11yViolations(page)
})

test('a student cannot open the staff roster or send a roster request', async ({ page, loginAs }) => {
  await loginAs('student')
  const requests: string[] = []
  page.on('request', (request) => {
    if (new URL(request.url()).pathname === rosterApi) requests.push(request.url())
  })
  await open(page, `${detail}/students`)
  await expect(page.getByRole('heading', { name: '你沒有權限執行這個操作。' })).toBeVisible()
  await expect(page.getByRole('tab', { name: '學生名單' })).toHaveCount(0)
  expect(requests).toEqual([])
})

// #794：學生帳號頁的檔案選擇改成自訂按鈕，按鈕與未選檔提示跟著介面語言，不再顯示瀏覽器語言
test('labels the roster file picker in the interface language and shows the chosen file', async ({ page, loginAs }) => {
  await loginAs('teacher')
  await open(page, '/teacher/roster')
  await expect(page.getByText(LONG_EMAIL).first()).toBeVisible({ timeout: 15_000 })
  // 學生帳號頁的匯入在「新增學生」彈出視窗裡（Figma E04）
  await page.getByRole('button', { name: '新增學生' }).click()
  const browse = page.getByRole('dialog').getByRole('button', { name: '瀏覽檔案' })
  await expect(browse).toHaveAccessibleDescription('未選擇檔案')
  await expect44(browse)
  await expectNoOverflow(page)
  await expectNoA11yViolations(page)
  await page.keyboard.press('Escape')

  await page.getByRole('banner').getByRole('button', { name: /合成教師/ }).click()
  await page.getByLabel('語言').selectOption('en')
  await page.keyboard.press('Escape')
  await page.getByRole('button', { name: 'Add students' }).click()
  const english = page.getByRole('dialog').getByRole('button', { name: 'Browse files' })
  await expect(english).toHaveAccessibleDescription('No file selected')

  const chooser = page.waitForEvent('filechooser')
  await english.click()
  await (await chooser).setFiles({ name: 'section-b.csv', mimeType: 'text/csv', buffer: Buffer.from('合成甲,12345678D\n') })
  await expect(english).toHaveAccessibleDescription('section-b.csv')
  await expect(page.getByLabel('Roster (name,student ID)')).toHaveValue('合成甲,12345678D\n')
  await english.evaluate((element) => element.scrollIntoView({ block: 'center' }))
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'teacher-roster-file-picker.png', { fullPage: false })
})
