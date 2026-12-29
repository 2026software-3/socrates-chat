import { act, fireEvent, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { Route, Routes } from 'react-router'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { LangSwitcher } from '@/components/lang-switcher'
import { TopicDetailPage } from '@/features/student/topic-detail-page'
import { makeConversation } from '@/features/chat/test-data'
import { api } from '@/lib/api'
import type { Available, StudentActivity, StudentBook, StudentCatalogTopic } from '@/lib/types'
import { apiError, makeMe, mockMe, renderApp } from '@/test/render'
import { server } from '@/test/server'

const topic = (over: Partial<StudentCatalogTopic> = {}): StudentCatalogTopic => ({
  book_count: 0,
  practice_count: 0,
  id: 'top-1',
  title: 'Trolley problem',
  description: '',
  is_active: true,
  title_pending: false,
  pending_questions: [],
  guiding_questions: ['Who is responsible?', 'Does intent matter?'],
  ...over,
})

const makeActivity = (over: Partial<StudentActivity> = {}): StudentActivity => ({
  id: 'act-1',
  title: '倫理學第一次討論',
  title_pending: false,
  description: '請閱讀參考資料後，選擇一個立場並說明你的理由。',
  description_pending: false,
  topic_ids: ['top-1'],
  opens_at: '2026-11-01T08:00:00Z',
  closes_at: '2099-11-30T23:59:00Z',
  classroom_id: 'room-a',
  classroom_name: '哲學概論 A 班',
  publisher_name: '林老師',
  status: 'published',
  is_archived: false,
  created_at: '2026-11-01T00:00:00Z',
  completed: false,
  topics: [
    {
      topic_id: 'top-1',
      title: 'Trolley problem',
      conversation_id: null,
      conversation_status: null,
      summary_ready: false,
      title_pending: false,
    },
  ],
  ...over,
})

const makeBook = (over: Partial<StudentBook> = {}): StudentBook => ({
  id: 'book-1',
  title: '正義：一場思辨之旅',
  authors: 'Michael J. Sandel',
  isbn: '9789862413012',
  source_url: 'https://example.test/justice',
  description: '透過電車難題與日常案例探討功利主義與義務論。',
  recommendation_note: '建議先看第一章電車難題的兩種直覺反應。',
  ...over,
})

function mockCatalog(topics: StudentCatalogTopic[], activities: Available['activities'] = [], books: StudentBook[] = []) {
  server.use(
    http.get('/api/catalog', () => HttpResponse.json({ activities, topics })),
    http.get('/api/catalog/activities/:activityId/topics/:topicId/books', () => HttpResponse.json(books)),
  )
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
    expect(within(items[0]!).queryByRole('button', { name: '注意' })).toBeNull()
    await userEvent.click(within(items[1]!).getByRole('button', { name: '注意' }))
    expect((await screen.findAllByText(/翻譯尚待完成/)).length).toBeGreaterThan(0)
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
    mockCatalog([topic()], [makeActivity()])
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

  it('shows R02 classroom activity header, path, status chip, topic title, metadata, description, and back link', async () => {
    mockCatalog([topic()], [makeActivity()])
    renderDetail('/topics/top-1?activity=act-1')

    expect(await screen.findByRole('heading', { level: 1, name: '倫理學第一次討論' })).toBeInTheDocument()
    expect(screen.getByRole('heading', { level: 2, name: 'Trolley problem' })).toBeInTheDocument()
    expect(screen.getByText('討論題目')).toBeInTheDocument()
    expect(screen.getAllByText('活動詳細')).toHaveLength(1)
    expect(screen.getByText('哲學概論 A 班')).toBeInTheDocument()
    expect(screen.getByText('進行中')).toBeInTheDocument()
    expect(screen.getByText('發布人：林老師')).toBeInTheDocument()
    expect(screen.getByText(/發布時間/)).toBeInTheDocument()
    expect(screen.getByText(/截止時間/)).toBeInTheDocument()
    expect(screen.getByText('請閱讀參考資料後，選擇一個立場並說明你的理由。')).toBeInTheDocument()
    expect(screen.getByRole('link', { name: /返回活動列表/ })).toHaveAttribute('href', '/classrooms/room-a/activities')
  })

  it('hides publisher item when publisher_name is null', async () => {
    mockCatalog([topic()], [makeActivity({ publisher_name: null })])
    renderDetail('/topics/top-1?activity=act-1')

    expect(await screen.findByRole('heading', { level: 2, name: 'Trolley problem' })).toBeInTheDocument()
    expect(screen.queryByText(/發布人/)).toBeNull()
  })

  it('shows teacher recommended books for an activity topic and filters unsafe URLs', async () => {
    mockCatalog(
      [topic()],
      [makeActivity()],
      [
        makeBook(),
        makeBook({
          id: 'book-2',
          title: '不安全連結書籍',
          authors: null,
          isbn: null,
          source_url: 'javascript:alert(1)',
          description: null,
          recommendation_note: null,
        }),
      ],
    )
    renderDetail('/topics/top-1?activity=act-1')

    const booksRegion = await screen.findByRole('region', { name: '教師推薦書籍' })
    expect(await within(booksRegion).findByText('正義：一場思辨之旅')).toBeInTheDocument()
    expect(within(booksRegion).getByText(/Michael J\. Sandel/)).toBeInTheDocument()
    expect(within(booksRegion).getByText(/9789862413012/)).toBeInTheDocument()
    expect(within(booksRegion).getByText('透過電車難題與日常案例探討功利主義與義務論。')).toBeInTheDocument()
    expect(within(booksRegion).getByText(/建議先看第一章電車難題的兩種直覺反應。/)).toBeInTheDocument()
    const link = within(booksRegion).getByRole('link', { name: '查看書籍來源' })
    expect(link).toHaveAttribute('href', 'https://example.test/justice')

    expect(within(booksRegion).getByText('不安全連結書籍')).toBeInTheDocument()
    expect(within(booksRegion).getAllByRole('link', { name: '查看書籍來源' })).toHaveLength(1)
  })

  it('每本推薦書都有小書封：有 ISBN 時取該版本的封面，沒有 ISBN 或載入失敗時顯示預設書封', async () => {
    mockCatalog(
      [topic()],
      [makeActivity()],
      [makeBook({ isbn: '978-986-241-301-2' }), makeBook({ id: 'book-2', title: '沒有 ISBN 的書', isbn: null })],
    )
    renderDetail('/topics/top-1?activity=act-1')

    const booksRegion = await screen.findByRole('region', { name: '教師推薦書籍' })
    const [withIsbn, withoutIsbn] = await within(booksRegion).findAllByRole('listitem')
    const cover = (item: HTMLElement) => item.querySelector('[data-vedute-book-cover]')
    const image = withIsbn!.querySelector('img')!
    expect(image).toHaveAttribute('src', 'https://covers.openlibrary.org/b/isbn/9789862413012-M.jpg?default=false')
    expect(image).toHaveAttribute('referrerpolicy', 'no-referrer')
    expect(cover(withIsbn!)).toHaveAttribute('data-size', 'sm')
    expect(cover(withoutIsbn!)).toHaveAttribute('data-placeholder', 'true')

    fireEvent.error(image)
    expect(cover(withIsbn!)).toHaveAttribute('data-placeholder', 'true')
    expect(within(withIsbn!).getByText('正義：一場思辨之旅')).toBeInTheDocument()
  })

  it('omits teacher recommended books when empty or when viewing from personal topic bank', async () => {
    let bookRequests = 0
    server.use(
      http.get('/api/catalog', () => HttpResponse.json({ activities: [makeActivity()], topics: [topic()] })),
      http.get('/api/catalog/activities/:activityId/topics/:topicId/books', () => {
        bookRequests++
        return HttpResponse.json([])
      }),
    )

    const view = renderDetail('/topics/top-1?activity=act-1')
    await screen.findByRole('heading', { level: 2, name: 'Trolley problem' })
    await waitFor(() => {
      expect(bookRequests).toBe(1)
      expect(screen.queryByRole('region', { name: '教師推薦書籍' })).not.toBeInTheDocument()
    })
    view.unmount()

    renderDetail('/topics/top-1')
    await screen.findByRole('heading', { level: 1, name: 'Trolley problem' })
    expect(bookRequests).toBe(1)
    expect(screen.queryByRole('region', { name: '教師推薦書籍' })).not.toBeInTheDocument()
  })

  it('shows a retryable error inside recommended books without blocking discussion start', async () => {
    let attempts = 0
    server.use(
      http.get('/api/catalog', () => HttpResponse.json({ activities: [makeActivity()], topics: [topic()] })),
      http.get('/api/catalog/activities/:activityId/topics/:topicId/books', () => {
        attempts++
        return attempts === 1 ? apiError(500, 'internal') : HttpResponse.json([makeBook()])
      }),
    )

    renderDetail('/topics/top-1?activity=act-1')
    const booksRegion = await screen.findByRole('region', { name: '教師推薦書籍' })
    expect(await within(booksRegion).findByText('系統發生錯誤，請稍後再試。')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: '開始討論' })).toBeEnabled()

    await userEvent.click(within(booksRegion).getByRole('button', { name: '重試' }))
    expect(await within(booksRegion).findByText('正義：一場思辨之旅')).toBeInTheDocument()
  })

  it('hides start button when activity is closed and student has no conversation yet', async () => {
    mockCatalog([topic()], [makeActivity({ status: 'closed' })])
    renderDetail('/topics/top-1?activity=act-1')

    expect(await screen.findByRole('heading', { level: 2, name: 'Trolley problem' })).toBeInTheDocument()
    expect(screen.getByText('已結束')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: '開始討論' })).not.toBeInTheDocument()
  })

  it('shows 查看我的對話 when activity is closed and student already has a conversation', async () => {
    mockCatalog(
      [topic()],
      [
        makeActivity({
          status: 'closed',
          topics: [
            {
              topic_id: 'top-1',
              title: 'Trolley problem',
              conversation_id: 'c9',
              conversation_status: 'ended',
              summary_ready: true,
              title_pending: false,
            },
          ],
        }),
      ],
    )
    renderDetail('/topics/top-1?activity=act-1')

    expect(await screen.findByRole('heading', { level: 2, name: 'Trolley problem' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: /查看總結/ })).toHaveTextContent('查看我的對話')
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

  it('opens from the classroom activity directory and returns to the same classroom', async () => {
    mockCatalog([topic()], [makeActivity()])
    mockMe(makeMe({ student: true }))
    renderApp(null, { route: '/classrooms/room-a/activities' })
    const link = await screen.findByRole('link', { name: '倫理學第一次討論' })
    expect(link).toHaveAttribute('href', '/topics/top-1?activity=act-1')
    await userEvent.click(link)
    expect(await screen.findByRole('heading', { level: 1, name: '倫理學第一次討論' })).toBeInTheDocument()
    expect(screen.getByRole('heading', { level: 2, name: 'Trolley problem' })).toBeInTheDocument()
    expect(screen.getByRole('link', { name: '返回活動列表' })).toHaveAttribute('href', '/classrooms/room-a/activities')
  })

  it('does not start a discussion for an activity the student cannot access', async () => {
    mockCatalog([topic()])
    renderDetail('/topics/top-1?activity=unknown')
    expect(await screen.findByRole('button', { name: '目前無法查看這間教室的可選活動。' })).toBeDisabled()
    expect(screen.queryByRole('button', { name: '開始討論' })).not.toBeInTheDocument()
  })

  it('offers to continue instead of starting again when this activity topic already has a conversation', async () => {
    mockCatalog(
      [topic()],
      [
        makeActivity({
          topics: [{ topic_id: 'top-1', title: 'Trolley problem', conversation_id: 'c9', conversation_status: 'active', summary_ready: false, title_pending: false }],
        }),
      ],
    )
    renderDetail('/topics/top-1?activity=act-1')
    await screen.findByRole('heading', { level: 2, name: 'Trolley problem' })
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
    const activity = makeActivity({
      closes_at: deadline.toISOString(),
      topics: [{
        topic_id: 'top-1', title: 'Trolley problem', title_pending: false,
        conversation_id: status ? 'c1' : null, conversation_status: status ?? null, summary_ready: status === 'ended',
      }],
    })
    mockCatalog([topic()], [activity])
    vi.setSystemTime(initiallyOpen)
    return renderDetail('/topics/top-1?activity=act-1')
  }

  // 推薦書籍載入中也有一個 role="status"，等它結束，截止公告才會是畫面上唯一的 status。
  async function findStartAfterBooksLoad() {
    const start = await screen.findByRole('button', { name: '開始討論' })
    await waitFor(() => expect(screen.queryByText('正在載入推薦書籍')).not.toBeInTheDocument())
    return start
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

  it('removes starting and announces the deadline while the topic stays open', async () => {
    const post = vi.spyOn(api, 'post')
    const setTimer = vi.spyOn(window, 'setTimeout')
    openTopic()
    const start = await findStartAfterBooksLoad()
    await waitFor(() => expect(setTimer).toHaveBeenCalledWith(expect.any(Function), timeToDeadline))
    const scheduled = setTimer.mock.calls.find(([, delay]) => delay === timeToDeadline)

    vi.setSystemTime(deadline.getTime() - 1)
    expect(start).toBeEnabled()
    vi.setSystemTime(deadline)
    act(scheduled![0] as () => void)
    expect(screen.queryByRole('button', { name: '開始討論' })).not.toBeInTheDocument()
    expect(screen.getByText('已結束')).toBeInTheDocument()
    expect(screen.getByRole('status')).toHaveTextContent('活動已截止，無法開始新的對話。')
    expect(post).not.toHaveBeenCalled()
  })

  it('explains a deadline reached at click time before the scheduled UI update', async () => {
    const post = vi.spyOn(api, 'post')
    openTopic()
    const start = await findStartAfterBooksLoad()

    // 設定系統時鐘不執行計時器，模擬背景分頁或事件競態。
    vi.setSystemTime(deadline)
    expect(start).toBeEnabled()
    fireEvent.click(start)

    expect(screen.queryByRole('button', { name: '開始討論' })).not.toBeInTheDocument()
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
    fireEvent.click(await findStartAfterBooksLoad())

    expect(await screen.findByText('已結束')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: '開始討論' })).not.toBeInTheDocument()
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
    const action = await waitFor(() => {
      fireEvent.focus(window)
      return screen.getByText('查看我的對話')
    })
    expect(screen.queryByRole('button', { name: '開始討論' })).not.toBeInTheDocument()
    fireEvent.click(action)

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
    const handle = setTimer.mock.results[deadlineTimer]!.value
    expect(clearTimer).not.toHaveBeenCalledWith(handle)
    detail.unmount()
    expect(clearTimer).toHaveBeenCalledWith(handle)
  })
})
