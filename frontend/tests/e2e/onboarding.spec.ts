import type { Page } from '@playwright/test'
import { expect, expectNoA11yViolations, expectScreenshot, test } from './fixtures'

const STEP_1 = '先選一間教室'
const STEP_2 = '選一題開始'
const STEP_3 = '說出你的第一個想法'

/** 登入後把合成學生設成還沒有對話，重新整理首頁讓指引從頭判斷。 */
async function visitFirstTime(page: Page, loginAs: (role: 'student') => Promise<void>, scenario = 'first') {
  await loginAs('student')
  await page.evaluate((value) => sessionStorage.setItem('socrates:e2e-onboarding', value), scenario)
  await page.goto('/')
}

/** 移開滑鼠，避免上一次點擊留下的停留樣式進到截圖。 */
async function expectStepScreenshot(page: Page, name: string) {
  await page.mouse.move(0, 0)
  await expectScreenshot(page, name, { fullPage: false })
}

const card = (page: Page, name: string) => page.getByRole('dialog', { name })

/** 字卡完整在畫面內、按鈕至少 44 高，而且主要目標沒有被字卡或遮罩擋住。 */
async function expectUsable(page: Page) {
  const problems = await page.evaluate(() => {
    const found: string[] = []
    const dialog = document.querySelector('.vedute-guide-card')!
    const box = dialog.getBoundingClientRect()
    if (box.left < 0 || box.top < 0 || box.right > innerWidth || box.bottom > innerHeight) found.push('card leaves the viewport')
    for (const button of dialog.querySelectorAll('button')) {
      const rect = button.getBoundingClientRect()
      if (rect.height < 44 || rect.width < 44) found.push(`small button ${button.textContent}`)
      if (rect.left < box.left || rect.right > box.right) found.push(`button overflows ${button.textContent}`)
    }
    const target = document.querySelector('[data-guide]:not([data-guide="opening"])')!
    const action = target.querySelector('.vedute-button[data-vedute-variant="primary"], textarea')
    if (action) {
      const rect = action.getBoundingClientRect()
      const hit = document.elementFromPoint(rect.left + rect.width / 2, rect.top + rect.height / 2)
      if (!hit || !(action === hit || action.contains(hit))) found.push(`target is covered by ${hit?.className}`)
    }
    if (document.documentElement.scrollWidth > innerWidth) found.push('page scrolls sideways')
    return found
  })
  expect(problems).toEqual([])
}

test('three steps lead from the home page to the first thought', async ({ page, loginAs }) => {
  test.slow() // 連走三個頁面，開發伺服器第一次編譯對話頁較慢
  await visitFirstTime(page, loginAs)
  await expect(card(page, STEP_1)).toBeFocused()
  await expectUsable(page)
  await expectNoA11yViolations(page)
  await expectStepScreenshot(page, 'onboarding-classroom.png')

  // 點暗處沒有反應，焦點不跑掉
  await page.mouse.click(4, 4)
  await expect(card(page, STEP_1)).toBeFocused()
  await page.getByRole('button', { name: '下一步' }).click()

  await expect(card(page, STEP_2)).toBeFocused()
  await expect(page).toHaveURL(/\/classrooms\/guide-room-a\/activities$/)
  await expectUsable(page)
  await expectNoA11yViolations(page)
  await expectStepScreenshot(page, 'onboarding-topic.png')
  await page.getByRole('region', { name: '下一步' }).getByRole('button', { name: '開始討論：說謊有時候是對的嗎？' }).click()

  await expect(card(page, STEP_3)).toBeFocused({ timeout: 15_000 })
  await expectUsable(page)
  await expectNoA11yViolations(page)
  await expectStepScreenshot(page, 'onboarding-reply.png')
  await page.getByRole('button', { name: '完成' }).click()
  await expect(page.getByRole('dialog')).toHaveCount(0)
  await expect(page.getByRole('textbox')).toBeFocused()

  await page.goto('/')
  await expect(page.getByRole('list', { name: '目前有可選活動的教室' })).toBeVisible()
  await expect(page.getByRole('dialog')).toHaveCount(0)
})

test('the whole guide works from the keyboard', async ({ page, loginAs }) => {
  test.slow() // 連走三個頁面，開發伺服器第一次編譯對話頁較慢
  await visitFirstTime(page, loginAs)
  await expect(card(page, STEP_1)).toBeFocused()
  for (const name of ['略過', '下一步']) {
    await page.keyboard.press('Tab')
    await expect(page.getByRole('button', { name, exact: true })).toBeFocused()
  }
  for (const name of ['進入教室：哲學入門 A 班', '進入教室：哲學入門 B 班']) {
    await page.keyboard.press('Tab')
    const link = page.getByRole('link', { name })
    await expect(link).toBeFocused()
    await expect(link).toBeInViewport({ ratio: 1 })
  }
  await page.keyboard.press('Shift+Tab')
  await page.keyboard.press('Enter')
  await expect(card(page, STEP_2)).toBeFocused()
  await page.keyboard.press('Shift+Tab')
  await expect(page.getByRole('button', { name: '開始討論：說謊有時候是對的嗎？' }).first()).toBeFocused()
  await page.keyboard.press('Enter')
  await expect(card(page, STEP_3)).toBeFocused({ timeout: 15_000 })
  await page.keyboard.press('Escape')
  await expect(page.getByRole('textbox')).toBeFocused()
  await page.keyboard.type('我覺得要看情況')
  await expect(page.getByRole('textbox')).toHaveValue('我覺得要看情況')
})

test('skipping is remembered, and the footer replays the guide', async ({ page, loginAs }) => {
  await visitFirstTime(page, loginAs)
  await page.getByRole('button', { name: '略過' }).click()
  await expect(page.getByRole('dialog')).toHaveCount(0)
  await expect(page.getByRole('link', { name: '進入教室：哲學入門 A 班' })).toBeFocused()
  await expect(page.locator('.vedute-toast')).toContainText('想再看一次，按頁尾的「使用說明」。')
  await expectNoA11yViolations(page)

  await page.reload()
  await expect(page.getByRole('list', { name: '目前有可選活動的教室' })).toBeVisible()
  await expect(page.getByRole('dialog')).toHaveCount(0)

  await page.goto('/practice')
  await expect(page.getByRole('button', { name: '開始練習：說謊有時候是對的嗎？' })).toBeVisible()
  await expect(page.getByRole('dialog')).toHaveCount(0)
  await page.getByRole('button', { name: '使用說明' }).click()
  await expect(page).toHaveURL(/\/$/)
  await expect(card(page, STEP_1)).toBeFocused()
  await expectUsable(page)
})

test('without a classroom the guide leads to personal practice', async ({ page, loginAs }) => {
  await visitFirstTime(page, loginAs, 'no-classroom')
  await expect(card(page, '先從個人練習開始')).toBeFocused()
  await expectUsable(page)
  await expectStepScreenshot(page, 'onboarding-no-classroom.png')
  await page.getByRole('button', { name: '下一步' }).click()
  await expect(page).toHaveURL(/\/practice$/)
  await expect(card(page, STEP_2)).toBeFocused()
  await expectUsable(page)
  await expectNoA11yViolations(page)
  await expectStepScreenshot(page, 'onboarding-practice.png')
})

test('a classroom with nothing open explains why and offers personal practice', async ({ page, loginAs }) => {
  await visitFirstTime(page, loginAs, 'closed')
  await page.getByRole('button', { name: '下一步' }).click()
  await expect(card(page, '這間教室目前沒有能開始的題目')).toBeFocused()
  await expectUsable(page)
  await expectNoA11yViolations(page)
  await expectStepScreenshot(page, 'onboarding-no-topic.png')
  await page.getByRole('button', { name: '下一步' }).click()
  await expect(page).toHaveURL(/\/practice$/)
  await expect(card(page, STEP_2)).toBeFocused()
})

test('stays away from errors, empty topic banks and deep links', async ({ page, loginAs }) => {
  await visitFirstTime(page, loginAs, 'error')
  await expect(page.getByRole('alert')).toContainText('系統發生錯誤')
  await expect(page.getByRole('dialog')).toHaveCount(0)
  await page.evaluate(() => sessionStorage.setItem('socrates:e2e-onboarding', 'bare'))
  await page.getByRole('button', { name: '重試' }).click()
  await expect(page.getByText('目前沒有可選活動的教室。')).toBeVisible()
  await expect(page.getByRole('dialog')).toHaveCount(0)
  await page.evaluate(() => sessionStorage.setItem('socrates:e2e-onboarding', 'first'))
  await page.goto('/practice')
  await expect(page.getByRole('button', { name: '開始練習：說謊有時候是對的嗎？' })).toBeVisible()
  await expect(page.getByRole('dialog')).toHaveCount(0)
})

for (const [lang, next, titles] of [
  ['en', 'Next', ['Choose a classroom first', 'Pick a topic to begin', 'Share your first thought']],
  ['es', 'Siguiente', ['Primero, elige un aula', 'Elige un tema para empezar', 'Comparte tu primera idea']],
] as const) {
  for (const [width, height] of [[320, 640], [375, 812], [812, 375]] as const) {
    test(`the guide fits ${width}x${height} in ${lang}`, async ({ page, loginAs }, testInfo) => {
      test.skip(testInfo.project.name !== 'mobile', 'sets its own sizes')
      await page.setViewportSize({ width, height })
      await loginAs('student')
      await page.evaluate((value) => {
        sessionStorage.setItem('socrates:e2e-onboarding', 'first')
        sessionStorage.setItem('socrates:e2e-onboarding-language', value)
      }, lang)
      await page.goto('/')
      await expect(card(page, titles[0])).toBeVisible()
      await expectUsable(page)
      await page.getByRole('button', { name: next, exact: true }).click()
      await expect(card(page, titles[1])).toBeVisible()
      await expectUsable(page)
      await page.locator('[data-guide="topic"] button').first().click()
      await expect(card(page, titles[2])).toBeVisible({ timeout: 15_000 })
      await expectUsable(page)
    })
  }
}
