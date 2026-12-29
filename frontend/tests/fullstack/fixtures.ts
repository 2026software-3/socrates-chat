import { test as base, expect } from '@playwright/test'
import { contractViolations } from '../../src/test/contract.ts'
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
    // 前端實際打出的每個 API：5xx 代表前後端接起來後壞了，不符契約代表假後端測不出的落差
    const checks: Promise<void>[] = []
    page.on('response', (res) => {
      const { pathname } = new URL(res.url())
      if (!pathname.startsWith('/api/')) return
      if (res.status() >= 500) problems.push(`${res.status()} ${res.url()}`)
      if (!(res.headers()['content-type'] ?? '').includes('json')) return
      checks.push(
        res.json().then(
          (body: unknown) => {
            problems.push(...contractViolations(res.request().method(), pathname, res.status(), body))
          },
          // 換頁時瀏覽器會丟掉還沒讀完的本文，這種回應沒有內容可驗
          () => undefined,
        ),
      )
    })
    await run(page)
    // 頁面自己沒讀完的本文永遠等不到，最多等 2 秒
    await Promise.race([Promise.all(checks), new Promise((done) => setTimeout(done, 2000))])
    expect(problems, 'page errors, 5xx or off-contract API responses').toEqual([])
  },
  loginAs: async ({ page }, run) => {
    await run(async (role) => {
      await page.goto('/login')
      await page.getByLabel('學號或電子郵件').fill(ACCOUNTS[role])
      await page.getByLabel('密碼', { exact: true }).fill(PASSWORD)
      await page.getByRole('button', { name: '登入', exact: true }).click()
      await page.waitForURL((url) => url.pathname !== '/login')
    })
  },
})
