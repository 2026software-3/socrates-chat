import type { Locator, Page } from '@playwright/test'
import { ACTIVITY_ROOM, ACTIVITY_TITLES, ARCHIVED_ACTIVITY_ROOM } from '../../src/test/e2e-classroom-activities-data'
import {
  ARCHIVED_ROOM_ACTIVITY, DISTRIBUTION_ACTIVITY, DISTRIBUTION_SCENARIO, DISTRIBUTION_TOPIC, LONG_CLAIM, LONG_REASON, OTHER_ACTIVITY,
} from '../../src/test/e2e-classroom-distribution-data'
import { expect, expectNoA11yViolations, expectScreenshot, test } from './fixtures'

const room = `/teacher/classrooms/${ACTIVITY_ROOM}`
const activity = `${room}/activities/${DISTRIBUTION_ACTIVITY}`
const api = '/api/dashboard/class'
const distributionTab = '論點分佈'
const title = '電車難題'

async function open(page: Page, url: string, scenario = 'management') {
  await page.evaluate(({ key, value }) => sessionStorage.setItem(key, value), { key: DISTRIBUTION_SCENARIO, value: scenario })
  await page.goto(url)
}

function topic(page: Page, name = title) {
  return page.locator('section').filter({ has: page.getByRole('heading', { name, level: 3, exact: true }) }).last()
}

async function expect44(control: Locator) {
  await expect(control).toBeVisible()
  const bounds = await control.boundingBox()
  expect(bounds?.width).toBeGreaterThanOrEqual(44)
  expect(bounds?.height).toBeGreaterThanOrEqual(44)
}

async function expectNoOverflow(control: Locator) {
  expect(await control.evaluate((element) => element.scrollWidth - element.clientWidth)).toBeLessThanOrEqual(0)
}

async function capture(page: Page, name: string, dialog?: Locator) {
  await page.mouse.move(0, 0)
  if (dialog) {
    await dialog.evaluate((element: HTMLElement) => element.focus())
    await expect(dialog.locator('button:focus-visible')).toHaveCount(0)
  } else {
    await page.evaluate(() => {
      if (document.activeElement instanceof HTMLElement) document.activeElement.blur()
      window.scrollTo(0, 0)
    })
  }
  await expectScreenshot(page, `${name}.png`, { fullPage: !dialog })
}

test('E11 opens scoped activities from the classroom distribution tab', async ({ page, loginAs }, info) => {
  await loginAs('teacher')
  await open(page, room)
  const selected = page.getByRole('tab', { name: '討論活動' })
  await selected.press('ArrowRight')
  const distribution = page.getByRole('tab', { name: distributionTab })
  await expect(distribution).toBeFocused()
  await distribution.press('Enter')
  await expect(page).toHaveURL(`${room}?tab=distribution`)
  const panel = page.getByRole('tabpanel', { name: distributionTab })
  const link = panel.getByRole('link', { name: ACTIVITY_TITLES.published })
  await expect(link).toHaveAttribute('href', activity)
  await expect(panel.getByRole('link', { name: ACTIVITY_TITLES.closed })).toHaveAttribute('href', `${room}/activities/${OTHER_ACTIVITY}`)
  await expect44(link)
  await page.keyboard.press('Tab')
  await expect(panel).toBeFocused()
  await page.keyboard.press('Tab')
  await expect(link).toBeFocused()
  await expect(link).toHaveCSS('outline-style', 'solid')
  // Figma E11：每個活動一組題目卡，桌機兩欄
  // DESIGN.md E11：「N 人完成」；未表態是最後一段，尚未分組用文字寫、不放進長條
  const card = panel.getByRole('article').filter({ has: page.getByRole('heading', { name: title, exact: true }) }).first()
  await expect(card.getByText('14 人完成', { exact: true })).toBeVisible()
  await expect(card.getByRole('listitem')).toHaveText([`${LONG_CLAIM}6`, '優先保護個人權利3', '其他1', '未表態2'])
  await expect(card.getByText('2 場的主張還沒有歸群。')).toBeVisible()
  // DESIGN.md 版號目錄列：印章 64，比右側兩行文字略大並垂直置中
  const lockup = await card.locator('[data-vedute-stamp]').evaluate((stamp) => {
    const [mark, text] = [stamp.getBoundingClientRect(), stamp.nextElementSibling!.getBoundingClientRect()]
    return { stamp: mark.height, text: text.height, offset: Math.abs(mark.top + mark.height / 2 - text.top - text.height / 2) }
  })
  expect(lockup.stamp).toBe(64)
  expect(lockup.text).toBeCloseTo(54, 0)
  expect(lockup.offset).toBeLessThan(1)
  const columns = await panel.getByRole('list').first().evaluate((element) => getComputedStyle(element).gridTemplateColumns.split(' ').length)
  expect(columns).toBe(info.project.name === 'desktop' ? 2 : 1)
  await expectNoOverflow(page.locator('html'))
  await expectNoA11yViolations(page)
  await capture(page, 'distribution-overview')
  await link.click()
  await expect(page).toHaveURL(activity)
  await expect(topic(page)).toBeVisible()
  await expect(page.getByText('另一活動的合成主張')).toHaveCount(0)
  await page.goBack()
  await expect(distribution).toHaveAttribute('aria-selected', 'true')
  await panel.getByRole('link', { name: ACTIVITY_TITLES.closed }).click()
  await expect(topic(page).getByTestId('claim-group')).toHaveText('另一活動的合成主張4(100%)')
  await expect(page.getByRole('heading', { name: '自由意志與責任' })).toHaveCount(0)
})

test('E12 fits long legends and expands the reason list by keyboard', async ({ page, loginAs }, info) => {
  await loginAs('teacher')
  const read = page.waitForRequest((request) => {
    const url = new URL(request.url())
    return url.pathname === api && url.searchParams.get('classroom_id') === ACTIVITY_ROOM
  })
  await open(page, activity)
  await read
  await expect(page.getByRole('heading', { name: /論點分[布佈]/u })).toHaveCount(1)
  const first = topic(page)
  const chart = first.locator('[data-vedute-stack-bar]')
  await expect(first.getByText('14 人完成', { exact: true })).toBeVisible()
  await expect(chart.getByRole('listitem')).toHaveCount(4)
  await expect(chart.getByRole('listitem').last()).toHaveText('未表態2')
  const legend = chart.getByRole('listitem').first()
  await expect(legend).toHaveText(`${LONG_CLAIM}6`)
  const onFirstLine = await legend.evaluate((item) => {
    const [swatch, label, count] = Array.from(item.children)
    const range = document.createRange()
    range.selectNodeContents(label!)
    const line = range.getClientRects()[0]
    return !!line && [swatch!, count!].every((marker) => {
      const bounds = marker.getBoundingClientRect()
      const center = bounds.top + bounds.height / 2
      return center >= line.top && center <= line.bottom
    })
  })
  expect(onFirstLine).toBe(true)
  // 各段依比例 flex-grow，段間留 2px 空隙（Figma E12）
  const grow = await chart.locator('[data-vedute-segment]').evaluateAll((segments) => segments.map((s) => (s as HTMLElement).style.flexGrow))
  // 6、3、1 與未表態 2，分母 12
  expect(grow.map((value) => Math.round(Number.parseFloat(value)))).toEqual([50, 25, 8, 17])
  await expect(chart.locator('[data-vedute-segment]').first().locator('..')).toHaveCSS('column-gap', '2px')
  await expect(first.getByText('2 場的主張還沒有歸群。')).toBeVisible()
  await expect(topic(page, '自由意志與責任').getByText('這道題目還沒有主張資料。')).toBeVisible()
  const groups = first.getByTestId('claim-group')
  // 未表態只在長條出現，不另開一欄
  await expect(groups).toHaveCount(3)
  await expect(groups.nth(2)).toContainText('其他1(8%)')
  // DESIGN.md E12：平板以上各欄直接展開理由卡；手機是可收合段落，預設展開第一段
  await expect(groups.nth(2).getByRole('button')).toHaveCount(0)
  const reason = groups.first().getByText(LONG_REASON, { exact: true })
  await expect(reason).toBeVisible()
  await expect(groups.first().getByRole('listitem')).toHaveCount(2)
  const toggle = groups.first().getByRole('button')
  if (info.project.name === 'mobile') {
    await expect44(toggle)
    await expect(toggle).toHaveAttribute('aria-expanded', 'true')
    await toggle.press('Enter')
    await expect(toggle).toBeFocused()
    await expect(toggle).toHaveCSS('outline-style', 'solid')
    await expect(reason).toBeHidden()
    await toggle.press('Space')
    await expect(reason).toBeVisible()
    await groups.nth(1).getByRole('button').click()
  } else {
    await expect(toggle).toHaveCount(0)
  }
  const columns = await first.getByRole('list', { name: '論點分布' }).evaluate((element) => getComputedStyle(element).gridTemplateColumns.split(' ').length)
  expect(columns).toBe(info.project.name === 'desktop' ? 3 : info.project.name === 'tablet' ? 2 : 1)
  for (const element of [page.locator('html'), chart, groups.first(), reason]) await expectNoOverflow(element)
  const regroup = first.getByRole('button', { name: '重新分組', exact: true })
  await expect44(regroup)
  await expectNoA11yViolations(page)
  await capture(page, 'distribution-claims')

  if (info.project.name === 'mobile') {
    const dock = page.getByRole('navigation', { name: '主要區域' })
    for (const control of [regroup, toggle]) {
      await control.evaluate((element) => element.scrollIntoView({ block: 'center' }))
      await expect.poll(async () => {
        const [a, b] = await Promise.all([control.boundingBox(), dock.boundingBox()])
        return Boolean(a && b && a.y >= 0 && a.y + a.height <= b.y)
      }).toBe(true)
      await control.click({ trial: true })
    }
  }
})

test('E12 tells six claims, other and no position apart', async ({ page, loginAs }) => {
  await loginAs('teacher')
  await open(page, activity, 'many-claims')
  const first = topic(page)
  await expect(first.getByText('34 人完成', { exact: true })).toBeVisible()
  const looks = await first.locator('[data-vedute-segment]').evaluateAll((segments) => segments.map((segment) => {
    const { backgroundColor, backgroundImage, color } = getComputedStyle(segment)
    return backgroundImage === 'none' ? backgroundColor : `hatch ${color}`
  }))
  expect(looks).toHaveLength(8)
  expect(new Set(looks).size).toBe(8)
  await expect(first.getByTestId('claim-group')).toHaveCount(7)
  await expectNoOverflow(page.locator('html'))
  await expectNoA11yViolations(page)
  await capture(page, 'distribution-many-claims')
})

test('E13 cancels and submits regrouping for one topic before refreshing the dashboard', async ({ page, loginAs }) => {
  await loginAs('teacher')
  await open(page, activity)
  const first = topic(page)
  const regroup = first.getByRole('button', { name: '重新分組', exact: true })
  const posts: unknown[] = []
  page.on('request', (request) => {
    if (request.method() === 'POST' && new URL(request.url()).pathname === `${api}/regroup`) posts.push(request.postDataJSON())
  })
  await regroup.press('Enter')
  const dialog = page.getByRole('alertdialog')
  const cancel = dialog.getByRole('button', { name: '取消' })
  const confirm = dialog.getByRole('button', { name: '重新分組', exact: true })
  await expect(cancel).toBeFocused()
  await expect(dialog).toContainText(title)
  await expect(dialog).toContainText(ACTIVITY_TITLES.published)
  await expect(dialog).toContainText('不會傳送姓名或對話原文給 AI')
  await cancel.click()
  await expect(dialog).toHaveCount(0)
  expect(posts).toEqual([])
  await regroup.click()
  await expectNoA11yViolations(page)
  await capture(page, 'distribution-regroup', dialog)
  const bounds = await Promise.all([cancel.boundingBox(), confirm.boundingBox()])
  await test.info().attach('shared-touch-targets', { body: JSON.stringify(bounds), contentType: 'application/json' })
  await confirm.click()
  await expect(first.getByRole('button', { name: '分組中…' })).toBeDisabled({ timeout: 10000 })
  expect(posts).toEqual([{ activity_id: DISTRIBUTION_ACTIVITY, topic_id: DISTRIBUTION_TOPIC }])
  await page.evaluate(() => sessionStorage.setItem('e2e-distribution-job', 'ready'))
  await expect(first.getByText('2 場的主張還沒有歸群。')).toHaveCount(0, { timeout: 12000 })
  await expect(regroup).toBeEnabled()
})

test('shows loading, a retryable error and an empty distribution', async ({ page, loginAs }) => {
  await loginAs('teacher')
  await open(page, activity, 'read-error')
  const busy = page.locator('[aria-busy="true"]').filter({ has: page.locator('.vedute-skeleton') })
  await expect(busy).toBeVisible({ timeout: 15000 })
  await page.evaluate(() => {
    sessionStorage.setItem('e2e-distribution-read', 'released')
    window.dispatchEvent(new Event('e2e-distribution-release'))
  })
  const alert = page.getByRole('alert').filter({ hasText: '系統發生錯誤' })
  await expect(alert).toBeVisible()
  const retry = alert.getByRole('button', { name: '重試' })
  await expect44(retry)
  await page.evaluate(() => sessionStorage.setItem('e2e-distribution-read', 'retry'))
  await retry.click()
  await expect(page.getByText('還沒有學生完成對話，完成後這裡會顯示論點分布。')).toBeVisible()
  await expect(page.getByRole('button', { name: '重新分組', exact: true })).toHaveCount(0)
})

test('shows a background regroup failure beside the affected topic', async ({ page, loginAs }) => {
  await loginAs('teacher')
  await open(page, activity)
  const first = topic(page)
  const regroup = first.getByRole('button', { name: '重新分組', exact: true })
  await regroup.click()
  await page.getByRole('alertdialog').getByRole('button', { name: '重新分組', exact: true }).click()
  await expect(first.getByRole('button', { name: '分組中…' })).toBeDisabled()
  await page.evaluate(() => sessionStorage.setItem('e2e-distribution-job', 'failed'))
  await expect(first.getByRole('alert')).toHaveText('AI 暫時無法回覆。', { timeout: 12000 })
  await expect(regroup).toBeEnabled()
  await expect(page.getByRole('button', { name: /AI 工作中/ })).toHaveCount(0)
  await expectNoA11yViolations(page)
  await capture(page, 'distribution-regroup-failed')
})

test('keeps the request error in the regroup dialog without losing the claims', async ({ page, loginAs }) => {
  await loginAs('teacher')
  await open(page, activity, 'regroup-error')
  const first = topic(page)
  await first.getByRole('button', { name: '重新分組', exact: true }).click()
  const dialog = page.getByRole('alertdialog')
  await dialog.getByRole('button', { name: '重新分組', exact: true }).click()
  await expect(dialog).toContainText('AI 用量已達上限')
  await dialog.getByRole('button', { name: '取消' }).click()
  await expect(first.getByTestId('claim-group')).toHaveCount(3)
})

test('keeps archived classroom claims readable without regrouping', async ({ page, loginAs }) => {
  await loginAs('teacher')
  await open(page, `/teacher/classrooms/${ARCHIVED_ACTIVITY_ROOM}/activities/${ARCHIVED_ROOM_ACTIVITY}`)
  const first = topic(page)
  await expect(first.getByText(LONG_REASON, { exact: true })).toBeVisible({ timeout: 15_000 })
  await expect(page.getByRole('button', { name: '重新分組', exact: true })).toHaveCount(0)
})

test('masks the administrator deep link', async ({ page, loginAs }) => {
  await loginAs('admin')
  await open(page, activity.replace('/teacher/', '/admin/'))
  await expect(page.getByText(/管理者看不到分析結果/u)).toBeVisible()
  await expect(page.getByTestId('claim-group')).toHaveCount(0)
  await expect(page.getByRole('button', { name: '重新分組', exact: true })).toHaveCount(0)
})

test('rejects the student deep link before requesting the dashboard', async ({ page, loginAs }) => {
  await loginAs('student')
  const reads: string[] = []
  page.on('request', (request) => {
    if (new URL(request.url()).pathname === api) reads.push(request.url())
  })
  await open(page, activity)
  await expect(page.getByRole('heading', { name: '你沒有權限執行這個操作。' })).toBeVisible()
  expect(reads).toEqual([])
})
