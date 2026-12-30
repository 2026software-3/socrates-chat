import { screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { describe, expect, it } from 'vitest'
import { AdminHome } from '@/features/admin/admin-home'
import type { DiagnosticEvent, Statistics, SystemStatus } from '@/features/admin/diagnostics-model'
import { apiError, makeMe, mockMe, renderApp } from '@/test/render'
import { server } from '@/test/server'

const REQUEST_ID = '11111111-1111-4111-8111-111111111111'

const event: DiagnosticEvent = {
  occurred_at: '2026-11-12T03:00:00Z',
  request_id: REQUEST_ID,
  kind: 'ai',
  failure_class: 'rate_limited',
  function: 'chat_reply',
  route: '/api/conversations/{id}/messages',
  status: 200,
  error_code: 'ai_unavailable',
  user_id: null,
  classroom_id: null,
  duration_ms: 120,
  retry_count: 1,
  model: 'synthetic-model',
}

const STATS: Statistics = {
  ai_status: 'has_failures',
  ai_calls: 12,
  ai_failures: 3,
  ai_invalid_outputs: 1,
  login_failures: 4,
  account_locks: 2,
}

const status = (overrides: Partial<SystemStatus> = {}): SystemStatus => ({
  service: 'ok',
  database: 'ok',
  period: '24h',
  diagnostics_available: true,
  statistics: STATS,
  recent_errors: [event],
  ...overrides,
})

function mockStatus(build: (period: string) => SystemStatus | Response = () => status()) {
  const periods: string[] = []
  server.use(
    http.get('/api/admin/teachers', () => HttpResponse.json({ emails: [] })),
    http.get('/api/dashboard/class', () => HttpResponse.json({ masked: true, students_total: 0, students_participating: 0, activities: [] })),
    http.get('/api/topics', () => HttpResponse.json([])),
    http.get('/api/admin/status', ({ request }) => {
      const period = new URL(request.url).searchParams.get('period') ?? ''
      periods.push(period)
      const body = build(period)
      return body instanceof Response ? body : HttpResponse.json(body)
    }),
  )
  return periods
}

const area = (title: string) => within(screen.getByRole('navigation', { name: '維運區域' })).getByRole('link', { name: new RegExp(`^${title}`) })
const overall = () => screen.getByRole('region', { name: '整體狀態' })
const attention = (title: string) => within(overall()).getByRole('link', { name: new RegExp(title) })

it('shows the number of active topics on the admin home page', async () => {
  mockMe(makeMe({ admin: true }))
  mockStatus()
  server.use(
    http.get('/api/topics', () =>
      HttpResponse.json([
        { id: '1', title: 'Active one', description: '', is_active: true, title_pending: false, pending_questions: [] },
        { id: '2', title: 'Active two', description: '', is_active: true, title_pending: false, pending_questions: [] },
        { id: '3', title: 'Inactive', description: '', is_active: false, title_pending: false, pending_questions: [] },
      ]),
    ),
  )

  renderApp(<AdminHome />)
  expect(await within(area('題目庫')).findByText('2')).toBeInTheDocument()
})

describe('system overview', () => {
  it('shows service, database, AI status and the failure counts for the last 24 hours', async () => {
    mockMe(makeMe({ admin: true }))
    const periods = mockStatus()

    renderApp(<AdminHome />)

    expect(await screen.findByRole('heading', { name: '系統概況' })).toBeInTheDocument()
    expect(await screen.findByText('有失敗')).toBeInTheDocument()
    expect(periods).toEqual(['24h'])
    expect(screen.getByRole('button', { name: '最近 24 小時' })).toHaveAttribute('aria-pressed', 'true')
    expect(attention('AI 失敗次數')).toHaveTextContent('3')
    expect(attention('AI 失敗次數')).toHaveTextContent('期間內共 12 次呼叫')
    expect(attention('登入失敗')).toHaveTextContent('4')
    expect(attention('帳號鎖定')).toHaveTextContent('2')
    expect(attention('AI 輸出無法解析')).toHaveTextContent('1')
    expect(within(overall()).getAllByText('正常').length).toBeGreaterThanOrEqual(3)
  })

  it('renders traffic timeseries and clickable diagnostic breakdown charts when available', async () => {
    mockMe(makeMe({ admin: true }))
    mockStatus()
    server.use(
      http.get('/api/admin/health/timeseries', () =>
        HttpResponse.json({
          period_days: 1,
          bucket: 'hour',
          requests_available: true,
          requests: [
            {
              bucket: '2026-12-03T01:00:00Z',
              total: 50,
              status_2xx: 45,
              status_3xx: 2,
              status_4xx: 2,
              status_5xx: 1,
              p95_ms: 420,
            },
          ],
          diagnostics_available: true,
          diagnostic_breakdown: [{ kind: 'ai', failure_class: 'rate_limited', count: 7 }],
        }),
      ),
    )

    renderApp(<AdminHome />)

    expect(await screen.findByRole('slider', { name: '請求與延遲趨勢' })).toBeInTheDocument()
    const breakdownLink = await screen.findByRole('link', { name: /頻率限制.*7/ })
    const url = new URL(breakdownLink.getAttribute('href') ?? '', 'http://localhost')
    expect(url.pathname).toBe('/admin/diagnostics')
    expect(url.searchParams.get('kind')).toBe('ai')
    expect(url.searchParams.get('failure_class')).toBe('rate_limited')
  })

  it('switches the statistics period to 7 or 30 days', async () => {
    mockMe(makeMe({ admin: true }))
    const periods = mockStatus((period) =>
      status({ period: period as '24h', statistics: { ...STATS, ai_failures: period === '7d' ? 9 : 3 } }),
    )
    const user = userEvent.setup()

    renderApp(<AdminHome />)
    await screen.findByText('有失敗')
    await user.click(screen.getByRole('button', { name: '最近 7 天' }))
    await waitFor(() => expect(attention('AI 失敗次數')).toHaveTextContent('9'))
    await user.click(screen.getByRole('button', { name: '最近 30 天' }))
    await waitFor(() => expect(periods).toEqual(['24h', '7d', '30d']))
    expect(screen.getByRole('button', { name: '最近 30 天' })).toHaveAttribute('aria-pressed', 'true')
  })

  it('says there is no data yet when the AI was not called in the period', async () => {
    mockMe(makeMe({ admin: true }))
    mockStatus(() =>
      status({
        statistics: {
          ai_status: 'no_data',
          ai_calls: 0,
          ai_failures: 0,
          ai_invalid_outputs: 0,
          login_failures: 0,
          account_locks: 0,
        },
        recent_errors: [],
      }),
    )

    renderApp(<AdminHome />)

    expect(await screen.findByText('尚無資料')).toBeInTheDocument()
    expect(screen.getByText('這段期間沒有錯誤。')).toBeInTheDocument()
    expect(within(overall()).getByText('沒有需要處理的事')).toBeInTheDocument()
    expect(within(overall()).queryByRole('link')).not.toBeInTheDocument()
  })

  it('links failure counts to the diagnostics page for the same period', async () => {
    mockMe(makeMe({ admin: true }))
    mockStatus()

    renderApp(<AdminHome />)

    const ai = (await screen.findByText('AI 失敗次數')).closest('a')!
    const url = new URL(ai.getAttribute('href') ?? '', 'http://localhost')
    expect(url.pathname).toBe('/admin/diagnostics')
    expect(url.searchParams.get('kind')).toBe('ai')
    const from = new Date(url.searchParams.get('from') ?? '').getTime()
    expect(Math.abs(Date.now() - from - 24 * 3_600_000)).toBeLessThan(60_000)
    const lock = attention('帳號鎖定')
    expect(lock.getAttribute('href')).toContain('kind=account_lock')
    const invalid = attention('AI 輸出無法解析')
    expect(invalid.getAttribute('href')).toContain('failure_class=invalid_output')
  })

  it('lists recent errors with a link to the request in the diagnostics page', async () => {
    mockMe(makeMe({ admin: true }))
    mockStatus()

    renderApp(<AdminHome />)

    const link = await screen.findByRole('link', { name: /對話回覆/ })
    expect(link).toHaveAttribute('href', `/admin/diagnostics?request_id=${REQUEST_ID}`)
    expect(within(link).getByText('頻率限制')).toBeInTheDocument()
    expect(within(link).getByText('請求 11111111')).toBeInTheDocument()
    expect(screen.getByRole('link', { name: '查看全部診斷' })).toHaveAttribute('href', '/admin/diagnostics')
  })

  it('keeps service and database status when diagnostics cannot be read', async () => {
    mockMe(makeMe({ admin: true }))
    mockStatus(() => status({ diagnostics_available: false, statistics: null, recent_errors: [] }))

    renderApp(<AdminHome />)

    expect(await screen.findByText('診斷資料暫時無法讀取。')).toBeInTheDocument()
    expect(within(overall()).getAllByText('正常').length).toBeGreaterThanOrEqual(2)
    expect(within(overall()).queryByText('沒有需要處理的事')).not.toBeInTheDocument()
    expect(screen.queryByText('近期錯誤')).not.toBeInTheDocument()
  })

  it('keeps the health summary and the areas when only the status request fails', async () => {
    mockMe(makeMe({ admin: true }))
    mockStatus(() => apiError(500, 'internal'))

    renderApp(<AdminHome />)

    expect(await screen.findByRole('alert')).toBeInTheDocument()
    expect(within(overall()).getByTestId('overall-status')).toHaveTextContent('正常')
    expect(within(overall()).queryByText('沒有需要處理的事')).not.toBeInTheDocument()
    expect(area('題目庫')).toBeInTheDocument()
  })

  it('warns when a refresh fails instead of quietly keeping old numbers', async () => {
    mockMe(makeMe({ admin: true }))
    let calls = 0
    mockStatus(() => (++calls === 1 ? status() : apiError(500, 'internal')))
    const user = userEvent.setup()

    renderApp(<AdminHome />)
    await screen.findByText('有失敗')
    expect(screen.queryByRole('alert')).not.toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: '重新整理' }))
    expect(await screen.findByRole('alert')).toBeInTheDocument()
    expect(attention('AI 失敗次數')).toBeInTheDocument()
  })

  it('offers a retry when the status request fails', async () => {
    mockMe(makeMe({ admin: true }))
    let calls = 0
    mockStatus(() => {
      calls += 1
      return calls === 1 ? (apiError(500, 'internal')) : status()
    })
    const user = userEvent.setup()

    renderApp(<AdminHome />)

    await user.click(await screen.findByRole('button', { name: '重試' }))
    expect(await screen.findByText('有失敗')).toBeInTheDocument()
  })

  it('never shows sensitive identifiers in the overview', async () => {
    mockMe(makeMe({ admin: true }))
    mockStatus(() =>
      status({ recent_errors: [{ ...event, user_id: '22222222-2222-4222-8222-222222222222' }] }),
    )

    const { container } = renderApp(<AdminHome />)
    await screen.findByText('近期錯誤')

    expect(container.textContent).not.toContain('22222222-2222-4222-8222-222222222222')
    expect(container.textContent).not.toContain('@')
  })
})

describe('system status icons', () => {
  const HEALTH = {
    status: 'healthy', period_days: 1,
    database: { status: 'healthy', response_time_ms: 3 },
    services: { total: 0, healthy: 0, unhealthy: 0, unknown: 0 },
    pool: { size: 4, idle: 3, max: 10 },
    process: { started_at: '2026-11-20T00:00:00Z', uptime_seconds: 60, version: 'abc1234' },
    maintenance: false, cleanup: { last_success_at: new Date().toISOString() }, stats_available: true,
    requests: { total: 10, error_5xx_ratio: 0, p95_ms: 480 }, open_complaints: 0, active_error_fingerprints: 0,
  }
  const useHealth = (overrides: object = {}) =>
    server.use(http.get('/api/admin/health', () => HttpResponse.json({ ...HEALTH, ...overrides })))
  const fact = async (label: string) =>
    within(await screen.findByRole('region', { name: '整體狀態' })).getByText(label).closest<HTMLElement>('[data-fact-state]')!
  const check = (el: HTMLElement) => el.querySelector('.lucide-circle-check')
  const warning = (el: HTMLElement) => el.querySelector('.lucide-triangle-alert')

  it('shows a check for what works, with the word for screen readers and on hover', async () => {
    mockMe(makeMe({ admin: true }))
    useHealth()
    mockStatus(() => status({ statistics: { ...STATS, ai_status: 'ok' } }))
    const user = userEvent.setup()
    renderApp(<AdminHome />)

    for (const label of ['服務', '資料庫', 'AI 狀態']) {
      const el = await fact(label)
      expect(el).toHaveAttribute('data-fact-state', 'ok')
      expect(check(el)).toHaveClass('text-aerugo')
      expect(within(el).getByText('正常')).toHaveClass('sr-only')
    }
    await user.hover(await fact('服務'))
    await waitFor(() => expect(document.querySelector('[data-vedute-icon-tooltip]')).toHaveTextContent('正常'))
  })

  it('shows a warning icon and visible words for what fails', async () => {
    mockMe(makeMe({ admin: true }))
    useHealth({ status: 'unhealthy', database: { status: 'unhealthy', response_time_ms: null } })
    mockStatus()
    renderApp(<AdminHome />)

    const database = await fact('資料庫')
    expect(warning(database)).toBeInTheDocument()
    expect(check(database)).toBeNull()
    expect(within(database).getByText('異常')).not.toHaveClass('sr-only')
    expect(within(database).getByText('異常').closest('dd')).toHaveClass('text-error')
    const ai = await fact('AI 狀態')
    expect(warning(ai)).toBeInTheDocument()
    expect(within(ai).getByText('有失敗')).not.toHaveClass('sr-only')
    expect(within(ai).getByText('有失敗').closest('dd')).toHaveClass('text-ochra')
  })

  it('keeps no data neutral: words only, neither a check nor a warning', async () => {
    mockMe(makeMe({ admin: true }))
    useHealth()
    mockStatus(() => status({ statistics: { ...STATS, ai_status: 'no_data' } }))
    renderApp(<AdminHome />)

    const ai = await fact('AI 狀態')
    expect(within(ai).getByText('尚無資料')).not.toHaveClass('sr-only')
    expect(check(ai)).toBeNull()
    expect(warning(ai)).toBeNull()
  })

  it('tells unknown from unavailable when only the public health checks are left', async () => {
    mockMe(makeMe({ admin: true }))
    mockStatus(() => apiError(500, 'internal'))
    server.use(
      http.get('/api/admin/health', () => apiError(500, 'internal')),
      http.get('/health', () => HttpResponse.error()),
      http.get('/ready', () => HttpResponse.json({ error: { code: 'database_unavailable' } }, { status: 503 })),
    )
    renderApp(<AdminHome />)

    await waitFor(async () => expect(await fact('資料庫')).toHaveAttribute('data-fact-state', 'error'))
    const service = await fact('服務')
    expect(within(service).getByText('無法確認')).not.toHaveClass('sr-only')
    expect(check(service)).toBeNull()
    expect(warning(service)).toBeNull()
  })

  it('explains unparseable output behind an icon that does not leave the page', async () => {
    mockMe(makeMe({ admin: true }))
    mockStatus()
    const user = userEvent.setup()
    const { router } = renderApp(<AdminHome />)

    const hint = await screen.findByRole('button', { name: 'AI 輸出無法解析說明' })
    expect(hint.closest('a')).toBeNull()
    expect(screen.queryByText(/供應商正常回應/)).not.toBeInTheDocument()
    await user.click(hint)
    expect(await screen.findByRole('tooltip')).toHaveTextContent('供應商正常回應')
    expect(router.state.location.pathname).toBe('/')
    await user.click(attention('AI 輸出無法解析'))
    expect(router.state.location.pathname).toBe('/admin/diagnostics')
  })

  it('gives every thing to handle its own icon', async () => {
    mockMe(makeMe({ admin: true }))
    useHealth({ services: { total: 4, healthy: 3, unhealthy: 1, unknown: 0 }, open_complaints: 2, active_error_fingerprints: 3 })
    mockStatus()
    renderApp(<AdminHome />)

    await screen.findByText('未處理客訴')
    const icons = within(overall()).getAllByRole('link').map((link) => link.querySelector('svg')?.getAttribute('class')?.match(/lucide-[a-z-]+/)?.[0])
    expect(icons).toHaveLength(7)
    expect(new Set(icons).size).toBe(7)
  })
})

describe('admin home six area links', () => {
  function mockAllAreaCounts() {
    const now = '2026-01-01T00:00:00Z'
    const room = (id: string, name: string) => ({
      id,
      name,
      year_label: null,
      description: null,
      is_archived: false,
      student_count: 10,
      active_activity_count: 1,
      next_closes_at: null,
      ai_model_missing: false,
      created_at: now,
      updated_at: now,
    })
    const work = (id: string, title: string) => ({
      id,
      title,
      is_active: true,
      created_at: now,
      updated_at: now,
      editions: [],
    })
    mockStatus()
    server.use(
      http.get('/api/classrooms', () => HttpResponse.json([room('c1', 'A班'), room('c2', 'B班')])),
      http.get('/api/admin/teachers', () => HttpResponse.json({ emails: ['t1@example.com', 't2@example.com', 't3@example.com'] })),
      http.get('/api/book-works', () => HttpResponse.json([work('w1', '書一'), work('w2', '書二'), work('w3', '書三'), work('w4', '書四')])),
      http.get('/api/topics', () =>
        HttpResponse.json([
          { id: '1', title: 'Active one', description: '', is_active: true, title_pending: false, pending_questions: [] },
          { id: '2', title: 'Active two', description: '', is_active: true, title_pending: false, pending_questions: [] },
        ]),
      ),
      http.get('/api/admin/system-ai', () =>
        HttpResponse.json({
          source: 'env',
          routing_enabled: true,
          encryption_configured: true,
          host_model: 'gpt-4o-mini',
          off_topic_enabled: false,
          providers: [],
          keys: [
            {
              id: 'k1',
              provider: 'openai',
              provider_name: 'OpenAI',
              mask: 'sk-...1234',
              status: 'active',
              created_at: now,
              requests_30d: 0,
              input_tokens_30d: 0,
              output_tokens_30d: 0,
              unreported_requests_30d: 0,
            },
          ],
        }),
      ),
    )
  }

  it('renders all six areas with numerals, key counts and links', async () => {
    mockMe(makeMe({ admin: true }))
    mockAllAreaCounts()

    renderApp(<AdminHome />)

    const expected = [
      { title: '教室管理', numeral: 'Β', to: '/admin/classrooms', count: '2' },
      { title: '教師管理', numeral: 'Γ', to: '/admin/teachers', count: '3' },
      { title: '共用書庫', numeral: 'Δ', to: '/admin/books', count: '4' },
      { title: '題目庫', numeral: 'Ε', to: '/admin/topics', count: '2' },
      { title: '系統設定', numeral: 'ΣΤ', to: '/admin/system-ai', count: '1' },
      { title: '執行日誌', numeral: 'Ζ', to: '/admin/diagnostics', count: '診斷、指標、稽核' },
    ]

    for (const item of expected) {
      const link = area(item.title)
      expect(link).toHaveAttribute('href', item.to)
      expect(within(link).getByText(item.numeral)).toBeInTheDocument()
      expect(await within(link).findByText(item.count)).toBeInTheDocument()
    }
  })

  it('shows Vedute skeletons inside the areas while counts are loading', async () => {
    let release!: () => void
    const gate = new Promise<void>((resolve) => { release = resolve })
    mockMe(makeMe({ admin: true }))
    mockStatus()
    server.use(
      http.get('/api/classrooms', async () => {
        await gate
        return HttpResponse.json([])
      }),
    )

    const { container } = renderApp(<AdminHome />)
    await waitFor(() => expect(container.querySelector('.vedute-skeleton')).not.toBeNull())
    release()
    await waitFor(() => expect(container.querySelector('.vedute-skeleton')).toBeNull())
  })
})
