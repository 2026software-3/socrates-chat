import { E2E_PASSWORD } from '../../src/test/e2e-accounts'
import { expect, expectNoA11yViolations, expectScreenshot, test } from './fixtures'

test.describe('profile tabs (settings, stats, privacy) and activity detail', () => {
  test('student profile switches between settings, stats, and privacy tabs with a11y and screenshots', async ({
    page,
    loginAs,
  }) => {
    test.setTimeout(60_000)
    await loginAs('student')
    await page.goto('/account')

    await expect(page.getByRole('heading', { level: 1, name: '個人檔案' })).toBeVisible()
    await expect(page.getByText('學號', { exact: true })).toBeVisible()
    await expect(page.getByText('12345678A', { exact: true })).toBeVisible()
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true)
    await expectNoA11yViolations(page)
    await expectScreenshot(page, 'account-settings.png')

    // 顯示名稱就地編輯：空白不能存，改名後回到檢視並顯示 Toast
    const card = page.getByRole('region', { name: '個人檔案' })
    await card.getByRole('button', { name: '編輯顯示名稱' }).click()
    const nameInput = card.getByLabel('顯示名稱')
    await nameInput.fill('')
    await card.getByRole('button', { name: '儲存' }).click()
    await expect(card.getByText('名稱不可空白，請重新輸入。')).toBeVisible()
    await expectNoA11yViolations(page)
    await expectScreenshot(page, 'account-profile-name-error.png')
    await nameInput.fill('蘇格拉底學生')
    await card.getByRole('button', { name: '儲存' }).click()
    await expect(card.getByText('蘇格拉底學生')).toBeVisible()
    await expect(page.getByText('顯示名稱已更新為「蘇格拉底學生」。').last()).toBeVisible()
    const dismissNotification = page.getByRole('button', { name: '關閉通知' })
    await dismissNotification.click()
    await expect(dismissNotification).toBeHidden()
    const security = page.getByRole('region', { name: '安全設定' })
    await expect(security.getByRole('button', { name: '更改密碼' })).toBeVisible()

    // 取消 Google 連結：先彈出視窗說明後果，可以改選「保留連結」
    await security.getByRole('button', { name: '取消連結' }).click()
    const unlinkDialog = page.getByRole('alertdialog', { name: '取消連結 Google 帳號？' })
    await expect(unlinkDialog.getByRole('button', { name: '先更改密碼' })).toBeVisible()
    await expectNoA11yViolations(page)
    await expectScreenshot(page, 'account-unlink-google.png')
    await unlinkDialog.getByRole('button', { name: '保留連結' }).click()
    await expect(unlinkDialog).toBeHidden()

    // 點擊切換至「統計資料」頁籤
    const statsTab = page.getByRole('tab', { name: '統計資料' })
    // 個人資料列數會影響開啟解除連結視窗時的捲動位置。從頁首切換，固定截圖中的導覽列位置。
    await page.evaluate(() => window.scrollTo(0, 0))
    await statsTab.click()
    await expect(statsTab).toHaveAttribute('aria-selected', 'true')
    await expect(page.getByRole('heading', { name: '最近完成的討論' })).toBeVisible()
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true)
    await expectNoA11yViolations(page)
    await expectScreenshot(page, 'account-stats.png')

    // 點擊切換至「隱私設定」頁籤
    const privacyTab = page.getByRole('tab', { name: '隱私設定' })
    await privacyTab.click()
    await expect(privacyTab).toHaveAttribute('aria-selected', 'true')
    await expect(page.getByRole('heading', { name: '同學看得到什麼' })).toBeVisible()
    await expect(page.getByRole('heading', { name: '同學看到的樣子（預覽）' })).toBeVisible()
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true)
    await expectNoA11yViolations(page)
    await expectScreenshot(page, 'account-privacy.png')
  })

  test('student confirms the current password before linking another Google account', async ({ page, loginAs }) => {
    await loginAs('student')
    await page.goto('/account')
    const security = page.getByRole('region', { name: '安全設定' })
    await security.getByRole('button', { name: '改連結其他 Google 帳號' }).click()
    const linkDialog = page.getByRole('alertdialog', { name: '連結前先確認密碼' })
    await linkDialog.getByLabel('目前密碼').fill('synthetic-wrong')
    await linkDialog.getByRole('button', { name: '前往 Google' }).click()
    await expect(linkDialog.getByText('目前密碼不正確。')).toBeVisible()
    await expectNoA11yViolations(page)
    await expectScreenshot(page, 'account-link-google.png')
    await linkDialog.getByLabel('目前密碼').fill(E2E_PASSWORD)
    await linkDialog.getByRole('button', { name: '前往 Google' }).click()
    await expect(page.getByText('已連結 Google 帳號。').last()).toBeVisible()
  })

  test('student opens classroom activity detail from home with a11y and screenshots', async ({ page, loginAs }) => {
    await loginAs('student')
    await page.getByRole('link', { name: '進入教室：合成 A 班' }).click()

    // 點擊教室活動「什麼是正義？」底下的題目進入活動詳細頁
    await page.getByRole('link', { name: /正義是強者的利益嗎？/ }).first().click()
    await expect(page).toHaveURL(/\/topics\/topic-justice\?activity=act-1$/)

    await expect(page.getByRole('heading', { level: 1, name: '什麼是正義？' })).toBeVisible()
    await expect(page.getByRole('heading', { level: 2, name: '正義是強者的利益嗎？' })).toBeVisible()
    await expect(page.getByText('討論題目')).toBeVisible()
    await expect(page.getByText('進行中')).toBeVisible()
    await expect(page.getByRole('heading', { name: '活動說明' })).toBeVisible()
    await expect(page.getByRole('heading', { name: '引導問題' })).toBeVisible()
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true)

    await expectNoA11yViolations(page)
    await expectScreenshot(page, 'activity-detail.png')
  })

  test('the avatar wears the outfit in use and falls back to the first letter', async ({ page, loginAs }) => {
    await page.addInitScript(() => {
      sessionStorage.setItem('socrates:e2e-student-shop', 'shop')
      sessionStorage.setItem('socrates:e2e-outfits', JSON.stringify([1, 2, 3].map((number) => (
        { number, active: number === 2, clothes: 'top_06', shoes: 'sandals', accessory: 'round', hat: 'mortarboard' }
      ))))
    })
    await loginAs('student')
    await page.goto('/account')
    const card = page.getByRole('region', { name: '個人檔案' })
    const account = page.getByRole('banner').locator('[aria-controls="vedute-account-menu"]')
    await expect(account.locator('[data-slot="avatar"] img')).toHaveCount(4)
    const name = await account.textContent()
    await expect(account).toHaveAccessibleName(name!)
    await expectNoA11yViolations(page)
    await expectScreenshot(card, 'account-avatar-outfit.png')

    await page.addInitScript(() => sessionStorage.setItem('socrates:e2e-student-shop', 'outfits-error'))
    await page.reload()
    await expect(account.locator('[data-slot="avatar"]')).toHaveText([...name!][0]!)
    await expect(account).toHaveAccessibleName(name!)
    await expect(account.locator('img')).toHaveCount(0)
  })
})
