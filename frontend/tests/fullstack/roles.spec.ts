import { CLASSROOM } from './accounts'
import { expect, test } from './fixtures'

test.describe('角色與權限（由真後端判斷）', () => {
  test('教師登入後看到自己建立的教室', async ({ page, loginAs }) => {
    await loginAs('teacher')
    await expect(page).toHaveURL(/\/teacher\/classrooms$/)
    await expect(page.getByRole('heading', { level: 1, name: '我的教室' })).toBeVisible()
    await expect(page.getByText(CLASSROOM)).toBeVisible()
  })

  test('管理者登入後進入後台', async ({ page, loginAs }) => {
    await loginAs('admin')
    await expect(page).toHaveURL(/\/admin/)
  })

  test('學生的 session 打管理者 API 會被後端拒絕', async ({ page, loginAs }) => {
    await loginAs('student')
    // 瀏覽器帶著 cookie 直接打：授權由後端把關，不是前端藏選單
    const status = await page.evaluate(async () => (await fetch('/api/admin/teachers')).status)
    expect(status).toBe(403)
  })

  test('未登入打需要登入的 API 回 401', async ({ request }) => {
    expect((await request.get('/api/me')).status()).toBe(401)
  })
})
