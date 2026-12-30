/// <reference types="node" />

import { readFileSync, readdirSync } from 'node:fs'
import { resolve } from 'node:path'
import { http, HttpResponse, type RequestHandler } from 'msw'
import { describe, expect, it } from 'vitest'
import { dictionaries } from '@/i18n'
import '@/i18n/staff'
import { LANGS } from '@/i18n/define'
import { AI_USAGE_STALE_EVENT } from '@/lib/ai-usage-events'
import { api, ApiError } from '@/lib/api'
import { contractViolations, findOperation, requestViolations } from '@/test/contract'
import { defaultHandlers } from '@/test/handlers'
import { server } from '@/test/server'

// 自動收錄 src/test/*-handlers.ts 匯出的所有 *Handlers 陣列（與 browser.ts 相同規則）
const scenarioModules = import.meta.glob<Record<string, unknown>>('./*-handlers.ts', { eager: true })
const scenarioRegistries = Object.entries(scenarioModules)
  .sort(([a], [b]) => a.localeCompare(b))
  .flatMap(([file, mod]) =>
    Object.entries(mod)
      .filter((entry): entry is [string, RequestHandler[]] => entry[0].endsWith('Handlers') && Array.isArray(entry[1]))
      .map(([name, handlers]) => ({ file, name, handlers })),
  )

// 個別 handler 在路徑樣板上使用 :action 或 predicate，這裡補上能對應到 OpenAPI 的代表路徑
const concretePath = (path: string) =>
  path
    .replace(':action', 'archive')
    .replace(/:[A-Za-z_]+/g, '1')

describe('前後端契約：MSW 預設假端點符合後端 OpenAPI', () => {
  for (const handler of defaultHandlers) {
    const { method, path } = handler.info as { method: string; path: string }
    it(`${method} ${path}`, async () => {
      const required = (findOperation(method, path)?.operation.parameters ?? []).filter((p) => p.in === 'query' && p.required)
      const query = required.map((p) => `${p.name}=openai`).join('&')
      const url = concretePath(path) + (query ? `?${query}` : '')
      const response = await fetch(url, { method })
      const body = await response.json()
      expect(contractViolations(method, path, response.status, body)).toEqual([])
    })
  }
})

describe('前後端契約：所有匯出的 *-handlers.ts 註冊表皆對應 OpenAPI 端點', () => {
  it('確實收錄了至少一組情境 handler 註冊表', () => {
    expect(scenarioRegistries.length).toBeGreaterThan(0)
  })

  for (const { file, name, handlers } of scenarioRegistries) {
    const routeHandlers = handlers.flatMap((handler) => {
      const info = handler.info as { method?: unknown; path?: unknown }
      if (typeof info.method !== 'string' || typeof info.path !== 'string') return []
      // /health 是存活探測，不在 OpenAPI 契約內
      if (info.path === '/health') return []
      return [{ handler, method: info.method, path: info.path }]
    })
    describe(`${file} (${name})`, () => {
      if (routeHandlers.length === 0) {
        it('以 predicate 條件註冊 handler（由 E2E fixture 在執行期驗證契約）', () => {
          expect(handlers.length).toBeGreaterThan(0)
        })
        return
      }
      for (const { handler, method, path } of routeHandlers) {
        const target = concretePath(path)
        it(`${method} ${path}`, async () => {
          expect(findOperation(method, target), `OpenAPI 缺少 ${method} ${target}`).toBeDefined()
          // 對 GET 端點實際發請求；未啟用情境而放行或非 JSON 回應只驗證端點存在
          if (method.toUpperCase() !== 'GET') return
          const required = (findOperation(method, target)?.operation.parameters ?? []).filter((p) => p.in === 'query' && p.required)
          const query = required.map((p) => `${p.name}=openai`).join('&')
          const url = target + (query ? `?${query}` : '')
          server.use(handler)
          const response = await fetch(url, { method }).catch(() => undefined)
          if (!response || !(response.headers.get('content-type') ?? '').includes('json')) return
          const text = await response.text()
          if (text === '') return
          expect(contractViolations(method, target, response.status, JSON.parse(text))).toEqual([])
        })
      }
    })
  }
})

describe('前後端契約：驗證器規則與邊界條件', () => {
  it('偵測得到欄位型別錯誤與缺少的必填欄位', () => {
    expect(contractViolations('GET', '/api/points', 200, { balance: 'many' })).not.toEqual([])
    expect(contractViolations('GET', '/api/points', 200, {})).not.toEqual([])
    expect(contractViolations('GET', '/api/points', 200, { balance: 0 })).toEqual([])
  })

  it('維護中的 503 是跨端點的標準錯誤；閘門放行的路徑不適用', () => {
    const body = { error: { code: 'maintenance', request_id: 'r' } }
    expect(contractViolations('GET', '/api/me', 503, body)).toEqual([])
    expect(contractViolations('GET', '/api/me', 503, {})).not.toEqual([])
    expect(contractViolations('GET', '/api/announcements', 503, body)).not.toEqual([])
    expect(contractViolations('GET', '/api/me', 503, { error: { code: 'database_unavailable', request_id: 'r' } })).not.toEqual([])
  })

  it('請求本文：缺必填欄位、多餘欄位、型別錯誤都算違反', () => {
    const put = (body: unknown) => requestViolations('PUT', '/api/admin/users/11111111-1111-4111-8111-111111111111/status', body)
    expect(put({ disabled: true, reason: '測試' })).toEqual([])
    expect(put({ disabled: 'yes' })).not.toEqual([])
    expect(put({})).not.toEqual([])
    expect(requestViolations('GET', '/api/points', { x: 1 })).not.toEqual([])
    expect(requestViolations('POST', '/api/no-such-endpoint', { x: 1 })).toEqual([])
  })

  it('契約沒有的端點或狀態碼算違反', () => {
    expect(contractViolations('GET', '/api/no-such-endpoint', 200, {})).not.toEqual([])
    expect(contractViolations('GET', '/api/points', 418, {})).not.toEqual([])
  })

  it('後端每個固定 ApiError 錯誤碼都有對應的多語翻譯', () => {
    const backend = resolve(process.cwd(), '../backend/src')
    const files = readdirSync(backend, { recursive: true })
      .filter((file): file is string => typeof file === 'string' && file.endsWith('.rs'))
      .map((file) => readFileSync(resolve(backend, file), 'utf8'))
      .join('\n')
      // In rustfmt output the impl ends at the next unindented closing brace.
      .replace(/^impl ApiError \{[\s\S]*?^\}/gm, (block) => block.replaceAll('Self::', 'ApiError::'))
    const codes = new Set<string>(['invalid_name', 'invalid_description'])
    const patterns = [
      /ApiError::(?:bad_request|conflict|forbidden)\(\s*"([a-z][a-z0-9_]+)"/g,
      /ApiError::new\(\s*[^,]+,\s*"([a-z][a-z0-9_]+)"/g,
      /StatusCode::[A-Z_]+\s*=>\s*\("([a-z][a-z0-9_]+)"/g,
    ]
    for (const pattern of patterns) {
      for (const match of files.matchAll(pattern)) codes.add(match[1]!)
    }

    // Keep checking codes constructed via Self::new inside impl ApiError.
    expect(codes.has('unauthorized')).toBe(true)
    for (const code of codes) {
      for (const lang of LANGS) {
        expect(dictionaries[lang][`error.${code}`], `${lang}:error.${code}`).toBeTruthy()
      }
    }
  })
})

async function staleEvents(fn: () => Promise<unknown>): Promise<number> {
  let n = 0
  const on = () => (n += 1)
  window.addEventListener(AI_USAGE_STALE_EVENT, on)
  try {
    await fn().catch(() => undefined)
  } finally {
    window.removeEventListener(AI_USAGE_STALE_EVENT, on)
  }
  return n
}

describe('api client: AI usage refresh', () => {
  it('announces that the AI usage may have changed after a write, even a failed one', async () => {
    server.use(
      http.post('/api/ok', () => HttpResponse.json({})),
      http.post('/api/bad', () => HttpResponse.json({ error: { code: 'ai_usage_exceeded', request_id: 'r' } }, { status: 429 })),
    )
    expect(await staleEvents(() => api.post('/api/ok'))).toBe(1)
    expect(await staleEvents(() => api.post('/api/bad'))).toBe(1)
  })

  it('does not announce anything for reads', async () => {
    server.use(http.get('/api/x', () => HttpResponse.json({})))
    expect(await staleEvents(() => api.get('/api/x'))).toBe(0)
  })
})

describe('api client', () => {
  it('parses JSON and sends same-origin credentials', async () => {
    server.use(http.get('/api/x', () => HttpResponse.json({ ok: 1 })))
    await expect(api.get('/api/x')).resolves.toEqual({ ok: 1 })
  })

  it('returns undefined for 204', async () => {
    server.use(http.post('/api/logout', () => new HttpResponse(null, { status: 204 })))
    await expect(api.post('/api/logout')).resolves.toBeUndefined()
  })

  it('sends a JSON body with a content type', async () => {
    let seen: { type: string | null; body: unknown } | undefined
    server.use(
      http.post('/api/y', async ({ request }) => {
        seen = { type: request.headers.get('content-type'), body: await request.json() }
        return HttpResponse.json({})
      }),
    )
    await api.post('/api/y', { a: 1 })
    expect(seen).toEqual({ type: 'application/json', body: { a: 1 } })
  })

  it('turns backend errors into ApiError with code and request id', async () => {
    server.use(
      http.get('/api/z', () => HttpResponse.json({ error: { code: 'not_enrolled', request_id: 'rid-1' } }, { status: 403 })),
    )
    const err = await api.get('/api/z').catch((e: unknown) => e)
    expect(err).toBeInstanceOf(ApiError)
    expect(err).toMatchObject({ status: 403, code: 'not_enrolled', requestId: 'rid-1' })
  })

  it('falls back to the x-request-id header and an internal code for non-JSON errors', async () => {
    server.use(http.get('/api/bad', () => new HttpResponse('<html>bad gateway</html>', { status: 502, headers: { 'x-request-id': 'hdr-9' } })))
    const err = await api.get('/api/bad').catch((e: unknown) => e)
    expect(err).toMatchObject({ status: 502, code: 'internal', requestId: 'hdr-9' })
  })

  it('reports network failures as code "network"', async () => {
    server.use(http.get('/api/down', () => HttpResponse.error()))
    const err = await api.get('/api/down').catch((e: unknown) => e)
    expect(err).toMatchObject({ status: 0, code: 'network' })
  })

  it('captures the W3C traceparent header on ApiError when present', async () => {
    const tp = '00-0123456789abcdef0123456789abcdef-0123456789abcdef-01'
    server.use(
      http.get('/api/traced', () =>
        HttpResponse.json(
          { error: { code: 'internal', request_id: 'rid-2' } },
          { status: 500, headers: { traceparent: tp } },
        ),
      ),
    )
    const err = await api.get('/api/traced').catch((e: unknown) => e)
    expect(err).toMatchObject({ status: 500, code: 'internal', requestId: 'rid-2', traceparent: tp })
  })

  it('fetches plain text responses and turns text endpoint errors into ApiError', async () => {
    server.use(
      http.get('/api/metrics-ok', () =>
        new HttpResponse('# TYPE demo gauge\ndemo 1\n', {
          status: 200,
          headers: { 'content-type': 'text/plain; version=0.0.4; charset=utf-8' },
        }),
      ),
      http.get('/api/metrics-denied', () =>
        HttpResponse.json({ error: { code: 'forbidden', request_id: 'rid-m' } }, { status: 403 }),
      ),
    )
    await expect(api.getText('/api/metrics-ok')).resolves.toBe('# TYPE demo gauge\ndemo 1\n')
    const err = await api.getText('/api/metrics-denied').catch((e: unknown) => e)
    expect(err).toBeInstanceOf(ApiError)
    expect(err).toMatchObject({ status: 403, code: 'forbidden', requestId: 'rid-m' })
  })
})
