import { E2E_ACCOUNTS, E2E_PASSWORD } from '../../src/test/e2e-accounts'
import { expect, expectNoA11yViolations, expectScreenshot, test } from './fixtures'

test.describe('student login → home', () => {
  test('shows the login page without accessibility violations', async ({ page }) => {
    await page.goto('/login')
    await expect(page.getByRole('button', { name: '使用 Google 登入' })).toBeVisible()
    await expectNoA11yViolations(page)
    await expectScreenshot(page, 'login.png')
  })

  test('rejects a wrong password with a translated message', async ({ page }) => {
    await page.goto('/login')
    await page.getByLabel('學號或電子郵件').fill(E2E_ACCOUNTS.student)
    await page.getByLabel('密碼').fill(`${E2E_PASSWORD}-wrong`)
    await page.getByRole('button', { name: '登入', exact: true }).click()
    await expect(page.getByRole('alert')).toHaveText('學號、電子郵件或密碼錯誤。')
    await expect(page).toHaveURL(/\/login$/)
  })

  test('opens a classroom from the student directory and returns', async ({ page, loginAs }, testInfo) => {
    await loginAs('student')
    await page.evaluate(() => sessionStorage.setItem('socrates:e2e-my-classrooms', 'list'))
    await page.reload()
    await expect(page.getByRole('heading', { level: 1, name: '我的教室' })).toBeVisible()
    const list = page.getByRole('list', { name: '目前有可選活動的教室' })
    const cards = list.getByRole('article')
    await expect(cards).toHaveCount(3)
    await expect(list.getByText('2 項可選活動')).toBeVisible()
    await expect(list.getByText(/2026 年 11 月 15 日/)).toBeVisible()
    await page.evaluate(() => document.fonts.ready)
    const [a, b, c] = await cards.evaluateAll((items) => items.map((node) => {
      const { x, y, height } = node.getBoundingClientRect()
      const action = node.querySelector('a')!.getBoundingClientRect()
      return { x, y, height, actionHeight: action.height, actionBottom: action.bottom }
    }))
    expect(a!.actionHeight).toBeGreaterThanOrEqual(44)
    if (testInfo.project.name === 'mobile') {
      expect(a!.x).toBe(b!.x)
      expect(b!.y).toBeGreaterThan(a!.y)
    } else {
      expect(a!.y).toBe(b!.y)
      expect(a!.height).toBe(b!.height)
      expect(a!.actionBottom).toBe(b!.actionBottom)
      if (testInfo.project.name === 'desktop') expect(a!.y).toBe(c!.y)
      else expect(c!.y).toBeGreaterThan(a!.y)
    }
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(page.viewportSize()!.width)
    await expectNoA11yViolations(page)
    await expectScreenshot(page, 'student-home.png')
    const enter = list.getByRole('link', { name: '進入教室：合成 A 班' })
    await enter.focus()
    await page.keyboard.press('Enter')
    await expect(page).toHaveURL(/\/classrooms\/room-a\/activities$/)
    await expect(page.getByText('什麼是正義？')).toBeVisible()
    await expect(page.getByText('合成活動：自由是什麼？')).toHaveCount(0)
    const search = page.getByRole('searchbox')
    await search.fill('勇氣')
    await expect(page.getByText('勇氣是一種知識嗎？')).toBeVisible()
    await page.getByRole('link', { name: '返回我的教室' }).click()
    await expect(list).toBeVisible()
  })

  test('retries the catalog, explains an empty result and handles unavailable classroom links', async ({ page, loginAs }) => {
    await loginAs('student')
    await page.evaluate(() => sessionStorage.setItem('socrates:e2e-my-classrooms', 'error'))
    await page.reload()
    await expect(page.getByRole('alert')).toContainText('系統發生錯誤')
    await expectNoA11yViolations(page)
    await page.evaluate(() => sessionStorage.setItem('socrates:e2e-my-classrooms', 'empty'))
    await page.getByRole('button', { name: '重試' }).click()
    await expect(page.getByText('目前沒有可選活動的教室。')).toBeVisible()
    await expectNoA11yViolations(page)
    await page.goto('/classrooms/unknown/activities')
    await expect(page.getByText('目前無法查看這間教室的可選活動。')).toBeVisible()
    await expect(page.getByRole('searchbox')).toHaveCount(0)
    await page.getByRole('link', { name: '返回我的教室' }).click()
    await expect(page.getByRole('heading', { level: 1, name: '我的教室' })).toBeVisible()
  })
})

test.describe('other roles', () => {
  test('a teacher lands on 我的教室', async ({ page, loginAs }) => {
    await loginAs('teacher')
    await expect(page).toHaveURL(/\/teacher\/classrooms$/)
    await expect(page.getByRole('heading', { level: 1, name: '我的教室' })).toBeVisible()
    await expect(page.getByText('合成 A 班')).toBeVisible()
  })

  test('an admin lands on the admin home', async ({ page, loginAs }) => {
    await loginAs('admin')
    await expect(page).toHaveURL(/\/admin$/)
    await expect(page.getByRole('heading', { level: 1 })).toBeVisible()
  })
})
