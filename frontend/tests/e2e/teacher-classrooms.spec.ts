import type { Locator, Page } from '@playwright/test'
import { expect, expectNoA11yViolations, expectScreenshot, test } from './fixtures'

async function openList(page: Page, scenario: 'management' | 'long-text' | 'error-then-empty') {
  await page.evaluate((value) => sessionStorage.setItem('e2e-classrooms-scenario', value), scenario)
  await page.goto('/teacher/classrooms')
}

function card(page: Page, name: string) {
  return page.getByRole('article').filter({ has: page.getByRole('heading', { name, exact: true }) })
}

function more(page: Page, name: string) {
  return card(page, name).getByRole('button', { name: `${name}的更多操作` })
}

async function choose(page: Page, name: string, item: string) {
  await more(page, name).click()
  await page.getByRole('menuitem', { name: item }).click()
}

async function expectTargetSize(target: Locator) {
  const { width, height } = await target.evaluate((element) => {
    const style = getComputedStyle(element)
    return { width: Number.parseFloat(style.width), height: Number.parseFloat(style.height) }
  })
  expect(width, 'target width').toBeGreaterThanOrEqual(44)
  expect(height, 'target height').toBeGreaterThanOrEqual(44)
}

async function expectNoHorizontalOverflow(page: Page) {
  const overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth)
  expect(overflow).toBeLessThanOrEqual(0)
}

async function recordDialogTargets(dialog: Locator, name: string) {
  const sizes = await dialog.getByRole('button').evaluateAll((buttons) => buttons.map((button) => {
    const { width, height } = getComputedStyle(button)
    return { label: button.getAttribute('aria-label') ?? button.textContent, width, height }
  }))
  await test.info().attach(`${name}-targets.json`, { body: JSON.stringify(sizes), contentType: 'application/json' })
}

test('matches the responsive list and supports keyboard switching', async ({ page, loginAs }, info) => {
  await loginAs('teacher')
  await openList(page, 'management')
  const active = page.getByRole('tab', { name: /使用中/ })
  const archived = page.getByRole('tab', { name: /已封存/ })
  const create = page.getByRole('button', { name: '+ 建立教室', exact: true })
  const createCard = page.getByRole('tabpanel').getByRole('button', { name: '建立教室', exact: true })
  await expect(card(page, '合成 A 班')).toBeVisible()
  await expect(card(page, '合成 A 班').getByRole('link')).toHaveCount(1)
  for (const text of ['56 位學生', '2 個進行中活動', '下個截止 11/26']) {
    await expect(card(page, '合成 A 班').getByText(text, { exact: true })).toBeVisible()
  }
  await expect(card(page, '合成 B 班').getByText('0 位學生', { exact: true })).toBeVisible()
  await expect(card(page, '合成 B 班').getByText('0 個進行中活動', { exact: true })).toBeVisible()
  await expect(card(page, '合成 B 班').getByText(/下個截止/)).toHaveCount(0)
  const enter = card(page, '合成 A 班').getByRole('link', { name: '進入教室' })
  await expect(enter.locator('svg.lucide-arrow-right')).toHaveAttribute('aria-hidden', 'true')
  const boxes = await page.getByRole('article').evaluateAll((cards) => cards.map((item) => {
    const { x, y } = item.getBoundingClientRect()
    return { x, y }
  }))
  expect(boxes).toHaveLength(3)
  const columns = { mobile: 1, tablet: 2, desktop: 3 }
  expect(new Set(boxes.filter(({ y }) => y === boxes[0]!.y).map(({ x }) => x)).size)
    .toBe(columns[info.project.name as keyof typeof columns])

  if (info.project.name === 'mobile') {
    await expect(createCard).toBeHidden()
  } else {
    await expect(createCard).toBeVisible()
    await expect(createCard.locator('..')).toHaveCSS('border-top-style', 'dashed')
    await expectTargetSize(createCard)
  }

  for (const target of [
    active, archived, create, enter,
    more(page, '合成 A 班'),
  ]) await expectTargetSize(target)
  await expectNoHorizontalOverflow(page)
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'classrooms-list.png')

  if (info.project.name !== 'mobile') {
    await createCard.focus()
    await page.keyboard.press('Enter')
    const dialog = page.getByRole('dialog', { name: '建立新教室' })
    await expect(dialog).toBeVisible()
    await dialog.getByRole('button', { name: '取消' }).click()
  }

  await active.focus()
  await page.keyboard.press('ArrowRight')
  await expect(archived).toBeFocused()
  await page.keyboard.press('Enter')
  await expect(archived).toHaveAttribute('aria-selected', 'true')
  await expect(card(page, '合成封存班')).toBeVisible()
  const view = card(page, '合成封存班').getByRole('link', { name: '查看教室' })
  await expect(view).toHaveAttribute('href', /104$/)
  await expect(view.locator('svg.lucide-arrow-right')).toHaveAttribute('aria-hidden', 'true')
  await expect(createCard).toHaveCount(0)
  for (const text of ['42 位學生', '2 個進行中活動', '下個截止 11/26', '已封存（唯讀）']) {
    await expect(card(page, '合成封存班').getByText(text, { exact: true })).toBeVisible()
  }
  await expectNoHorizontalOverflow(page)
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'classrooms-archived.png')
})

for (const [lang, students] of [['zh-TW', '123456 位學生'], ['en', 'Students: 123456'], ['es', 'Estudiantes: 123456']] as const) {
  test(`keeps long text inside equal-height cards in ${lang}`, async ({ page, loginAs }) => {
    await loginAs('teacher')
    await openList(page, 'long-text')
    if (lang !== 'zh-TW') {
      await page.getByRole('banner').getByRole('button', { name: /合成教師/ }).click()
      await page.getByLabel('語言').selectOption(lang)
      await page.keyboard.press('Escape')
    }
    await expect(page.getByText(students, { exact: true })).toBeVisible()
    await page.evaluate(() => document.fonts.ready)

    const cards = await page.getByRole('article').evaluateAll((items) => items.map((item) => {
      const { right, y, height } = item.getBoundingClientRect()
      const content = [...item.querySelectorAll('h2, p, span, a, button')]
      return { y, height, overflow: Math.max(...content.map((node) => node.getBoundingClientRect().right)) - right }
    }))
    expect(cards).toHaveLength(3)
    for (const { y, height, overflow } of cards) {
      expect(overflow, 'content past the right edge of the card').toBeLessThanOrEqual(0)
      for (const other of cards.filter((item) => item.y === y)) expect(other.height).toBeCloseTo(height, 0)
    }
    await expectNoHorizontalOverflow(page)
    await expectNoA11yViolations(page)
  })
}

test('creates, edits, archives, restores and deletes a classroom', async ({ page, loginAs }) => {
  await loginAs('teacher')
  await openList(page, 'management')

  await page.getByRole('button', { name: '+ 建立教室', exact: true }).click()
  const create = page.getByRole('dialog', { name: '建立新教室' })
  const createButton = create.getByRole('button', { name: '建立教室', exact: true })
  await expect(createButton).toHaveAttribute('data-vedute-variant', 'quiet')
  await expect(createButton).toBeDisabled()
  await expectTargetSize(createButton)
  await expectNoHorizontalOverflow(page)
  await expectNoA11yViolations(page)
  await recordDialogTargets(create, 'create')
  await expectScreenshot(page, 'classrooms-create.png', { fullPage: false })
  await create.getByLabel('教室名稱').fill('   ')
  await expect(createButton).toBeDisabled()
  await create.getByLabel('教室名稱').fill('合成 A 班')
  await expect(createButton).toBeEnabled()
  await createButton.click()
  await expect(create.getByRole('alert')).toContainText('已有同名教室')
  await create.getByLabel('教室名稱').fill('合成新教室')
  await createButton.click()
  await expect(card(page, '合成新教室')).toBeVisible()

  await choose(page, '合成新教室', '編輯教室')
  const edit = page.getByRole('dialog')
  await edit.getByLabel('教室名稱').fill('合成編輯教室')
  await edit.getByRole('button', { name: '儲存變更' }).click()

  // 先驗證並關閉儲存結果，避免封存視窗截圖取決於通知自動消失的時間。
  const saved = page.locator('.vedute-toast').filter({ hasText: '教室資料已更新。' })
  await expect(saved).toBeVisible()
  await saved.getByRole('button', { name: '關閉通知' }).click()
  await expect(saved).toHaveCount(0)

  const edited = card(page, '合成編輯教室')
  await choose(page, '合成編輯教室', '封存教室')
  const archive = page.getByRole('alertdialog')
  await expect(archive).toContainText('確定要封存「合成編輯教室」嗎？')
  await expectNoHorizontalOverflow(page)
  await expectNoA11yViolations(page)
  await recordDialogTargets(archive, 'archive')
  await expectScreenshot(page, 'classrooms-archive.png', { fullPage: false })
  await archive.getByRole('button', { name: '取消' }).click()
  await expect(edited).toBeVisible()
  await choose(page, '合成編輯教室', '封存教室')
  await archive.getByRole('button', { name: '封存', exact: true }).click()
  await expect(edited).toHaveCount(0)

  const archived = page.getByRole('tab', { name: /已封存/ })
  const active = page.getByRole('tab', { name: /使用中/ })
  await archived.click()
  await more(page, '合成編輯教室').click()
  await expect(page.getByRole('menuitem', { name: '編輯教室' })).toHaveCount(0)
  await page.getByRole('menuitem', { name: '復原教室' }).click()
  await expect(edited).toHaveCount(0)
  await active.click()
  await choose(page, '合成編輯教室', '刪除教室')
  const deletion = page.getByRole('dialog')
  const remove = deletion.getByRole('button', { name: '永久刪除' })
  await expect(remove).toBeDisabled()
  await recordDialogTargets(deletion, 'delete')
  await deletion.getByLabel('請輸入「合成編輯教室」以確認').fill('合成編輯教室')
  await remove.click()
  await expect(edited).toHaveCount(0)
})

test('mobile navigation leaves classroom actions reachable while scrolling', async ({ page, loginAs }, info) => {
  test.skip(info.project.name !== 'mobile', 'Fixed bottom navigation is mobile-only')
  await loginAs('teacher')
  await openList(page, 'management')

  const navigation = page.getByRole('navigation', { name: '主要區域' })
  await expect(navigation).toBeInViewport()
  const lastCard = card(page, '合成 C 班')
  const enter = lastCard.getByRole('link', { name: '進入教室' })
  await enter.evaluate((element) => element.scrollIntoView({ block: 'center' }))

  await expect.poll(async () => {
    const [cardBox, navigationBox] = await Promise.all([lastCard.boundingBox(), navigation.boundingBox()])
    return Boolean(cardBox && navigationBox && cardBox.y + cardBox.height <= navigationBox.y)
  }).toBe(true)
  for (const target of [
    enter,
    more(page, '合成 C 班'),
  ]) {
    await target.click({ trial: true })
  }
})

test('retries a failed list request and shows both empty views', async ({ page, loginAs }) => {
  await loginAs('teacher')
  await openList(page, 'error-then-empty')
  await expect(page.getByRole('alert')).toContainText('系統發生錯誤', { timeout: 15_000 })
  const retry = page.getByRole('button', { name: '重試' })
  await expectTargetSize(retry)
  await page.evaluate(() => sessionStorage.setItem('e2e-classrooms-retry', 'ready'))
  await retry.click()
  await expect(page.getByText('你還沒有教室，先建立一間吧。')).toBeVisible()
  await page.getByRole('tab', { name: /已封存/ }).click()
  await expect(page.getByText('沒有已封存的教室。')).toBeVisible()
  await expectNoHorizontalOverflow(page)
  await expectNoA11yViolations(page)
})

test('a pure administrator can view classrooms without a create action', async ({ page, loginAs }) => {
  await loginAs('admin')
  await page.goto('/admin/classrooms')
  await expect(card(page, '合成 A 班')).toBeVisible()
  await expect(card(page, '合成 A 班').getByRole('link', { name: '進入教室' })).toHaveAttribute('href', '/admin/classrooms/room-a')
  await expect(page.getByRole('button', { name: /建立教室/ })).toHaveCount(0)
})

test('a student cannot access the teacher classroom list', async ({ page, loginAs }) => {
  await loginAs('student')
  await page.goto('/teacher/classrooms')
  await expect(page.getByRole('heading', { name: '你沒有權限執行這個操作。' })).toBeVisible()
  await expect(page.getByRole('button', { name: /建立教室/ })).toHaveCount(0)
})
