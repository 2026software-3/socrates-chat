import type { Locator, Page } from '@playwright/test'
import { expect, expectNoA11yViolations, expectScreenshot, test } from './fixtures'

// CI has no GPU; recent Chromium only falls back to software WebGL when asked.
test.use({ launchOptions: { args: ['--enable-unsafe-swiftshader'] } })

const SCENARIO = 'socrates:e2e-student-shop'

async function openCompanion(page: Page, viewport: string) {
  const area = { name: '我的蘇格拉底' }
  if (viewport === 'mobile') {
    await page.getByRole('banner').getByRole('button', { name: /目前位置/ }).click()
    await page.getByRole('dialog', { name: '廣場平面圖' }).getByRole('link', area).click()
  } else if (viewport === 'tablet') {
    await page.getByRole('button', { name: '開啟導覽' }).click()
    await page.getByRole('dialog', { name: '主導覽' }).getByRole('link', area).click()
  } else {
    await page.getByRole('navigation', { name: '主導覽' }).getByRole('link', area).click()
  }
  await expect(page).toHaveURL(/\/companion$/)
  await page.mouse.move(0, 0)
}

async function start(page: Page, scenario: string) {
  await page.addInitScript(({ key, value }) => {
    if (!sessionStorage.getItem(key)) sessionStorage.setItem(key, value)
  }, { key: SCENARIO, value: scenario })
}

// The first visit compiles Three.js, which can take longer than an assertion waits.
const figureReady = (page: Page) => page.getByRole('slider', { name: /蘇格拉底/ }).waitFor()

test('shows the saved outfits in 3D and in words', async ({ page, loginAs }, testInfo) => {
  await start(page, 'shop')
  await loginAs('student')
  await openCompanion(page, testInfo.project.name)
  await figureReady(page)
  const worn = page.getByRole('list', { name: '目前穿戴' })
  await expect(worn.getByRole('listitem')).toHaveText(['衣服古典長袍', '鞋子涼鞋', '配件復古圓框眼鏡', '帽子橄欖枝頭冠'])
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'student-companion.png')

  await page.getByRole('tab', { name: '造型 2' }).click()
  await expect(worn.getByRole('listitem')).toHaveText(['衣服古典長袍', '鞋子涼鞋', '配件未穿戴', '帽子未穿戴'])
  await page.getByRole('link', { name: '商店', exact: true }).click()
  await expect(page).toHaveURL(/\/parts$/)
})

test('dresses, saves and still sees the outfit after reloading', async ({ page, loginAs }, testInfo) => {
  await start(page, 'shop')
  await loginAs('student')
  await openCompanion(page, testInfo.project.name)
  await page.getByRole('link', { name: '編輯' }).click()
  await expect(page).toHaveURL(/\/companion\/dress\?look=1$/)
  await figureReady(page)
  const save = page.getByRole('button', { name: '儲存' })
  await expect(save).toBeDisabled()

  const suit = page.getByRole('region', { name: '休閒西裝' })
  await suit.getByRole('button', { name: '配戴' }).press('Enter')
  await expect(suit.getByRole('button', { name: '卸下' })).toBeFocused()
  expect((await suit.getByRole('button').boundingBox())!.height).toBeGreaterThanOrEqual(44)
  await expect(page.getByText('目前穿戴：休閒西裝、涼鞋、復古圓框眼鏡和橄欖枝頭冠')).toBeVisible()
  await expect(page.getByText('尚未儲存')).toBeVisible()
  await expect(page.getByRole('slider', { name: /蘇格拉底/ })).toBeInViewport()
  // 先捲回頂端：頁籤被頂部固定列遮住一半時，axe 會誤判成觸控範圍太小。
  await page.evaluate(() => window.scrollTo(0, 0))
  await expectNoA11yViolations(page)
  await suit.getByRole('button').blur()
  await page.mouse.move(0, 0)
  await expectScreenshot(page, 'student-dressing.png')

  await save.click()
  await expect(page.locator('.vedute-toast')).toHaveText('造型 1 已儲存並換上。')
  await expect(page.getByText('尚未儲存')).toHaveCount(0)
  await expectNoA11yViolations(page)
  await page.getByRole('link', { name: '退出' }).click()
  await expect(page).toHaveURL(/\/companion$/)
  await page.reload()
  await expect(page.getByRole('list', { name: '目前穿戴' }).getByRole('listitem').first()).toHaveText('衣服休閒西裝')
})

test('clears the outfit, undoes it and asks before leaving unsaved changes', async ({ page, loginAs }, testInfo) => {
  await start(page, 'save-error')
  await loginAs('student')
  await openCompanion(page, testInfo.project.name)
  await page.getByRole('link', { name: '編輯' }).click()
  await page.getByRole('button', { name: '清除' }).click()
  await expect(page.getByText('目前沒有穿戴任何部件')).toBeVisible()
  await page.locator('.vedute-toast').getByRole('button', { name: '復原' }).click()
  await expect(page.getByText('目前穿戴：古典長袍、涼鞋、復古圓框眼鏡和橄欖枝頭冠')).toBeVisible()

  await page.getByRole('tab', { name: '帽子' }).click()
  await page.getByRole('region', { name: '橄欖枝頭冠' }).getByRole('button', { name: '卸下' }).click()
  await page.getByRole('button', { name: '儲存' }).click()
  await expect(page.locator('.vedute-toast')).toContainText('e2e-outfit-save')
  await expect(page.getByText('尚未儲存')).toBeVisible()
  // 先捲回頂端：頁籤被頂部固定列遮住一半時，axe 會誤判成觸控範圍太小。
  await page.evaluate(() => window.scrollTo(0, 0))
  await expectNoA11yViolations(page)

  await page.getByRole('link', { name: '退出' }).click()
  const dialog = page.getByRole('alertdialog', { name: '不儲存就退出？' })
  await expect(dialog).toBeVisible()
  await expectNoA11yViolations(page)
  await dialog.getByRole('button', { name: '不儲存' }).click()
  await expect(page.getByRole('list', { name: '目前穿戴' }).getByRole('listitem').last()).toHaveText('帽子橄欖枝頭冠')
})

test('asks before leaving unsaved changes by any way out and puts focus back', async ({ page, loginAs }, testInfo) => {
  const viewport = testInfo.project.name
  await start(page, 'shop')
  await loginAs('student')
  await openCompanion(page, viewport)
  await page.getByRole('link', { name: '編輯' }).click()
  await page.getByRole('region', { name: '休閒西裝' }).getByRole('button', { name: '配戴' }).click()
  const dialog = page.getByRole('alertdialog', { name: '不儲存就退出？' })

  async function stay(leave: () => Promise<unknown>, focused?: Locator) {
    await leave()
    await expect(dialog).toBeVisible()
    await expect(dialog.getByRole('button', { name: '取消' })).toBeFocused()
    await dialog.getByRole('button', { name: '取消' }).press('Enter')
    await expect(dialog).toHaveCount(0)
    await expect(page).toHaveURL(/\/companion\/dress\?look=1$/)
    await expect(page.getByText('尚未儲存')).toBeVisible()
    if (focused) await expect(focused).toBeFocused()
  }

  const banner = page.getByRole('banner')
  const tabs = page.getByRole('navigation', { name: '區域分頁' })
  for (const name of ['我的造型', '商店']) {
    const tab = tabs.getByRole('link', { name })
    await stay(() => tab.click(), tab)
  }
  if (viewport === 'mobile') {
    const bar = page.getByRole('navigation', { name: '主要區域' }).getByRole('link', { name: '個人練習' })
    await stay(() => bar.click(), bar)
    const opener = banner.getByRole('button', { name: /目前位置/ })
    const sheet = page.getByRole('dialog', { name: '廣場平面圖' })
    await stay(async () => { await opener.click(); await sheet.getByRole('link', { name: '點數與任務' }).click() }, opener)
    await stay(async () => { await opener.click(); await sheet.locator('[data-building="heroes"]').click() }, opener)
  } else {
    const home = banner.getByRole('link', { name: '蘇格拉底・教室' })
    await stay(() => home.click(), home)
    if (viewport === 'tablet') {
      const opener = page.getByRole('button', { name: '開啟導覽' })
      const drawer = page.getByRole('dialog', { name: '主導覽' })
      await stay(async () => { await opener.click(); await drawer.getByRole('link', { name: '點數與任務' }).click() }, opener)
      await stay(async () => { await opener.click(); await drawer.locator('[data-building="heroes"]').click() }, opener)
    } else {
      const area = page.getByRole('navigation', { name: '主導覽' }).getByRole('link', { name: '點數與任務' })
      await stay(() => area.click(), area)
      await stay(() => page.locator('aside [data-building="heroes"]').click())
    }
  }

  const suit = page.getByRole('region', { name: '休閒西裝' }).getByRole('button', { name: '卸下' })
  await suit.focus()
  await stay(() => page.evaluate(() => history.back()), suit)

  const asked = page.waitForEvent('dialog')
  const reload = page.reload().catch(() => {})
  const prompt = await asked
  expect(prompt.type()).toBe('beforeunload')
  await prompt.accept()
  await reload
  await expect(page.getByText('目前穿戴：古典長袍、涼鞋、復古圓框眼鏡和橄欖枝頭冠')).toBeVisible()

  await page.getByRole('region', { name: '休閒西裝' }).getByRole('button', { name: '配戴' }).click()
  await page.evaluate(() => history.back())
  await expect(dialog).toBeVisible()
  await expectNoA11yViolations(page)
  await dialog.getByRole('button', { name: '不儲存' }).click()
  await expect(page).toHaveURL(/\/companion(\?look=1)?$/)
  await expect(page.getByRole('list', { name: '目前穿戴' }).getByRole('listitem').first()).toHaveText('衣服古典長袍')
  await page.evaluate(() => window.scrollTo(0, 0)) // 返回時還原的捲動位置會讓「編輯」被頁首蓋住一半
  await expectNoA11yViolations(page)
})

test('shows a read error and recovers with retry', async ({ page, loginAs }, testInfo) => {
  await start(page, 'outfits-error')
  await loginAs('student')
  await openCompanion(page, testInfo.project.name)
  const retry = page.getByRole('alert').getByRole('button', { name: '重試' })
  await expect(retry).toBeVisible()
  await expectNoA11yViolations(page)
  await page.evaluate((key) => sessionStorage.setItem(key, 'shop'), SCENARIO)
  await retry.click()
  await expect(page.getByRole('list', { name: '目前穿戴' })).toBeVisible()
})

test('puts on the chosen outfit and opens it first from then on', async ({ page, loginAs }, testInfo) => {
  await start(page, 'shop')
  await loginAs('student')
  await openCompanion(page, testInfo.project.name)
  await figureReady(page)
  await page.getByRole('tab', { name: '造型 2' }).click()
  await expect(page.locator('.vedute-toast')).toHaveText('已換上造型 2。')
  await expectNoA11yViolations(page)

  await openCompanion(page, testInfo.project.name)
  await expect(page.getByRole('tab', { name: '造型 2' })).toHaveAttribute('aria-selected', 'true')
  await page.getByRole('link', { name: '換裝', exact: true }).click()
  await expect(page).toHaveURL(/\/companion\/dress$/)
  await expect(page.getByRole('tab', { name: '造型 2' })).toHaveAttribute('aria-selected', 'true')
})

test('goes back to the outfit in use when the change fails', async ({ page, loginAs }, testInfo) => {
  await start(page, 'save-error')
  await loginAs('student')
  await openCompanion(page, testInfo.project.name)
  await page.getByRole('tab', { name: '造型 3' }).click()
  await expect(page.locator('.vedute-toast')).toContainText('e2e-outfit-active')
  await expect(page.getByRole('tab', { name: '造型 1' })).toHaveAttribute('aria-selected', 'true')
  await expectNoA11yViolations(page)
})

/** Changes the language the way a student does; names are longer than in Chinese and stress the layout. */
async function useLanguage(page: Page, value: 'en' | 'es') {
  await page.getByRole('banner').getByRole('button', { name: '合成學生' }).click()
  await page.getByLabel('語言', { exact: true }).selectOption(value)
  await expect(page.locator('html')).toHaveAttribute('lang', value)
  await page.keyboard.press('Escape')
}

test('keeps the Spanish category tabs inside the frame and shows the chosen one in full', async ({ page, loginAs }, testInfo) => {
  await start(page, 'shop')
  await loginAs('student')
  await openCompanion(page, testInfo.project.name)
  await page.getByRole('link', { name: '換裝', exact: true }).click()
  await useLanguage(page, 'es')
  const list = page.getByRole('tablist').filter({ hasText: 'Sombreros' })
  const last = list.getByRole('tab', { name: 'Sombreros' })
  await last.click()
  const gaps = () => last.evaluate((tab) => {
    const row = tab.closest('[role=tablist]')!
    const frame = row.closest('.bg-paper')!.getBoundingClientRect()
    const right = row.getBoundingClientRect().right
    return { frame: frame.right - right, tab: right - tab.getBoundingClientRect().right }
  })
  await expect.poll(async () => (await gaps()).tab).toBeGreaterThanOrEqual(-1)
  expect((await gaps()).frame).toBeGreaterThanOrEqual(0)
})

test('lines up the shop buttons when part names wrap to different heights', async ({ page, loginAs }, testInfo) => {
  await start(page, 'shop')
  await loginAs('student')
  await openCompanion(page, testInfo.project.name)
  await page.getByRole('link', { name: '商店', exact: true }).click()
  await useLanguage(page, 'es')
  const top = async (name: string) => (await page.getByRole('region', { name }).getByRole('button', { name: 'Probar' }).boundingBox())!.y
  await expect(page.getByRole('region', { name: 'Túnica clásica' })).toBeVisible()
  expect(Math.abs(await top('Túnica clásica') - await top('Túnica con ribete dorado'))).toBeLessThanOrEqual(1)
})

test('draws the area tab underline from the left unless motion is reduced', async ({ page, loginAs }, testInfo) => {
  await start(page, 'shop')
  await loginAs('student')
  await openCompanion(page, testInfo.project.name)
  const underline = (name: string) => page.getByRole('link', { name, exact: true }).and(page.locator('.vedute-area-tab'))
    .evaluate((tab) => { const { scale, transitionDuration } = getComputedStyle(tab, '::after'); return { scale, transitionDuration } })
  expect(await underline('換裝')).toEqual({ scale: '0 1', transitionDuration: '0s' })
  await page.emulateMedia({ reducedMotion: 'no-preference' })
  expect((await underline('換裝')).transitionDuration).toBe('0.32s')
  await page.getByRole('link', { name: '換裝', exact: true }).click()
  await expect.poll(async () => (await underline('換裝')).scale).toBe('1')
})
