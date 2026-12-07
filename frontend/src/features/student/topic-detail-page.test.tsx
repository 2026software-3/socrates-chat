import { act, fireEvent, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { Route, Routes } from 'react-router'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { LangSwitcher } from '@/components/lang-switcher'
import { TopicDetailPage } from '@/features/student/topic-detail-page'
import { makeConversation } from '@/features/chat/test-data'
import { api } from '@/lib/api'
import type { Available, StudentActivity, Topic } from '@/lib/types'
import { apiError, makeMe, mockMe, renderApp } from '@/test/render'
import { server } from '@/test/server'

const topic = (over: Partial<Topic> = {}): Topic => ({
  id: 'top-1',
  title: 'Trolley problem',
  description: '',
  is_active: true,
  title_pending: false,
  pending_questions: [],
  guiding_questions: ['Who is responsible?', 'Does intent matter?'],
  ...over,
})

function mockCatalog(topics: Topic[], activities: Available['activities'] = []) {
  server.use(http.get('/api/catalog', () => HttpResponse.json({ activities, topics })))
}

function renderDetail(route = '/topics/top-1') {
  mockMe(makeMe({ student: true }))
  return renderApp(
    <Routes>
      <Route path="/topics/:topicId" element={<TopicDetailPage />} />
      <Route path="/conversations/:id" element={<p>chat page</p>} />
    </Routes>,
    { route },
  )
}

describe('student topic detail page', () => {
  it('shows the title, guiding questions and a start button', async () => {
    mockCatalog([topic()])
    renderDetail()
    expect(await screen.findByRole('heading', { level: 1, name: 'Trolley problem' })).toBeInTheDocument()
    const section = screen.getByRole('region', { name: '引導問題' })
    const items = within(section).getAllByRole('listitem')
    expect(items.map((li) => li.textContent)).toEqual(['Who is responsible?', 'Does intent matter?'])
    expect(screen.getByRole('button', { name: '開始討論' })).toBeEnabled()
  })

  it('loads the English title and ordered questions when the student switches language', async () => {
    const me = makeMe({ student: true })
    mockMe(me)
    server.use(
      http.patch('/api/me', () => HttpResponse.json({ ...me, language: 'en' })),
      http.get('/api/catalog', ({ request }) => {
        const english = new URL(request.url).searchParams.get('language') === 'en'
        return HttpResponse.json({ activities: [], topics: [topic(english ? {
          title: 'A choice', guiding_questions: ['Who decides?', 'Why?'],
        } : { title: '選擇', guiding_questions: ['誰決定？', '為什麼？'] })] })
      }),
    )
    renderApp(<><LangSwitcher /><Routes><Route path="/topics/:topicId" element={<TopicDetailPage />} /></Routes></>, { route: '/topics/top-1' })
    await screen.findByRole('heading', { name: '選擇' })
    await userEvent.selectOptions(screen.getByRole('combobox'), 'en')
    await screen.findByRole('heading', { name: 'A choice' })
    expect(screen.getAllByRole('listitem').map((item) => item.textContent)).toEqual(['Who decides?', 'Why?'])
  })

  it('marks only the guiding question awaiting translation', async () => {
    mockCatalog([{ ...topic({ guiding_questions: ['Who is responsible?', '意圖重要嗎？'] }), pending_questions: [1] }])
    renderDetail()
    const items = await screen.findAllByRole('listitem')
    expect(within(items[0]).queryByRole('button', { name: '注意' })).toBeNull()
    fireEvent.click(within(items[1]).getByRole('button', { name: '注意' }))
    expect(await screen.findByRole('tooltip')).toHaveTextContent('翻譯尚待完成')
  })

  it('hides the guiding questions block when the topic has none', async () => {
    mockCatalog([topic({ guiding_questions: [] })])
    renderDetail()
    await screen.findByRole('heading', { level: 1, name: 'Trolley problem' })
    expect(screen.queryByRole('region', { name: '引導問題' })).not.toBeInTheDocument()
    expect(screen.queryByText('引導問題')).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: '開始討論' })).toBeInTheDocument()
  })

  it('does not show the deprecated topic content', async () => {
    mockCatalog([topic({ description: 'Old content' })])
    renderDetail()
    await screen.findByRole('heading', { level: 1, name: 'Trolley problem' })
    expect(screen.queryByText('Old content')).not.toBeInTheDocument()
  })

  it('starts a practice conversation from the topic bank and opens it', async () => {
    mockCatalog([topic()])
    let body: unknown
    server.use(
      http.post('/api/conversations', async ({ request }) => {
        body = await request.json()
        return HttpResponse.json(makeConversation({ id: 'c1' }), { status: 201 })
      }),
    )
    renderDetail()
    await userEvent.click(await screen.findByRole('button', { name: '開始討論' }))
    expect(await screen.findByText('chat page')).toBeInTheDocument()
    expect(body).toEqual({ topic_id: 'top-1' })
  })

  it('starts within the activity when opened from an activity topic', async () => {
    mockCatalog([topic()])
    let body: unknown
    server.use(
      http.post('/api/conversations', async ({ request }) => {
        body = await request.json()
        return HttpResponse.json(makeConversation({ id: 'c1' }), { status: 201 })
      }),
    )
    renderDetail('/topics/top-1?activity=act-1')
    await userEvent.click(await screen.findByRole('button', { name: '開始討論' }))
    await screen.findByText('chat page')
    expect(body).toEqual({ activity_id: 'act-1', topic_id: 'top-1' })
  })

  it('shows a not-found message for an unknown topic', async () => {
    mockCatalog([topic()])
    renderDetail('/topics/missing')
    expect(await screen.findByText('找不到這個題目，它可能已被停用。')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: '開始討論' })).not.toBeInTheDocument()
  })

  it('shows a start error inline and keeps the page', async () => {
    mockCatalog([topic()])
    server.use(http.post('/api/conversations', () => apiError(500, 'internal')))
    renderDetail()
    await userEvent.click(await screen.findByRole('button', { name: '開始討論' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('系統發生錯誤，請稍後再試。')
    expect(screen.getByRole('button', { name: '開始討論' })).toBeEnabled()
  })

  it('is reachable from the personal practice directory', async () => {
    mockCatalog([topic()])
    mockMe(makeMe({ student: true }))
    renderApp(null, { route: '/practice' })
    const bank = await screen.findByRole('list', { name: '個人練習' })
    await userEvent.click(within(bank).getByRole('link', { name: 'Trolley problem' }))
    expect(await screen.findByRole('heading', { level: 1, name: 'Trolley problem' })).toBeInTheDocument()
    expect(screen.getByRole('region', { name: '引導問題' })).toBeInTheDocument()
  })

  it('is reachable from an activity topic row, keeping the activity', async () => {
    mockCatalog([topic()], [
      {
        id: 'act-1', title: 'Activity One', title_pending: false, description: '', description_pending: false, topic_ids: ['top-1'], opens_at: null, closes_at: null,
        classroom_id: 'room-a', classroom_name: '合成 A 班', status: 'published', is_archived: false,
        created_at: '2026-01-01T00:00:00Z', completed: false,
        topics: [{ topic_id: 'top-1', title: 'Trolley problem', conversation_id: null, conversation_status: null, summary_ready: false, title_pending: false }],
      },
    ])
    mockMe(makeMe({ student: true }))
    renderApp(null, { route: '/classrooms/room-a/activities' })
    const link = await screen.findByRole('link', { name: 'Activity One' })
    expect(link).toHaveAttribute('href', '/topics/top-1?activity=act-1&from=classroom')
    await userEvent.click(link)
    expect(await screen.findByRole('heading', { level: 1, name: 'Trolley problem' })).toBeInTheDocument()
    expect(screen.getByRole('link', { name: '返回教室活動' })).toHaveAttribute('href', '/classrooms/room-a/activities')
  })

  it('offers to continue instead of starting again when this activity topic already has a conversation', async () => {
    mockCatalog([topic()], [
      {
        id: 'act-1', title: 'Activity One', title_pending: false, description: '', description_pending: false, topic_ids: ['top-1'], opens_at: null, closes_at: null,
        classroom_id: 'room-a', classroom_name: '合成 A 班', status: 'published', is_archived: false,
        created_at: '2026-01-01T00:00:00Z', completed: false,
        topics: [{ topic_id: 'top-1', title: 'Trolley problem', conversation_id: 'c9', conversation_status: 'active', summary_ready: false, title_pending: false }],
      },
    ])
    renderDetail('/topics/top-1?activity=act-1')
    await screen.findByRole('heading', { level: 1, name: 'Trolley problem' })
    expect(screen.queryByRole('button', { name: '開始討論' })).not.toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: /Trolley problem/ }))
    expect(await screen.findByText('chat page')).toBeInTheDocument()
  })
})

describe('S02 activity deadline on the topic detail page', () => {
  const initiallyOpen = new Date('2026-11-02T01:00:00Z')
  const deadline = new Date('2026-11-02T01:01:00Z')
  const timeToDeadline = deadline.getTime() - initiallyOpen.getTime()

  function openTopic(status?: 'active' | 'ended') {
    const activity: StudentActivity = {
      id: 'act-1', title: '合成活動', title_pending: false, description: '', description_pending: false,
      topic_ids: ['top-1'], opens_at: null, closes_at: deadline.toISOString(),
      classroom_id: 'room-a', classroom_name: '合成 A 班', status: 'published', is_archived: false,
      created_at: '2026-01-01T00:00:00Z', completed: false,
      topics: [{
        topic_id: 'top-1', title: 'Trolley problem', title_pending: false,
        conversation_id: status ? 'c1' : null, conversation_status: status ?? null, summary_ready: status === 'ended',
      }],
    }
    mockCatalog([topic()], [activity])
    vi.setSystemTime(initiallyOpen)
    return renderDetail('/topics/top-1?activity=act-1&from=classroom')
  }

  afterEach(() => {
    vi.restoreAllMocks()
    vi.useRealTimers()
  })

  it('can start a discussion in the selected activity before its deadline', async () => {
    let body: unknown
    server.use(http.post('/api/conversations', async ({ request }) => {
      body = await request.json()
      return HttpResponse.json(makeConversation({ id: 'c1' }), { status: 201 })
    }))
    openTopic()

    await userEvent.click(await screen.findByRole('button', { name: '開始討論' }))
    expect(await screen.findByText('chat page')).toBeInTheDocument()
    expect(body).toEqual({ activity_id: 'act-1', topic_id: 'top-1' })
  })

  it('disables starting and announces the deadline while the topic stays open', async () => {
    const post = vi.spyOn(api, 'post')
    const setTimer = vi.spyOn(window, 'setTimeout')
    openTopic()
    const start = await screen.findByRole('button', { name: '開始討論' })
    await waitFor(() => expect(setTimer).toHaveBeenCalledWith(expect.any(Function), timeToDeadline))
    const scheduled = setTimer.mock.calls.find(([, delay]) => delay === timeToDeadline)

    vi.setSystemTime(deadline.getTime() - 1)
    expect(start).toBeEnabled()
    vi.setSystemTime(deadline)
    act(scheduled![0] as () => void)
    const ended = screen.getByRole('button', { name: '已結束' })
    expect(ended).toBeDisabled()
    expect(screen.getByRole('status')).toHaveTextContent('活動已截止，無法開始新的對話。')
    fireEvent.click(ended)
    expect(post).not.toHaveBeenCalled()
  })

  it('explains a deadline reached at click time before the scheduled UI update', async () => {
    const post = vi.spyOn(api, 'post')
    openTopic()
    const start = await screen.findByRole('button', { name: '開始討論' })

    // 設定系統時鐘不執行計時器，模擬背景分頁或事件競態。
    vi.setSystemTime(deadline)
    expect(start).toBeEnabled()
    fireEvent.click(start)

    expect(screen.getByRole('button', { name: '已結束' })).toBeDisabled()
    expect(screen.getByRole('status')).toHaveTextContent('活動已截止，無法開始新的對話。')
    expect(post).not.toHaveBeenCalled()
  })

  it('shows the deadline if the server rejects a request made just before it', async () => {
    const post = vi.spyOn(api, 'post')
    server.use(http.post('/api/conversations', () => {
      vi.setSystemTime(deadline)
      return apiError(400, 'invalid_conversation_source')
    }))
    openTopic()
    fireEvent.click(await screen.findByRole('button', { name: '開始討論' }))

    expect(await screen.findByRole('button', { name: '已結束' })).toBeDisabled()
    expect(screen.getByRole('status')).toHaveTextContent('活動已截止，無法開始新的對話。')
    expect(post).toHaveBeenCalledTimes(1)
  })

  it.each([
    ['active', '繼續：Trolley problem'],
    ['ended', '查看總結：Trolley problem'],
  ] as const)('keeps the %s conversation action after the activity deadline', async (status, label) => {
    const post = vi.spyOn(api, 'post')
    openTopic(status)
    await screen.findByRole('button', { name: label })

    vi.setSystemTime(deadline)
    fireEvent.focus(window)
    expect(screen.queryByRole('button', { name: '開始討論' })).not.toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: label }))

    expect(await screen.findByText('chat page')).toBeInTheDocument()
    expect(post).not.toHaveBeenCalled()
  })

  it('clears the activity timer when leaving the topic detail page', async () => {
    const setTimer = vi.spyOn(window, 'setTimeout')
    const clearTimer = vi.spyOn(window, 'clearTimeout')
    const detail = openTopic()
    await screen.findByRole('button', { name: '開始討論' })
    await waitFor(() => expect(setTimer).toHaveBeenCalledWith(expect.any(Function), timeToDeadline))

    const deadlineTimer = setTimer.mock.calls.findIndex(([, delay]) => delay === timeToDeadline)
    const handle = setTimer.mock.results[deadlineTimer].value
    expect(clearTimer).not.toHaveBeenCalledWith(handle)
    detail.unmount()
    expect(clearTimer).toHaveBeenCalledWith(handle)
  })
})
