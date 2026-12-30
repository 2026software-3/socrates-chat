import { screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { describe, expect, it } from 'vitest'
import { TopicsPage } from '@/features/admin/topics-page'
import type { Topic } from '@/lib/types'
import { apiError, makeMe, mockMe, renderApp } from '@/test/render'
import { server } from '@/test/server'

const topic = (id: string, over: Partial<Topic> = {}): Topic => ({
  id,
  title: `Topic ${id}`,
  description: '',
  guiding_questions: [],
  is_active: true,
  title_pending: false,
  pending_questions: [],
  ...over,
})

function mockTopics(initial: Topic[]) {
  const topics = [...initial]
  const calls: { method: string; url: string; body: unknown }[] = []
  const reads: string[] = []
  server.use(
    http.get('/api/topics', ({ request }) => {
      reads.push(new URL(request.url).search)
      return HttpResponse.json(topics)
    }),
    http.post('/api/topics', async ({ request }) => {
      const body = (await request.json()) as Partial<Topic>
      calls.push({ method: 'POST', url: '/api/topics', body })
      const created = topic(`n${topics.length + 1}`, { title: body.title, guiding_questions: body.guiding_questions ?? [] })
      topics.push(created)
      return HttpResponse.json(created, { status: 201 })
    }),
    http.patch('/api/topics/:id', async ({ request, params }) => {
      const body = (await request.json()) as Partial<Topic>
      calls.push({ method: 'PATCH', url: `/api/topics/${String(params.id)}`, body })
      const i = topics.findIndex((x) => x.id === params.id)
      const current = topics[i]
      if (!current) return apiError(404, 'not_found')
      topics[i] = { ...current, ...body }
      return HttpResponse.json(topics[i])
    }),
  )
  return { calls, reads }
}

function render() {
  mockMe(makeMe({ admin: true }))
  return renderApp(<TopicsPage />)
}

async function selectStatus(name: string) {
  const status = screen.queryByRole('combobox', { name: '題目狀態' })
  expect(status).toBeInTheDocument()
  status?.focus()
  await userEvent.keyboard('{ArrowDown}')
  const option = await screen.findByRole('option', { name })
  option.focus()
  await userEvent.keyboard('{Enter}')
}

const numberedTopics = (count: number) => Array.from({ length: count }, (_, i) => topic(String(i + 1)))

describe('E41 Vedute topic list', () => {
  it('renders topic directory rows with a ΖΗΤ. stamp and the actual topic status', async () => {
    mockTopics([topic('1'), topic('2', { is_active: false })])
    render()
    const active = await screen.findByText('Topic 1')
    const inactive = screen.getByText('Topic 2')
    for (const [title, tone, label] of [
      [active, 'topic', '啟用'],
      [inactive, 'inactive', '已停用'],
    ] as const) {
      const row = title.closest<HTMLElement>('[data-vedute-directory-row]')
      expect(row).toHaveAttribute('data-variant', 'topic')
      expect(row).toHaveAttribute('data-tone', tone)
      expect(row?.querySelector('[data-vedute-stamp]')).toHaveTextContent('ΖΗΤ.')
      expect(within(row!).getByText(label)).toHaveClass('vedute-status-chip')
    }
  })

  it('offers named icon actions and retains the book list and dimensions entries in the more menu', async () => {
    mockTopics([topic('1'), topic('2', { is_active: false })])
    server.use(http.get('/api/topics/1/books', () => HttpResponse.json([])))
    render()
    await screen.findByText('Topic 1')
    for (const name of ['編輯「Topic 1」', '停用「Topic 1」', '啟用「Topic 2」', '「Topic 1」的更多操作']) {
      const button = screen.getByRole('button', { name })
      expect(button).toHaveAttribute('data-vedute-variant', 'icon')
      expect(button).toHaveTextContent(/^$/)
      expect(button.querySelector('svg')).toBeInTheDocument()
    }
    const more = screen.getByRole('button', { name: '「Topic 1」的更多操作' })
    await userEvent.click(more)
    expect(screen.getByRole('menuitem', { name: '雷達維度' })).toBeInTheDocument()
    await userEvent.click(screen.getByRole('menuitem', { name: '預設書單' }))
    expect(await screen.findByRole('dialog', { name: '「Topic 1」書單' })).toBeInTheDocument()
  })

  it('shows a Vedute skeleton region with a topic row placeholder on initial load', () => {
    mockTopics([])
    const { container } = render()
    expect(screen.getAllByRole('status').some((node) => /載入/.test(node.textContent ?? ''))).toBe(true)
    const busy = container.querySelector('[aria-busy="true"]')
    expect(busy).toBeInTheDocument()
    expect(busy?.querySelectorAll('.vedute-skeleton').length).toBeGreaterThanOrEqual(5)
  })

  it('uses a Vedute error alert for the initial read failure', async () => {
    server.use(http.get('/api/topics', () => apiError(500, 'internal')))
    render()
    const message = await screen.findByText('系統發生錯誤，請稍後再試。')
    expect(message.closest('[role="alert"]')).toHaveAttribute('data-kind', 'error')
    expect(screen.getByRole('button', { name: '重試' })).toBeEnabled()
  })

  it('combines the existing title and guiding-question search with state filters without re-fetching', async () => {
    const { reads } = mockTopics([
      topic('1', { title: 'Justice' }),
      topic('2', { title: 'Another topic', guiding_questions: ['Justice and fairness'], is_active: false }),
      topic('3', { title: 'Truth' }),
    ])
    render()
    await screen.findByText('Justice')
    await userEvent.type(screen.getByRole('searchbox', { name: '搜尋題目' }), ' JUSTICE ')
    await selectStatus('已停用')
    expect(screen.getByText('Another topic')).toBeInTheDocument()
    expect(screen.queryByText('Justice')).not.toBeInTheDocument()
    expect(screen.queryByText('Truth')).not.toBeInTheDocument()
    expect(screen.getByText('顯示 1 / 3 個題目')).toBeInTheDocument()
    await selectStatus('啟用中')
    expect(screen.getByText('Justice')).toBeInTheDocument()
    expect(screen.queryByText('Another topic')).not.toBeInTheDocument()
    await selectStatus('全部')
    expect(screen.getByText('Another topic')).toBeInTheDocument()
    expect(reads).toEqual([''])
  })

  it('pages the fetched array in groups of ten and returns to a valid page after searching', async () => {
    const { reads } = mockTopics([...numberedTopics(20), topic('21', { is_active: false })])
    render()
    await screen.findByText('Topic 1')
    expect(screen.queryByText('Topic 11')).not.toBeInTheDocument()
    const nav = within(screen.getByRole('navigation', { name: '題目分頁' }))
    expect(nav.getByRole('button', { name: '上一頁' })).toBeDisabled()
    expect(screen.getByText('共 21 個題目')).toBeInTheDocument()
    expect(screen.getByText('顯示第 1–10 筆')).toBeInTheDocument()
    await userEvent.click(nav.getByRole('button', { name: '第 3 頁' }))
    expect(nav.getByRole('button', { name: '第 3 頁' })).toHaveAttribute('aria-current', 'page')
    expect(nav.getByRole('button', { name: '下一頁' })).toBeDisabled()
    expect(screen.getByText('Topic 21')).toBeInTheDocument()
    expect(screen.queryByText('Topic 20')).not.toBeInTheDocument()
    await userEvent.type(screen.getByRole('searchbox', { name: '搜尋題目' }), 'Topic 20')
    expect(screen.getByText('Topic 20')).toBeInTheDocument()
    expect(screen.queryByText('Topic 21')).not.toBeInTheDocument()
    expect(screen.getByText('顯示 1 / 21 個題目')).toBeInTheDocument()
    await userEvent.clear(screen.getByRole('searchbox', { name: '搜尋題目' }))
    await userEvent.click(screen.getByRole('button', { name: '第 3 頁' }))
    await selectStatus('已停用')
    expect(screen.getByText('Topic 21')).toBeInTheDocument()
    expect(screen.queryByText('Topic 20')).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: '第 3 頁' })).not.toBeInTheDocument()
    expect(reads).toEqual([''])
  })

  it('keeps the state filter after a toggle and clamps a page that becomes empty', async () => {
    const { calls, reads } = mockTopics([...numberedTopics(11), topic('12', { is_active: false })])
    render()
    await screen.findByText('Topic 1')
    await selectStatus('啟用中')
    const nav = within(screen.getByRole('navigation', { name: '題目分頁' }))
    await userEvent.click(nav.getByRole('button', { name: '第 2 頁' }))
    await userEvent.click(screen.getByRole('button', { name: '停用「Topic 11」' }))
    const dialog = await screen.findByRole('alertdialog')
    await userEvent.click(within(dialog).getByRole('button', { name: '停用題目' }))
    await waitFor(() => expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument())
    expect(screen.getByRole('combobox', { name: '題目狀態' })).toHaveTextContent('啟用中')
    expect(screen.getByText('Topic 1')).toBeInTheDocument()
    expect(screen.queryByText('Topic 11')).not.toBeInTheDocument()
    expect(screen.queryByText('Topic 12')).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: '第 2 頁' })).not.toBeInTheDocument()
    expect(calls).toEqual([{ method: 'PATCH', url: '/api/topics/11', body: { is_active: false } }])
    expect(reads).toEqual([''])
  })
})

function toastText() {
  return [...document.querySelectorAll('.vedute-toast')].map((node) => node.textContent).join(' ')
}

async function openCreate() {
  await userEvent.click(screen.getByRole('button', { name: '+ 新增題目' }))
  return screen.findByRole('dialog', { name: '新增題目' })
}

describe('TopicsPage', () => {
  it('lists all topics including inactive ones, marking inactive ones', async () => {
    mockTopics([topic('1'), topic('2', { is_active: false })])
    render()
    const list = await screen.findByRole('list', { name: '題目清單' })
    const rows = within(list).getAllByRole('listitem')
    expect(rows).toHaveLength(2)
    expect(within(rows[0]!).getByText('啟用')).toBeInTheDocument()
    expect(within(rows[0]!).getByRole('button', { name: '停用「Topic 1」' })).toBeInTheDocument()
    expect(within(rows[1]!).getByText('已停用')).toBeInTheDocument()
    expect(within(rows[1]!).getByRole('button', { name: '啟用「Topic 2」' })).toBeInTheDocument()
    expect(screen.getByText('共 2 個題目')).toBeInTheDocument()
  })

  it('saves a manual English title without changing the source or other translations', async () => {
    const { calls } = mockTopics([topic('1', { translations: { en: { title: 'Before' }, es: { title: 'Antes' } } })])
    render()
    await userEvent.click(await screen.findByRole('button', { name: '編輯「Topic 1」' }))
    const field = screen.getByRole('textbox', { name: 'English — Topic 1' })
    await userEvent.clear(field)
    await userEvent.type(field, 'After')
    await userEvent.click(screen.getByRole('button', { name: '儲存' }))
    await waitFor(() => expect(calls[0]?.body).toEqual({ translations: { en: { title: 'After' } } }))
  })

  it('groups the edit form and keeps the explanations behind hint icons', async () => {
    mockTopics([topic('1', { guiding_questions: ['Q1'], translations: { en: { title: 'Before' }, es: { title: 'Antes' } } })])
    render()
    await userEvent.click(await screen.findByRole('button', { name: '編輯「Topic 1」' }))
    const dialog = await screen.findByRole('dialog', { name: '編輯題目' })
    for (const name of ['題目', '引導問題', '譯文']) expect(within(dialog).getByRole('group', { name })).toBeInTheDocument()
    expect(within(dialog).getByRole('button', { name: '譯文說明' })).toHaveAttribute('data-vedute-info-hint', 'ai')
    expect(within(dialog).queryByText('譯文由 AI 產生，可以修改。')).not.toBeInTheDocument()
    await userEvent.click(within(dialog).getByRole('button', { name: '引導問題說明' }))
    expect((await screen.findAllByText('最多 5 個、每個最多 200 字，學生開始討論前會看到。')).length).toBeGreaterThan(0)
  })

  it('has no translation section when adding a topic', async () => {
    mockTopics([])
    render()
    await screen.findByText('題目庫還沒有題目。請按右上角新增。')
    expect(within(await openCreate()).queryByRole('group', { name: '譯文' })).not.toBeInTheDocument()
  })

  it('shows loading and empty states', async () => {
    mockTopics([])
    render()
    expect(screen.getAllByRole('status').some((node) => /載入/.test(node.textContent ?? ''))).toBe(true)
    expect(await screen.findByText('題目庫還沒有題目。請按右上角新增。')).toBeInTheDocument()
  })

  it('shows an error with retry', async () => {
    server.use(http.get('/api/topics', () => apiError(500, 'internal')))
    render()
    expect(await screen.findByText('系統發生錯誤，請稍後再試。')).toBeInTheDocument()
    mockTopics([topic('1')])
    await userEvent.click(screen.getByRole('button', { name: '重試' }))
    expect(await screen.findByText('Topic 1')).toBeInTheDocument()
  })

  it('creates a topic with exactly the entered fields', async () => {
    const { calls } = mockTopics([topic('1')])
    render()
    await screen.findByText('Topic 1')
    const dialog = await openCreate()
    await userEvent.type(within(dialog).getByLabelText('題目名稱'), ' New topic ')
    await userEvent.click(within(dialog).getByRole('button', { name: '新增引導問題' }))
    await userEvent.type(within(dialog).getByLabelText('引導問題 1'), ' Why? ')
    await userEvent.click(within(dialog).getByRole('button', { name: '新增題目' }))
    expect(await screen.findByText('New topic')).toBeInTheDocument()
    expect(calls).toEqual([
      { method: 'POST', url: '/api/topics', body: { title: 'New topic', guiding_questions: ['Why?'] } },
    ])
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
    await waitFor(() => expect(toastText()).toContain('已新增題目「New topic」。'))
  })

  it('omits empty optional fields and requires a title', async () => {
    const { calls } = mockTopics([])
    render()
    await screen.findByText('題目庫還沒有題目。請按右上角新增。')
    const dialog = await openCreate()
    expect(within(dialog).getByRole('button', { name: '新增題目' })).toBeDisabled()
    await userEvent.type(within(dialog).getByLabelText('題目名稱'), 'Only title')
    await userEvent.click(within(dialog).getByRole('button', { name: '新增題目' }))
    await screen.findByText('Only title')
    expect(calls[0]!.body).toEqual({ title: 'Only title' })
  })

  it('shows invalid_title inline and keeps the input', async () => {
    mockTopics([])
    server.use(http.post('/api/topics', () => apiError(400, 'invalid_title')))
    render()
    await screen.findByText('題目庫還沒有題目。請按右上角新增。')
    const dialog = await openCreate()
    await userEvent.type(within(dialog).getByLabelText('題目名稱'), 'x')
    await userEvent.click(within(dialog).getByRole('button', { name: '新增題目' }))
    await waitFor(() => expect(within(dialog).getByRole('alert')).toHaveTextContent('標題不可為空，且最多 100 個字元。'))
    expect(dialog.querySelector('.vedute-toast')).toHaveTextContent('標題不可為空，且最多 100 個字元。')
    expect(dialog.querySelector('.vedute-alert')).toBeNull()
    expect(within(dialog).getByLabelText('題目名稱')).toHaveValue('x')
  })

  it('blocks double submit while creating', async () => {
    mockTopics([])
    let posts = 0
    let release!: () => void
    const gate = new Promise<void>((r) => (release = r))
    server.use(
      http.post('/api/topics', async () => {
        posts += 1
        await gate
        return HttpResponse.json(topic('n1'), { status: 201 })
      }),
    )
    render()
    await screen.findByText('題目庫還沒有題目。請按右上角新增。')
    const dialog = await openCreate()
    await userEvent.type(within(dialog).getByLabelText('題目名稱'), 'x{Enter}')
    expect(await screen.findByRole('button', { name: '新增中…' })).toBeDisabled()
    await userEvent.type(within(dialog).getByLabelText('題目名稱'), '{Enter}')
    release()
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument())
    expect(posts).toBe(1)
  })

  it('edits a topic in a dialog and sends only the changed fields', async () => {
    const { calls } = mockTopics([topic('1')])
    render()
    await screen.findByText('Topic 1')
    await userEvent.click(screen.getByRole('button', { name: '編輯「Topic 1」' }))
    const dialog = await screen.findByRole('dialog')
    const title = within(dialog).getByLabelText('題目名稱')
    expect(title).toHaveValue('Topic 1')
    await userEvent.clear(title)
    await userEvent.type(title, 'Renamed')
    await userEvent.click(within(dialog).getByRole('button', { name: '儲存' }))
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument())
    expect(calls).toEqual([{ method: 'PATCH', url: '/api/topics/1', body: { title: 'Renamed' } }])
    expect(screen.getByText('Renamed')).toBeInTheDocument()
    await waitFor(() => expect(toastText()).toContain('已儲存題目「Renamed」。'))
  })

  it('enables save only while the edit form differs from what is stored', async () => {
    mockTopics([topic('1', { guiding_questions: ['Q1', 'Q2'], translations: { en: { title: 'Before' } } })])
    render()
    await userEvent.click(await screen.findByRole('button', { name: '編輯「Topic 1」' }))
    const dialog = await screen.findByRole('dialog')
    const save = within(dialog).getByRole('button', { name: '儲存' })
    expect(save).toBeDisabled()
    // 前後空白與空的引導問題不會送出，不算變更
    await userEvent.type(within(dialog).getByLabelText('題目名稱'), ' ')
    await userEvent.click(within(dialog).getByRole('button', { name: '新增引導問題' }))
    expect(save).toBeDisabled()
    const english = within(dialog).getByRole('textbox', { name: 'English — Topic 1' })
    await userEvent.type(english, '!')
    expect(save).toBeEnabled()
    await userEvent.type(english, '{Backspace}')
    expect(save).toBeDisabled()
    await userEvent.type(within(dialog).getByLabelText('引導問題 2'), '?')
    expect(save).toBeEnabled()
  })

  it('shows invalid_title in the edit dialog and keeps it open', async () => {
    mockTopics([topic('1')])
    server.use(http.patch('/api/topics/:id', () => apiError(400, 'invalid_title')))
    render()
    await screen.findByText('Topic 1')
    await userEvent.click(screen.getByRole('button', { name: '編輯「Topic 1」' }))
    const dialog = await screen.findByRole('dialog')
    await userEvent.type(within(dialog).getByLabelText('題目名稱'), '!')
    await userEvent.click(within(dialog).getByRole('button', { name: '儲存' }))
    await waitFor(() => expect(within(dialog).getByRole('alert')).toHaveTextContent('標題不可為空，且最多 100 個字元。'))
    expect(dialog.querySelector('.vedute-toast')).toHaveTextContent('標題不可為空，且最多 100 個字元。')
    expect(dialog.querySelector('.vedute-alert')).toBeNull()
    expect(screen.getByRole('dialog')).toBeInTheDocument()
  })

  it('toggles a topic inactive with a PATCH of is_active only', async () => {
    const { calls } = mockTopics([topic('1')])
    render()
    await userEvent.click(await screen.findByRole('button', { name: '停用「Topic 1」' }))
    const confirm = await screen.findByRole('alertdialog')
    expect(confirm).toHaveTextContent('確認停用題目？')
    expect(confirm).toHaveTextContent('不會影響已使用此題目的活動')
    expect(calls).toEqual([])
    await userEvent.click(within(confirm).getByRole('button', { name: '停用題目' }))
    await screen.findByRole('button', { name: '啟用「Topic 1」' })
    expect(calls).toEqual([{ method: 'PATCH', url: '/api/topics/1', body: { is_active: false } }])
    expect(screen.getByText('已停用')).toBeInTheDocument()
  })

  it('does nothing when the deactivate confirmation is cancelled, and activates after confirming', async () => {
    const { calls } = mockTopics([topic('1', { is_active: false })])
    render()
    await userEvent.click(await screen.findByRole('button', { name: '啟用「Topic 1」' }))
    let confirm = await screen.findByRole('alertdialog')
    expect(confirm).toHaveTextContent('確認啟用題目？')
    await userEvent.click(within(confirm).getByRole('button', { name: '取消' }))
    await waitFor(() => expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument())
    expect(calls).toEqual([])
    await userEvent.click(screen.getByRole('button', { name: '啟用「Topic 1」' }))
    confirm = await screen.findByRole('alertdialog')
    await userEvent.click(within(confirm).getByRole('button', { name: '啟用題目' }))
    await screen.findByRole('button', { name: '停用「Topic 1」' })
    expect(calls).toEqual([{ method: 'PATCH', url: '/api/topics/1', body: { is_active: true } }])
  })

  it('reverts the status and shows the translated error when the toggle fails', async () => {
    mockTopics([topic('1')])
    server.use(http.patch('/api/topics/:id', () => apiError(500, 'internal')))
    render()
    await userEvent.click(await screen.findByRole('button', { name: '停用「Topic 1」' }))
    await userEvent.click(within(await screen.findByRole('alertdialog')).getByRole('button', { name: '停用題目' }))
    // 一次性的操作結果用 Toast，不在頁面留下 Alert。
    await waitFor(() => expect(toastText()).toContain('系統發生錯誤，請稍後再試。'))
    expect(document.querySelector('.vedute-alert')).toBeNull()
    expect(screen.getByRole('button', { name: '停用「Topic 1」' })).toBeInTheDocument()
    expect(screen.queryByText('已停用')).not.toBeInTheDocument()
  })

  it('keeps each topic number when the list is filtered', async () => {
    mockTopics([topic('1', { title: 'Justice' }), topic('2', { title: 'Truth' }), topic('3', { title: 'Courage' })])
    render()
    await userEvent.type(await screen.findByRole('searchbox', { name: '搜尋題目' }), 'Courage')
    const rows = within(screen.getByRole('list', { name: '題目清單' })).getAllByRole('listitem')
    expect(rows).toHaveLength(1)
    expect(rows[0]).toHaveTextContent(/ΖΗΤ\.\s*3/)
  })

  for (const [status, shown] of [[500, true], [400, false]] as const) {
    it(`${shown ? 'shows' : 'hides'} the error code when the toggle fails with ${status}`, async () => {
      mockTopics([topic('1')])
      server.use(http.patch('/api/topics/:id', () => HttpResponse.json({ error: { code: status === 400 ? 'invalid_title' : 'internal', request_id: 'req-toggle' } }, { status })))
      render()
      await userEvent.click(await screen.findByRole('button', { name: '停用「Topic 1」' }))
      await userEvent.click(within(await screen.findByRole('alertdialog')).getByRole('button', { name: '停用題目' }))
      await waitFor(() => expect(toastText()).not.toBe(''))
      expect(toastText().includes('req-toggle')).toBe(shown)
    })
  }

  it('moves focus to the next row when a filtered topic leaves the list', async () => {
    mockTopics([topic('1'), topic('2'), topic('3')])
    render()
    await screen.findByRole('list', { name: '題目清單' })
    await selectStatus('啟用中')
    const toggle = await screen.findByRole('button', { name: '停用「Topic 1」' })
    toggle.focus()
    await userEvent.keyboard('{Enter}')
    await userEvent.click(within(await screen.findByRole('alertdialog')).getByRole('button', { name: '停用題目' }))
    await waitFor(() => expect(screen.queryByText('Topic 1')).not.toBeInTheDocument())
    await waitFor(() => expect(screen.getByRole('button', { name: '編輯「Topic 2」' })).toHaveFocus())
  })

  it('moves focus to the new page of the list after paging', async () => {
    mockTopics(Array.from({ length: 12 }, (_, i) => topic(String(i + 1))))
    render()
    await screen.findByRole('list', { name: '題目清單' })
    await userEvent.click(screen.getByRole('button', { name: '下一頁' }))
    await waitFor(() => expect(screen.getByRole('list', { name: '題目清單' })).toHaveFocus())
    await userEvent.tab()
    expect(screen.getByRole('button', { name: '編輯「Topic 11」' })).toHaveFocus()
  })

  it('filters by text', async () => {
    mockTopics([
      topic('1', { title: 'Justice' }),
      topic('2', { title: 'Truth' }),
      topic('3', { title: 'Old one', is_active: false }),
    ])
    render()
    await screen.findByText('Justice')
    expect(screen.getByText('Old one')).toBeInTheDocument()

    await userEvent.type(screen.getByLabelText('搜尋題目'), 'justice')
    expect(screen.queryByText('Truth')).not.toBeInTheDocument()
    expect(screen.getByText('Justice')).toBeInTheDocument()

    await userEvent.clear(screen.getByLabelText('搜尋題目'))
    await userEvent.type(screen.getByLabelText('搜尋題目'), 'zzz')
    expect(screen.getByText('沒有符合條件的題目。')).toBeInTheDocument()
  })

  it('does not send a PATCH when the edit changes nothing', async () => {
    const { calls } = mockTopics([topic('1')])
    render()
    await screen.findByText('Topic 1')
    await userEvent.click(screen.getByRole('button', { name: '編輯「Topic 1」' }))
    const dialog = await screen.findByRole('dialog')
    // 儲存停用時，在欄位按 Enter 也不送出
    await userEvent.type(within(dialog).getByLabelText('題目名稱'), '{Enter}')
    expect(dialog).toBeInTheDocument()
    expect(calls).toEqual([])
  })

  it('has no topic content field any more', async () => {
    mockTopics([])
    render()
    await screen.findByText('題目庫還沒有題目。請按右上角新增。')
    const dialog = await openCreate()
    expect(within(dialog).queryByLabelText('題目內容')).not.toBeInTheDocument()
  })

  it('has no category field any more (removed with the topics.category column)', async () => {
    mockTopics([topic('1')])
    render()
    await screen.findByText('Topic 1')
    const dialog = await openCreate()
    expect(within(dialog).queryByLabelText('分類')).not.toBeInTheDocument()
    await userEvent.click(within(dialog).getByRole('button', { name: '取消' }))
    await userEvent.click(screen.getByRole('button', { name: '編輯「Topic 1」' }))
    const edit = await screen.findByRole('dialog')
    expect(within(edit).queryByLabelText('分類')).not.toBeInTheDocument()
  })

  it('adds, removes and reorders guiding questions, showing counts', async () => {
    const { calls } = mockTopics([])
    render()
    await screen.findByText('題目庫還沒有題目。請按右上角新增。')
    const dialog = await openCreate()
    expect(within(dialog).getByText('0 / 5')).toBeInTheDocument()
    const add = within(dialog).getByRole('button', { name: '新增引導問題' })
    for (const text of ['A', 'B', 'C']) {
      await userEvent.click(add)
      const boxes = within(dialog).getAllByRole('textbox', { name: /^引導問題 \d$/ })
      await userEvent.type(boxes[boxes.length - 1]!, text)
    }
    expect(within(dialog).getByText('3 / 5')).toBeInTheDocument()
    // 字數只在接近上限時才顯示
    expect(within(dialog).queryByText(/ \/ 200$/)).not.toBeInTheDocument()
    await userEvent.click(within(dialog).getByRole('button', { name: '上移引導問題 3' }))
    await userEvent.click(within(dialog).getByRole('button', { name: '移除引導問題 1' }))
    expect(within(dialog).getByText('2 / 5')).toBeInTheDocument()
    await userEvent.type(within(dialog).getByLabelText('題目名稱'), 'T')
    await userEvent.click(within(dialog).getByRole('button', { name: '新增題目' }))
    await screen.findByText('已新增題目「T」。')
    expect(calls[0]!.body).toEqual({ title: 'T', guiding_questions: ['C', 'B'] })
  })

  it('disables the first up and last down buttons', async () => {
    mockTopics([])
    render()
    await screen.findByText('題目庫還沒有題目。請按右上角新增。')
    const dialog = await openCreate()
    await userEvent.click(within(dialog).getByRole('button', { name: '新增引導問題' }))
    await userEvent.click(within(dialog).getByRole('button', { name: '新增引導問題' }))
    expect(within(dialog).getByRole('button', { name: '上移引導問題 1' })).toBeDisabled()
    expect(within(dialog).getByRole('button', { name: '下移引導問題 2' })).toBeDisabled()
    expect(within(dialog).getByRole('button', { name: '下移引導問題 1' })).toBeEnabled()
  })

  it('stops at 5 guiding questions', async () => {
    mockTopics([])
    render()
    await screen.findByText('題目庫還沒有題目。請按右上角新增。')
    const dialog = await openCreate()
    const add = within(dialog).getByRole('button', { name: '新增引導問題' })
    for (let i = 0; i < 5; i++) await userEvent.click(add)
    expect(add).not.toBeInTheDocument()
    expect(within(dialog).getByText('5 / 5')).toBeInTheDocument()
    expect(within(dialog).getByText('最多 5 個引導問題。')).toBeInTheDocument()
    await userEvent.click(within(dialog).getByRole('button', { name: '移除引導問題 5' }))
    expect(within(dialog).getByRole('button', { name: '新增引導問題' })).toBeEnabled()
  })

  it('keeps over-long text, explains the limit and does not send it', async () => {
    const { calls } = mockTopics([])
    render()
    await screen.findByText('題目庫還沒有題目。請按右上角新增。')
    const dialog = await openCreate()
    const title = within(dialog).getByLabelText('題目名稱')
    const submit = within(dialog).getByRole('button', { name: '新增題目' })
    await userEvent.click(title)
    await userEvent.paste('題'.repeat(101))
    expect(title).toHaveValue('題'.repeat(101))
    expect(within(dialog).getByText('目前 101 字，最多 100 字，請縮短後再送出。')).toBeInTheDocument()
    await userEvent.click(submit)
    expect(calls).toHaveLength(0)

    await userEvent.clear(title)
    await userEvent.paste('題目')
    await userEvent.click(within(dialog).getByRole('button', { name: '新增引導問題' }))
    const question = within(dialog).getByLabelText('引導問題 1')
    await userEvent.click(question)
    await userEvent.paste('問'.repeat(201))
    expect(question).toHaveValue('問'.repeat(201))
    await userEvent.click(submit)
    expect(calls).toHaveLength(0)

    await userEvent.type(question, '{Backspace}')
    await userEvent.click(submit)
    await waitFor(() => expect(calls).toHaveLength(1))
  })

  it('drops blank guiding questions on submit', async () => {
    const { calls } = mockTopics([])
    render()
    await screen.findByText('題目庫還沒有題目。請按右上角新增。')
    const dialog = await openCreate()
    await userEvent.type(within(dialog).getByLabelText('題目名稱'), 'T')
    await userEvent.click(within(dialog).getByRole('button', { name: '新增引導問題' }))
    await userEvent.type(within(dialog).getByLabelText('引導問題 1'), '   ')
    await userEvent.click(within(dialog).getByRole('button', { name: '新增題目' }))
    await screen.findByText('已新增題目「T」。')
    expect(calls[0]!.body).toEqual({ title: 'T' })
  })

  it('prefills existing guiding questions and patches only when they change', async () => {
    const { calls } = mockTopics([topic('1', { guiding_questions: ['Q1', 'Q2'] })])
    render()
    await screen.findByText('Topic 1')
    await userEvent.click(screen.getByRole('button', { name: '編輯「Topic 1」' }))
    const dialog = await screen.findByRole('dialog')
    expect(within(dialog).getByLabelText('引導問題 1')).toHaveValue('Q1')
    expect(within(dialog).getByLabelText('引導問題 2')).toHaveValue('Q2')
    expect(within(dialog).getByRole('button', { name: '儲存' })).toBeDisabled()
    await userEvent.click(within(dialog).getByRole('button', { name: '移除引導問題 1' }))
    await userEvent.click(within(dialog).getByRole('button', { name: '儲存' }))
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument())
    expect(calls).toEqual([{ method: 'PATCH', url: '/api/topics/1', body: { guiding_questions: ['Q2'] } }])
  })

  it('clears all guiding questions with an empty list on edit', async () => {
    const { calls } = mockTopics([topic('1', { guiding_questions: ['Q1'] })])
    render()
    await screen.findByText('Topic 1')
    await userEvent.click(screen.getByRole('button', { name: '編輯「Topic 1」' }))
    const dialog = await screen.findByRole('dialog')
    await userEvent.click(within(dialog).getByRole('button', { name: '移除引導問題 1' }))
    await userEvent.click(within(dialog).getByRole('button', { name: '儲存' }))
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument())
    expect(calls).toEqual([{ method: 'PATCH', url: '/api/topics/1', body: { guiding_questions: [] } }])
  })

  it('shows the backend validation error inline and keeps the questions', async () => {
    mockTopics([])
    server.use(http.post('/api/topics', () => apiError(400, 'invalid_guiding_questions')))
    render()
    await screen.findByText('題目庫還沒有題目。請按右上角新增。')
    const dialog = await openCreate()
    await userEvent.type(within(dialog).getByLabelText('題目名稱'), 'T')
    await userEvent.click(within(dialog).getByRole('button', { name: '新增引導問題' }))
    await userEvent.type(within(dialog).getByLabelText('引導問題 1'), 'keep')
    await userEvent.click(within(dialog).getByRole('button', { name: '新增題目' }))
    expect(await within(dialog).findByRole('alert')).toHaveTextContent('引導問題')
    expect(within(dialog).getByLabelText('引導問題 1')).toHaveValue('keep')
  })

  it('shows a 500 on create inline and keeps the input', async () => {
    mockTopics([])
    server.use(http.post('/api/topics', () => apiError(500, 'internal')))
    render()
    await screen.findByText('題目庫還沒有題目。請按右上角新增。')
    const dialog = await openCreate()
    await userEvent.type(within(dialog).getByLabelText('題目名稱'), 'x')
    await userEvent.click(within(dialog).getByRole('button', { name: '新增題目' }))
    expect(await within(dialog).findByRole('alert')).toHaveTextContent('系統發生錯誤，請稍後再試。')
    expect(within(dialog).getByLabelText('題目名稱')).toHaveValue('x')
  })

  it('lets fresh server data win over earlier local edits after a reload', async () => {
    mockTopics([topic('1')])
    render()
    await screen.findByText('Topic 1')
    await userEvent.click(screen.getByRole('button', { name: '停用「Topic 1」' }))
    await userEvent.click(within(await screen.findByRole('alertdialog')).getByRole('button', { name: '停用題目' }))
    await screen.findByText('已停用')
    server.use(http.get('/api/topics', () => HttpResponse.json([topic('1', { title: 'Server title' }), topic('2')])))
    const dialog = await openCreate()
    await userEvent.type(within(dialog).getByLabelText('題目名稱'), 'N')
    await userEvent.click(within(dialog).getByRole('button', { name: '新增題目' }))
    expect(await screen.findByText('Server title')).toBeInTheDocument()
    expect(screen.queryByText('已停用')).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: '停用「Server title」' })).toBeInTheDocument()
  })

  it('shows a retryable error next to the stale list when a reload fails', async () => {
    mockTopics([topic('1')])
    render()
    await screen.findByText('Topic 1')
    server.use(http.get('/api/topics', () => apiError(500, 'internal')))
    const dialog = await openCreate()
    await userEvent.type(within(dialog).getByLabelText('題目名稱'), 'N')
    await userEvent.click(within(dialog).getByRole('button', { name: '新增題目' }))
    expect(await screen.findByText('系統發生錯誤，請稍後再試。')).toBeInTheDocument()
    expect(screen.getByText('Topic 1')).toBeInTheDocument()
  })

  it('localizes the edit dialog: cancel button, no English close label', async () => {
    mockTopics([topic('1')])
    render()
    await screen.findByText('Topic 1')
    await userEvent.click(screen.getByRole('button', { name: '編輯「Topic 1」' }))
    const dialog = await screen.findByRole('dialog')
    expect(within(dialog).queryByText('Close')).not.toBeInTheDocument()
    await userEvent.click(within(dialog).getByRole('button', { name: '取消' }))
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument())
  })

  it('uses the same translated title in the list and actions and edits the original', async () => {
    mockTopics([topic('1', { title: '中文原題', translations: { es: { title: 'Título traducido' } } })])
    renderApp(<TopicsPage />, { lang: 'es' })
    const list = await screen.findByRole('list', { name: 'Lista de temas' })
    expect(within(list).getByText('Título traducido')).toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: /Editar.*Título traducido/ }))
    expect(within(await screen.findByRole('dialog')).getByDisplayValue('中文原題')).toBeInTheDocument()
  })

  it('renders in Spanish', async () => {
    mockTopics([topic('1')])
    renderApp(<TopicsPage />, { lang: 'es' })
    expect(await screen.findByText('Temas: 1')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: '+ Nuevo tema' })).toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: /Editar/ }))
    const dialog = await screen.findByRole('dialog')
    expect(within(dialog).getByRole('button', { name: 'Cancelar' })).toBeInTheDocument()
  })
})
