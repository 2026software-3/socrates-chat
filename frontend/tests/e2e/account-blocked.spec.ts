import type { Page } from '@playwright/test'
import { E2E_ACCOUNTS, E2E_ACCOUNT_BLOCK_KEY, type E2eAccountBlock } from '../../src/test/e2e-accounts'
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
  await expect(page.getByRole('banner').getByText('蘇格拉底・教室')).toBeVisible()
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

for (const [lang, title] of [['en', 'Not enabled yet'], ['es', 'Aún no habilitado']] as const) {
  test(`尚未開通 ${lang}：可以切換語言，文字不會超出畫面`, async ({ page, loginAs }) => {
    await block(page, 'pending')
    await loginAs('student')
    await page.getByRole('combobox', { name: '語言' }).selectOption(lang)
    await expect(page.getByRole('heading', { level: 1, name: title })).toBeVisible()
    expect(await fitsWidth(page)).toBe(true)
  })
}
