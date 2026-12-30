import { expect, expectNoA11yViolations, test, type E2eRole } from './fixtures'

/** 每頁的背景說明收在標題旁的圖示：用鍵盤與點擊都能打開，放得進畫面，觸控範圍至少 44。 */
const PAGES: { role: E2eRole; path: string; name: string; note: RegExp }[] = [
  { role: 'student', path: '/', name: '我的教室說明', note: /只顯示目前有可選活動的教室/ },
  { role: 'teacher', path: '/teacher/keys?search-key-test', name: 'API key 管理說明', note: /之後只顯示末四碼/ },
  { role: 'teacher', path: '/teacher/summaries', name: '學生總結說明', note: /已結束的活動對話可以打開看原文/ },
  { role: 'admin', path: '/admin/traces', name: '慢請求與追蹤說明', note: /不代表沒有發生過/ },
]

for (const { role, path, name, note } of PAGES) {
  test(`${path} keeps its background note behind the info icon`, async ({ page, loginAs }) => {
    await loginAs(role)
    await page.goto(path)
    const icon = page.getByRole('button', { name, exact: true })
    await expect(icon).toBeVisible()
    await expect(page.getByText(note)).toHaveCount(0)
    const box = (await icon.boundingBox())!
    expect(Math.min(box.width, box.height)).toBeGreaterThanOrEqual(44)

    await icon.focus()
    const tip = page.locator('.vedute-info-hint-content')
    await expect(tip).toContainText(note)
    const bounds = (await tip.boundingBox())!
    expect(bounds.x).toBeGreaterThanOrEqual(0)
    expect(bounds.x + bounds.width).toBeLessThanOrEqual(page.viewportSize()!.width)
    await expectNoA11yViolations(page)
    await page.keyboard.press('Escape')
    await expect(tip).toHaveCount(0)

    await icon.click()
    await expect(tip).toContainText(note)
  })
}
