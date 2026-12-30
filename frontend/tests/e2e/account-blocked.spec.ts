import type { Page } from '@playwright/test'
import { E2E_ACCOUNTS, E2E_ACCOUNT_BLOCK_KEY, E2E_PASSWORD, type E2eAccountBlock, type E2eRole } from '../../src/test/e2e-accounts'
import { expect, expectNoA11yViolations, expectScreenshot, test } from './fixtures'

async function block(page: Page, reason: E2eAccountBlock) {
  await page.addInitScript(({ key, value }) => {
    if (sessionStorage.getItem(key)) return
    sessionStorage.setItem(key, 'seeded')
    localStorage.setItem(key, value)
  }, { key: E2E_ACCOUNT_BLOCK_KEY, value: reason })
}

const unblock = (page: Page) => page.evaluate((key) => localStorage.removeItem(key), E2E_ACCOUNT_BLOCK_KEY)
const fitsWidth = (page: Page) => page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)

/** 量測外觀前移開游標，避免截到 hover 樣式。 */
async function expectLooksRight(page: Page, screenshot: string) {
  await page.mouse.move(0, 0)
  await expect(page.getByRole('banner').getByText('蘇格拉底・教室').last()).toBeVisible()
  expect(await fitsWidth(page)).toBe(true)
  await expectNoA11yViolations(page)
  await expectScreenshot(page, screenshot)
}

test('尚未開通：重新檢查仍未開通時留在原頁，加入名單後進入首頁', async ({ page, loginAs }) => {
  await block(page, 'pending')
  await loginAs('student')
  const card = page.getByRole('alertdialog', { name: '尚未開通' })
  await expect(card.getByText(`目前登入的帳號：${E2E_ACCOUNTS.student}`)).toBeVisible()
  await expect(card.getByRole('button', { name: '改用其他帳號登入' })).toHaveCSS('padding-left', '0px')
  await expectLooksRight(page, 'pending.png')

  const recheck = card.getByRole('button', { name: '我已被加入，重新檢查' })
  const checked = page.waitForResponse('**/api/me')
  await recheck.click()
  await checked
  await expect(card).toBeVisible()
  await unblock(page)
  await recheck.click()
  await expect(page.getByRole('heading', { level: 1, name: '我的教室' })).toBeVisible()
})

test('尚未開通：可以改用其他帳號登入', async ({ page, loginAs }) => {
  await block(page, 'pending')
  await loginAs('student')
  await page.getByRole('button', { name: '改用其他帳號登入' }).click()
  await expect(page.getByLabel('學號或電子郵件')).toBeVisible()
})

test('帳號停用：說明原因，可以返回登入', async ({ page, loginAs }) => {
  await loginAs('student')
  await page.evaluate(([key, value]) => localStorage.setItem(key, value), [E2E_ACCOUNT_BLOCK_KEY, 'disabled'] as const)
  await page.goto('/')
  const card = page.getByRole('alertdialog', { name: '帳號已停用' })
  await expect(card).toBeVisible()
  await expectLooksRight(page, 'disabled.png')

  await unblock(page)
  await card.getByRole('button', { name: '返回登入' }).click()
  await expect(page.getByLabel('學號或電子郵件')).toBeVisible()
})

test('登出沒有成功時留在原頁說明原因，重試後才離開', async ({ page, loginAs }) => {
  await loginAs('student')
  await page.evaluate(() => localStorage.setItem('socrates:e2e-fail-once', '/api/auth/logout'))
  await page.getByRole('banner').getByRole('button', { name: /合成學生/ }).click()
  await page.getByRole('button', { name: '登出' }).click()
  await expect(page.locator('.vedute-toast').getByText('系統發生錯誤，請稍後再試。')).toBeVisible()
  await expect(home(page)).toBeVisible()
  expect(await fitsWidth(page)).toBe(true)
  await expectNoA11yViolations(page)

  await page.reload() // 真的還在登入
  await expect(home(page)).toBeVisible()
  await page.evaluate(() => localStorage.setItem('socrates:e2e-fail-once', '/api/auth/logout'))
  await page.getByRole('banner').getByRole('button', { name: /合成學生/ }).click()
  await page.getByRole('button', { name: '登出' }).click()
  await page.getByRole('button', { name: '重試' }).click()
  await expect(page.getByLabel('學號或電子郵件')).toBeVisible()
  await expect(page.locator('.vedute-toast').getByText('系統發生錯誤，請稍後再試。')).toBeHidden()
})

test('維護中：顯示公告，恢復後重新檢查就離開', async ({ page }) => {
  await block(page, 'maintenance')
  await page.goto('/')
  const card = page.getByRole('region', { name: '系統維護中' })
  // 這裡沒有先登入，整個 app 的首次載入都算在這一步
  await expect(card).toBeVisible({ timeout: 15_000 })
  await expect(page.getByRole('region', { name: '公告' })).toContainText('預計上午 10 點恢復')
  await expect(card.getByRole('link', { name: '管理者登入' })).toHaveAttribute('href', '/login')
  await expectLooksRight(page, 'maintenance.png')

  await unblock(page)
  await card.getByRole('button', { name: '重新檢查' }).click()
  await expect(page.getByLabel('學號或電子郵件')).toBeVisible()
})

async function signInAs(page: Page, role: E2eRole) {
  await page.evaluate(() => fetch('/api/auth/logout', { method: 'POST' }))
  await page.goto('/login')
  await page.getByLabel('學號或電子郵件').fill(E2E_ACCOUNTS[role])
  await page.getByLabel('密碼', { exact: true }).fill(E2E_PASSWORD)
  await page.getByRole('button', { name: '登入', exact: true }).click()
  await page.waitForURL((url) => url.pathname !== '/login')
}

const home = (page: Page) => page.getByRole('heading', { level: 1, name: '我的教室' })

test('另一個分頁改用其他帳號登入：說明原因，可以改用目前的帳號', async ({ page, context, loginAs }) => {
  await loginAs('teacher')
  await expect(home(page)).toBeVisible()

  const other = await context.newPage()
  await other.goto('/')
  await expect(home(other)).toBeVisible()
  // 同一個帳號在別的分頁載入時，這個分頁不受影響
  await expect(home(page)).toBeVisible()
  await signInAs(other, 'student')

  const card = page.getByRole('alertdialog', { name: '你已在另一個分頁登入其他帳號' })
  await expect(card).toBeVisible()
  await expect(card.getByRole('link', { name: '改用目前登入的帳號' })).toBeFocused()
  await expectLooksRight(page, 'switched.png')
  expect(await page.evaluate(() => localStorage.getItem('signed-in-account'))).toBeNull()

  await card.getByRole('link', { name: '改用目前登入的帳號' }).click()
  await expect(home(page)).toBeVisible()
  // 教師的首頁會轉到 /teacher/classrooms，留在 / 表示已換成學生
  await expect(page).toHaveURL('/')
})

test('原帳號重新登入後，原分頁打到一半的內容還在', async ({ page, context, loginAs }) => {
  await loginAs('teacher')
  await page.getByRole('button', { name: '建立教室' }).first().click()
  const name = page.getByRole('dialog').getByRole('textbox').first()
  await name.fill('合成 B 班')

  const other = await context.newPage()
  await other.goto('/')
  await expect(home(other)).toBeVisible()
  await signInAs(other, 'student')
  const card = page.getByRole('alertdialog', { name: '你已在另一個分頁登入其他帳號' })
  await expect(card).toBeVisible()
  // 在提醒上按 Esc 或點空白處，都不能關掉提醒或底下的視窗
  await page.keyboard.press('Escape')
  await card.getByRole('heading').click()
  await expect(card).toBeVisible()

  await expect(home(other)).toBeVisible()
  await signInAs(other, 'teacher')
  await expect(card).toBeHidden()
  await expect(name).toHaveValue('合成 B 班')
})

for (const [lang, title] of [['en', 'Not enabled yet'], ['es', 'Aún no habilitado']] as const) {
  test(`尚未開通 ${lang}：可以切換語言，文字不會超出畫面`, async ({ page, loginAs }) => {
    await block(page, 'pending')
    await loginAs('student')
    await page.getByRole('combobox', { name: '語言' }).selectOption(lang)
    await expect(page.getByRole('heading', { level: 1, name: title })).toBeVisible()
    expect(await fitsWidth(page)).toBe(true)
  })
}
