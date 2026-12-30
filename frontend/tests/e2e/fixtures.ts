import AxeBuilder from '@axe-core/playwright'
import { test as base, expect, type Locator, type Page } from '@playwright/test'
import { contractViolations, requestViolations } from '../../src/test/contract.ts'
import { E2E_ACCOUNTS, E2E_PASSWORD, type E2eRole } from '../../src/test/e2e-accounts'

export { expect }
export type { E2eRole }

/** 所有測試共用的固定時間（Asia/Taipei 上午 9 點），讓日期、「幾分鐘前」等文字與截圖穩定。 */
export const FIXED_NOW = new Date('2026-11-02T01:00:00Z')

type Fixtures = {
  /** 以合成帳號從登入頁登入，等到離開登入頁為止。 */
  loginAs: (role: E2eRole) => Promise<void>
}

// fixture 的第二個參數照 Playwright 文件慣例叫 `use`，但會被 oxlint 誤認成 React 的 use()，所以改叫 run
export const test = base.extend<Fixtures>({
  page: async ({ page }, run) => {
    const problems: string[] = []
    const checks: Promise<void>[] = []
    page.on('console', (msg) => {
      if (msg.type() === 'error' && msg.text().includes('[MSW]')) problems.push(msg.text())
    })
    page.on('pageerror', (err) => problems.push(`pageerror: ${err.message}`))
    page.on('response', (res) => {
      const { pathname } = new URL(res.url())
      if (!pathname.startsWith('/api/')) return
      const req = res.request()
      if ((req.headers()['content-type'] ?? '').includes('json')) {
        const postData = req.postData()
        if (postData) {
          try {
            problems.push(...requestViolations(req.method(), pathname, JSON.parse(postData)))
          } catch {
            problems.push(`${req.method()} ${pathname} 的請求：宣告為 JSON 但無法解析`)
          }
        }
      }
      if (!(res.headers()['content-type'] ?? '').includes('json')) return
      checks.push(
        res.text().then(
          (text) => {
            if (text === '') return
            let body: unknown
            try {
              body = JSON.parse(text)
            } catch {
              problems.push(`${req.method()} ${pathname} 的回應：宣告為 JSON 但無法解析`)
              return
            }
            problems.push(...contractViolations(req.method(), pathname, res.status(), body))
          },
          // 換頁時瀏覽器會丟掉還沒讀完的本文，這種回應沒有內容可驗
          () => undefined,
        ),
      )
    })
    await page.clock.setFixedTime(FIXED_NOW)
    await run(page)
    // 頁面自己沒讀完的本文永遠等不到，最多等 2 秒
    await Promise.race([Promise.all(checks), new Promise((done) => setTimeout(done, 2000))])
    expect(problems, 'unhandled /api requests, page errors, or off-contract API requests/responses').toEqual([])
  },
  loginAs: async ({ page }, run) => {
    await run(async (role) => {
      await page.goto('/login')
      await page.getByLabel('學號或電子郵件').fill(E2E_ACCOUNTS[role])
      await page.getByLabel('密碼', { exact: true }).fill(E2E_PASSWORD)
      await page.getByRole('button', { name: '登入', exact: true }).click()
      await page.waitForURL((url) => url.pathname !== '/login')
      await page.mouse.move(0, 0) // 滑鼠還停在剛才的登入按鈕上，內頁同一個位置的按鈕會變成滑過的樣子
    })
  },
})

/** axe 掃描整頁；serious、critical 視為失敗（S-11.6）。完整結果附在測試報告裡。 */
export async function expectNoA11yViolations(page: Page, { exclude = [] }: { exclude?: string[] } = {}) {
  let builder = new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'])
  for (const selector of exclude) builder = builder.exclude(selector)
  const results = await builder.analyze()
  await test.info().attach('axe-results.json', { body: JSON.stringify(results.violations, null, 2), contentType: 'application/json' })
  const blocking = results.violations
    .filter((v) => v.impact === 'serious' || v.impact === 'critical')
    .map((v) => `${v.impact} ${v.id}: ${v.help} (${v.nodes.map((n) => n.target.join(' ')).join(', ')})`)
  expect(blocking, 'axe serious/critical violations').toEqual([])
}

/**
 * 等字型載入後，強制指定元素的文字重新排版。
 * Chromium 不一定會重算文字的位置（差不到 1px），同一頁會拍出不同的截圖；重新排版後的結果固定。
 * <select> 一律處理（網頁字型換上時會遇到）；彈出視窗內的文字也遇過，截圖時以 `settle` 指定。
 */
async function settleText(target: Locator) {
  await target.evaluateAll(async (elements) => {
    await document.fonts.ready
    const styled = elements as HTMLElement[]
    const previous = styled.map((element) => element.style.letterSpacing)
    for (const element of styled) element.style.letterSpacing = '1px'
    void document.body.offsetWidth
    styled.forEach((element, index) => { element.style.letterSpacing = previous[index]! })
    void document.body.offsetWidth
  })
}

/** 整頁、視窗覆蓋層或單一元件的截圖比對：先等字型載入完成，避免字型還在下載時截到後備字型。 */
export async function expectScreenshot(target: Page | Locator, name: string, { fullPage = true, settle }: { fullPage?: boolean; settle?: Locator } = {}) {
  await settleText(('goto' in target ? target : target.page()).locator('select'))
  if (settle) await settleText(settle.locator('*'))
  if ('goto' in target) {
    // A dialogue portrait can still be loading its renderer when the rest of the page is ready.
    const portrait = target.locator('.dialogue-portrait')
    if (await portrait.count()) {
      await portrait.locator('img').evaluate(img => (img as HTMLImageElement).decode(), undefined, { timeout: 20_000 })
    }
    // The avatar reads the outfit on its own, so it can arrive after the page.
    await expect(target.locator('[data-slot="avatar"] .vedute-skeleton')).toHaveCount(0)
    await target.locator('[data-slot="avatar"] img').evaluateAll(imgs => Promise.all(imgs.map(img => (img as HTMLImageElement).decode().catch(() => {}))))
    await expect(target).toHaveScreenshot(name, { fullPage })
  } else {
    await expect(target).toHaveScreenshot(name)
  }
}
