import { expect, expectNoA11yViolations, expectScreenshot, test } from './fixtures'

test.describe('staff account page (teacher and admin Vedute layout)', () => {
  test('teacher views profile card, edits display name in place, and opens change password dialog with a11y and screenshots', async ({
    page,
    loginAs,
  }) => {
    test.setTimeout(60_000)
    await loginAs('teacher')
    await page.goto('/account')

    await expect(page.getByRole('heading', { level: 1, name: '帳號' })).toBeVisible()
    await expect(page.getByRole('tablist')).toHaveCount(0)
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true)
    await expectNoA11yViolations(page)
    await expectScreenshot(page, 'teacher-account.png')

    // 顯示名稱就地編輯：空白不能存，改名後回到檢視並顯示 Toast
    const card = page.getByRole('region', { name: '帳號' })
    await expect(card.getByText('所屬教室')).toHaveCount(0)
    await card.getByRole('button', { name: '編輯顯示名稱' }).click()
    const nameInput = card.getByLabel('顯示名稱')
    await nameInput.fill('')
    await card.getByRole('button', { name: '儲存' }).click()
    await expect(card.getByText('名稱不可空白，請重新輸入。')).toBeVisible()
    await expectNoA11yViolations(page)

    await nameInput.fill('蘇格拉底教師')
    await card.getByRole('button', { name: '儲存' }).click()
    await expect(card.getByText('蘇格拉底教師')).toBeVisible()
    await expect(page.getByText('顯示名稱已更新為「蘇格拉底教師」。').last()).toBeVisible()
    await page.getByRole('button', { name: '關閉通知' }).click()

    // 安全設定：只有「更改密碼」，沒有 Google 帳號連結
    const security = page.getByRole('region', { name: '安全設定' })
    await expect(security.getByRole('heading', { name: 'Google 帳號' })).toHaveCount(0)
    await security.getByRole('button', { name: '更改密碼' }).click()
    const dialog = page.getByRole('dialog', { name: '更改密碼' })
    await expect(dialog).toBeVisible()
    await expectNoA11yViolations(page)
    await page.keyboard.press('Escape')
    await expect(dialog).toBeHidden()
  })

  test('admin-only account renders Vedute profile card and security settings with a11y and screenshots', async ({
    page,
    loginAs,
  }) => {
    await loginAs('admin')
    await page.goto('/account')

    await expect(page.getByRole('heading', { level: 1, name: '帳號' })).toBeVisible()
    const card = page.getByRole('region', { name: '帳號' })
    await expect(card.getByText('管理者', { exact: true })).toBeVisible()
    await expect(card.getByText('所屬教室')).toHaveCount(0)
    const security = page.getByRole('region', { name: '安全設定' })
    await expect(security.getByRole('button', { name: '更改密碼' })).toBeVisible()
    await expect(security.getByRole('heading', { name: 'Google 帳號' })).toHaveCount(0)

    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true)
    await expectNoA11yViolations(page)
    await expectScreenshot(page, 'admin-account.png')
  })
})
