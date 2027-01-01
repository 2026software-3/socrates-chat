import { screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { describe, expect, it } from 'vitest'
import { ServicesPage } from '@/features/admin/services-page'
import type {
  ServiceRow,
  ServicesView,
  VoiceNodeRow,
  VoiceServiceNodeRow,
} from '@/features/admin/service-health-model'
import { apiError, makeMe, mockMe, renderApp } from '@/test/render'
import { server } from '@/test/server'

const row = (overrides: Partial<ServiceRow>): ServiceRow => {
  const now = Date.now()
  return {
    name: 'asr',
    label: { 'zh-TW': '語音辨識', en: 'Speech recognition' },
    impact: { 'zh-TW': '語音輸入', en: 'Voice input' },
    target: 'cascade-whisper:8101/openapi.json',
    status: 'healthy',
    failure: null,
    response_time_ms: 42,
    checked_at: new Date(now).toISOString(),
    last_healthy_at: '2026-11-22T01:00:00Z',
    status_since: new Date(now - 2 * 3600_000).toISOString(),
    availability: 0.9987,
    recent_events: [{ status: 'healthy', occurred_at: '2026-11-22T00:00:00Z', failure: null }],
    ...overrides,
  }
}

const DATABASE = row({
  name: 'database',
  label: 'PostgreSQL',
  impact: { 'zh-TW': '全站' },
  target: null,
  availability: 1,
})
const TTS = row({
  name: 'tts',
  label: '語音合成',
  impact: '語音回覆',
  target: 'cascade-tts:8100/health',
  status: 'unhealthy',
  failure: 'timeout',
  response_time_ms: null,
  availability: 0.5,
  recent_events: [
    { status: 'unhealthy', occurred_at: '2026-11-22T00:30:00Z', failure: 'timeout' },
    { status: 'healthy', occurred_at: '2026-11-22T00:00:00Z', failure: null },
  ],
})
const CHECKING = row({ name: 'adapter', label: '轉接', impact: '回覆', status: 'checking', availability: null, recent_events: [] })

const view = (services: ServiceRow[], extra: Partial<ServicesView> = {}): ServicesView => ({
  services,
  history_available: true,
  period_days: 1,
  voice_nodes: [],
  voice_service_nodes: [],
  ...extra,
})

function mockServices(build: (days: string) => ServicesView | Response) {
  const periods: string[] = []
  server.use(
    http.get('/api/admin/services', ({ request }) => {
      const days = new URL(request.url).searchParams.get('period_days') ?? ''
      periods.push(days)
      const body = build(days)
      return body instanceof Response ? body : HttpResponse.json(body)
    }),
  )
  return periods
}

const card = (name: string) => screen.getByText(name).closest('[data-slot="card"]') as HTMLElement

const node = (overrides: Partial<VoiceNodeRow>): VoiceNodeRow => ({
  ...row({
    name: 'voice-node:1',
    label: 'raynb',
    impact: { 'zh-TW': '即時語音', en: 'Real-time voice' },
    target: '100.64.0.1:8110/health',
  }),
  node_status: 'active',
  healthy: true,
  sessions: 1,
  max_sessions: 2,
  ...overrides,
})

describe('voice nodes on the services page', () => {
  it('lists nodes as ordinary services, with node status and sessions on the card', async () => {
    mockMe(makeMe({ admin: true }))
    mockServices(() =>
      view([DATABASE], {
        voice_nodes: [
          node({}),
          node({ name: 'voice-node:2', label: 'env', sessions: 3, max_sessions: null }),
          node({ name: 'voice-node:3', label: 'old', node_status: 'draining', status: 'unhealthy', failure: 'timeout' }),
        ],
      }),
    )
    renderApp(<ServicesPage />)
    await screen.findByText('raynb')
    const inCard = (label: string) => within(screen.getByText(label).closest('[data-slot="card"]') as HTMLElement)
    const raynb = inCard('raynb')
    expect(raynb.getByText('1 / 2')).toBeInTheDocument()
    expect(raynb.getByText('運作中')).toBeInTheDocument()
    expect(raynb.getByText('100.64.0.1:8110/health')).toBeInTheDocument()
    expect(raynb.getByText('99.87%')).toBeInTheDocument()
    expect(raynb.getByRole('button', { name: '立即檢查 raynb' })).toBeInTheDocument()
    expect(inCard('env').getByText('3（無上限）')).toBeInTheDocument()
    const old = inCard('old')
    expect(old.getByText('排空中（不接新場次）')).toBeInTheDocument()
    expect(old.getByRole('status', { name: 'old: 異常' })).toBeInTheDocument()
  })

  it('checks a node now through the same endpoint as other services', async () => {
    mockMe(makeMe({ admin: true }))
    mockServices(() => view([DATABASE], { voice_nodes: [node({ status: 'unhealthy', failure: 'timeout' })] }))
    let asked: unknown
    server.use(
      http.post('/api/admin/services/check', async ({ request }) => {
        asked = await request.json()
        return HttpResponse.json(row({ name: 'voice-node:1', label: 'raynb', status: 'healthy' }))
      }),
    )
    renderApp(<ServicesPage />)
    await userEvent.click(await screen.findByRole('button', { name: '立即檢查 raynb' }))
    await waitFor(() => expect(asked).toEqual({ name: 'voice-node:1' }))
    expect(await screen.findByRole('status', { name: 'raynb: 正常' })).toBeInTheDocument()
  })

  it('filters nodes together with other services', async () => {
    mockMe(makeMe({ admin: true }))
    mockServices(() =>
      view([DATABASE], { voice_nodes: [node({}), node({ name: 'voice-node:3', label: 'old', status: 'unhealthy', failure: 'timeout' })] }),
    )
    renderApp(<ServicesPage />)
    await userEvent.click(await screen.findByRole('button', { name: '異常' }))
    expect(screen.getByText('old')).toBeInTheDocument()
    expect(screen.queryByText('raynb')).not.toBeInTheDocument()
    expect(screen.queryByText('PostgreSQL')).not.toBeInTheDocument()
  })
})

describe('services page', () => {
  it('lists unhealthy services first with their details, in the viewer language order', async () => {
    mockMe(makeMe({ admin: true }))
    mockServices(() => view([DATABASE, row({ name: 'asr' }), TTS]))
    renderApp(<ServicesPage />)

    await screen.findByText('語音合成')
    const names = screen
      .getAllByRole('listitem')
      .map((li) => li.querySelector('[data-slot="card-title"]')?.textContent)
    expect(names).toEqual(['語音合成', 'PostgreSQL', '語音辨識'])
    const tts = within(card('語音合成'))
    expect(tts.getByText('異常 · 逾時')).toBeInTheDocument()
    expect(tts.getByText('語音回覆', { exact: false })).toBeInTheDocument()
    expect(tts.getByText('cascade-tts:8100/health')).toBeInTheDocument()
    expect(tts.getByText('50%')).toBeInTheDocument()
    expect(tts.getByText(/異常已持續/)).toBeInTheDocument()
    const asr = within(card('語音辨識'))
    expect(asr.getByText('42 毫秒')).toBeInTheDocument()
    expect(asr.getByText('99.87%')).toBeInTheDocument()
    expect(asr.getByText(/正常已持續 2 小時/)).toBeInTheDocument()
  })

  it('switches the period', async () => {
    mockMe(makeMe({ admin: true }))
    const periods = mockServices(() => view([DATABASE]))
    const user = userEvent.setup()
    renderApp(<ServicesPage />)
    await screen.findByText('PostgreSQL')
    await user.click(screen.getByRole('button', { name: '最近 7 天' }))
    await user.click(screen.getByRole('button', { name: '最近 30 天' }))
    await waitFor(() => expect(periods).toEqual(['1', '7', '30']))
  })

  it('hides old availability after a period change fails and retries the selected period', async () => {
    mockMe(makeMe({ admin: true }))
    let attempts = 0
    const periods = mockServices((days) => {
      if (days === '1') return view([TTS])
      if (++attempts === 1) return apiError(500, 'internal')
      return view([{ ...TTS, availability: 0.75 }], { period_days: 7 })
    })
    const user = userEvent.setup()
    renderApp(<ServicesPage />)
    expect(await screen.findByText('50%')).toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: '最近 7 天' }))
    const alert = await screen.findByRole('alert')
    expect(screen.queryByText('50%')).not.toBeInTheDocument()

    await user.click(within(alert).getByRole('button', { name: '重試' }))
    expect(await screen.findByText('75%')).toBeInTheDocument()
    expect(screen.queryByRole('alert')).not.toBeInTheDocument()
    expect(periods).toEqual(['1', '7', '7'])
  })

  it('filters by status and says so when nothing matches', async () => {
    mockMe(makeMe({ admin: true }))
    mockServices(() => view([DATABASE, TTS, CHECKING]))
    const user = userEvent.setup()
    renderApp(<ServicesPage />)
    await screen.findByText('語音合成')
    await user.click(screen.getByRole('button', { name: '異常' }))
    expect(screen.getByText('語音合成')).toBeInTheDocument()
    expect(screen.queryByText('PostgreSQL')).not.toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: '檢查中／尚無資料' }))
    expect(screen.getByText('轉接')).toBeInTheDocument()
    expect(screen.queryByText('語音合成')).not.toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: '正常' }))
    expect(screen.getByText('PostgreSQL')).toBeInTheDocument()
  })

  it('expands the recent status changes', async () => {
    mockMe(makeMe({ admin: true }))
    mockServices(() => view([TTS]))
    const user = userEvent.setup()
    renderApp(<ServicesPage />)
    await screen.findByText('語音合成')
    await user.click(screen.getByRole('button', { name: '最近的狀態變化' }))
    const events = within(card('語音合成')).getAllByRole('listitem')
    expect(events).toHaveLength(2)
    expect(events[0]).toHaveTextContent('異常')
    expect(events[0]).toHaveTextContent('逾時')
    expect(events[1]).toHaveTextContent('正常')
  })

  it('checks now: shows progress then the new result, without losing availability', async () => {
    mockMe(makeMe({ admin: true }))
    mockServices(() => view([TTS]))
    let calls = 0
    let release!: () => void
    const responseReady = new Promise<void>((resolve) => (release = resolve))
    server.use(
      http.post('/api/admin/services/check', async ({ request }) => {
        calls += 1
        expect(await request.json()).toEqual({ name: 'tts' })
        await responseReady
        return HttpResponse.json(
          row({ ...TTS, status: 'healthy', failure: null, response_time_ms: 7, availability: null, recent_events: [] }),
        )
      }),
    )
    const user = userEvent.setup()
    renderApp(<ServicesPage />)
    await screen.findByText('語音合成')
    const button = screen.getByRole('button', { name: '立即檢查 語音合成' })
    await user.click(button)
    try {
      expect(screen.getByRole('button', { name: '立即檢查 語音合成' })).toBeDisabled()
      expect(within(card('語音合成')).getAllByText('檢查中…').length).toBeGreaterThan(0)
    } finally {
      release()
    }
    await waitFor(() => expect(within(card('語音合成')).getByText('7 毫秒')).toBeInTheDocument())
    expect(within(card('語音合成')).getByText('50%')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: '立即檢查 語音合成' })).toBeEnabled()
    expect(calls).toBe(1)
  })

  it('shows an understandable message on rate limit', async () => {
    mockMe(makeMe({ admin: true }))
    mockServices(() => view([TTS]))
    server.use(http.post('/api/admin/services/check', () => apiError(429, 'service_check_rate_limited')))
    const user = userEvent.setup()
    renderApp(<ServicesPage />)
    await screen.findByText('語音合成')
    await user.click(screen.getByRole('button', { name: '立即檢查 語音合成' }))
    expect(await screen.findByText('檢查太頻繁，請 10 秒後再試。')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: '立即檢查 語音合成' })).toBeEnabled()
  })

  it('explains how to configure services when only the database is monitored', async () => {
    mockMe(makeMe({ admin: true }))
    mockServices(() => view([DATABASE]))
    renderApp(<ServicesPage />)
    expect(await screen.findByText('還沒有加入其他服務，目前只監控資料庫。')).toBeInTheDocument()
    expect(screen.queryByText(/MONITORED_SERVICES/)).toBeNull()
    await userEvent.click(screen.getByRole('button', { name: '如何加入服務' }))
    expect(await screen.findByRole('tooltip')).toHaveTextContent(/MONITORED_SERVICES/)
    expect(screen.getByText('PostgreSQL')).toBeInTheDocument()
  })

  it('still shows current status when history is unavailable', async () => {
    mockMe(makeMe({ admin: true }))
    mockServices(() => view([TTS], { history_available: false }))
    const user = userEvent.setup()
    renderApp(<ServicesPage />)
    expect(await screen.findByText('語音合成')).toBeInTheDocument()
    expect(screen.getAllByText(/狀態資料暫時無法讀取/).length).toBeGreaterThan(0)
    expect(screen.getByText('異常 · 逾時')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: '最近的狀態變化' }))
    expect(within(card('語音合成')).queryAllByRole('listitem')).toHaveLength(0)
  })

  it('shows a recoverable error and a loading state', async () => {
    mockMe(makeMe({ admin: true }))
    let calls = 0
    mockServices(() => (++calls === 1 ? apiError(500, 'internal') : view([DATABASE])))
    const user = userEvent.setup()
    renderApp(<ServicesPage />)
    expect(await screen.findByRole('alert')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: '重試' }))
    expect(await screen.findByText('PostgreSQL')).toBeInTheDocument()
  })

  it('shows the checking and no-data states', async () => {
    mockMe(makeMe({ admin: true }))
    mockServices(() => view([CHECKING, row({ name: 'x', label: 'X', impact: 'Y', status: 'no_data' })]))
    renderApp(<ServicesPage />)
    expect(await screen.findByText('轉接')).toBeInTheDocument()
    expect(within(card('轉接')).getByText('檢查中')).toBeInTheDocument()
    expect(within(card('X')).getByText('尚無資料')).toBeInTheDocument()
  })

  it('never renders anything beyond host and path for the target', async () => {
    mockMe(makeMe({ admin: true }))
    mockServices(() => view([row({ name: 'asr' })]))
    renderApp(<ServicesPage />)
    await screen.findByText('語音辨識')
    expect(document.body.textContent).not.toMatch(/secret|token|password|http:\/\//i)
  })
})

const serviceNode = (overrides: Partial<VoiceServiceNodeRow>): VoiceServiceNodeRow => ({
  ...row({
    name: 'voice-service:tts:1',
    label: 'gpu-tts',
    impact: { 'zh-TW': '語音回覆', en: 'Voice replies' },
    target: '100.64.0.1:8100/health',
  }),
  id: '11111111-1111-4111-8111-111111111111',
  kind: 'tts',
  url: 'http://100.64.0.1:8100/v1',
  node_status: 'active',
  healthy: true,
  in_flight: 2,
  read_only: false,
  token_set: false,
  ...overrides,
})

const envNode = serviceNode({
  name: 'voice-service:asr:env',
  label: 'env-asr',
  id: 'env-asr',
  kind: 'asr',
  url: 'http://cascade-whisper:8101/v1',
  read_only: true,
})

const inCard = (label: string) => within(screen.getByText(label).closest('[data-slot="card"]') as HTMLElement)

/** `POST`／`PATCH` 的回應（`ServiceNodeView`）；契約檢查會對照 OpenAPI 快照。 */
const nodeBody = (overrides: Record<string, unknown> = {}) => ({
  id: '11111111-1111-4111-8111-111111111111',
  name: 'gpu-tts',
  kind: 'tts',
  url: 'http://100.64.0.1:8100/v1',
  status: 'active',
  healthy: true,
  in_flight: 0,
  read_only: false,
  token_set: false,
  ...overrides,
})

describe('voice service nodes on the services page', () => {
  it('shows kind, status and requests in flight, with edit and delete only for editable nodes', async () => {
    mockMe(makeMe({ admin: true }))
    mockServices(() => view([DATABASE], { voice_service_nodes: [serviceNode({}), envNode] }))
    renderApp(<ServicesPage />)
    await screen.findByText('gpu-tts')
    const gpu = inCard('gpu-tts')
    expect(gpu.getByText('語音合成（TTS）')).toBeInTheDocument()
    expect(gpu.getByText('運作中')).toBeInTheDocument()
    expect(gpu.getByText('2')).toBeInTheDocument()
    expect(gpu.getByRole('button', { name: '編輯 gpu-tts' })).toBeInTheDocument()
    expect(gpu.getByRole('button', { name: '刪除 gpu-tts' })).toBeInTheDocument()

    const env = inCard('env-asr')
    expect(env.getByText('語音辨識（ASR）')).toBeInTheDocument()
    expect(env.getByText('由環境變數設定，無法在這裡修改。')).toBeInTheDocument()
    expect(env.queryByRole('button', { name: /編輯|刪除/ })).not.toBeInTheDocument()
    expect(env.getByRole('button', { name: '立即檢查 env-asr' })).toBeInTheDocument()
  })

  it('adds a node and reloads the list', async () => {
    mockMe(makeMe({ admin: true }))
    let nodes: VoiceServiceNodeRow[] = []
    mockServices(() => view([DATABASE], { voice_service_nodes: nodes }))
    let posted: unknown
    server.use(
      http.post('/api/admin/voice-service-nodes', async ({ request }) => {
        posted = await request.json()
        nodes = [serviceNode({ label: 'new-asr', kind: 'asr', url: 'http://100.64.0.2:8101/v1' })]
        return HttpResponse.json(nodeBody({ name: 'new-asr', kind: 'asr' }), { status: 201 })
      }),
    )
    renderApp(<ServicesPage />)
    await userEvent.click(await screen.findByRole('button', { name: '新增語音服務節點' }))
    const dialog = await screen.findByRole('dialog')
    expect(within(dialog).getByRole('button', { name: '新增' })).toBeDisabled()

    await userEvent.type(within(dialog).getByLabelText('名稱'), 'new-asr')
    await userEvent.click(within(dialog).getByRole('button', { name: '語音辨識（ASR）' }))
    await userEvent.type(within(dialog).getByLabelText('網址'), 'http://100.64.0.2:8101/v1')
    await userEvent.click(within(dialog).getByRole('button', { name: '新增' }))

    await waitFor(() => expect(posted).toEqual({ name: 'new-asr', kind: 'asr', url: 'http://100.64.0.2:8101/v1' }))
    expect(await screen.findByText('new-asr')).toBeInTheDocument()
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument())
  })

  it('adds a standalone voice node by host and port and shows the session kind', async () => {
    mockMe(makeMe({ admin: true }))
    let nodes: VoiceServiceNodeRow[] = []
    mockServices(() => view([DATABASE], { voice_service_nodes: nodes }))
    let posted: unknown
    server.use(
      http.post('/api/admin/voice-service-nodes', async ({ request }) => {
        posted = await request.json()
        nodes = [serviceNode({ label: 'laptop-node', kind: 'session', url: 'http://100.64.0.2:8300' })]
        return HttpResponse.json(nodeBody({ name: 'laptop-node', kind: 'session' }), { status: 201 })
      }),
    )
    renderApp(<ServicesPage />)
    await userEvent.click(await screen.findByRole('button', { name: '新增語音服務節點' }))
    const dialog = await screen.findByRole('dialog')

    await userEvent.type(within(dialog).getByLabelText('名稱'), 'laptop-node')
    await userEvent.click(within(dialog).getByRole('button', { name: '獨立語音節點' }))
    expect(within(dialog).getByText(/只寫主機與埠/)).toBeInTheDocument()
    expect(within(dialog).getByText(/其他位址需用 https/)).toBeInTheDocument()
    await userEvent.type(within(dialog).getByLabelText('網址'), 'http://100.64.0.2:8300')
    await userEvent.click(within(dialog).getByRole('button', { name: '新增' }))

    await waitFor(() => expect(posted).toEqual({ name: 'laptop-node', kind: 'session', url: 'http://100.64.0.2:8300' }))
    await screen.findByText('laptop-node')
    expect(inCard('laptop-node').getByText('獨立語音節點')).toBeInTheDocument()
  })

  it('sets the node token when adding a session node and never shows it again', async () => {
    mockMe(makeMe({ admin: true }))
    let nodes: VoiceServiceNodeRow[] = []
    mockServices(() => view([DATABASE], { voice_service_nodes: nodes }))
    let posted: unknown
    server.use(
      http.post('/api/admin/voice-service-nodes', async ({ request }) => {
        posted = await request.json()
        nodes = [serviceNode({ label: 'laptop-node', kind: 'session', url: 'http://100.64.0.2:8300', token_set: true })]
        return HttpResponse.json(nodeBody({ name: 'laptop-node', kind: 'session', token_set: true }), { status: 201 })
      }),
    )
    renderApp(<ServicesPage />)
    await userEvent.click(await screen.findByRole('button', { name: '新增語音服務節點' }))
    const dialog = await screen.findByRole('dialog')

    await userEvent.type(within(dialog).getByLabelText('名稱'), 'laptop-node')
    await userEvent.click(within(dialog).getByRole('button', { name: '獨立語音節點' }))
    await userEvent.type(within(dialog).getByLabelText('網址'), 'http://100.64.0.2:8300')
    await userEvent.type(within(dialog).getByLabelText('連線密鑰（選填）'), 'laptop-secret')
    await userEvent.click(within(dialog).getByRole('button', { name: '新增' }))

    await waitFor(() =>
      expect(posted).toEqual({ name: 'laptop-node', kind: 'session', url: 'http://100.64.0.2:8300', token: 'laptop-secret' }),
    )
    await screen.findByText('laptop-node')
    expect(inCard('laptop-node').getByText('已設定密鑰')).toBeInTheDocument()
    expect(document.body.textContent).not.toContain('laptop-secret')
  })

  it('clears a session node token from the edit dialog', async () => {
    mockMe(makeMe({ admin: true }))
    mockServices(() =>
      view([DATABASE], {
        voice_service_nodes: [
          serviceNode({ label: 'laptop-node', kind: 'session', url: 'http://100.64.0.2:8300', token_set: true }),
        ],
      }),
    )
    let patched: unknown
    server.use(
      http.patch('/api/admin/voice-service-nodes/:id', async ({ request }) => {
        patched = await request.json()
        return HttpResponse.json(nodeBody({ name: 'laptop-node', kind: 'session' }))
      }),
    )
    renderApp(<ServicesPage />)
    await userEvent.click(await screen.findByRole('button', { name: '編輯 laptop-node' }))
    const dialog = await screen.findByRole('dialog')
    expect(within(dialog).getByText('目前已設定密鑰。留空保持不變，但變更主機或埠會清除；輸入新值會更換。')).toBeInTheDocument()

    await userEvent.click(within(dialog).getByRole('button', { name: '清除密鑰' }))
    await userEvent.click(within(dialog).getByRole('button', { name: '儲存' }))

    await waitFor(() =>
      expect(patched).toEqual({ name: 'laptop-node', url: 'http://100.64.0.2:8300', status: 'active', token: '' }),
    )
  })

  it('shows the server error and keeps the dialog open', async () => {
    mockMe(makeMe({ admin: true }))
    mockServices(() => view([DATABASE]))
    server.use(
      http.post('/api/admin/voice-service-nodes', () =>
        apiError(400, 'service_url_not_internal'),
      ),
    )
    renderApp(<ServicesPage />)
    await userEvent.click(await screen.findByRole('button', { name: '新增語音服務節點' }))
    const dialog = await screen.findByRole('dialog')
    await userEvent.type(within(dialog).getByLabelText('名稱'), 'x')
    await userEvent.type(within(dialog).getByLabelText('網址'), 'http://8.8.8.8/v1')
    await userEvent.click(within(dialog).getByRole('button', { name: '新增' }))
    expect(await within(dialog).findByRole('alert')).toHaveTextContent('節點網址必須是內網位址或內部主機名稱')
    expect(screen.getByRole('dialog')).toBeInTheDocument()
  })

  it('edits name, URL and status; the kind cannot be changed', async () => {
    mockMe(makeMe({ admin: true }))
    mockServices(() => view([DATABASE], { voice_service_nodes: [serviceNode({})] }))
    let patched: { id?: string; body?: unknown } = {}
    server.use(
      http.patch('/api/admin/voice-service-nodes/:id', async ({ params, request }) => {
        patched = { id: String(params.id), body: await request.json() }
        return HttpResponse.json(nodeBody({ status: 'draining' }))
      }),
    )
    renderApp(<ServicesPage />)
    await userEvent.click(await screen.findByRole('button', { name: '編輯 gpu-tts' }))
    const dialog = await screen.findByRole('dialog')
    expect(within(dialog).getByLabelText('名稱')).toHaveValue('gpu-tts')
    expect(within(dialog).getByLabelText('網址')).toHaveValue('http://100.64.0.1:8100/v1')
    expect(within(dialog).queryByRole('group', { name: '節點種類' })).not.toBeInTheDocument()

    await userEvent.clear(within(dialog).getByLabelText('網址'))
    await userEvent.type(within(dialog).getByLabelText('網址'), 'http://100.64.0.9:8100/v1')
    await userEvent.click(within(dialog).getByRole('button', { name: '排空中（不接新場次）' }))
    await userEvent.click(within(dialog).getByRole('button', { name: '儲存' }))

    await waitFor(() =>
      expect(patched).toEqual({
        id: '11111111-1111-4111-8111-111111111111',
        body: { name: 'gpu-tts', url: 'http://100.64.0.9:8100/v1', status: 'draining' },
      }),
    )
  })

  it('asks before deleting and removes the node', async () => {
    mockMe(makeMe({ admin: true }))
    let nodes = [serviceNode({})]
    mockServices(() => view([DATABASE], { voice_service_nodes: nodes }))
    let deleted: string | undefined
    server.use(
      http.delete('/api/admin/voice-service-nodes/:id', ({ params }) => {
        deleted = String(params.id)
        nodes = []
        return new HttpResponse(null, { status: 204 })
      }),
    )
    renderApp(<ServicesPage />)
    await userEvent.click(await screen.findByRole('button', { name: '刪除 gpu-tts' }))
    const confirm = await screen.findByRole('alertdialog')
    expect(deleted).toBeUndefined()
    await userEvent.click(within(confirm).getByRole('button', { name: '刪除節點' }))
    await waitFor(() => expect(deleted).toBe('11111111-1111-4111-8111-111111111111'))
    await waitFor(() => expect(screen.queryByText('gpu-tts')).not.toBeInTheDocument())
  })

  it('cancelling the delete confirmation keeps the node', async () => {
    mockMe(makeMe({ admin: true }))
    mockServices(() => view([DATABASE], { voice_service_nodes: [serviceNode({})] }))
    renderApp(<ServicesPage />)
    await userEvent.click(await screen.findByRole('button', { name: '刪除 gpu-tts' }))
    await userEvent.click(within(await screen.findByRole('alertdialog')).getByRole('button', { name: '取消' }))
    await waitFor(() => expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument())
    expect(screen.getByText('gpu-tts')).toBeInTheDocument()
  })

  it('shows the uptime timeline strip and auto-refresh control', async () => {
    mockMe(makeMe({ admin: true }))
    mockServices(() => view([DATABASE, TTS]))
    renderApp(<ServicesPage />)
    expect(await screen.findByLabelText('自動更新頻率')).toBeInTheDocument()
    const timelines = await screen.findAllByRole('img', { name: '狀態時間軸' })
    expect(timelines).toHaveLength(2)
  })
})
