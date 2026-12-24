import type { Page } from '@playwright/test'
import { expect, expectNoA11yViolations, expectScreenshot, test } from './fixtures'

const SCENARIO = 'socrates:e2e-student-shop'

async function setScenario(page: Page, value: string) {
  await page.evaluate(({ key, value }) => sessionStorage.setItem(key, value), { key: SCENARIO, value })
}

async function openShop(page: Page, viewport: string) {
  const area = { name: '我的蘇格拉底' }
  if (viewport === 'mobile') {
    await page.getByRole('banner').getByRole('button', { name: /目前位置/ }).click()
    await page.getByRole('dialog', { name: /Pianta del Foro/i }).getByRole('link', area).click()
  } else if (viewport === 'tablet') {
    await page.getByRole('button', { name: '開啟導覽' }).click()
    await page.getByRole('dialog', { name: '主導覽' }).getByRole('link', area).click()
  } else {
    await page.getByRole('navigation', { name: '主導覽' }).getByRole('link', area).click()
  }
  await page.mouse.move(0, 0)
}

async function prepareScenario(page: Page, value: string) {
  await page.addInitScript(({ key, value }) => sessionStorage.setItem(key, value), { key: SCENARIO, value })
}

test('shows the responsive shop and updates ownership and balance after purchase', async ({ page, loginAs }, testInfo) => {
  await prepareScenario(page, 'shop')
  await loginAs('student')
  await openShop(page, testInfo.project.name)

  await expect(page.getByRole('heading', { name: '我的蘇格拉底' })).toBeVisible()
  const part = page.getByRole('region', { name: '青銅胸針' })
  await expect(part.getByRole('button', { name: '解鎖，30 點' })).toBeVisible()
  await expect(page.getByRole('region', { name: '銀色頭環' }).getByText('已擁有')).toBeVisible()
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'student-shop.png')

  const purchase = page.waitForRequest((request) =>
    request.method() === 'POST' && request.url().endsWith('/api/parts/synthetic-brooch/purchase'),
  )
  await part.getByRole('button', { name: '解鎖，30 點' }).press('Enter')
  const dialog = page.getByRole('alertdialog', { name: '解鎖「青銅胸針」？' })
  await expect(dialog.getByText('餘額 128 → 98 點')).toBeVisible()
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'student-shop-confirm.png')
  await dialog.getByRole('button', { name: '解鎖' }).click()
  expect((await purchase).postDataJSON()).toEqual({ expected_price: 30 })
  await expect(part.getByText('已擁有')).toBeVisible()
  await expect(part.getByRole('button')).toHaveCount(0)
  await expect(part).toBeFocused()
  await expect(page.getByText('目前餘額：98 點')).toBeVisible()
  await expect(page.locator('.vedute-toast')).toHaveText('已使用 30 點解鎖「青銅胸針」。')
  if (testInfo.project.name !== 'mobile') {
    await expect(page.getByRole('banner').getByText('98', { exact: true })).toBeVisible()
  }
  await expectNoA11yViolations(page)
})

test('explains missing points in a dialog after pressing the price button', async ({ page, loginAs }, testInfo) => {
  await prepareScenario(page, 'insufficient')
  await loginAs('student')
  await openShop(page, testInfo.project.name)
  const part = page.getByRole('region', { name: '青銅胸針' })
  await part.getByRole('button', { name: '解鎖，30 點' }).click()
  const dialog = page.getByRole('alertdialog', { name: '點數不足' })
  await expect(dialog.getByText('解鎖「青銅胸針」需要 30 點，目前有 10 點，還差 20 點。')).toBeVisible()
  await expect(dialog.getByRole('button', { name: '取消' })).toHaveCount(0)
  await expectNoA11yViolations(page)
  await expectScreenshot(page, 'student-shop-insufficient.png')
  await dialog.getByRole('button', { name: '知道了' }).click()
  await expect(dialog).toHaveCount(0)
  await expect(part.getByText('已擁有')).toHaveCount(0)
  await expect(page.getByText('目前餘額：10 點')).toBeVisible()
  await expectNoA11yViolations(page)
})

test('asks the student to confirm again when the price changed during confirmation', async ({ page, loginAs }, testInfo) => {
  await prepareScenario(page, 'price-changed')
  await loginAs('student')
  await openShop(page, testInfo.project.name)
  const part = page.getByRole('region', { name: '青銅胸針' })
  await part.getByRole('button', { name: '解鎖，30 點' }).click()
  const dialog = page.getByRole('alertdialog', { name: '解鎖「青銅胸針」？' })
  await dialog.getByRole('button', { name: '解鎖' }).click()
  await expect(page.locator('.vedute-toast')).toHaveText('價格已變更為 45 點。')
  await expect(dialog).toHaveCount(0)
  await expect(page.getByText('目前餘額：128 點')).toBeVisible()
  await expectNoA11yViolations(page)

  await part.getByRole('button', { name: '解鎖，45 點' }).click()
  await expect(dialog.getByText('餘額 128 → 83 點')).toBeVisible()
  await dialog.getByRole('button', { name: '解鎖' }).click()
  await expect(part.getByText('已擁有')).toBeVisible()
  await expect(page.getByText('目前餘額：83 點')).toBeVisible()
})

test('shows a catalog error and retries to the empty state', async ({ page, loginAs }, testInfo) => {
  await prepareScenario(page, 'error')
  await loginAs('student')
  await openShop(page, testInfo.project.name)
  const retry = page.getByRole('alert').getByRole('button', { name: '重試' })
  await expect(retry).toBeVisible()
  await expectNoA11yViolations(page)
  await setScenario(page, 'empty')
  await retry.click()
  await expect(page.getByText('目前沒有可兌換的部件。')).toBeVisible()
  await expect(page.locator('.vedute-alert')).toHaveCount(0)
  await expect(page.getByRole('button', { name: /^解鎖/ })).toHaveCount(0)
  await expectNoA11yViolations(page)
})
