import type { Page } from '@playwright/test'
import { E2E_TEMP_PASSWORD_KEY } from '../../src/test/e2e-accounts'
import { expect, expectNoA11yViolations, expectScreenshot, test } from './fixtures'

const TEMP_PASSWORD = 'temp-password'
const COLOR_CHALK = 'rgb(169, 68, 43)'

const current = (page: Page) => page.getByLabel('目前密碼')
const next = (page: Page) => page.getByLabel('新密碼', { exact: true })
const confirm = (page: Page) => page.getByLabel('確認新密碼')
const submit = (page: Page) => page.getByRole('button', { name: '更改密碼' })

async function fillAndSubmit(page: Page, values: { current: string; next: string; confirm: string }) {
  await current(page).fill(values.current)
  await next(page).fill(values.next)
  await confirm(page).fill(values.confirm)
  await submit(page).click()
}

/** 焦點時下緣的紅粉筆線：背景第一層的寬度由 0 畫到 100%。 */
const chalkLine = (page: Page) => current(page).evaluate((input) => {
  const style = getComputedStyle(input)
  return { width: style.backgroundSize.split(' ')[0], image: style.backgroundImage, duration: style.transitionDuration }
})

test.beforeEach(async ({ page, loginAs }) => {
  await page.addInitScript(({ key, value }) => {
    if (sessionStorage.getItem(key)) return
    sessionStorage.setItem(key, 'seeded')
    localStorage.setItem(key, value)
  }, { key: E2E_TEMP_PASSWORD_KEY, value: TEMP_PASSWORD })
  await loginAs('student')
  await expect(page.getByRole('heading', { level: 1, name: '更改密碼' })).toBeVisible()
  // 登入按鈕的位置剛好疊在「更改密碼」上，移開游標避免截到 hover 樣式
  await page.mouse.move(0, 0)
})

test('臨時密碼登入後先改密碼，完成後進入首頁', async ({ page }) => {
  await expect(page.getByRole('navigation', { name: '主導覽' })).toHaveCount(0)
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true)
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'change-password.png')

  await fillAndSubmit(page, { current: TEMP_PASSWORD, next: 'new-password-1', confirm: 'new-password-1' })
  await expect(page.getByRole('heading', { name: '更改密碼' })).toHaveCount(0)
  await expect(page.getByRole('heading', { level: 1, name: '我的教室' })).toBeVisible()
})

test('兩次新密碼不一致、目前密碼錯誤時說明原因，留在原頁可以重填', async ({ page }) => {
  await fillAndSubmit(page, { current: 'wrong-password', next: 'new-password-1', confirm: 'new-password-2' })
  await expect(page.getByRole('alert')).toHaveText('兩次輸入的新密碼不一致。')
  await expect(confirm(page)).toHaveAttribute('aria-invalid', 'true')
  await page.mouse.move(0, 0)
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'change-password-mismatch.png')

  await confirm(page).fill('new-password-1')
  await submit(page).click()
  await expect(page.getByRole('alert')).toHaveText('目前密碼不正確。')
  await expect(confirm(page)).not.toHaveAttribute('aria-invalid')
  await expect(submit(page)).toBeEnabled()
})

test('矮手機上表單不蓋住版畫右下的蘇格拉底', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 667 })
  const main = (await page.getByRole('main').boundingBox())!
  const card = (await page.getByRole('region', { name: '更改密碼' }).boundingBox())!
  // 他的頭頂在版畫由下往上 27% 的地方
  expect(card.y + card.height).toBeLessThanOrEqual(main.y + main.height * 0.73)
})

test('焦點時下緣的紅粉筆線畫開；減少動態時直接到位', async ({ page }) => {
  await expect(current(page)).not.toBeFocused()
  expect(await chalkLine(page)).toMatchObject({ width: '0px', duration: '0s' })
  await current(page).focus()
  const still = await chalkLine(page)
  expect(still.width).toBe('100%')
  expect(still.image).toContain(COLOR_CHALK)

  await current(page).blur()
  await page.emulateMedia({ reducedMotion: 'no-preference' })
  expect((await chalkLine(page)).duration).toBe('0.32s')
  await current(page).focus()
  await expect.poll(async () => (await chalkLine(page)).width).toBe('100%')
})

for (const [lang, title] of [['en', 'Change password'], ['es', 'Cambiar contraseña']] as const) {
  test(`${lang}：文字放得下，不會超出畫面`, async ({ page }) => {
    await page.getByRole('combobox', { name: '語言' }).selectOption(lang)
    await expect(page.getByRole('heading', { level: 1, name: title })).toBeVisible()
    await expect(page.getByRole('button', { name: title })).toBeVisible()
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true)
  })
}
