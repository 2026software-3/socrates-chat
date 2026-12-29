import type { Locator, Page } from '@playwright/test'
import { expect, expectNoA11yViolations, expectScreenshot, test } from './fixtures'

const COLOR_CHALK = 'rgb(169, 68, 43)'
const COLOR_PAPER_DEEP = 'rgb(221, 212, 190)'
const COLOR_INK_SOFT = 'rgb(74, 64, 56)'
const TRANSPARENT = 'rgba(0, 0, 0, 0)'

async function openGallery(page: Page) {
  await page.goto('/__design')
  // Vite loads the development gallery and its examples through a dynamic import.
  await expect(page.getByRole('heading', { name: 'Vedute 基礎元件' })).toBeVisible({ timeout: 15_000 })
}

// Capture the short press state in the browser before its release timer can expire.
async function quickPress(button: Locator) {
  return button.evaluate(async (element: HTMLElement) => {
    element.click()
    await Promise.resolve()
    const style = getComputedStyle(element)
    return {
      pressed: element.hasAttribute('data-pressed'),
      background: style.backgroundColor,
      color: style.color,
      translate: style.translate,
      scale: style.scale,
    }
  })
}

test('Vedute component states, keyboard and pointer interactions', async ({ page }) => {
  await openGallery(page)

  const notifications = page.getByRole('switch', { name: '活動通知' })
  await notifications.focus()
  await page.keyboard.press('Space')
  await expect(notifications).toBeChecked()
  await expect(page.getByRole('switch', { name: '公開反思' })).toBeDisabled()

  const field = page.getByRole('textbox', { name: '活動名稱' })
  await expect(field).toHaveAccessibleDescription('請填寫活動名稱。')
  await field.fill('正義的意義')

  await page.getByRole('combobox', { name: '教室' }).click()
  await page.getByRole('option', { name: '倫理學討論室' }).click()
  await expect(page.getByRole('combobox', { name: '教室' })).toHaveText('倫理學討論室')

  const activeTab = page.getByRole('tab', { name: '進行中' })
  await activeTab.focus()
  await page.keyboard.press('ArrowRight')
  await expect(page.getByRole('tab', { name: '已封存' })).toBeFocused()
  await expect(page.getByRole('tabpanel')).toHaveText('沒有已封存的活動。')

  const pager = page.getByRole('navigation', { name: '教室頁碼' })
  await expect(pager.getByRole('button', { name: '上一頁' })).toBeDisabled()
  await pager.getByRole('button', { name: '下一頁' }).click()
  await expect(pager.getByRole('button', { name: '第 2 頁' })).toHaveAttribute('aria-current', 'page')

  const toastTrigger = page.getByRole('button', { name: '顯示儲存失敗' })
  const error = page.getByRole('alert').filter({ hasText: '儲存失敗，請重試。' })
  await toastTrigger.click()
  await expect(error).toBeAttached()
  await page.getByRole('button', { name: '重試', exact: true }).click()
  await expect(error).toHaveCount(0)
  await expect(page.getByRole('status').filter({ hasText: '討論活動已儲存。' })).toBeAttached()
  await page.getByRole('button', { name: '關閉通知' }).click()
  await expect(page.getByRole('button', { name: '關閉通知' })).toHaveCount(0)
})

test('Vedute interaction motion and disabled options', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'no-preference' })
  await openGallery(page)

  const field = page.getByRole('textbox', { name: '活動名稱' })
  await field.focus()
  await expect(field).toHaveCSS('background-size', '100% 2px, 100% 1px')

  const tab = page.getByRole('tab', { name: '已封存' })
  await tab.click()
  await expect(tab).toHaveAttribute('aria-selected', 'true')
  expect(await tab.evaluate((el) => getComputedStyle(el, '::after').transitionProperty)).toBe('scale')

  const switchThumb = page.getByRole('switch', { name: '活動通知' }).locator('[data-slot="switch-thumb"]')
  await expect(switchThumb).toHaveCSS('transition-duration', '0.32s, 0.25s')

  for (const name of ['建立活動', '取消', '上一步']) {
    const button = page.getByRole('button', { name, exact: true })
    const resting = await button.evaluate((el) => getComputedStyle(el).backgroundColor)
    await button.hover()
    if (name !== '取消') await expect(button).not.toHaveCSS('background-color', resting)
    await button.evaluate(async (el) => {
      await Promise.all(el.getAnimations().map((animation) => animation.finished))
    })
    const hovered = await button.evaluate((el) => getComputedStyle(el).backgroundColor)
    await page.mouse.down()
    await expect(button).not.toHaveCSS('background-color', hovered)
    await expect(button).toHaveCSS('translate', 'none')
    await page.mouse.up()
    await expect(button).toHaveCSS('background-color', hovered)
  }

  for (const name of ['取消', '上一步']) {
    const button = page.getByRole('button', { name, exact: true })
    await button.hover()
    await button.evaluate(async (el) => {
      await Promise.all(el.getAnimations().map((animation) => animation.finished))
    })
    const hovered = await button.evaluate((el) => getComputedStyle(el).backgroundColor)
    const pressed = await quickPress(button)
    expect(pressed).toMatchObject({ pressed: true, translate: 'none', scale: 'none' })
    expect(pressed.background).not.toBe(hovered)
    await expect(button).not.toHaveAttribute('data-pressed')
    await expect(button).toHaveCSS('background-color', hovered)
  }

  const pager = page.getByRole('navigation', { name: '教室頁碼' })
  const pageTwo = pager.getByRole('button', { name: '第 2 頁' })
  const nextPage = pager.getByRole('button', { name: '下一頁' })
  const pressedPageColor = await pager.evaluate((el) => {
    const probe = document.createElement('span')
    probe.style.color = 'color-mix(in srgb, var(--color-chalk) 75%, var(--color-chalk-deep))'
    el.append(probe)
    const color = getComputedStyle(probe).color
    probe.remove()
    return color
  })
  for (const [control, selected] of [[pageTwo, pageTwo], [nextPage, pager.getByRole('button', { name: '第 3 頁' })]] as const) {
    await control.hover()
    await expect(control).toHaveCSS('color', COLOR_CHALK)
    await expect(control).toHaveCSS('background-color', TRANSPARENT)
    expect(await quickPress(control)).toMatchObject({
      pressed: true, color: pressedPageColor, background: TRANSPARENT,
    })
    await expect(selected).toHaveAttribute('aria-current', 'page')
    await expect(control).toHaveCSS('color', COLOR_CHALK)
  }

  const help = page.getByRole('link', { name: '操作通知說明' })
  await help.hover()
  await page.mouse.down()
  await expect(help).toHaveCSS('text-decoration-thickness', '2px')
  await expect(help).toHaveCSS('background-color', TRANSPARENT)
  await page.mouse.move(0, 0)
  await page.mouse.up()

  const icon = page.getByRole('button', { name: '編輯', exact: true })
  const normalIconColor = await icon.evaluate((el) => getComputedStyle(el).color)
  await icon.hover()
  await expect(icon).not.toHaveCSS('color', normalIconColor)
  await expect(icon.locator('svg')).toHaveCSS('stroke-width', '2.5px')
  await expect(icon).toHaveCSS('background-color', TRANSPARENT)
  await page.mouse.down()
  await expect(icon).toHaveCSS('translate', 'none')
  await expect(icon.locator('svg')).toHaveCSS('scale', 'none')
  await expect(icon.locator('svg')).toHaveCSS('stroke-width', '3px')
  await page.mouse.up()

  const saving = page.getByRole('button', { name: '儲存中…' })
  await saving.hover()
  await page.mouse.down()
  await expect(saving).toHaveCSS('translate', 'none')
  await page.mouse.up()

  await page.getByRole('combobox', { name: '教室' }).click()
  const enabledOption = page.getByRole('option', { name: '倫理學討論室' })
  await enabledOption.hover()
  await expect(enabledOption).toHaveCSS('background-color', COLOR_PAPER_DEEP)
  await expect(enabledOption).toHaveCSS('text-decoration-line', 'none')
  const archived = page.getByRole('option', { name: /形上學討論室/ })
  await expect(archived).toBeDisabled()
  await expect(archived).toContainText('已封存')
  await archived.hover()
  await expect(archived).toHaveCSS('cursor', 'not-allowed')
  await expect(archived).toHaveCSS('background-color', TRANSPARENT)
  await expect(archived).toHaveCSS('color', COLOR_INK_SOFT)
  await expect(archived.locator('span').first()).toHaveCSS('text-decoration-line', 'line-through')
  await archived.click({ force: true })
  await expect(page.getByRole('listbox')).toBeVisible()
  await page.keyboard.press('Escape')

  await page.getByRole('button', { name: '顯示儲存失敗' }).click()
  const notice = page.locator('.vedute-toast')
  await expect(notice).toHaveCSS('animation-name', 'vedute-toast-enter')
  // 這裡只驗證結果。
  await page.getByRole('button', { name: '重試' }).click()
  await expect(notice).toHaveCount(1)
  await expect(notice).toContainText('討論活動已儲存。')
  await expect(notice).not.toContainText('儲存失敗，請重試。')
  await expect(notice).toHaveCSS('animation-name', 'vedute-toast-enter')
  await page.getByRole('button', { name: '關閉通知' }).click()
  await expect(notice).toHaveCount(0)
})

test('Vedute select distinguishes the current value from keyboard focus', async ({ page }) => {
  await openGallery(page)
  const trigger = page.getByRole('combobox', { name: '教室' })
  await trigger.click()
  await page.getByRole('option', { name: '倫理學討論室' }).click()
  const fieldBox = (await trigger.boundingBox())!
  await trigger.press('Enter')

  const menu = page.getByRole('listbox')
  const current = menu.getByRole('option', { name: '倫理學討論室' })
  const next = menu.getByRole('option', { name: '知識論討論室' })
  await expect(current).toBeFocused()
  await page.keyboard.press('ArrowDown')
  await expect(next).toBeFocused()
  await expect(current).toHaveCSS('font-weight', '700')
  await expect(current.locator('[data-vedute-check] svg')).toBeVisible()
  await expect(current).toHaveCSS('background-color', TRANSPARENT)
  await expect(next).toHaveCSS('background-color', COLOR_PAPER_DEEP)
  await expect(next.locator('[data-vedute-check]')).toHaveCount(0)
  expect(await next.evaluate((el) => getComputedStyle(el, '::before').backgroundColor)).toBe(COLOR_CHALK)
  await expect(menu).toHaveCSS('box-shadow', 'none')
  const menuBox = (await menu.boundingBox())!
  expect(Math.abs(menuBox.x - fieldBox.x)).toBeLessThanOrEqual(1)
  expect(menuBox.width).toBeGreaterThanOrEqual(fieldBox.width - 1)
  // Popper may open above the field when the viewport has less space below it.
  expect(menuBox.y >= fieldBox.y + fieldBox.height || menuBox.y + menuBox.height <= fieldBox.y).toBe(true)

  await page.keyboard.press('Tab')
  await expect(next).toBeFocused()
  await page.mouse.move(0, 0)
  await expect(menu).toBeVisible()
  await expectScreenshot(menu, 'vedute-select.png')
  await page.keyboard.press('Escape')
  await expect(trigger).toHaveText('倫理學討論室')
  await expect(trigger).toBeFocused()
  await expectNoA11yViolations(page)
})

test('Vedute visual baseline and accessibility', async ({ page }) => {
  await openGallery(page)
  await page.getByRole('button', { name: '顯示儲存失敗' }).click()
  await expect(page.getByRole('alert').filter({ hasText: '無法載入學生名單。' })).toHaveCSS('font-size', '13px')
  const disabled = page.getByRole('button', { name: '儲存中…' })
  await expect(disabled).toHaveCSS('opacity', '1')
  await expect(disabled).toHaveCSS('border-top-color', COLOR_INK_SOFT)
  // 純圖示按鈕停用時仍不加框（DESIGN.md「純圖示按鈕不加框」），只把圖示改成淡墨
  const disabledIcon = page.getByRole('button', { name: '無法編輯' })
  await expect(disabledIcon).toBeDisabled()
  await expect(disabledIcon).toHaveCSS('border-top-color', TRANSPARENT)
  await expect(disabledIcon).toHaveCSS('color', COLOR_INK_SOFT)
  await expect(page.getByRole('textbox', { name: '活動名稱' })).toHaveCSS('box-shadow', 'none')
  const locked = page.getByRole('switch', { name: '公開反思' })
  expect(await locked.evaluate((element) => getComputedStyle(element, '::before').borderStyle)).toBe('solid')
  await expect(page.locator('[data-slot="skeleton"]').first()).toHaveCSS('animation-name', 'none')

  await page.mouse.move(0, 0)
  await expectNoA11yViolations(page)
  // Font swaps can change the page height and move the sticky topbar and fixed toast.
  await page.evaluate(async () => {
    await document.fonts.ready
    window.scrollTo({ top: document.documentElement.scrollHeight, behavior: 'instant' })
  })
  await expectScreenshot(page, 'vedute-components.png')
})

test('Vedute print components interactions, equal card heights, and semantics', async ({ page }) => {
  await openGallery(page)
  await expect(page.getByRole('heading', { name: 'Vedute 版畫元件' })).toBeVisible()

  const collapseJustice = page.getByRole('button', { name: '收合 2 個版本' })
  await expect(collapseJustice).toHaveAttribute('aria-expanded', 'true')
  await expect(page.getByText("Justice: What's the Right Thing to Do?")).toBeVisible()
  await collapseJustice.click()
  const expandJustice = page.getByRole('button', { name: '展開 2 個版本' })
  await expect(expandJustice).toHaveAttribute('aria-expanded', 'false')
  await expect(page.getByText("Justice: What's the Right Thing to Do?")).toHaveCount(0)

  const expandRepublic = page.getByRole('button', { name: '展開 1 個版本' })
  await expandRepublic.focus()
  await page.keyboard.press('Enter')
  await expect(page.getByRole('button', { name: '收合 1 個版本' })).toHaveAttribute('aria-expanded', 'true')
  await expect(page.getByText('柏拉圖')).toBeVisible()

  const grid = page.getByTestId('plate-card-grid')
  const cards = grid.locator('[data-vedute-plate-card]')
  await expect(cards).toHaveCount(3)
  const firstBox = (await cards.nth(0).boundingBox())!
  const secondBox = (await cards.nth(1).boundingBox())!
  if (Math.abs(firstBox.y - secondBox.y) < 4) {
    expect(Math.abs(firstBox.height - secondBox.height)).toBeLessThanOrEqual(1)
  }

  const distribution = page.getByRole('group', { name: '為救五人該犧牲一人嗎 論點分布' })
  const tones = await distribution.locator('[data-vedute-segment]').evaluateAll((els) =>
    els.map((el) => el.getAttribute('data-tone')),
  )
  expect(tones).toEqual(['caeruleum', 'ochra', 'aerugo', 'neutral'])

  const swapRegion = page.getByTestId('plate-card-swap')
  const belowHeading = page.getByRole('heading', { name: '書目與共用書庫' })
  const getDocTop = (el: Element) => el.getBoundingClientRect().top + window.scrollY
  const skeletonCard = swapRegion.locator('[data-vedute-plate-card-skeleton]')
  const skeletonHeight = (await skeletonCard.boundingBox())!.height
  const beforeY = await belowHeading.evaluate(getDocTop)
  await page.getByRole('button', { name: '模擬載入完成' }).click()
  const loadedCard = swapRegion.locator('[data-vedute-plate-card]')
  await expect(loadedCard).toBeVisible()
  const afterY = await belowHeading.evaluate(getDocTop)
  const loadedHeight = (await loadedCard.boundingBox())!.height
  expect(
    Math.abs(loadedHeight - skeletonHeight),
    `card height changed from ${skeletonHeight}px to ${loadedHeight}px`,
  ).toBeLessThanOrEqual(1)
  expect(
    Math.abs(afterY - beforeY),
    `below content shifted by ${afterY - beforeY}px (skeleton=${skeletonHeight}, card=${loadedHeight})`,
  ).toBeLessThanOrEqual(1)
  await page.getByRole('button', { name: '重置骨架' }).click()
  await expect(loadedCard).toHaveCount(0)

  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true)

  await expectNoA11yViolations(page)
})

// Tailwind v4 preflight resets <button> to `cursor: default`; Vedute controls set their own (prototypes/c-interior/shared.css .btn / .tab).
test('Vedute clickable controls show a pointer cursor and disabled ones show not-allowed', async ({ page }) => {
  await openGallery(page)
  const pointer = [
    page.getByRole('button', { name: '建立活動', exact: true }),
    page.getByRole('button', { name: '取消', exact: true }),
    page.getByRole('button', { name: '編輯', exact: true }),
    page.getByRole('navigation', { name: '教室頁碼' }).getByRole('button', { name: '第 2 頁' }),
    page.getByRole('tab', { name: '進行中' }),
    page.getByRole('switch', { name: '活動通知' }),
    page.getByText('活動通知', { exact: true }),
    page.getByRole('combobox', { name: '教室' }),
  ]
  for (const control of pointer) await expect(control).toHaveCSS('cursor', 'pointer')

  const notAllowed = [
    page.getByRole('button', { name: '儲存中…' }),
    page.getByRole('navigation', { name: '教室頁碼' }).getByRole('button', { name: '上一頁' }),
    page.getByRole('switch', { name: '公開反思' }),
    page.getByText('公開反思', { exact: true }),
  ]
  for (const control of notAllowed) await expect(control).toHaveCSS('cursor', 'not-allowed')
})

test('Vedute gallery covers validation, empty options and disabled controls', async ({ page }) => {
  await openGallery(page)
  await expect(page.getByRole('combobox', { name: '分組' })).toBeDisabled()
  await expect(page.getByRole('combobox', { name: '分組' })).toHaveText('尚無分組')
  await expect(page.getByRole('combobox', { name: '課題' })).toHaveAccessibleDescription('請選擇課題。')
  await expect(page.getByRole('textbox', { name: '反思' })).toHaveAccessibleDescription('請填寫反思。')
  await expect(page.getByRole('textbox', { name: '代碼' })).toBeDisabled()
  await expect(page.getByRole('tab', { name: '待開放' })).toBeDisabled()
  await page.getByRole('button', { name: '刪除範例' }).click()
  const dialog = page.getByRole('alertdialog')
  await expect(dialog).toBeVisible()
  await dialog.getByRole('button', { name: '確認刪除' }).click()
  await expect(dialog).toBeHidden()
})

test('Vedute shell navigation stays inside the role preview', async ({ page }) => {
  await openGallery(page)
  const shell = page.getByRole('region', { name: 'Vedute 殼層' })
  await shell.getByRole('combobox', { name: '預覽角色' }).click()
  await page.getByRole('option', { name: '教師' }).click()
  await expect(shell.locator('[data-vedute-page-header]')).toContainText('教室管理')
  const keys = shell.getByRole('link', { name: 'API key', exact: true })
  await keys.click()
  await expect(keys).toHaveAttribute('aria-current', 'page')
  await expect(page).toHaveURL(/\/__design$/)
  const width = page.viewportSize()!.width
  if (width < 1024) {
    await shell.getByRole('button', { name: width < 768 ? /開啟廣場平面圖/ : '開啟導覽' }).click()
    await expect(page.getByRole('dialog')).toBeVisible()
    await page.setViewportSize({ width: 1440, height: 900 })
    await expect(page.getByRole('dialog', { includeHidden: true })).toHaveCount(0)
    await page.setViewportSize({ width, height: 900 })
    await expect(page.getByRole('dialog')).toBeHidden()
  }
  await shell.getByRole('combobox', { name: '預覽角色' }).click()
  await page.getByRole('option', { name: '管理者' }).click()
  await expect(shell.locator('[data-vedute-page-header]')).toContainText('總覽')
  await expect(page).toHaveURL(/\/__design$/)
})

test('Vedute icon buttons show their name on hover and keyboard focus', async ({ page }) => {
  await openGallery(page)
  const tooltip = page.locator('[data-vedute-icon-tooltip]')
  const edit = page.getByRole('button', { name: '編輯', exact: true })

  await edit.hover()
  await expect(tooltip).toHaveText('編輯')
  // 滑鼠移到提示上時不會消失
  const box = (await tooltip.boundingBox())!
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2, { steps: 8 })
  await expect(tooltip).toHaveCSS('pointer-events', 'auto')
  expect(await tooltip.evaluate((el) => el.matches(':hover'))).toBe(true)
  await page.mouse.move(0, 0)
  await expect(tooltip).toHaveCount(0)

  // 從前一個按鈕按 Tab 過來
  await page.getByRole('link', { name: '操作通知說明' }).focus()
  await page.keyboard.press('Tab')
  await expect(edit).toBeFocused()
  await expect(tooltip).toHaveText('編輯')
  await expect(edit).not.toHaveAttribute('aria-describedby')
  await expectNoA11yViolations(page)
  await expectScreenshot(page.getByRole('region', { name: '按鈕' }), 'vedute-icon-tooltip.png')
  await page.keyboard.press('Escape')
  await expect(tooltip).toHaveCount(0)
  await expect(edit).toBeFocused()
})

test.describe('touch', () => {
  test.use({ hasTouch: true })

  test('Vedute icon buttons do not show a name tooltip on touch', async ({ page }) => {
    await openGallery(page)
    const next = page.getByRole('navigation', { name: '教室頁碼' }).getByRole('button', { name: '下一頁' })
    await next.tap()
    await expect(page.getByRole('button', { name: '第 2 頁' })).toHaveAttribute('aria-current', 'page')
    // 超過停留時間（0.4 秒）仍不出現
    await page.waitForTimeout(600)
    await expect(page.locator('[data-vedute-icon-tooltip]')).toHaveCount(0)
  })
})
