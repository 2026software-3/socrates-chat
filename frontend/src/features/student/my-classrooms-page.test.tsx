import { screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { expect, it } from 'vitest'
import type { StudentActivity } from '@/lib/types'
import { apiError, makeMe, mockMe, renderApp } from '@/test/render'
import { server } from '@/test/server'

function activity(id: string, classroomId: string, over: Partial<StudentActivity> = {}): StudentActivity {
  return {
    id, classroom_id: classroomId, classroom_name: '合成同名教室', title: `合成活動 ${id}`, description: '',
    title_pending: false, description_pending: false, topic_ids: [id], opens_at: null, closes_at: null,
    status: 'published', is_archived: false, created_at: '2026-01-01T00:00:00Z', completed: false,
    topics: [{ topic_id: id, title: `合成題目 ${id}`, conversation_id: null, conversation_status: null, summary_ready: false, title_pending: false }],
    ...over,
  }
}

const activities = [
  activity('b', 'room-b', { closes_at: '2099-01-01T00:00:00Z' }),
  activity('a1', 'room-a', { closes_at: '2099-02-01T00:00:00Z' }),
  activity('a2', 'room-a', { closes_at: '2099-01-15T00:00:00Z' }),
  activity('a3', 'room-a'),
  activity('c', 'room-c', { classroom_name: '無截止合成教室' }),
]

function mockCatalog(items = activities) {
  server.use(http.get('/api/catalog', () => HttpResponse.json({ activities: items, topics: [] })))
}

function renderStudent(route = '/') {
  mockMe(makeMe({ student: true }))
  renderApp(null, { route })
}

it('groups by classroom ID, orders duplicate names by ID, and uses the nearest available deadline', async () => {
  mockCatalog()
  renderStudent()
  const heading = await screen.findByRole('heading', { level: 1, name: '我的教室' })
  expect(heading).toBeInTheDocument()
  const list = await screen.findByRole('list', { name: '目前有可選活動的教室' })
  const links = within(list).getAllByRole('link')
  expect(links.map((link) => link.getAttribute('href'))).toEqual([
    '/classrooms/room-a/activities', '/classrooms/room-b/activities', '/classrooms/room-c/activities',
  ])
  const first = links[0]!.closest('li')!
  expect(within(first).getByText('3 項可選活動')).toBeInTheDocument()
  expect(within(first).getByText(/2099 年 1 月 15 日/)).toBeInTheDocument()
  expect(within(first).queryByText(/2099 年 2 月 1 日/)).not.toBeInTheDocument()
  expect(within(links[2]!.closest('li')!).queryByText('最近截止')).not.toBeInTheDocument()
})

it('orders classrooms by name even when the newest activity is in a later classroom', async () => {
  mockCatalog([
    activity('newer', 'room-b', { classroom_name: 'B 班', created_at: '2026-01-02T00:00:00Z' }),
    activity('older', 'room-a', { classroom_name: 'A 班', created_at: '2026-01-01T00:00:00Z' }),
  ])
  renderStudent()
  const list = await screen.findByRole('list', { name: '目前有可選活動的教室' })
  expect(within(list).getAllByRole('link').map((link) => link.getAttribute('href'))).toEqual([
    '/classrooms/room-a/activities', '/classrooms/room-b/activities',
  ])
})

it('opens only the chosen classroom and returns to the classroom directory', async () => {
  mockCatalog()
  renderStudent()
  const list = await screen.findByRole('list', { name: '目前有可選活動的教室' })
  await userEvent.click(within(list).getAllByRole('link')[0]!)
  expect(await screen.findByText('合成活動 a1')).toBeInTheDocument()
  expect(screen.queryByText('合成活動 b')).not.toBeInTheDocument()
  expect(screen.queryByText('無截止合成教室')).not.toBeInTheDocument()
  await userEvent.click(screen.getByRole('link', { name: '返回我的教室' }))
  expect(await screen.findByRole('heading', { level: 1, name: '我的教室' })).toBeInTheDocument()
})

it('renders the same unavailable state for an unknown classroom and never lists other activity data', async () => {
  mockCatalog()
  renderStudent('/classrooms/unknown/activities')
  expect(await screen.findByText('目前無法查看這間教室的可選活動。')).toBeInTheDocument()
  expect(screen.queryByText('合成活動 a1')).not.toBeInTheDocument()
  expect(screen.getByRole('link', { name: '返回我的教室' })).toHaveAttribute('href', '/')
})

it('requires enrollment before a classroom activity URL can request the catalog', async () => {
  mockMe(makeMe())
  let catalogRequests = 0
  server.use(http.get('/api/catalog', () => {
    catalogRequests += 1
    return HttpResponse.json({ activities, topics: [] })
  }))
  renderApp(null, { route: '/classrooms/room-a/activities' })
  expect(await screen.findByRole('heading', { name: '尚未開通' })).toBeInTheDocument()
  expect(catalogRequests).toBe(0)
})

it('retries a failed catalog read and describes an empty result in terms of currently available activities', async () => {
  server.use(http.get('/api/catalog', () => apiError(500, 'internal')))
  renderStudent()
  expect(await screen.findByRole('alert')).toHaveTextContent('系統發生錯誤')
  mockCatalog([])
  await userEvent.click(screen.getByRole('button', { name: '重試' }))
  expect(await screen.findByText('目前沒有可選活動的教室。')).toBeInTheDocument()
})

it('shows plate skeletons while the catalog is pending', async () => {
  let release = () => {}
  const pending = new Promise<void>((resolve) => { release = resolve })
  server.use(http.get('/api/catalog', async () => {
    await pending
    return HttpResponse.json({ activities: [], topics: [] })
  }))
  renderStudent()
  await screen.findByRole('heading', { level: 1, name: '我的教室' })
  expect(await screen.findByText('載入中…')).toBeInTheDocument()
  expect(document.querySelectorAll('[data-vedute-plate-card-skeleton]')).toHaveLength(3)
  release()
  expect(await screen.findByText('目前沒有可選活動的教室。')).toBeInTheDocument()
})

it.each([
  ['en', 'My classrooms', 'Enter classroom'],
  ['es', 'Mis aulas', 'Entrar al aula'],
] as const)('localizes %s and keeps long classroom names available', async (lang, title, open) => {
  const name = 'Interdisciplinary classroom name '.repeat(4).trim()
  mockCatalog([activity('a', 'room-a', { classroom_name: name })])
  mockMe(makeMe({ student: true }, { language: lang }))
  renderApp(null, { route: '/', lang })
  expect(await screen.findByRole('heading', { level: 1, name: title })).toBeInTheDocument()
  expect(await screen.findByRole('heading', { level: 2, name })).toBeInTheDocument()
  expect(screen.getByRole('link', { name: `${open}: ${name}` })).toHaveAttribute('href', '/classrooms/room-a/activities')
})

it('checks the verified classroom when returning from a scoped activity topic', async () => {
  server.use(http.get('/api/catalog', () => HttpResponse.json({
    activities,
    topics: [{ id: 'a1', title: '合成題目 a1', description: '', book_count: 0, practice_count: 0, is_active: true, title_pending: false,
      pending_questions: [], guiding_questions: ['合成引導問題？'] }],
  })))
  renderStudent('/classrooms/room-a/activities')
  await userEvent.click(await screen.findByRole('link', { name: '合成活動 a1' }))
  expect(await screen.findByText('合成引導問題？')).toBeInTheDocument()
  const back = screen.getByRole('link', { name: '返回活動列表' })
  expect(back).toHaveAttribute('href', '/classrooms/room-a/activities')
  await userEvent.click(back)
  expect(await screen.findByText('合成活動 a1')).toBeInTheDocument()
  expect(screen.queryByText('合成活動 b')).not.toBeInTheDocument()
})
