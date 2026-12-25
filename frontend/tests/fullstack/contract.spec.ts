import type { APIRequestContext } from '@playwright/test'
import openapi from '../../../docs/api/openapi.json' with { type: 'json' }
import { contractViolations } from '../../src/test/contract.ts'
import { expect, test } from './fixtures'

/** 前端測試用契約驗證假後端；這裡驗證真後端也照契約回應，兩邊才會一致。 */
type Ids = Record<string, string>

const firstId = async (request: APIRequestContext, path: string): Promise<string | undefined> => {
  const res = await request.get(path)
  if (!res.ok()) return undefined
  const body = (await res.json()) as { id?: string }[] | { items?: { id?: string }[]; activities?: { id?: string }[] }
  return (Array.isArray(body) ? body : (body.items ?? body.activities ?? []))[0]?.id
}

/** 種子資料裡各類資源的 id；查不到的用不存在的 id，只驗 404 的格式。 */
async function seededIds(request: APIRequestContext): Promise<Ids> {
  const found = await Promise.all(
    Object.entries({
      '/api/activities': '/api/activities',
      '/api/books': '/api/books',
      '/api/catalog/activities': '/api/catalog',
      '/api/classrooms': '/api/classrooms',
      '/api/conversations': '/api/conversations',
      '/api/topics': '/api/topics',
    }).map(async ([prefix, list]) => [prefix, await firstId(request, list)] as const),
  )
  return Object.fromEntries(found.filter((entry): entry is [string, string] => entry[1] !== undefined))
}

// SSE、WebSocket 與導向 Google 的端點不是一般 JSON 回應
const SKIPPED = /\/(stream|voice|google\/(login|link|callback))$/
const MISSING = '00000000-0000-4000-8000-000000000000'

for (const role of ['student', 'teacher', 'admin'] as const) {
  test(`${role} 讀取每個 GET 端點，真後端的回應都符合 OpenAPI`, async ({ page, loginAs }) => {
    await loginAs(role)
    const ids = await seededIds(page.request)
    const topic = ids['/api/topics'] ?? MISSING
    const violations: string[] = []
    let ok = 0
    for (const [template, item] of Object.entries(openapi.paths)) {
      // `/ready`、`/health` 不經前端的代理
      if (!template.startsWith('/api/') || !('get' in item) || SKIPPED.test(template)) continue
      const id = Object.entries(ids).find(([prefix]) => template.startsWith(`${prefix}/{`))?.[1] ?? MISSING
      const path = template.replaceAll(/\{(\w+)\}/g, (_, name) => (name === 'topic_id' ? topic : id))
      const res = await page.request.get(path)
      const isJson = (res.headers()['content-type'] ?? '').includes('json')
      violations.push(...contractViolations('GET', path, res.status(), isJson ? await res.json() : undefined))
      if (res.ok()) ok += 1
    }
    expect(violations).toEqual([])
    // 避免登入失效、全部是 403／404 也算通過；學生能讀的最少，種子資料下有 12 個
    expect(ok).toBeGreaterThanOrEqual(10)
  })
}
