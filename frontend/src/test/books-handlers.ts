import { http, HttpResponse } from 'msw'
import type { BookInput, BookWork } from '@/features/books/types'

const stamp = '2026-10-01T00:00:00Z'
const base = { created_at: stamp, updated_at: stamp, is_active: true }
const author = '00000000-0000-4000-8000-000000000002'
const fields = {
  authors: '林文',
  publication_year: '2024',
  language: 'zh',
  description: null,
  isbn: null,
  source_url: null,
}
function work(id: string, title: string, active = true): BookWork {
  return {
    ...base,
    id,
    title,
    is_active: active,
    editions: [
      {
        ...base,
        ...fields,
        id,
        work_id: id,
        title,
        created_by: author,
        external_sources: [],
        recommendation_note: null,
      },
    ],
  }
}
const first = work('justice', '正義的兩難')
first.editions.push({
  ...first.editions[0]!,
  id: 'justice-en',
  title: 'A Question of Justice',
  language: 'en',
  created_by: null,
})
const catalog = [first, work('choice', '選擇與責任'), work('reason', '理性與生活', false)]
const scenario = () => sessionStorage.getItem('e2e-books')
const paths = ['/api/topics/:id/books', '/api/activities/:activity/topics/:id/books']
export const booksHandlers = [
  http.get('/api/book-works', () => {
    if (!scenario()) return
    if (scenario() === 'retry') {
      return HttpResponse.json({ error: { code: 'internal', request_id: 'books' } }, { status: 500 })
    }
    return HttpResponse.json(scenario() === 'empty' ? [] : catalog)
  }),
  http.get('/api/books/search', () =>
    scenario()
      ? HttpResponse.json([{ ...fields, title: '倫理學入門', source: 'Open Library', source_id: '/books/OL1M' }])
      : undefined,
  ),
  http.post('/api/books', async ({ request }) => {
    if (!scenario()) return
    const input = (await request.json()) as BookInput
    const created = work('new', input.title)
    const edition = { ...created.editions[0]!, ...input }
    catalog.unshift({ ...created, editions: [edition] })
    return HttpResponse.json(edition, { status: 201 })
  }),
  http.get('/api/books/new/editions', () => (scenario() ? HttpResponse.json([]) : undefined)),
  http.get('/api/books/justice/deletion-impact', () =>
    scenario() ? HttpResponse.json({ topic_count: 1, activity_topic_count: 2, deletes_work: false }) : undefined,
  ),
  http.get('/api/topics', () =>
    scenario()
      ? HttpResponse.json([
          { id: 'ethics', title: '公平的選擇', description: '', is_active: true, title_pending: false, pending_questions: [], guiding_questions: [] },
        ])
      : undefined,
  ),
  http.get('/api/summaries', () => (scenario() ? HttpResponse.json({ items: [], next_cursor: null }) : undefined)),
  ...paths.flatMap((path) => [
    http.get(path, () => (scenario() ? HttpResponse.json([first]) : undefined)),
    http.put(path, async ({ request }) => {
      if (!scenario()) return
      const { work_ids } = (await request.json()) as { work_ids: string[] }
      return HttpResponse.json(catalog.filter((book) => work_ids.includes(book.id)))
    }),
  ]),
]
