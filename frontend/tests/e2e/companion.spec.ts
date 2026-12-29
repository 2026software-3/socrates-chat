import type { Page } from '@playwright/test'
import { expect, expectNoA11yViolations, expectScreenshot, test } from './fixtures'

// CI has no GPU; recent Chromium only falls back to software WebGL when asked.
test.use({ launchOptions: { args: ['--enable-unsafe-swiftshader'] } })

async function wear(page: Page, parts: Record<string, string>) {
  for (const [slot, part] of Object.entries(parts)) {
    const select = page.getByRole('combobox', { name: slot })
    await select.click()
    await page.getByRole('option', { name: part, exact: true }).click()
    await expect(select).toContainText(part)
    await select.blur()
  }
}

test('turns the figure and changes its parts', async ({ page }) => {
  await page.goto('/__design/companion')
  const figure = page.getByRole('slider', { name: /蘇格拉底/ })
  // The first visit compiles Three.js, which can take longer than an assertion waits.
  await figure.waitFor()
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'companion-default.png')

  await page.getByRole('button', { name: '向右轉' }).click()
  await expect(figure).toHaveAttribute('aria-valuenow', '45')
  await figure.focus()
  await page.keyboard.press('ArrowLeft')
  await expect(figure).toHaveAttribute('aria-valuenow', '30')

  const box = (await figure.boundingBox())!
  await page.mouse.move(box.x + box.width / 2, box.y + 100)
  await page.mouse.down()
  await page.mouse.move(box.x + box.width / 4, box.y + 100)
  await page.mouse.up()
  await expect(figure).toHaveAttribute('aria-valuenow', '300')
  await figure.press('Home')

  await wear(page, { 衣服: 'top_06', 鞋子: 'sneakers', 配件: 'round', 帽子: 'olive_wreath' })
  await expectScreenshot(page, 'companion-dressed.png')

  // Pages choose the height; the figure must stay inside it.
  await page.locator('[data-slot="companion"]').evaluate((element: HTMLElement) => { element.style.height = '240px' })
  await expect.poll(async () => (await figure.boundingBox())!.height).toBeLessThanOrEqual(240)
})

test('wears boots with the graduation cap and the straw hat', async ({ page }) => {
  await page.goto('/__design/companion')
  await page.getByRole('slider', { name: /蘇格拉底/ }).waitFor()
  await wear(page, { 衣服: 'top_06', 鞋子: 'boots', 配件: 'round', 帽子: 'mortarboard' })
  await expectScreenshot(page, 'companion-mortarboard.png')
  await wear(page, { 衣服: 'robe_classic', 配件: 'sunglasses', 帽子: 'straw_hat' })
  await expectScreenshot(page, 'companion-straw-hat.png')
})

test('wears the Lunar New Year parts', async ({ page }) => {
  await page.goto('/__design/companion')
  await page.getByRole('slider', { name: /蘇格拉底/ }).waitFor()
  await wear(page, { 衣服: 'lunar_gown', 鞋子: 'embroidered_shoes', 配件: 'round', 帽子: 'fortune_hat' })
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'companion-lunar-new-year.png')
})

test('wears the painter parts', async ({ page }) => {
  await page.goto('/__design/companion')
  await page.getByRole('slider', { name: /蘇格拉底/ }).waitFor()
  await wear(page, { 衣服: 'painter_smock', 配件: 'ear_brush', 帽子: 'beret' })
  await page.getByRole('button', { name: '向右轉' }).click()
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'companion-painter.png')
})

test('wears the doctor set', async ({ page }) => {
  await page.goto('/__design/companion')
  await page.getByRole('slider', { name: /蘇格拉底/ }).waitFor()
  await wear(page, { 衣服: 'doctor_coat', 鞋子: 'doctor_shoes', 配件: 'face_mask' })
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'companion-doctor.png')
})

test('wears the Christmas parts', async ({ page }) => {
  await page.goto('/__design/companion')
  await page.getByRole('slider', { name: /蘇格拉底/ }).waitFor()
  await wear(page, { 衣服: 'santa_suit', 鞋子: 'santa_boots', 配件: 'round', 帽子: 'santa_hat' })
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'companion-christmas.png')
  // The boots tuck under the robe, and the tip of the hat shows from the side.
  await wear(page, { 衣服: 'robe_classic' })
  await page.getByRole('button', { name: '向左轉' }).click()
  await page.mouse.move(0, 0)
  await expectScreenshot(page, 'companion-christmas-robe.png')
})

test('shows a still picture without WebGL 2', async ({ page }) => {
  await page.addInitScript(() => {
    HTMLCanvasElement.prototype.getContext = () => null
  })
  await page.goto('/__design/companion')
  await page.getByRole('img', { name: '蘇格拉底預設造型' }).waitFor()
  await expect(page.getByText(/無法顯示 3D/)).toBeVisible()
  await expect(page.getByRole('slider')).toHaveCount(0)
  const box = (await page.locator('[data-slot="companion"]').boundingBox())!
  const note = (await page.getByText(/無法顯示 3D/).boundingBox())!
  expect(note.y + note.height).toBeLessThanOrEqual(box.y + box.height)
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'companion-still.png')
})
