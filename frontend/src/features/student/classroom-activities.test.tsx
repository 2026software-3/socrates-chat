import { fireEvent, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { useLocation } from 'react-router'
import { describe, expect, it, vi } from 'vitest'
import { AppRoutes } from '@/app/routes'
import { makeConversation, makeDetail } from '@/features/chat/test-data'
import type { StudentActivity, StudentCatalogTopic } from '@/lib/types'
import { apiError, makeMe, mockMe, renderApp } from '@/test/render'
import { server } from '@/test/server'
import { ClassroomActivityList } from './classroom-activities'

function activity(title: string, overrides: Partial<StudentActivity> = {}): StudentActivity {
  return {
    id: title, title, description: '', classroom_id: 'room', classroom_name: '合成 A 班',
    status: 'published', is_archived: false, created_at: '2026-01-01T00:00:00Z',
    opens_at: null, closes_at: null, title_pending: false, description_pending: false,
    topic_ids: [title], completed: false,
    topics: [{ topic_id: title, title, title_pending: false, conversation_id: null, conversation_status: null, summary_ready: false }],
    ...overrides,
  }
}

const route = '/classrooms/room/activities'

function setup(activities: StudentActivity[], topics: StudentCatalogTopic[] = []) {
  mockMe(makeMe({ student: true }))
  server.use(http.get('/api/catalog', () => HttpResponse.json({ activities, topics })))
  renderApp(null, { route })
}

describe('classroom AI provider', () => {
  const privacy = '對話會送往教師為該教室選定的 AI 供應商，詳見教室資訊。'

  it('shows the classroom provider name and opens the privacy explanation from InfoHint', async () => {
    server.use(http.get('/api/classrooms/room/ai-provider', () => HttpResponse.json({
      provider: { id: 'openai', name: 'OpenAI', gateway: false },
    })))
    setup([activity('合成活動')])

    expect(await screen.findByText('本教室的 AI 由 OpenAI 提供')).toBeInTheDocument()
    expect(document.body.textContent).not.toMatch(/sk-|gpt/)
    expect(screen.queryByRole('tooltip')).not.toBeInTheDocument()
    const hint = screen.getByRole('button', { name: '說明' })
    await userEvent.click(hint)
    expect(await screen.findByRole('tooltip')).toHaveTextContent(privacy)
    await userEvent.keyboard('{Escape}')
    expect(screen.queryByRole('tooltip')).not.toBeInTheDocument()
  })

  it('says that a gateway passes conversations on to other companies', async () => {
    server.use(http.get('/api/classrooms/room/ai-provider', () => HttpResponse.json({
      provider: { id: 'openrouter', name: 'OpenRouter', gateway: true },
    })))
    setup([activity('合成活動')])
    expect(await screen.findByText('本教室的 AI 由 OpenRouter 提供；對話會再轉給實際執行模型的其他公司。')).toBeInTheDocument()
  })

  it('keeps the general privacy explanation when no provider is configured', async () => {
    const providerRequest = vi.fn(() => HttpResponse.json({ provider: null }))
    server.use(http.get('/api/classrooms/room/ai-provider', providerRequest))
    setup([activity('合成活動')])

    await userEvent.click(await screen.findByRole('button', { name: '說明' }))
    expect(await screen.findByRole('tooltip')).toHaveTextContent(privacy)
    expect(providerRequest).toHaveBeenCalledTimes(1)
    expect(screen.queryByText(/本教室的 AI 由/)).not.toBeInTheDocument()
  })
})

it('shows only the selected classroom’s activities and excludes practice topics', async () => {
  setup([
    activity('本班第一個活動'),
    activity('別班活動', { classroom_id: 'other' }),
    activity('本班第二個活動'),
  ], [{ id: 'practice', title: '獨立題庫題目', description: '', book_count: 0, practice_count: 0, is_active: true, title_pending: false, pending_questions: [] }])

  const directory = await screen.findByRole('tabpanel', { name: /^進行中/ })
  expect(within(directory).getByRole('link', { name: '本班第一個活動' })).toBeInTheDocument()
  expect(within(directory).getByRole('link', { name: '本班第二個活動' })).toBeInTheDocument()
  expect(screen.queryByText('別班活動')).not.toBeInTheDocument()
  expect(screen.queryByText('獨立題庫題目')).not.toBeInTheDocument()
})

describe('starting a classroom activity', () => {
  const item = activity('合成活動', { id: 'act-1' })
  const startLabel = '開始討論：合成活動'

  it.each(['empty', 'failed'] as const)('stays on the activity page when the archived lookup is %s', async (lookup) => {
    const archivedLookup = vi.fn(() => lookup === 'empty'
      ? HttpResponse.json({ items: [], next_cursor: null })
      : apiError(500, 'internal'))
    server.use(
      http.post('/api/conversations', () => apiError(409, 'activity_already_started')),
      http.get('/api/conversations', archivedLookup),
    )
    setup([item])

    await userEvent.click(await screen.findByRole('button', { name: startLabel }))
    expect(await screen.findByRole('alert')).toHaveTextContent(
      '你已經開始過這個活動，請從你的對話紀錄繼續，或刪除該場對話後重新開始。',
    )
    expect(archivedLookup).toHaveBeenCalledTimes(1)
    expect(screen.queryByText('activity_already_started')).not.toBeInTheDocument()
    expect(screen.getByRole('heading', { name: '教室活動', level: 1 })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: startLabel })).toBeEnabled()
  })

  it('opens /conversations?archived=true after finding the archived activity conversation', async () => {
    function CurrentLocation() {
      const { pathname, search } = useLocation()
      return <output aria-label="目前網址">{pathname}{search}</output>
    }
    const queries: string[] = []
    const archived = makeConversation({ activity_id: item.id, is_archived: true, title: '已封存的合成對話' })
    mockMe(makeMe({ student: true }))
    server.use(
      http.get('/api/catalog', () => HttpResponse.json({ activities: [item], topics: [] })),
      http.post('/api/conversations', () => apiError(409, 'activity_already_started')),
      http.get('/api/conversations', ({ request }) => {
        queries.push(new URL(request.url).search)
        return HttpResponse.json({ items: [archived], next_cursor: null })
      }),
    )
    renderApp(<><AppRoutes /><CurrentLocation /></>, { route })

    await userEvent.click(await screen.findByRole('button', { name: startLabel }))
    expect(await screen.findByRole('link', { name: /已封存的合成對話/ })).toBeInTheDocument()
    expect(screen.getByLabelText('目前網址')).toHaveTextContent(/^\/conversations\?archived=true$/)
    expect(screen.getByRole('tab', { name: '已封存' })).toHaveAttribute('aria-selected', 'true')
    expect(queries).toEqual(['?archived=true&activity_id=act-1&limit=1', '?language=zh-TW&archived=true'])
  })

  it('announces and scrolls to a network error and re-enables the start actions', async () => {
    const scroll = vi.spyOn(Element.prototype, 'scrollIntoView')
    try {
      server.use(http.post('/api/conversations', () => HttpResponse.error()))
      setup([item, activity('另一個合成活動')])

      const start = await screen.findByRole('button', { name: startLabel })
      expect(start).toHaveTextContent('開始討論')
      await userEvent.click(start)
      expect(await screen.findByRole('alert')).toBeInTheDocument()
      expect(scroll).toHaveBeenCalledWith({ block: 'nearest' })
      expect(screen.getByRole('button', { name: startLabel })).toBeEnabled()
      expect(screen.getByRole('button', { name: '開始討論：另一個合成活動' })).toBeEnabled()
    } finally {
      scroll.mockRestore()
    }
  })

  it.each(['unavailable', 'error'] as const)('reloads the catalog after invalid_conversation_source and shows %s', async (result) => {
    let loads = 0
    mockMe(makeMe({ student: true }))
    server.use(
      http.get('/api/catalog', () => {
        loads += 1
        if (loads === 1) return HttpResponse.json({ activities: [item], topics: [] })
        return result === 'error' ? apiError(500, 'internal') : HttpResponse.json({ activities: [], topics: [] })
      }),
      http.post('/api/conversations', () => apiError(400, 'invalid_conversation_source')),
    )
    renderApp(null, { route })

    await userEvent.click(await screen.findByRole('button', { name: startLabel }))
    expect(await screen.findByText('請選擇可用的活動或題目。')).toBeInTheDocument()
    if (result === 'error') {
      expect(await screen.findByText('系統發生錯誤，請稍後再試。')).toBeInTheDocument()
      expect(screen.getAllByRole('alert')).toHaveLength(2)
    } else {
      expect(await screen.findByText('目前無法查看這間教室的可選活動。')).toBeInTheDocument()
      expect(screen.queryByRole('button', { name: startLabel })).not.toBeInTheDocument()
    }
    expect(loads).toBe(2)
  })
})

describe('multi-topic activities', () => {
  function multiTopic(done: number, active = false) {
    const titles = ['題目甲', '題目乙', '題目丙']
    const topics = titles.map((title, index) => ({
      ...activity(title).topics[0]!,
      conversation_id: index < done || index === 0 ? `c-${index}` : null,
      conversation_status: index === 0 && active ? 'active' as const : index < done || index === 0 ? 'ended' as const : null,
      summary_ready: index < done,
    }))
    return activity('多題活動', { topics, topic_ids: titles, completed: done === titles.length })
  }

  it('shows progress and starts only the selected remaining topic', async () => {
    const item = multiTopic(2)
    const bodies: unknown[] = []
    server.use(
      http.get('/api/conversations', () => HttpResponse.json({ items: [], next_cursor: null })),
      http.post('/api/conversations', async ({ request }) => {
        bodies.push(await request.json())
        return HttpResponse.json(makeConversation({ id: 'c1' }), { status: 201 })
      }),
      http.get('/api/conversations/c1', () => HttpResponse.json(makeDetail())),
    )
    setup([item])

    expect(await screen.findByText('已完成 2／3 題')).toBeInTheDocument()
    const topics = screen.getByRole('list', { name: item.title })
    expect(within(topics).getAllByRole('listitem')).toHaveLength(3)
    expect(within(topics).queryByRole('button', { name: '開始討論：題目甲' })).not.toBeInTheDocument()
    await userEvent.click(within(topics).getByRole('button', { name: '開始討論：題目丙' }))
    expect(await screen.findByRole('link', { name: '返回我的對話' })).toBeInTheDocument()
    expect(bodies).toEqual([{ activity_id: item.id, topic_id: '題目丙' }])
  })

  it.each([
    { done: 0, active: true, action: '繼續對話' },
    { done: 1, active: false, action: '查看總結' },
    { done: 0, active: false, action: '查看總結' },
  ])('opens an existing conversation via $action with $done summaries ready', async ({ done, active, action }) => {
    const post = vi.fn(() => apiError(409, 'activity_already_started'))
    server.use(
      http.get('/api/conversations', () => HttpResponse.json({ items: [], next_cursor: null })),
      http.get('/api/conversations/c-0', () => HttpResponse.json(makeDetail())),
      http.post('/api/conversations', post),
    )
    setup([multiTopic(done, active)])

    expect(await screen.findByText(`已完成 ${done}／3 題`)).toBeInTheDocument()
    expect(screen.queryByText('活動已完成')).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: '開始討論：題目甲' })).not.toBeInTheDocument()
    const link = screen.getByRole('link', { name: `${action}：題目甲` })
    expect(link).toHaveAttribute('href', '/conversations/c-0')
    if (!active) expect(screen.queryByRole('link', { name: '繼續對話：題目甲' })).not.toBeInTheDocument()
    await userEvent.click(link)
    expect(await screen.findByRole('link', { name: '返回我的對話' })).toBeInTheDocument()
    expect(post).not.toHaveBeenCalled()
  })

  it('marks the activity complete and only offers summaries once every topic is done', async () => {
    server.use(http.get('/api/conversations', () => HttpResponse.json({ items: [], next_cursor: null })))
    setup([multiTopic(3)])

    expect(await screen.findByText('已完成 3／3 題')).toBeInTheDocument()
    expect(screen.getByText('活動已完成')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /開始討論/ })).not.toBeInTheDocument()
    expect(screen.getAllByRole('link', { name: /^查看總結：/ })).toHaveLength(3)
  })
})

it('recommends the nearest unfinished deadline and distinguishes unavailable history', async () => {
  setup([
    activity('較晚的任務', { closes_at: '2099-02-01T00:00:00Z' }),
    activity('最近的任務', { closes_at: '2099-01-02T00:00:00Z', description: '合成活動說明' }),
    activity('已完成任務', { closes_at: '2099-01-01T00:00:00Z', completed: true }),
    activity('異班任務', { classroom_id: 'other' }),
  ])
  const next = await screen.findByRole('region', { name: '下一步' })
  expect(within(next).getByRole('heading', { name: '最近的任務' })).toBeInTheDocument()
  expect(within(next).getByText('合成活動說明')).toBeInTheDocument()
  expect(screen.queryByText('異班任務')).not.toBeInTheDocument()
  await userEvent.click(screen.getByRole('tab', { name: /^已結束/ }))
  await userEvent.click(screen.getByRole('button', { name: '注意' }))
  expect(await screen.findByRole('tooltip')).toHaveTextContent('目前無法取得完整的已結束活動清單。')
})

it.each([
  // 用日曆日計算：離截止 41 天又幾小時是 41 天，不進位成 42 天
  ['2026-12-26T15:49:00', '2027-02-05T18:00:00', '下一步・還有 41 天截止', /・還有 41 天$/],
  ['2026-12-26T23:00:00', '2026-12-27T08:00:00', '下一步・還有 1 天截止', /・還有 1 天$/],
  ['2026-12-26T09:00:00', '2026-12-26T18:00:00', '下一步・今天截止', /・今天截止$/],
])('counts the same calendar days in the next card and the list (%s to %s)', (now, closesAt, card, row) => {
  vi.useFakeTimers({ now: new Date(now), toFake: ['Date'] })
  try {
    mockMe(makeMe({ student: true }))
    renderApp(<ClassroomActivityList activities={[activity('合成活動', { closes_at: new Date(closesAt).toISOString() })]} onStart={vi.fn()} />)
    expect(within(screen.getByRole('region', { name: '下一步' })).getByText(card)).toBeInTheDocument()
    expect(within(screen.getByRole('tabpanel')).getByText(row)).toBeInTheDocument()
  } finally {
    vi.useRealTimers()
  }
})

it('shows a locked upcoming activity, hides drafts and individually archived activities, and protects ended actions', async () => {
  server.use(http.get('/api/conversations', () => HttpResponse.json({ items: [], next_cursor: null })))
  const ended = activity('已截止的討論', { status: 'closed' })
  ended.topics.push({
    topic_id: 'existing', title: '已有對話的題目', title_pending: false,
    conversation_id: 'existing-conversation', conversation_status: 'active', summary_ready: false,
  })
  setup([
    activity('尚待開始的討論', { opens_at: '2099-01-01T00:00:00Z' }),
    activity('不可見草稿', { status: 'draft' }),
    activity('不可見封存', { is_archived: true }),
    ended,
  ])
  const lock = await screen.findByRole('button', { name: '尚未開放' })
  expect(lock).toBeDisabled()
  expect(lock.querySelector('svg')).toBeInTheDocument()
  expect(screen.queryByText('不可見草稿')).not.toBeInTheDocument()
  expect(screen.queryByText('不可見封存')).not.toBeInTheDocument()
  expect(screen.queryByRole('region', { name: '下一步' })).not.toBeInTheDocument()
  await userEvent.click(screen.getByRole('tab', { name: /^已結束/ }))
  expect(screen.getByRole('heading', { name: '已截止的討論', level: 2 })).toBeInTheDocument()
  expect(screen.queryByRole('button', { name: /開始討論/ })).not.toBeInTheDocument()
  expect(screen.getByRole('link', { name: /繼續對話：已有對話/ })).toHaveAttribute('href', '/conversations/existing-conversation')
})

it('only exposes review actions when an explicitly authorized archived classroom is rendered', async () => {
  const item = activity('封存教室的活動', { closes_at: '2099-01-01T00:00:00Z' })
  item.topics.push({
    topic_id: 'archived-existing', title: '封存教室的既有對話', title_pending: false,
    conversation_id: 'read-only-conversation', conversation_status: 'ended', summary_ready: true,
  })
  const onStart = vi.fn()
  mockMe(makeMe({ student: true }))
  renderApp(<ClassroomActivityList archived activities={[item, activity('單獨封存', { is_archived: true })]} onStart={onStart} />)
  expect(screen.getByText('這間教室已封存，活動與對話只能查看。')).toBeInTheDocument()
  expect(screen.queryByRole('tablist')).not.toBeInTheDocument()
  expect(screen.queryByRole('region', { name: '下一步' })).not.toBeInTheDocument()
  expect(screen.queryByRole('button', { name: /開始討論/ })).not.toBeInTheDocument()
  expect(screen.queryByRole('link', { name: /查看題目/ })).not.toBeInTheDocument()
  expect(screen.queryByText('單獨封存')).not.toBeInTheDocument()
  expect(screen.getByRole('link', { name: /回顧對話：封存教室的既有對話/ })).toHaveAttribute('href', '/conversations/read-only-conversation')
  expect(onStart).not.toHaveBeenCalled()
})

it.each([
  [{ opens_at: '2099-01-01T00:00:00Z' }, '尚未開放'],
  [{ closes_at: '2000-01-01T00:00:00Z' }, '活動已截止，無法開始新的對話。'],
] as const)('prevents starting an unavailable activity from its topic deep link', async (schedule, reason) => {
  const item = activity('合成題目', { id: 'act', ...schedule })
  mockMe(makeMe({ student: true }))
  server.use(http.get('/api/catalog', () => HttpResponse.json({
    activities: [item], topics: [{
      id: item.topics[0]!.topic_id, title: item.topics[0]!.title, description: '', book_count: 0, practice_count: 0, is_active: true,
      title_pending: false, pending_questions: [], guiding_questions: ['合成引導問題？'],
    }],
  })))
  renderApp(null, { route: `/topics/${encodeURIComponent(item.topics[0]!.topic_id)}?activity=act` })
  expect((await screen.findAllByText(reason)).length).toBeGreaterThan(0)
  expect(screen.getByRole('link', { name: '返回活動列表' })).toHaveAttribute('href', '/classrooms/room/activities')
  expect(screen.queryByRole('button', { name: '開始討論' })).not.toBeInTheDocument()
})

it('shows matching rounds without stages and supports local IME search', async () => {
  const item = activity('勇氣是什麼？')
  item.topics[0]!.conversation_id = 'c1'
  item.topics[0]!.conversation_status = 'active'
  server.use(http.get('/api/conversations', () => HttpResponse.json({
    items: [makeConversation({ id: 'c1', activity_id: item.id, topic_id: item.topics[0]!.topic_id })], next_cursor: null,
  })))
  setup([item, activity('自由是什麼？')])
  await screen.findByText(/^第 \d+ 回合$/)
  expect(screen.queryByRole('list', { name: '追問階段' })).not.toBeInTheDocument()
  const input = screen.getByRole('searchbox')
  input.focus()
  fireEvent.compositionStart(input)
  fireEvent.input(input, { target: { value: 'ㄗˋ' }, isComposing: true })
  expect(screen.getByRole('heading', { name: '勇氣是什麼？' })).toBeInTheDocument()
  fireEvent.input(input, { target: { value: '自由' }, isComposing: true })
  fireEvent.compositionEnd(input, { data: '自由' })
  expect(input).toHaveFocus()
  expect(screen.queryByRole('heading', { name: '勇氣是什麼？' })).not.toBeInTheDocument()
  expect(screen.getByRole('heading', { name: '自由是什麼？' })).toBeInTheDocument()
})

it('retries a failed catalog and keeps the unavailable classroom generic', async () => {
  setup([])
  server.use(http.get('/api/catalog', () => apiError(500, 'internal')))
  expect(await screen.findByRole('alert')).toHaveTextContent('系統發生錯誤')
  server.use(http.get('/api/catalog', () => HttpResponse.json({ activities: [], topics: [] })))
  await userEvent.click(screen.getByRole('button', { name: '重試' }))
  expect(await screen.findByText('目前無法查看這間教室的可選活動。')).toBeInTheDocument()
})

it('renders a skeleton while catalog authorization and data are pending', async () => {
  let release = () => {}
  const pending = new Promise<void>((resolve) => { release = resolve })
  mockMe(makeMe({ student: true }))
  server.use(http.get('/api/catalog', async () => {
    await pending
    return HttpResponse.json({ activities: [], topics: [] })
  }))
  renderApp(null, { route: '/classrooms/room/activities' })
  await screen.findByRole('heading', { level: 1, name: '教室活動' })
  expect(await screen.findByText('載入中…')).toBeInTheDocument()
  release()
  expect(await screen.findByText('目前無法查看這間教室的可選活動。')).toBeInTheDocument()
})

it('starts one conversation per pending action and opens the returned conversation', async () => {
  const item = activity('開始這個討論')
  setup([item])
  let release = () => {}
  const pending = new Promise<void>((resolve) => { release = resolve })
  const posts: unknown[] = []
  server.use(
    http.post('/api/conversations', async ({ request }) => {
      posts.push(await request.json())
      await pending
      return HttpResponse.json(makeConversation({ id: 'c1', activity_id: item.id }), { status: 201 })
    }),
    http.get('/api/conversations/c1', () => HttpResponse.json(makeDetail({ title: item.title }))),
  )
  await userEvent.dblClick(await screen.findByRole('button', { name: /開始討論：開始這個討論/ }))
  await waitFor(() => expect(posts).toEqual([{ activity_id: item.id, topic_id: item.topics[0]!.topic_id }]))
  expect(screen.getByRole('button', { name: '建立中…' })).toBeDisabled()
  release()
  expect(await screen.findByRole('link', { name: /返回我的對話/ })).toBeInTheDocument()
  expect(posts).toHaveLength(1)
})

it.each([
  ['en', 'Classroom activities', 'In progress', 'Ended'],
  ['es', 'Actividades del aula', 'En curso', 'Finalizadas'],
] as const)('localizes the directory and supports a long title in %s', async (lang, heading, open, ended) => {
  const title = 'Responsabilidad '.repeat(8).trim()
  mockMe(makeMe({ student: true }, { language: lang }))
  server.use(http.get('/api/catalog', ({ request }) => {
    expect(new URL(request.url).searchParams.get('language')).toBe(lang)
    return HttpResponse.json({ activities: [activity(title)], topics: [] })
  }))
  renderApp(null, { route: '/classrooms/room/activities', lang })
  expect(await screen.findByRole('heading', { level: 1, name: heading })).toBeInTheDocument()
  expect(await screen.findByRole('heading', { level: 2, name: title })).toBeInTheDocument()
  expect(screen.getByRole('tab', { name: new RegExp(`^${open}`) })).toHaveAttribute('aria-selected', 'true')
  expect(screen.getByRole('tab', { name: new RegExp(`^${ended}`) })).toBeInTheDocument()
})
