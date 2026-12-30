import { ACCOUNTS, ACTIVITY, AI_REPLY, STUDENT_NAME } from './accounts'
import { expect, test } from './fixtures'

test.describe('學生：登入 → 選活動 → 對話', () => {
  test('送出訊息後，串流回覆經由真後端出現，重新整理仍在', async ({ page, loginAs }) => {
    await loginAs('student')
    await expect(page.getByRole('heading', { level: 1, name: '我的教室' })).toBeVisible()
    await page.getByRole('link', { name: /^進入教室/ }).first().click()
    await expect(page.getByText(ACTIVITY).first()).toBeVisible()

    await page.getByRole('button', { name: /開始討論/ }).first().click()
    await page.waitForURL(/\/conversations\/[0-9a-f-]+$/)

    const mine = '我會拉桿，因為死一個人比死五個人好。'
    const reply = page.getByText(AI_REPLY, { exact: true })
    await page.getByLabel('訊息輸入').fill(mine)
    await page.getByRole('button', { name: '送出' }).click()
    await expect(reply).toBeVisible()

    // 資料真的存進資料庫：整頁重新載入後，兩則訊息都從後端讀回來
    await page.reload()
    await expect(page.getByText(mine)).toBeVisible()
    await expect(reply).toBeVisible()
  })

  test('登出後 session 失效，回到登入頁', async ({ page, loginAs }) => {
    await loginAs('student')
    // 登出在帳號選單裡；帳號按鈕的名稱是名單匯入的姓名（e2e_server.rs 的 STUDENT_NAME）
    await page.getByRole('banner').getByRole('button', { name: STUDENT_NAME }).click()
    await page.getByRole('button', { name: '登出' }).click()
    await expect(page).toHaveURL(/\/login$/)
    await page.goto('/')
    await expect(page).toHaveURL(/\/login$/)
  })

  test('密碼錯誤時留在登入頁並顯示後端的錯誤', async ({ page }) => {
    await page.goto('/login')
    await page.getByLabel('學號或電子郵件').fill(ACCOUNTS.student)
    await page.getByLabel('密碼', { exact: true }).fill('wrong-password')
    await page.getByRole('button', { name: '登入', exact: true }).click()
    await expect(page.getByRole('alert')).toHaveText('學號、電子郵件或密碼錯誤。')
  })
})
