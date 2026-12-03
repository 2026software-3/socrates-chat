import { fireEvent, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { expect, it, vi } from 'vitest'
import { makeConversation, makeDetail } from '@/features/chat/test-data'
import type { StudentActivity } from '@/lib/types'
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

function setup(activities: StudentActivity[]) {
  mockMe(makeMe({ student: true }))
  server.use(http.get('/api/catalog', () => HttpResponse.json({ activities, topics: [] })))
  renderApp(null, { route: '/classrooms/room/activities' })
}

it('recommends the nearest unfinished deadline and distinguishes unavailable history', async () => {
  setup([
    activity('較晚的任務', { closes_at: '2099-02-01T00:00:00Z' }),
    activity('最近的任務', { closes_at: '2099-01-02T00:00:00Z' }),
    activity('已完成任務', { closes_at: '2099-01-01T00:00:00Z', completed: true }),
    activity('異班任務', { classroom_id: 'other' }),
  ])
  const next = await screen.findByRole('region', { name: '下一步' })
  expect(within(next).getByRole('heading', { name: '最近的任務' })).toBeInTheDocument()
  expect(screen.queryByText('異班任務')).not.toBeInTheDocument()
  await userEvent.click(screen.getByRole('tab', { name: /^已結束/ }))
  await userEvent.click(screen.getByRole('button', { name: '注意' }))
  expect(await screen.findByRole('tooltip')).toHaveTextContent('目前無法取得完整的已結束活動清單。')
})

it('shows a locked upcoming activity, hides drafts and individually archived activities, and protects ended actions', async () => {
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
  [{ closes_at: '2000-01-01T00:00:00Z' }, '已結束'],
] as const)('prevents starting an unavailable activity from its topic deep link', async (schedule, label) => {
  const item = activity('合成題目', { id: 'act', ...schedule })
  mockMe(makeMe({ student: true }))
  server.use(http.get('/api/catalog', () => HttpResponse.json({
    activities: [item], topics: [{
      id: item.topics[0].topic_id, title: item.topics[0].title, description: '', is_active: true,
      title_pending: false, pending_questions: [], guiding_questions: ['合成引導問題？'],
    }],
  })))
  renderApp(null, { route: `/topics/${encodeURIComponent(item.topics[0].topic_id)}?activity=act&from=classroom` })
  expect(await screen.findByRole('button', { name: label })).toBeDisabled()
  expect(screen.getByRole('link', { name: '返回教室活動' })).toHaveAttribute('href', '/classrooms/room/activities')
  expect(screen.queryByRole('button', { name: '開始討論' })).not.toBeInTheDocument()
})

it('uses only matching conversation stages and supports local IME search', async () => {
  const item = activity('勇氣是什麼？')
  item.topics[0].conversation_id = 'c1'
  item.topics[0].conversation_status = 'active'
  server.use(http.get('/api/conversations', () => HttpResponse.json({
    items: [makeConversation({ id: 'c1', activity_id: item.id, topic_id: item.topics[0].topic_id, stage: 2 })], next_cursor: null,
  })))
  setup([item, activity('自由是什麼？')])
  const stage = await screen.findByRole('list', { name: '追問階段' })
  expect(within(stage).getByText('論證').closest('li')).toHaveAttribute('aria-current', 'step')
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
  await waitFor(() => expect(posts).toEqual([{ activity_id: item.id, topic_id: item.topics[0].topic_id }]))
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
