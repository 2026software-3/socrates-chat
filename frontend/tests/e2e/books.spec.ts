import type { Page } from '@playwright/test'
import { ACTIVITY_ROOM } from '../../src/test/e2e-classroom-activities-data'
import { DISTRIBUTION_ACTIVITY, DISTRIBUTION_SCENARIO } from '../../src/test/e2e-classroom-distribution-data'
import { expect, expectNoA11yViolations, expectScreenshot, test } from './fixtures'

async function open(page: Page, path = '/teacher/books', scenario = 'library') {
  await page.evaluate((value) => sessionStorage.setItem('e2e-books', value), scenario)
  await page.goto(path)
  // The shell renders before the lazy staff route and its catalog request.
  if (path.endsWith('/books')) await page.getByRole('tablist', { name: '共用書庫' }).waitFor()
}
const button = (page: Page, name: string) => page.getByRole('button', { name, exact: true })

test('browses editions and imports a searched title', async ({ page, loginAs }, info) => {
  await loginAs('teacher')
  await open(page)
  const more = button(page, '版本「正義的兩難」的更多操作')
  // The actions stay on one line at every width; narrow screens edit from the menu.
  expect((await more.boundingBox())!.y).toBe((await button(page, '查看「正義的兩難」').boundingBox())!.y)
  if (info.project.name === 'mobile') {
    await expect(button(page, '編輯「正義的兩難」')).toBeHidden()
    await more.click()
    await page.getByRole('menuitem', { name: '編輯「正義的兩難」' }).click()
    await expect(page.getByLabel('書名（必填）')).toHaveValue('正義的兩難')
    await button(page, '取消').click()
  } else await expect(button(page, '編輯「正義的兩難」')).toBeVisible()
  await expect(button(page, '編輯「A Question of Justice」')).toHaveCount(0)
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'library.png')
  await button(page, '收合').press('Enter')
  await expect(button(page, '查看「A Question of Justice」')).toHaveCount(0)
  await button(page, '展開 2 個版本').press('Enter')
  await button(page, '查看「正義的兩難」').click()
  await button(page, '關閉').click()
  await button(page, '新增書目').click()
  const query = page.getByLabel('外部書目搜尋（書名、作者或 ISBN）')
  await query.fill('倫理學')
  await query.press('Enter')
  await expect(button(page, '選擇此版本')).toBeVisible()
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'search.png', { fullPage: false })
  await button(page, '選擇此版本').click()
  await expect(page.getByLabel('書名（必填）')).toHaveValue('倫理學入門')
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'confirm.png', { fullPage: false })
  await button(page, '儲存書目').click()
  await expect(page.getByRole('dialog', { name: '其他版本：倫理學入門' })).toBeVisible()
  await expect(page.locator('.vedute-toast').getByText('「倫理學入門」已加入共用書庫。')).toBeVisible()
  await expectNoA11yViolations(page)
  await button(page, '關閉').click()
  await expect(page.getByRole('heading', { name: '倫理學入門', level: 2 })).toBeVisible()
})

test('retries a failed library read and shows the empty state', async ({ page, loginAs }) => {
  await loginAs('teacher')
  await open(page, '/teacher/books', 'retry')
  await expect(page.getByRole('alert')).toBeVisible()
  await expectNoA11yViolations(page)
  await page.evaluate(() => sessionStorage.setItem('e2e-books', 'empty'))
  await button(page, '重試').click()
  await expect(page.getByText('共用書庫尚無書目。')).toBeVisible()
  await expectNoA11yViolations(page)
})

test('admin checks deletion impact and cancels', async ({ page, loginAs }) => {
  await loginAs('admin')
  await open(page, '/admin/books')
  await button(page, '版本「正義的兩難」的更多操作').click()
  await page.getByRole('menuitem', { name: '永久刪除「正義的兩難」' }).click()
  await expect(page.getByText('影響 1 份題目書單、2 份活動題目書單。')).toBeVisible()
  await expectNoA11yViolations(page)
  await button(page, '取消').click()
  await expect(button(page, '查看「A Question of Justice」')).toBeVisible()
})

for (const activity of [false, true])
  test(`edits and saves the ${activity ? 'activity' : 'topic'} reading list`, async ({ page, loginAs }) => {
    await loginAs('teacher')
    if (activity) {
      await page.evaluate((key) => sessionStorage.setItem(key, 'management'), DISTRIBUTION_SCENARIO)
      await open(page, `/teacher/classrooms/${ACTIVITY_ROOM}/activities/${DISTRIBUTION_ACTIVITY}`)
      const trigger = button(page, '本題書單')
      await trigger.waitFor()
      const size = await trigger.boundingBox()
      expect(size?.width).toBeGreaterThanOrEqual(44)
      expect(size?.height).toBeGreaterThanOrEqual(44)
      await trigger.click()
    } else {
      await open(page, '/teacher/topics')
      await button(page, '「公平的選擇」的更多操作').click()
      await page.getByRole('menuitem', { name: '預設書單' }).click()
    }
    await button(page, '將「正義的兩難」移出書單').press('Enter')
    await button(page, '復原移出「正義的兩難」').click()
    await button(page, '將「選擇與責任」加入書單').click()
    await expect(page.getByText('待加入 1 本，待移除 0 本')).toBeVisible()
    await expectNoA11yViolations(page)
    await expectScreenshot(page, activity ? 'activity-list.png' : 'topic-list.png', { fullPage: false })
    await page.keyboard.press('Escape')
    const leaving = page.getByRole('alertdialog', { name: '不儲存就關閉？' })
    await expect(leaving).toBeVisible()
    await expectNoA11yViolations(page)
    await leaving.getByRole('button', { name: '取消' }).click()
    await expect(button(page, '儲存書單')).toBeInViewport({ ratio: 1 })
    await button(page, '儲存書單').click()
    await expect(page.locator('.vedute-toast').getByText('書單已儲存。')).toBeVisible()
  })
