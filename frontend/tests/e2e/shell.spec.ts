import type { Page } from '@playwright/test'
import { E2E_EMAIL_WITHOUT_DISPLAY_NAME_KEY } from '../../src/test/e2e-accounts'
import { expect, expectNoA11yViolations, expectScreenshot, test } from './fixtures'

test.describe('Vedute work shell across roles and viewports', () => {
  test('student work shell: landmarks, navigation, account menu, drawer/sheet, axe, and screenshots', async ({
    page,
    loginAs,
  }, testInfo) => {
    await loginAs('student')
    await expect(page.getByRole('heading', { level: 1, name: '我的教室' })).toBeVisible()
    await expect(page.getByRole('banner')).toBeVisible()
    await expect(page.getByRole('main')).toBeVisible()
    await expect(page.getByRole('contentinfo')).toBeVisible()

    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true)

    await expectNoA11yViolations(page)
    await expectScreenshot(page, 'shell-student.png')

    const project = testInfo.project.name

    if (project === 'desktop') {
      const sidebar = page.getByRole('navigation', { name: '主導覽' })
      await expect(sidebar).toBeVisible()
      await expect(sidebar.getByRole('link', { name: /我的教室/ })).toHaveAttribute('aria-current', 'page')
      await expect(page.getByRole('banner').getByText('ΣΩΚΡΑΤΟΥΣ ΔΙΑΤΡΙΒΗ')).toBeVisible()
      await expect(page.getByRole('button', { name: '開啟導覽' })).toBeHidden()
      await expect(page.getByRole('navigation', { name: '主要區域' })).toBeHidden()
    } else if (project === 'tablet') {
      const menuBtn = page.getByRole('button', { name: '開啟導覽' })
      await expect(menuBtn).toBeVisible()
      await expect(page.getByRole('navigation', { name: '主要區域' })).toBeHidden()

      await menuBtn.click()
      const drawer = page.getByRole('dialog', { name: '主導覽' })
      await expect(drawer).toBeVisible()
      await expect(drawer.getByRole('link', { name: /我的教室/ })).toHaveAttribute('aria-current', 'page')
      await expectNoA11yViolations(page)
      await expectScreenshot(page, 'shell-student-drawer.png', { fullPage: false })

      await page.keyboard.press('Escape')
      await expect(drawer).toBeHidden()
      await expect(menuBtn).toBeFocused()
    } else {
      await expect(page.getByRole('button', { name: '開啟導覽' })).toBeHidden()
      const tabBar = page.getByRole('navigation', { name: '主要區域' })
      await expect(tabBar).toBeVisible()
      await expect(tabBar.getByRole('link', { name: /我的教室/ })).toHaveAttribute('aria-current', 'page')

      const plazaBtn = tabBar.getByRole('button', { name: /廣場/ })
      await plazaBtn.click()
      const sheet = page.getByRole('dialog', { name: '廣場平面圖' })
      await expect(sheet).toBeVisible()
      await page.mouse.move(0, 0)
      await expectNoA11yViolations(page)
      await expectScreenshot(page, 'shell-student-sheet.png', { fullPage: false })

      await page.keyboard.press('Escape')
      await expect(sheet).toBeHidden()
      await expect(plazaBtn).toBeFocused()

      const locBtn = page.getByRole('banner').getByRole('button', { name: /目前位置/ })
      await locBtn.click()
      await expect(sheet).toBeVisible()
      await sheet.getByRole('link', { name: /點數與任務/ }).click()
      await expect(page).toHaveURL(/\/tasks$/)
      await expect(sheet).toBeHidden()
      await expect(tabBar.getByRole('button', { name: '點數', exact: true })).toHaveAttribute('aria-current', 'page')
      await page.goto('/')
    }

    const accountBtn = page.getByRole('banner').getByRole('button', { name: /合成學生/ })
    await accountBtn.click()
    await expect(page.getByRole('link', { name: '個人設定' })).toHaveAttribute('href', '/account')
    await expect(page.getByRole('button', { name: '登出' })).toBeVisible()
    await expect(page.getByLabel('語言')).toBeVisible()
    await page.keyboard.press('Escape')
    await expect(page.getByRole('button', { name: '登出' })).toBeHidden()
    await expect(accountBtn).toBeFocused()
  })

  test('teacher work shell across viewports with axe and screenshots', async ({ page, loginAs }, testInfo) => {
    await loginAs('teacher')
    await expect(page).toHaveURL(/\/teacher\/classrooms$/)
    await expect(page.getByRole('heading', { level: 1, name: '我的教室' })).toBeVisible()
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true)

    if (testInfo.project.name === 'desktop') {
      const sidebar = page.getByRole('navigation', { name: '主導覽' })
      await expect(sidebar.getByRole('link')).toHaveCount(5)
      await expect(sidebar.getByRole('link', { name: /教室管理/ })).toHaveAttribute('aria-current', 'page')
    } else if (testInfo.project.name === 'mobile') {
      const tabBar = page.getByRole('navigation', { name: '主要區域' })
      await expect(tabBar.getByRole('link', { name: /教室管理/ })).toHaveAttribute('aria-current', 'page')
      await expect(tabBar.getByRole('link', { name: /題目庫/ })).toBeVisible()
      await expect(tabBar.getByRole('link', { name: /學生總結/ })).toBeVisible()
    }

    // 頁籤底線比頁籤列多出 1px；頁籤列只能左右捲，不能因此冒出垂直捲軸。
    const subTabs = page.getByRole('navigation', { name: '區域分頁' })
    await expect(subTabs.getByRole('link', { name: 'API key' })).toBeVisible()
    await expect(subTabs).toHaveCSS('overflow-y', 'hidden')

    await expectNoA11yViolations(page)
    await expectScreenshot(page, 'shell-teacher.png')
  })

  test('admin work shell across viewports with grouped sub-tabs, axe, and screenshots', async ({
    page,
    loginAs,
  }, testInfo) => {
    await loginAs('admin')
    await expect(page).toHaveURL(/\/admin$/)
    await expect(page.getByRole('heading', { level: 1, name: '系統維運' })).toBeVisible()
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true)

    if (testInfo.project.name === 'desktop') {
      const sidebar = page.getByRole('navigation', { name: '主導覽' })
      await expect(sidebar.getByRole('link')).toHaveCount(7)
      await expect(sidebar.getByRole('link', { name: /總覽/ })).toHaveAttribute('aria-current', 'page')
    }

    await expectNoA11yViolations(page)
    await expectScreenshot(page, 'shell-admin.png')
  })

  test('topbar location: pointer cursor on the phone trigger and no trailing letter-spacing after the inscription', async ({
    page,
    loginAs,
  }, testInfo) => {
    await loginAs('student')
    const banner = page.getByRole('banner')
    const inscription = banner.locator('[data-vedute-inscription]').filter({ visible: true })
    await expect(inscription).toHaveCount(1)
    // letter-spacing is added after every glyph, including the last one; cancel it so the inscription's box
    // ends at its ink and the gaps to the pin and to the area label (or ⌄) match Figma Page/Topbar 2269:1573.
    const tracking = await inscription.evaluate((el) => {
      const cs = getComputedStyle(el)
      return { letterSpacing: parseFloat(cs.letterSpacing), marginRight: parseFloat(cs.marginRight) }
    })
    expect(tracking.letterSpacing).toBeGreaterThan(0)
    expect(tracking.marginRight).toBeCloseTo(-tracking.letterSpacing, 2)

    if (testInfo.project.name === 'mobile') {
      await expect(banner.getByRole('button', { name: /目前位置/ })).toHaveCSS('cursor', 'pointer')
    } else {
      await expect(banner.getByRole('button', { name: /合成學生/ })).toHaveCSS('cursor', 'pointer')
    }
    if (testInfo.project.name === 'tablet') {
      await expect(banner.getByRole('button', { name: '開啟導覽' })).toHaveCSS('cursor', 'pointer')
    }
  })

  test('topbar truncates a long account email before the dropdown chevron', async ({ page, loginAs }, testInfo) => {
    test.skip(testInfo.project.name === 'mobile', 'The label is visually hidden on mobile')
    const email = 'syntheticlongaccount1234567890@example.test'
    await page.addInitScript(({ key, email }) => sessionStorage.setItem(key, email), {
      key: E2E_EMAIL_WITHOUT_DISPLAY_NAME_KEY,
      email,
    })
    await loginAs('admin')

    const account = page.getByRole('banner').getByRole('button', { name: email, exact: true })
    const label = account.getByText(email, { exact: true })
    await expect(label).toHaveCSS('overflow', 'hidden')
    await expect(label).toHaveCSS('white-space', 'nowrap')
    await expect(label).toHaveCSS('text-overflow', 'ellipsis')
    expect(await label.evaluate(el => el.scrollWidth > el.clientWidth)).toBe(true)

    const chevron = account.locator('svg')
    await expect(chevron).toBeInViewport({ ratio: 1 })
    const labelRight = await label.evaluate(el => el.getBoundingClientRect().right)
    const chevronLeft = await chevron.evaluate(el => el.getBoundingClientRect().left)
    expect(labelRight).toBeLessThan(chevronLeft)

    await account.click()
    await expect(page.getByRole('button', { name: '登出' })).toBeVisible()
    // 頂欄省略的名稱，在選單裡要讀得到全部
    const fullName = page.getByRole('region', { name: '帳號選單' }).getByText(email, { exact: true })
    expect(await fullName.evaluate(el => el.scrollWidth <= el.clientWidth)).toBe(true)
    await expect(fullName).not.toHaveCSS('text-overflow', 'ellipsis')
  })

  test('focus shell on conversation page shows its page name and a content round count without work navigation', async ({
    page,
    loginAs,
  }) => {
    await loginAs('student')
    await page.goto('/conversations/e2e-conv-1')
    const header = page.getByRole('banner')
    await expect(header.getByRole('link', { name: /返回我的對話/ })).toBeVisible()
    await expect(header.getByText('對話', { exact: true })).toBeVisible()
    await expect(header.getByText('宙斯柱廊', { exact: true })).toBeVisible()
    await expect(page.getByText('回合：1', { exact: true })).toBeVisible()
    await expect(page.getByRole('heading', { level: 1, name: '正義是強者的利益嗎？' })).toBeVisible()
    await expect(page.getByRole('navigation', { name: '主導覽' })).toBeHidden()
    await expect(page.getByRole('navigation', { name: '主要區域' })).toBeHidden()
    await expect(page.getByRole('contentinfo')).toBeHidden()
    await expectNoA11yViolations(page)
    await expectScreenshot(page, 'shell-focus.png')
  })

  test('drawer and sheet play CSS slide transitions and close when crossing breakpoints', async ({
    page,
    loginAs,
  }, testInfo) => {
    const project = testInfo.project.name
    if (project === 'desktop') return

    await loginAs('student')
    await page.emulateMedia({ reducedMotion: 'no-preference' })
    await expect(page.getByRole('heading', { level: 1, name: '我的教室' })).toBeVisible()

    if (project === 'tablet') {
      const menuBtn = page.getByRole('button', { name: '開啟導覽' })
      await menuBtn.click()
      const drawer = page.getByRole('dialog', { name: '主導覽' })
      await expect(drawer).toHaveClass(/is-open/)
      const duration = await drawer.evaluate((el) => getComputedStyle(el).transitionDuration)
      expect(duration).toBe('0.24s')

      await page.setViewportSize({ width: 1024, height: 900 })
      await expect(drawer).toBeHidden()
      await expect(page.getByRole('navigation', { name: '主導覽' })).toBeVisible()
    } else {
      const tabBar = page.getByRole('navigation', { name: '主要區域' })
      await tabBar.getByRole('button', { name: /廣場/ }).click()
      const sheet = page.getByRole('dialog', { name: '廣場平面圖' })
      await expect(sheet).toHaveClass(/is-open/)
      const duration = await sheet.evaluate((el) => getComputedStyle(el).transitionDuration)
      expect(duration).toBe('0.32s')

      await page.setViewportSize({ width: 768, height: 1024 })
      await expect(sheet).toBeHidden()
      await page.keyboard.press('Tab')
      const focusedInsideSheet = await page.evaluate(
        () => document.activeElement?.closest('#vedute-plan-sheet') !== null,
      )
      expect(focusedInsideSheet).toBe(false)
    }
  })
})

test('the centred location never overlaps the brand or the account menu', async ({ page, loginAs }, testInfo) => {
  test.skip(testInfo.project.name !== 'desktop', 'sets its own viewport widths')
  await loginAs('admin')
  const bar = page.getByRole('banner')
  // 總覽在王者柱廊，銘文最長
  await expect(bar.locator('.vedute-pin')).toHaveText('Α')
  for (const [lang, languageLabel] of [['zh-TW', '語言'], ['es', '語言'], ['en', 'Idioma']] as const) {
    if (lang !== 'zh-TW') {
      await bar.getByRole('button', { name: '合成管理者' }).click()
      await page.getByLabel(languageLabel, { exact: true }).selectOption(lang)
      await page.keyboard.press('Escape')
      await expect(page.locator('html')).toHaveAttribute('lang', lang)
    }
    for (const width of [768, 1024, 1279, 1280, 1440]) {
      await page.setViewportSize({ width, height: 900 })
      const gaps = await bar.evaluate((el) => {
        const boxes = (selector: string) => [...el.querySelectorAll(selector)]
          .map((node) => node.getBoundingClientRect()).filter((r) => r.width > 0)
        const place = boxes('.vedute-pin, .vedute-inscription-topbar, .vedute-topbar-area-label')
        return {
          brand: Math.min(...place.map((r) => r.left)) - Math.max(...boxes('a[href], a[href] *').map((r) => r.right)),
          account: boxes('button').at(-1)!.left - Math.max(...place.map((r) => r.right)),
        }
      })
      expect(gaps.brand, `brand gap, ${lang} at ${width}`).toBeGreaterThanOrEqual(8)
      expect(gaps.account, `account gap, ${lang} at ${width}`).toBeGreaterThanOrEqual(8)
    }
  }
})

// 頂欄中央的對齊以「墨跡」量，不看行框：
// 銘文大寫字的中心對齊紅圈中心（手機沒有紅圈，對齊頂欄中心）、紅圈數字在圈內置中、中文區名的字底對齊銘文的字底。
// 文字會對齊整數像素，所以容差 0.5px。
test.describe('topbar location optical alignment', () => {
  test.use({ deviceScaleFactor: 4 })

  const ALIGNMENT_TOLERANCE_PX = 0.5
  const TOPBAR_BORDER_BOTTOM_PX = 1
  const PIN_RING_INSET_PX = 7
  const INK_LUMA_BELOW_PAPER = 60

  type Box = { x: number; y: number; width: number; height: number }
  const insidePinRing = (pin: Box): Box => ({
    x: pin.x + PIN_RING_INSET_PX,
    y: pin.y + PIN_RING_INSET_PX,
    width: pin.width - 2 * PIN_RING_INSET_PX,
    height: pin.height - 2 * PIN_RING_INSET_PX,
  })

  async function inkRows(page: Page, clip: Box) {
    const png = await page.screenshot({ clip, scale: 'device' })
    return page.evaluate(
      async ({ b64, clip, inkLumaBelowPaper }) => {
        const img = new Image()
        img.src = `data:image/png;base64,${b64}`
        await img.decode()
        const canvas = document.createElement('canvas')
        canvas.width = img.width
        canvas.height = img.height
        const ctx = canvas.getContext('2d')!
        ctx.drawImage(img, 0, 0)
        const data = ctx.getImageData(0, 0, img.width, img.height).data
        const luma = (i: number) => 0.3 * data[i]! + 0.59 * data[i + 1]! + 0.11 * data[i + 2]!
        const paper = luma(0)
        let top = Infinity
        let bottom = -1
        for (let y = 0; y < img.height; y++)
          for (let x = 0; x < img.width; x++)
            if (paper - luma((y * img.width + x) * 4) > inkLumaBelowPaper) {
              top = Math.min(top, y)
              bottom = Math.max(bottom, y)
            }
        const scale = img.width / clip.width
        return { top: clip.y + top / scale, bottom: clip.y + (bottom + 1) / scale }
      },
      { b64: png.toString('base64'), clip, inkLumaBelowPaper: INK_LUMA_BELOW_PAPER },
    )
  }
  const mid = (r: { top: number; bottom: number }) => (r.top + r.bottom) / 2

  test('inscription centres on the pin, numeral centres in the pin, area label shares the inscription bottom', async ({
    page,
    loginAs,
  }, testInfo) => {
    await loginAs('student')
    const banner = page.getByRole('banner')
    const inscription = banner.locator('[data-vedute-inscription]').filter({ visible: true })
    await expect(inscription).toBeVisible()
    await page.evaluate(() => document.fonts.ready)

    const header = (await banner.boundingBox())!
    const insc = (await inscription.boundingBox())!
    const headerContentHeight = header.height - TOPBAR_BORDER_BOTTOM_PX
    let centre = header.y + headerContentHeight / 2
    const inkClip = { x: insc.x, y: header.y, width: insc.width, height: headerContentHeight }

    if (testInfo.project.name !== 'mobile') {
      const pin = (await banner.locator('.vedute-pin').filter({ visible: true }).boundingBox())!
      centre = pin.y + pin.height / 2
      const numeral = await inkRows(page, insidePinRing(pin))
      expect(Math.abs(mid(numeral) - centre), 'numeral centred in the pin').toBeLessThanOrEqual(ALIGNMENT_TOLERANCE_PX)
    }

    const latin = await inkRows(page, inkClip)
    expect(Math.abs(mid(latin) - centre), 'inscription centred on the pin').toBeLessThanOrEqual(ALIGNMENT_TOLERANCE_PX)

    if (testInfo.project.name === 'desktop') {
      const label = (await banner.getByText('我的教室', { exact: true }).boundingBox())!
      const zh = await inkRows(page, { x: label.x, y: header.y, width: label.width, height: headerContentHeight })
      expect(Math.abs(zh.bottom - latin.bottom), 'area label bottom on the inscription bottom').toBeLessThanOrEqual(ALIGNMENT_TOLERANCE_PX)
    }

    const headerPin = (await page.locator('.vedute-pin-lg').filter({ visible: true }).first().boundingBox())!
    const headerNumeral = await inkRows(page, insidePinRing(headerPin))
    expect(Math.abs(mid(headerNumeral) - (headerPin.y + headerPin.height / 2)), 'numeral centred in the header pin').toBeLessThanOrEqual(ALIGNMENT_TOLERANCE_PX)
  })
})
