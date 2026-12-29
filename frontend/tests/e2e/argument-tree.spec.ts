import type { Page } from '@playwright/test'
import { expect, expectNoA11yViolations, expectScreenshot, test } from './fixtures'

test.beforeEach(async ({ loginAs }) => { await loginAs('student') })

const card = (page: Page, label: string) => page.locator('button[data-card]').filter({ has: page.locator('[data-label]').getByText(label, { exact: true }) })
const view = (page: Page) => page.getByTestId('tree-view')
const showList = (page: Page) => page.getByRole('button', { name: '改看清單' }).click()

/** 手機是選單，較寬的畫面是一排按鈕。 */
async function chooseLens(page: Page, name: string) {
  const menu = page.getByRole('combobox', { name: '想看什麼' })
  await expect(menu.or(page.getByRole('group', { name: '想看什麼' }))).toBeVisible()
  if (await menu.count()) {
    await menu.click()
    await page.getByRole('option', { name }).click()
  } else await page.getByRole('group', { name: '想看什麼' }).getByRole('button', { name }).click()
}

/** 目前的卡片整張看得到、卡片之間沒有重疊、還有下一層時露出一截。 */
async function expectReadable(page: Page) {
  const problems = await view(page).evaluate((element) => {
    const box = element.getBoundingClientRect()
    const cards = [...element.querySelectorAll<HTMLElement>('[data-measure]')].filter((item) => getComputedStyle(item).visibility === 'visible')
      .map((item) => ({ key: item.dataset.measure!, rect: item.getBoundingClientRect() }))
    const found: string[] = []
    cards.forEach((a, i) => cards.slice(i + 1).forEach((b) => {
      if (a.rect.left < b.rect.right - 1 && b.rect.left < a.rect.right - 1 && a.rect.top < b.rect.bottom - 1 && b.rect.top < a.rect.bottom - 1) found.push(`${a.key} overlaps ${b.key}`)
    }))
    const focused = document.activeElement?.closest<HTMLElement>('[data-measure]')
    if (!focused) return [...found, 'focus was lost']
    const button = focused.querySelector('button')!.getBoundingClientRect()
    if (button.top < box.top - 1 || button.bottom > box.bottom + 1 || button.left < box.left - 1 || button.right > box.right + 1) found.push('the focused thought is out of view')
    const next = cards.filter(({ key }) => key.startsWith(`${focused.dataset.measure}-`))
    if (next.length > 0 && !next.some(({ rect }) => rect.bottom > box.top + 16 && rect.top < box.bottom - 16)) found.push('no next thought in view')
    return found
  })
  expect(problems).toEqual([])
}

test('the camera starts at the current claim, grows one level at a time and comes back', async ({ page }) => {
  test.skip(test.info().project.name === 'desktop', '桌機放得下，會顯示整棵樹')
  await page.goto('/conversations/dialogue-shift/argument-tree')
  await expect(card(page, '目前主張不拉桿')).toBeInViewport({ ratio: 1 })
  await expect(card(page, '主動改變方向，責任就在我身上')).toBeInViewport()
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'tree.png')
  await card(page, '主動改變方向，責任就在我身上').click()
  await expect(page.getByText('如果是我拉的，那個人就是因為我才受傷。')).toBeInViewport()
  await expect(card(page, '袖手旁觀和親手造成不一樣')).toBeInViewport()
  await expect(page.getByRole('status')).toHaveText('長出 1 個想法')
  await expectReadable(page)
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'tree-thought.png')
  await page.keyboard.press('Escape')
  await expect(card(page, '目前主張不拉桿')).toBeFocused()
  await page.getByRole('button', { name: '看起初的主張' }).click()
  await expect(card(page, '原本主張拉桿')).toBeInViewport({ ratio: 1 })
  await card(page, '救下的人比較多').click()
  await expect(card(page, '人數不能決定一切')).toBeInViewport()
  await expectReadable(page)
  await expectScreenshot(page, 'tree-roots.png')
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true)
})

test('the camera visits thoughts that match a question one by one', async ({ page }) => {
  test.skip(test.info().project.name === 'desktop', '桌機放得下，會顯示整棵樹')
  await page.goto('/conversations/dialogue-shift/argument-tree')
  await chooseLens(page, '還沒想清楚的')
  const tour = page.getByRole('group', { name: '符合的想法' })
  await expect(tour).toContainText('1／1')
  await expect(card(page, '不行動算不算一種選擇')).toBeInViewport({ ratio: 1 })
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'tree-open.png')
  await chooseLens(page, '什麼支撐我的主張')
  await tour.getByRole('button', { name: '下一個' }).press('Enter')
  await expect(tour).toContainText('2／2')
  await expect(tour.getByRole('button', { name: '下一個' })).toBeFocused()
})

test('arrow keys move between thoughts and Enter grows the next level', async ({ page }) => {
  test.skip(test.info().project.name === 'desktop', '桌機放得下，會顯示整棵樹')
  await page.goto('/conversations/dialogue-shift/argument-tree')
  await card(page, '目前主張不拉桿').focus()
  await page.keyboard.press('ArrowUp')
  await expect(card(page, '目前主張不拉桿')).not.toBeFocused()
  await expect(page.locator('button[data-card]:focus')).toBeInViewport()
  await page.keyboard.press('Enter')
  await expect(page.locator('button[data-card]:focus')).toHaveAttribute('aria-expanded', 'true')
  await expectReadable(page)
})

test('a tree with 150 thoughts, 30 side by side and 15 levels deep stays usable', async ({ page }) => {
  test.slow() // 要走過 15 層再走回來，步驟比其他測試多
  await page.goto('/conversations/dialogue-tree-large/argument-tree')
  await expect(page.locator('button[data-card]')).toHaveCount(31)
  await card(page, '第 1 個理由，而且說明寫得比較長，會換成好幾行').click()
  await expectReadable(page)
  for (let level = 2; level <= 15; level++) {
    await card(page, `往下想的第 ${level} 層`).click()
    await expect(card(page, `往下想的第 ${level} 層`)).toHaveAttribute('aria-expanded', 'true')
    await expectReadable(page)
  }
  await expectScreenshot(page, 'tree-deep.png')
  for (let level = 0; level < 15; level++) await page.keyboard.press('Escape')
  await expect(card(page, '盡量減少傷害')).toBeFocused()
  await card(page, '第 30 個理由').click()
  await expect(card(page, '補充 30-1')).toBeInViewport()
  await expectReadable(page)
})

test('the camera glides, and gives way when the student moves it', async ({ page }) => {
  test.skip(test.info().project.name === 'desktop', '桌機放得下，會顯示整棵樹')
  await page.emulateMedia({ reducedMotion: 'no-preference' })
  await page.goto('/conversations/dialogue-shift/argument-tree')
  await expect(card(page, '目前主張不拉桿')).toBeInViewport({ ratio: 1 })
  // 在每一格畫面記下捲動位置；動到一半時模擬使用者撥動滾輪
  const glide = (interrupt: boolean) => view(page).evaluate((element, stop) => new Promise<number[]>((resolve) => {
    const seen: number[] = []
    const watch = () => {
      seen.push(element.scrollTop)
      if (stop && new Set(seen).size === 4) element.dispatchEvent(new WheelEvent('wheel'))
      if (seen.length < 100) requestAnimationFrame(watch)
      else resolve(seen)
    }
    requestAnimationFrame(watch)
    ;[...document.querySelectorAll('button')].find((button) => /看起初的主張|回到目前的主張/.test(button.textContent ?? ''))!.click()
  }), interrupt)
  const start = await view(page).evaluate((element) => element.scrollTop)
  expect(new Set(await glide(false)).size).toBeGreaterThan(5)
  await expect(card(page, '原本主張拉桿')).toBeInViewport({ ratio: 1 })
  const stopped = await glide(true)
  expect(new Set(stopped.slice(-20)).size).toBe(1)
  expect(Math.abs(stopped.at(-1)! - start)).toBeGreaterThan(20)
})

test('on a phone held sideways, scrolling past the tree reaches the controls around it', async ({ page }) => {
  await page.setViewportSize({ width: 667, height: 375 })
  await page.goto('/conversations/dialogue-shift/argument-tree')
  await expect(card(page, '目前主張不拉桿')).toBeVisible()
  await view(page).evaluate((element) => { element.scrollTop = element.scrollHeight })
  await view(page).hover({ position: { x: 5, y: 40 } })
  await page.mouse.wheel(0, 400)
  await expect(page.getByRole('button', { name: '看起初的主張' })).toBeInViewport({ ratio: 1 })
  await view(page).evaluate((element) => { element.scrollTop = 0 })
  await view(page).hover({ position: { x: 5, y: 200 } })
  await page.mouse.wheel(0, -600)
  await expect(page.getByRole('button', { name: '改看清單' })).toBeInViewport({ ratio: 1 })
})

test('an arrow key takes over from a gliding camera and the chosen thought stays in view', async ({ page }) => {
  test.skip(test.info().project.name === 'desktop', '桌機放得下，會顯示整棵樹')
  await page.emulateMedia({ reducedMotion: 'no-preference' })
  await page.goto('/conversations/dialogue-shift/argument-tree')
  await page.getByRole('button', { name: '看起初的主張' }).click()
  await expect(card(page, '原本主張拉桿')).toBeInViewport({ ratio: 1 })
  // 鏡頭往上移到一半時按方向鍵，之後等到捲動位置連續 60 格不變
  const interrupted = await view(page).evaluate((element) => new Promise<boolean>((resolve) => {
    const seen = new Set<number>()
    let pressed = false
    let still = 0
    let last = -1
    const watch = () => {
      seen.add(element.scrollTop)
      if (!pressed && seen.size === 4) {
        pressed = true
        document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true, cancelable: true }))
      }
      still = element.scrollTop === last ? still + 1 : 0
      last = element.scrollTop
      if (still < 60) requestAnimationFrame(watch)
      else resolve(pressed)
    }
    requestAnimationFrame(watch)
    ;[...document.querySelectorAll('button')].find((button) => button.textContent?.includes('回到目前的主張'))!.click()
  }))
  expect(interrupted).toBe(true)
  await expect(card(page, '目前主張不拉桿')).not.toBeFocused()
  await expect(page.locator('button[data-card]:focus')).toBeInViewport({ ratio: 0.9 })
})

test.describe('the whole tree', () => {
  test.beforeEach(() => { test.skip(test.info().project.name !== 'desktop', '手機與平板放不下整棵樹') })
  const whole = (page: Page) => page.getByTestId('whole-tree')

  /** 卡片之間沒有重疊、文字沒有被切掉，原句也沒有蓋住選到的卡片。 */
  async function expectClear(page: Page) {
    const problems = await whole(page).evaluate((element) => {
      const cards = [...element.querySelectorAll<HTMLElement>('[data-card]')].map((item) => ({ item, rect: item.getBoundingClientRect() }))
      const found: string[] = []
      cards.forEach((a, i) => {
        if (a.item.scrollWidth > a.item.clientWidth + 1) found.push(`${a.item.dataset.card} is cut off`)
        cards.slice(i + 1).forEach((b) => {
          if (a.rect.left < b.rect.right - 1 && b.rect.left < a.rect.right - 1 && a.rect.top < b.rect.bottom - 1 && b.rect.top < a.rect.bottom - 1) found.push(`${a.item.dataset.card} overlaps ${b.item.dataset.card}`)
        })
      })
      const dock = element.querySelector('section')?.getBoundingClientRect()
      const chosen = element.querySelector('[aria-expanded="true"]')?.getBoundingClientRect()
      if (dock && chosen && (chosen.bottom > dock.top || chosen.top < 0)) found.push('the quote covers its thought')
      return found
    })
    expect(problems).toEqual([])
  }

  test('shows every thought, and each quote stays at the bottom without covering its thought', async ({ page }) => {
    test.slow() // 十個想法逐一點開檢查
    await page.goto('/conversations/dialogue-shift/argument-tree')
    await expect(page.locator('button[data-card]')).toHaveCount(10)
    await expect(card(page, '目前主張不拉桿')).toBeInViewport({ ratio: 1 })
    await expectClear(page)
    await expectNoA11yViolations(page)
    await expectScreenshot(page, 'whole.png')
    for (let i = 0; i < 10; i++) {
      const thought = page.locator('button[data-card]').nth(i)
      await thought.click()
      await expect(thought).toHaveAttribute('aria-expanded', 'true')
      await expect(whole(page).locator('blockquote')).toBeInViewport()
      await expectClear(page)
    }
    await expect(whole(page).locator('blockquote')).toHaveText('可是人數多，不代表我就可以犧牲另一個人。')
    await expectNoA11yViolations(page)
    await expectScreenshot(page, 'whole-quote.png', { fullPage: false })
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true)
  })

  test('opens with the current claim in view on a short laptop screen', async ({ page }) => {
    for (const height of [620, 720]) {
      await page.setViewportSize({ width: 1280, height })
      await page.goto('/conversations/dialogue-shift/argument-tree')
      await expect(card(page, '目前主張不拉桿')).toBeInViewport({ ratio: 1 })
    }
    // 看得到主張時留在頁首
    await page.setViewportSize({ width: 1440, height: 900 })
    await page.goto('/conversations/dialogue-shift/argument-tree')
    await expect(card(page, '目前主張不拉桿')).toBeInViewport({ ratio: 1 })
    expect(await page.evaluate(() => window.scrollY)).toBe(0)
  })

  test('works with the keyboard alone', async ({ page }) => {
    await page.goto('/conversations/dialogue-shift/argument-tree')
    await card(page, '目前主張不拉桿').focus()
    for (const key of ['ArrowUp', 'ArrowUp', 'ArrowDown', 'ArrowRight', 'ArrowDown', 'ArrowDown', 'ArrowDown', 'ArrowDown']) {
      await page.keyboard.press(key)
      await expect(page.locator('button[data-card]:focus')).toBeInViewport({ ratio: 1 })
    }
    await page.keyboard.press('Enter')
    await expect(whole(page).locator('section')).toBeFocused()
    await expectClear(page)
    // 原句開著時改選另一個想法，焦點同樣移到新的原句
    await card(page, '主動改變方向，責任就在我身上').focus()
    await page.keyboard.press('Enter')
    await expect(card(page, '主動改變方向，責任就在我身上')).toHaveAttribute('aria-expanded', 'true')
    await expect(whole(page).locator('section')).toBeFocused()
    await page.keyboard.press('Escape')
    await expect(page.locator('button[data-card]:focus')).toHaveAttribute('aria-expanded', 'false')
    await expect(whole(page).locator('section')).toHaveCount(0)
  })

  test('points out thoughts that match a question and keeps the rest', async ({ page }) => {
    await page.goto('/conversations/dialogue-shift/argument-tree')
    await chooseLens(page, '什麼支撐我的主張')
    await expect(page.getByText('符合的想法：2')).toBeVisible()
    await expectNoA11yViolations(page)
    await expectScreenshot(page, 'whole-supports.png')
  })

  test('one click opens a thought that is mostly behind the open quote', async ({ page }) => {
    await page.goto('/conversations/dialogue-shift/argument-tree')
    await card(page, '主動改變方向，責任就在我身上').click()
    const behind = card(page, '從拉桿改為不拉桿')
    // 只露出上緣 16px
    await behind.evaluate((element) => {
      const quote = element.closest('[data-tree]')!.querySelector('section')!
      window.scrollBy(0, element.getBoundingClientRect().top - quote.getBoundingClientRect().top + 16)
    })
    const box = (await behind.boundingBox())!
    await page.mouse.move(box.x + box.width / 2, box.y + 8)
    await page.mouse.down()
    // 按下到放開之間留幾格畫面，和真的點擊一樣
    await page.evaluate(() => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve))))
    await page.mouse.up()
    await expect(behind).toHaveAttribute('aria-expanded', 'true')
    await expectClear(page)
  })

  test('keeps the chosen thought clear of its quote when the window gets wide again', async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 620 })
    await page.goto('/conversations/dialogue-shift/argument-tree')
    // 最靠近樹根的想法，放大後的位置最低
    const lowest = card(page, '人數不能決定一切')
    await lowest.click()
    await page.setViewportSize({ width: 880, height: 620 })
    await expect(whole(page)).toHaveCount(0)
    await page.evaluate(() => window.scrollTo(0, 0))
    await page.setViewportSize({ width: 1280, height: 620 })
    await expect(whole(page)).toBeVisible()
    await expect(lowest).toHaveAttribute('aria-expanded', 'true')
    await expect(lowest).toBeInViewport({ ratio: 1 })
    await expectClear(page)
  })

  test('gives way to the camera when the window gets narrow, and to big trees', async ({ page }) => {
    await page.goto('/conversations/dialogue-shift/argument-tree')
    await card(page, '主動改變方向，責任就在我身上').click()
    await page.setViewportSize({ width: 880, height: 900 })
    await expect(view(page)).toBeVisible()
    await expect(whole(page)).toHaveCount(0)
    await expect(card(page, '主動改變方向，責任就在我身上')).toBeFocused()
    await expect(page.getByText('如果是我拉的，那個人就是因為我才受傷。')).toBeInViewport()
    await expectReadable(page)
    await page.setViewportSize({ width: 1024, height: 900 })
    await expect(whole(page)).toBeVisible()
    await expect(card(page, '主動改變方向，責任就在我身上')).toBeFocused()
    await expectClear(page)
    await expectScreenshot(page, 'whole-1024.png')
    await page.setViewportSize({ width: 1440, height: 900 })
    await page.goto('/conversations/dialogue-tree-large/argument-tree')
    await expect(view(page)).toBeVisible()
  })
})

test('a saved argument tree has its own page, survives a reload and leads back to the summary', async ({ page }) => {
  await page.goto('/conversations/dialogue-shift/argument-tree')
  await expect(page.getByRole('heading', { level: 1, name: '電車難題' })).toBeVisible()
  await showList(page)
  await expect(page.getByRole('region', { name: '目前的主張' }).getByText('目前主張不拉桿', { exact: true })).toBeVisible()
  await expect(page.getByRole('region', { name: '起初的主張' }).getByText('原本主張拉桿', { exact: true })).toBeVisible()
  await expect(page.getByText('後來反駁過')).toHaveCount(1)
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'list.png')
  await page.reload()
  await expect(card(page, '從拉桿改為不拉桿')).toBeVisible()
  await page.getByRole('link', { name: '返回對話' }).click()
  await expect(page).toHaveURL(/\/conversations\/dialogue-shift#summary$/)
  await expect(page.getByRole('region', { name: '查看摘要' })).toBeFocused()
})

test('every thought can be reached and its quote opened with the keyboard', async ({ page }) => {
  await page.goto('/conversations/dialogue-shift/argument-tree')
  await showList(page)
  const cards = page.locator('details > summary')
  await expect(cards).toHaveCount(10)
  await cards.first().focus()
  for (let i = 0; i < 10; i++) {
    await expect(cards.nth(i)).toBeFocused()
    await page.keyboard.press('Enter')
    await expect(page.locator('details').nth(i).locator('blockquote')).toBeVisible()
    expect((await cards.nth(i).boundingBox())!.height).toBeGreaterThanOrEqual(44)
    // 原句後面是回到對話的連結，再下去才是下一個想法
    await page.keyboard.press('Tab')
    await expect(page.locator('details').nth(i).getByRole('link')).toBeFocused()
    await page.keyboard.press('Tab')
  }
  await expect(page.getByText('你在第 2 回合說').first()).toBeVisible()
  await expect(page.getByText('蘇格拉底在第 2 回合問')).toBeVisible()
  await expectNoA11yViolations(page)
  await page.evaluate(() => window.scrollTo(0, 0))
  await expectScreenshot(page, 'quotes.png')
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true)
})

test('choosing what to look at points out matching thoughts and keeps the rest', async ({ page }) => {
  await page.goto('/conversations/dialogue-shift/argument-tree')
  await showList(page)
  await chooseLens(page, '什麼支撐我的主張')
  await expect(page.getByText('符合的想法：2')).toBeVisible()
  await expect(page.getByText('不行動算不算一種選擇')).toBeVisible()
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'supports.png')
})

test('a lone claim shows a hint instead of an empty tree', async ({ page }) => {
  await page.goto('/conversations/dialogue-tree-single/argument-tree')
  await expect(page.getByText('盡量減少傷害')).toBeVisible()
  await expect(page.getByText(/只整理出一個主張/)).toBeVisible()
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'single.png')
})

test('generation in progress explains the wait and that leaving is fine', async ({ page }) => {
  await page.goto('/conversations/dialogue-tree-pending/argument-tree')
  await expect(page.getByText('正在整理你的想法')).toBeVisible()
  await expect(page.locator('[aria-busy="true"] .vedute-skeleton').first()).toBeVisible()
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'pending.png')
})

test('a failed attempt can be retried from the keyboard', async ({ page }) => {
  await page.goto('/conversations/dialogue-tree-failed/argument-tree')
  const retry = page.getByRole('alert').getByRole('button', { name: '重試' })
  await expect(retry).toBeVisible()
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'failed.png')
  await retry.press('Enter')
  await expect(page.getByText('正在整理你的想法')).toBeVisible()
})

test('a reached AI quota links back to the conversation instead of offering a retry', async ({ page }) => {
  await page.goto('/conversations/dialogue-tree-quota/argument-tree')
  await expect(page.getByText('AI 用量暫時已滿')).toBeVisible()
  await expect(page.getByRole('button', { name: '重試' })).toHaveCount(0)
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'quota.png')
  await page.getByRole('link', { name: '回顧對話' }).click()
  await expect(page).toHaveURL(/\/conversations\/dialogue-tree-quota$/)
})

test('a conversation without student messages shows an empty state', async ({ page }) => {
  await page.goto('/conversations/dialogue-tree-empty/argument-tree')
  await expect(page.getByText('還沒有可以整理的內容')).toBeVisible()
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'empty.png')
  await page.getByRole('link', { name: '回到我的對話' }).click()
  await expect(page).toHaveURL(/\/conversations$/)
})

test('a quote leads to its round in the conversation, and back to the same thought', async ({ page }) => {
  test.slow() // 來回換頁四次
  await page.goto('/conversations/dialogue-shift/argument-tree')
  const thought = card(page, '主動改變方向，責任就在我身上')
  await thought.click()
  await page.getByRole('link', { name: '回到第 2 回合的對話' }).click()
  await expect(page).toHaveURL(/\/conversations\/dialogue-shift#round-2$/)
  const mark = page.getByText('第 2 回合・原句在這裡')
  await expect(mark).toBeFocused()
  await expect(mark).toBeInViewport()
  await expect(page.locator('[data-round] [data-role]')).toHaveCount(2)
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'round.png', { fullPage: false })
  await page.getByRole('link', { name: '返回邏輯樹' }).click()
  await expect(thought).toBeFocused()
  await expect(thought).toBeInViewport({ ratio: 1 })
  await expect(page.getByText('如果是我拉的，那個人就是因為我才受傷。')).toBeInViewport()
  await page.getByRole('link', { name: '回到第 2 回合的對話' }).click()
  await expect(mark).toBeFocused()
  await page.goBack()
  await expect(thought).toBeFocused()
  await expect(thought).toHaveAttribute('aria-expanded', 'true')
})

test('a round far down a long conversation is brought into view', async ({ page }) => {
  await page.goto('/conversations/dialogue-tree-long/argument-tree')
  await showList(page)
  const thought = page.locator('details > summary').filter({ hasText: '後來才說的理由' })
  await thought.click()
  await page.locator('details[open]').getByRole('link', { name: '回到第 14 回合的對話' }).click()
  const mark = page.getByText('第 14 回合・原句在這裡')
  await expect(mark).toBeFocused()
  await expect(mark).toBeInViewport({ ratio: 1 })
  await page.goBack()
  await expect(thought).toBeFocused()
  await expect(thought).toBeInViewport({ ratio: 1 })
})

test('a change of mind points from the first claim to the current one, with its summary, quote and round', async ({ page }) => {
  await page.goto('/conversations/dialogue-tree-trolley/argument-tree')
  const turn = page.locator('button[data-card="turn"]')
  await expect(turn).toContainText('從起初的主張轉到目前的主張')
  await expect(turn).toContainText('重新衡量減少死亡與避免額外致命風險後，改為不拉桿')
  // 箭頭從起初的主張上緣，畫到目前的主張下緣
  await expect.poll(() => page.locator('svg [data-turn]').evaluate((arrow) => {
    const drawn = arrow.getBoundingClientRect()
    const box = (key: string) => document.querySelector(`button[data-card="${key}"]`)!.getBoundingClientRect()
    return Math.max(Math.abs(drawn.top - box('current').bottom), Math.abs(drawn.bottom - box('original').top))
  })).toBeLessThan(4)
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'turn.png')
  await turn.click()
  await expect(turn).toHaveAttribute('aria-expanded', 'true')
  await expect(page.locator('blockquote')).toContainText('我改變立場了')
  await expect(page.getByRole('link', { name: '回到第 4 回合的對話' })).toBeVisible()
  // 清單裡兩棵樹分開列，各自的想法留在自己的主張底下
  await showList(page)
  await expect(page.getByRole('region', { name: '目前的主張' }).locator('summary')).toHaveCount(3)
  await expect(page.getByRole('region', { name: '起初的主張' }).locator('summary')).toHaveCount(6)
})
