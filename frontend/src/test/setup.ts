import '@testing-library/jest-dom/vitest'
import { cleanup, configure } from '@testing-library/react'
import { afterAll, afterEach, beforeAll, beforeEach, expect } from 'vitest'
import '@/i18n/staff'
import { server } from '@/test/server'

// findBy／waitFor 預設只等 1 秒。每個測試的第一個 findBy 要等整個 App 啟動（登入狀態、外框、延遲載入的路由、資料請求），
// 整套測試並行、機器忙碌時（CI、開著別的程式）常常超過 1 秒而偶發失敗。通過的測試不會因此變慢，
// 只有真的壞掉的測試要多等一下才失敗。單一測試的逾時（vite.config.ts 的 testTimeout）必須比它長。
configure({ asyncUtilTimeout: 5000 })

// jsdom 沒有 ResizeObserver / scrollTo / scrollIntoView，assistant-ui 的 Viewport 與輸入框會用到
class ResizeObserverStub {
  observe() {}
  unobserve() {}
  disconnect() {}
}
if (typeof globalThis.ResizeObserver === 'undefined') {
  globalThis.ResizeObserver = ResizeObserverStub as unknown as typeof ResizeObserver
}
// 和 Playwright 的 reducedMotion: reduce 一樣，測試直接看到動畫的結果；要測動畫的測試自己放上 animate
Reflect.deleteProperty(Element.prototype, 'animate')
if (typeof Element.prototype.scrollTo !== 'function') {
  Element.prototype.scrollTo = () => {}
}
if (typeof Element.prototype.scrollIntoView !== 'function') {
  Element.prototype.scrollIntoView = () => {}
}

// contract.test.ts 用虛構端點測 HTTP 客戶端（原 lib/api.test.ts），契約檢查本身由該檔直接呼叫 contractViolations / requestViolations
const CONTRACT_EXEMPT_FILE = 'src/test/contract.test.ts'

type Contract = typeof import('@/test/contract')
const pendingChecks: Promise<string[]>[] = []
let accepting = false
beforeEach(() => {
  const testPath = expect.getState().testPath
  if (testPath === undefined) throw new Error('取不到 testPath，無法套用 MSW 契約檢查')
  accepting = !testPath.replaceAll('\\', '/').endsWith(CONTRACT_EXEMPT_FILE)
})

const shouldCheck = (pathname: string, headers: Headers) =>
  accepting && pathname.startsWith('/api/') && (headers.get('content-type') ?? '').includes('json')

/** 在 handler 讀走本文之前就複製，之後才解析並驗證。 */
function queueCheck(source: Request | Response, label: string, validate: (contract: Contract, body: unknown) => string[]) {
  const copy = source.clone()
  pendingChecks.push(
    (async () => {
      const text = await copy.text()
      if (text === '') return []
      let body: unknown
      try {
        body = JSON.parse(text)
      } catch {
        return [`${label}：宣告為 JSON 但無法解析`]
      }
      return validate(await import('@/test/contract'), body)
    })().catch((e: unknown) => [`契約檢查器內部錯誤：${String(e)}`]),
  )
}

server.events.on('request:start', ({ request }) => {
  const { pathname } = new URL(request.url)
  if (!shouldCheck(pathname, request.headers)) return
  queueCheck(request, `${request.method} ${pathname} 的請求`, (c, body) => c.requestViolations(request.method, pathname, body))
})
server.events.on('response:mocked', ({ request, response }) => {
  const { pathname } = new URL(request.url)
  if (!shouldCheck(pathname, response.headers)) return
  queueCheck(response, `${request.method} ${pathname} 的回應`, (c, body) => c.contractViolations(request.method, pathname, response.status, body))
})

beforeAll(() => server.listen({ onUnhandledRequest: 'error' }))
afterEach(async () => {
  const violations = [...new Set((await Promise.all(pendingChecks.splice(0))).flat())]
  accepting = false
  cleanup()
  server.resetHandlers()
  localStorage.clear()
  sessionStorage.clear()
  if (violations.length > 0) throw new Error(`MSW 假回應不符合 docs/api/openapi.json：\n${violations.join('\n')}`)
})
afterAll(() => server.close())
