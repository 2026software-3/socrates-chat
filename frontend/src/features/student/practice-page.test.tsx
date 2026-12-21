import { act, fireEvent, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { expect, it } from 'vitest'
import { makeConversation, makeDetail } from '@/features/chat/test-data'
import { apiError, makeMe, mockMe, renderApp } from '@/test/render'
import { server } from '@/test/server'

const topic = {
  id: 'practice-topic', title: '合成題目：自由意志', description: '合成關鍵詞', book_count: 0, practice_count: 0, is_active: true,
  title_pending: true, pending_questions: [], guiding_questions: ['選擇的條件是什麼？'],
}

function setup(route: string) {
  mockMe(makeMe({ student: true }))
  server.use(http.get('/api/catalog', () => HttpResponse.json({ activities: [], topics: [topic] })))
  renderApp(null, { route })
}

it.each([
  ['zh-TW', { book_count: 2, practice_count: 1 }, '題目書單 2 本', '練習過 1 場'],
  ['en', { book_count: 2, practice_count: 1 }, '2 recommended books', 'Practiced 1 time'],
  ['es', { book_count: 1, practice_count: 3 }, '1 libro recomendado', 'Practicado 3 veces'],
  ['zh-TW', { book_count: 1, practice_count: 0 }, '題目書單 1 本', null],
  ['zh-TW', { book_count: 0, practice_count: 2 }, null, '練習過 2 場'],
  ['zh-TW', { book_count: 0, practice_count: 0 }, null, null],
] as const)('renders practice topic counts in %s with %j', async (lang, counts, books, practice) => {
  mockMe(makeMe({ student: true }, { language: lang }))
  server.use(http.get('/api/catalog', () => HttpResponse.json({ activities: [], topics: [{ ...topic, ...counts }] })))
  renderApp(null, { route: '/practice', lang })

  const row = within(await screen.findByRole('list', { name: /個人練習|Personal practice|Práctica personal/ })).getByRole('listitem')
  if (books) expect(within(row).getByText(books)).toBeInTheDocument()
  else expect(within(row).queryByText(/題目書單/)).not.toBeInTheDocument()
  if (practice) expect(within(row).getByText(practice)).toBeInTheDocument()
  else expect(within(row).queryByText(/練習過/)).not.toBeInTheDocument()
})

it.each(['/practice', '/#practice'])('opens practice from %s and returns from the topic with the search intact', async (route) => {
  setup(route)
  expect(await screen.findByRole('heading', { level: 1, name: '個人練習' })).toBeInTheDocument()
  expect(screen.getAllByText('個人練習的對話內容不會顯示給教師。').length).toBeGreaterThan(0)
  const user = userEvent.setup()
  await user.type(screen.getByRole('searchbox'), '合成關鍵詞')
  const topicLink = await screen.findByRole('link', { name: '合成題目：自由意志' })
  await user.click(screen.getByRole('button', { name: '注意' }))
  expect(await screen.findByRole('tooltip')).toHaveTextContent(/翻譯尚待完成/)
  await user.keyboard('{Escape}')
  await user.click(topicLink)
  expect(await screen.findByText('選擇的條件是什麼？')).toBeInTheDocument()
  await user.click(screen.getByRole('link', { name: '返回個人練習' }))
  expect(await screen.findByRole('searchbox')).toHaveValue('合成關鍵詞')
})

it('reports a search with no matches and can clear it', async () => {
  setup('/practice?q=不存在的題目')
  expect(await screen.findByText('沒有符合的題目。')).toBeInTheDocument()
  await userEvent.clear(screen.getByRole('searchbox'))
  expect(await screen.findByRole('heading', { name: topic.title })).toBeInTheDocument()
})

it('keeps the committed search during composition and applies the final text once', async () => {
  setup('/practice?q=合成')
  const result = await screen.findByRole('link', { name: /^合成題目/ })
  const input = screen.getByRole('searchbox')
  input.focus()
  fireEvent.compositionStart(input)
  await act(async () => {
    fireEvent.input(input, { target: { value: 'ㄗˋ' }, isComposing: true })
  })
  expect(input).toHaveValue('ㄗˋ')
  expect(input).toHaveFocus()
  expect(result).toHaveAttribute('href', '/practice/practice-topic?q=%E5%90%88%E6%88%90')
  fireEvent.input(input, { target: { value: '自由' }, isComposing: true })
  fireEvent.compositionEnd(input, { data: '自由' })
  fireEvent.input(input, { target: { value: '自由' }, isComposing: false })
  expect(screen.getByRole('searchbox')).toBe(input)
  expect(input).toHaveFocus()
  expect(input).toHaveValue('自由')
  await waitFor(() => expect(result).toHaveAttribute('href', '/practice/practice-topic?q=%E8%87%AA%E7%94%B1'))
})

it('searches pasted Chinese and English text and keeps focus while clearing the search', async () => {
  setup('/practice')
  server.use(http.get('/api/catalog', () => HttpResponse.json({
    activities: [],
    topics: [{ ...topic, description: 'free will' }],
  })))
  const user = userEvent.setup()
  const input = await screen.findByRole('searchbox')
  await user.click(input)
  await user.paste('自由')
  expect(await screen.findByRole('heading', { name: topic.title })).toBeInTheDocument()
  await user.clear(input)
  await user.paste('FREE WILL')
  expect(await screen.findByRole('link', { name: topic.title })).toHaveAttribute('href', '/practice/practice-topic?q=FREE+WILL')
  await user.clear(input)
  expect(screen.getByRole('link', { name: topic.title })).toHaveAttribute('href', '/practice/practice-topic')
  expect(input).toHaveFocus()
})

it.each([
  ['en', 'Personal practice', 'Start practice'],
  ['es', 'Práctica personal', 'Empezar práctica'],
] as const)('renders localized controls and keeps a long topic name available in %s', async (lang, title, start) => {
  mockMe(makeMe({ student: true }, { language: lang }))
  const longTitle = 'Responsabilidad '.repeat(8).trim()
  server.use(http.get('/api/catalog', ({ request }) => {
    expect(new URL(request.url).searchParams.get('language')).toBe(lang)
    return HttpResponse.json({ activities: [], topics: [{ ...topic, title: longTitle }] })
  }))
  renderApp(null, { route: '/practice', lang })
  expect(await screen.findByRole('heading', { level: 1, name: title })).toBeInTheDocument()
  expect(await screen.findByRole('heading', { level: 2, name: longTitle })).toBeInTheDocument()
  expect(screen.getByRole('button', { name: `${start}: ${longTitle}` })).toBeEnabled()
})

it('retries a failed read and reports an empty catalog', async () => {
  setup('/practice')
  server.use(http.get('/api/catalog', () => apiError(500, 'internal')))
  expect(await screen.findByRole('alert')).toHaveTextContent('系統發生錯誤')
  server.use(http.get('/api/catalog', () => HttpResponse.json({ activities: [], topics: [] })))
  await userEvent.click(screen.getByRole('button', { name: '重試' }))
  expect(await screen.findByText('目前沒有可用的題庫題目')).toBeInTheDocument()
})

it('shows skeletons before the catalog resolves', async () => {
  let release = () => {}
  const pending = new Promise<void>((resolve) => { release = resolve })
  mockMe(makeMe({ student: true }))
  server.use(http.get('/api/catalog', async () => {
    await pending
    return HttpResponse.json({ activities: [], topics: [topic] })
  }))
  renderApp(null, { route: '/practice' })
  await screen.findByRole('heading', { level: 1, name: '個人練習' })
  expect(await screen.findByText('載入中…')).toBeInTheDocument()
  release()
  expect(await screen.findByRole('heading', { name: topic.title })).toBeInTheDocument()
  expect(screen.queryByText('載入中…')).not.toBeInTheDocument()
})

it('recovers from a failed start, deduplicates a pending start and opens the new conversation', async () => {
  setup('/practice')
  const bodies: unknown[] = []
  let release = () => {}
  const pending = new Promise<void>((resolve) => { release = resolve })
  server.use(
    http.post('/api/conversations', async ({ request }) => {
      bodies.push(await request.json())
      if (bodies.length === 1) return apiError(500, 'internal')
      await pending
      return HttpResponse.json(makeConversation({ topic_id: topic.id }), { status: 201 })
    }),
    http.get('/api/conversations/c1', () => HttpResponse.json(makeDetail({ title: topic.title }))),
  )
  const user = userEvent.setup()
  const start = () => screen.findByRole('button', { name: /開始練習：/ })
  await user.click(await start())
  expect(await screen.findByRole('alert')).toHaveTextContent('系統發生錯誤')
  await user.dblClick(await start())
  await waitFor(() => expect(bodies).toEqual([{ topic_id: topic.id }, { topic_id: topic.id }]))
  expect(screen.getByRole('button', { name: '建立中…' })).toBeDisabled()
  release()
  expect(await screen.findByRole('link', { name: /返回我的對話/ })).toBeInTheDocument()
})
