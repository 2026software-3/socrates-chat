import { randomUUID } from 'node:crypto'
import { ACTIVITY, CLASSROOM } from './accounts'
import { expect, test } from './fixtures'

/** 跨角色：一方在畫面上做的事，另一方要經由真後端看到。 */
test('教師建立的草稿學生看不到，發布後才出現在學生的教室', async ({ page, loginAs }) => {
  const title = `合成活動 ${randomUUID().slice(0, 8)}`

  await loginAs('teacher')
  const room = page.getByRole('article').filter({ has: page.getByRole('heading', { name: CLASSROOM, exact: true }) })
  await room.getByRole('link', { name: '進入教室' }).click()
  const panel = page.getByRole('tabpanel', { name: '討論活動' })
  await panel.getByRole('button', { name: '+ 建立活動', exact: true }).click()
  const form = page.getByRole('dialog', { name: '建立討論活動' })
  await form.getByLabel('活動標題').fill(title)
  await form.getByRole('combobox', { name: '新增題目' }).press('ArrowDown')
  await page.getByRole('option', { name: ACTIVITY, exact: true }).click()
  await form.getByRole('button', { name: '加入題目', exact: true }).click()
  await form.getByRole('button', { name: '儲存草稿', exact: true }).click()
  const draft = panel.locator('[data-vedute-directory-row]').filter({ has: page.getByRole('link', { name: title, exact: true }) })
  await expect(draft.getByText('草稿', { exact: true })).toBeVisible()
  const teacherUrl = page.url()

  const studentSees = async () => {
    await page.context().clearCookies()
    await loginAs('student')
    await page.getByRole('link', { name: /^進入教室/ }).first().click()
    await expect(page.getByText(ACTIVITY).first()).toBeVisible()
    return page.getByText(title)
  }
  await expect(await studentSees()).toHaveCount(0)

  await page.context().clearCookies()
  await loginAs('teacher')
  await page.goto(teacherUrl)
  await draft.getByRole('button', { name: '發布', exact: true }).click()
  await page.getByRole('alertdialog').getByRole('button', { name: '確認發布', exact: true }).click()
  await expect(draft.getByText('進行中', { exact: true })).toBeVisible()

  await expect((await studentSees()).first()).toBeVisible()
})
