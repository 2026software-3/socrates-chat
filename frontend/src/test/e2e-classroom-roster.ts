import { http, HttpResponse } from 'msw'
import type { SetupWorker } from 'msw/browser'
import type { Classroom, ClassDashboard, ListedActivity, StudentRow } from '@/lib/types'

import {
  ARCHIVED_ROSTER_ROOM, ARCHIVED_ROSTER_TITLE, LONG_EMAIL, LONG_NAME,
  ROSTER_CURSOR, ROSTER_ROOM, ROSTER_STUDENT, ROSTER_TITLE,
} from './e2e-classroom-roster-data'

const createdAt = '2026-09-01T00:00:00Z'
const rooms: Classroom[] = [
  { id: ROSTER_ROOM, name: ROSTER_TITLE, year_label: null, description: null, is_archived: false, created_at: createdAt, updated_at: createdAt, ai_model_missing: false, student_count: 3, active_activity_count: 1, next_closes_at: null },
  { id: ARCHIVED_ROSTER_ROOM, name: ARCHIVED_ROSTER_TITLE, year_label: null, description: null, is_archived: true, created_at: createdAt, updated_at: createdAt, ai_model_missing: false, student_count: 1, active_activity_count: 0, next_closes_at: null },
]

const firstStudent: StudentRow = {
  id: ROSTER_STUDENT, email: LONG_EMAIL, display_name: LONG_NAME, student_number: '12345678A',
  has_account: true, disabled: false, completed_conversations: 1,
}
const otherStudents: StudentRow[] = [
  { ...firstStudent, id: '00000000-0000-4000-8000-000000000212', email: 'pending@example.com', display_name: '合成待加入學生',
    student_number: '12345678B', has_account: false, completed_conversations: 0 },
  { ...firstStudent, id: '00000000-0000-4000-8000-000000000213', email: 'later@example.com', display_name: '合成第二頁學生',
    student_number: '12345678C', completed_conversations: 0 },
]

const activity: ListedActivity = {
  id: '00000000-0000-4000-8000-000000000221', title: '合成討論活動', description: '',
  topic_ids: ['00000000-0000-4000-8000-000000000231'], opens_at: null, closes_at: null,
  classroom_id: ROSTER_ROOM, status: 'published', is_archived: false, created_at: createdAt,
  students_participating: 1, students_total: 3,
}

function error(status: number, code: string) {
  return HttpResponse.json({ error: { code, request_id: 'e2e-classroom-roster' } }, { status })
}

export function mockClassroomRoster(worker: SetupWorker, scenario: 'roster' | 'error-then-empty', admin: boolean) {
  worker.use(
    http.get('/api/classrooms/:id', ({ params }) => {
      const room = rooms.find((item) => item.id === params.id)
      if (!room) return new HttpResponse(null, { status: 404 })
      return HttpResponse.json({ ...room, ...(room.is_archived ? { student_count: 1, joined_count: 1, never_logged_in_count: 0 } : { student_count: 3, joined_count: 2, never_logged_in_count: 1 }) })
    }),
    http.get('/api/classrooms', () => HttpResponse.json(rooms)),
    http.get('/api/dashboard/class', ({ request }) => {
      const active = new URL(request.url).searchParams.get('classroom_id') === ROSTER_ROOM
      const counts = { students_total: active ? 3 : 1, students_participating: active ? 1 : 0 }
      const stats: ClassDashboard = admin
        ? { masked: true, ...counts, activities: active ? [{ activity_id: activity.id, title: activity.title, topics: [] }] : [] }
        : { masked: false, ...counts, completed: active ? 1 : 0, activities: active ? [{ activity_id: activity.id, title: activity.title, completed: 1, topics: [] }] : [] }
      return HttpResponse.json(stats)
    }),
    http.get('/api/activities', ({ request }) => {
      const params = new URL(request.url).searchParams
      const items = params.get('classroom_id') === ROSTER_ROOM && params.get('archived') !== 'true' ? [activity] : []
      return HttpResponse.json({ items, next_cursor: null })
    }),
    http.get('/api/summaries', () => HttpResponse.json({ items: [], next_cursor: null })),
    http.get('/api/classrooms/:id/students', async ({ params, request }) => {
      if (params.id === ARCHIVED_ROSTER_ROOM) {
        return HttpResponse.json({ items: [firstStudent], next_cursor: null, total: 1 })
      }
      if (params.id !== ROSTER_ROOM) return error(404, 'not_found')
      if (scenario === 'error-then-empty') {
        if (sessionStorage.getItem('e2e-classroom-roster-loading') === 'pending') {
          await new Promise<void>((resolve) => window.addEventListener('e2e-roster-resume', () => resolve(), { once: true }))
        }
        if (sessionStorage.getItem('e2e-classroom-roster-retry') !== 'ready') return error(500, 'internal')
        return HttpResponse.json({ items: [], next_cursor: null, total: 0 })
      }
      const search = new URL(request.url).searchParams
      const query = search.get('q')?.toLowerCase()
      const matches = [firstStudent, ...otherStudents].filter((row) =>
        !query || [row.email, row.display_name].some((value) => value?.toLowerCase().includes(query)),
      )
      if (search.has('cursor') && search.get('cursor') !== ROSTER_CURSOR) return error(400, 'invalid_cursor')
      const offset = search.has('cursor') ? 2 : 0
      return HttpResponse.json({
        items: matches.slice(offset, offset + 2), total: matches.length,
        next_cursor: matches.length > offset + 2 ? ROSTER_CURSOR : null,
      })
    }),
  )
}
