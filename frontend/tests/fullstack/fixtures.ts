import { test as base, expect } from '@playwright/test'
import { ACCOUNTS, PASSWORD } from './accounts'

export { expect }

type Fixtures = {
  /** 從登入頁用真的密碼登入（真後端、真 session cookie），等到離開登入頁為止。 */
  loginAs: (role: keyof typeof ACCOUNTS) => Promise<void>
}

// fixture 的第二個參數照 Playwright 慣例叫 `use`，但會被 oxlint 誤認成 React 的 use()，所以改叫 run
export const test = base.extend<Fixtures>({
  page: async ({ page }, run) => {
    const problems: string[] = []
    page.on('pageerror', (err) => problems.push(`pageerror: ${err.message}`))
    // 5xx 代表前後端接起來後壞了；4xx（例如故意測的權限）不算
    page.on('response', (res) => {
      if (res.url().includes('/api/') && res.status() >= 500) problems.push(`${res.status()} ${res.url()}`)
    })
    await run(page)
    expect(problems, 'page errors or 5xx API responses').toEqual([])
  },
  loginAs: async ({ page }, run) => {
    await run(async (role) => {
      await page.goto('/login')
      await page.getByLabel('學號或電子郵件').fill(ACCOUNTS[role])
      await page.getByLabel('密碼').fill(PASSWORD)
      await page.getByRole('button', { name: '登入', exact: true }).click()
      await page.waitForURL((url) => url.pathname !== '/login')
    })
  },
})
