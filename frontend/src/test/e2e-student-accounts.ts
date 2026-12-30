import { http, HttpResponse } from 'msw'
import type { SetupWorker } from 'msw/browser'
import type { StudentRow } from '@/lib/types'
import {
  ACCOUNT_CURSOR, ACCOUNT_NAME, ACCOUNT_NUMBER, ACCOUNT_PASSWORD, ACCOUNTS_RELEASE,
  ACTIVE_ROOM, ARCHIVED_ROOM, LONG_ACCOUNT_EMAIL, LONG_ACCOUNT_NAME, POINT_GRANT_REQUESTS,
} from './e2e-student-accounts-data'

export function mockStudentAccounts(worker: SetupWorker, scenario: string) {
  const rows: StudentRow[] = [
    { id: '10000000-0000-4000-8000-000000000001', display_name: ACCOUNT_NAME, email: 'student-a@example.test', student_number: ACCOUNT_NUMBER, has_account: true, disabled: false, completed_conversations: 2 },
    { id: '10000000-0000-4000-8000-000000000002', display_name: LONG_ACCOUNT_NAME, email: LONG_ACCOUNT_EMAIL, student_number: '12345678B', has_account: true, disabled: true, completed_conversations: 0 },
    { id: '10000000-0000-4000-8000-000000000003', display_name: null, email: null, student_number: '12345678C', has_account: true, disabled: false, completed_conversations: 0 },
    { id: '10000000-0000-4000-8000-000000000004', display_name: '合成學生丁', email: 'student-d@example.test', student_number: '12345678D', has_account: true, disabled: false, completed_conversations: 0 },
  ]
  const removed = new Set<string>()
  const rooms = [
    { id: ACTIVE_ROOM, name: '合成開放教室', is_archived: false },
    { id: ARCHIVED_ROOM, name: '合成封存教室', is_archived: true },
  ].map((room) => ({ ...room, year_label: null, description: null, created_at: '2026-01-01T00:00:00Z', updated_at: '2026-01-01T00:00:00Z', ai_model_missing: false, student_count: 0, active_activity_count: 0, next_closes_at: null }))
  const failure = (status: number, code: string) => HttpResponse.json({ error: { code, request_id: 'e2e-834' } }, { status })
  const firstRead = scenario === 'error'
    ? new Promise<void>((resolve) => window.addEventListener(ACCOUNTS_RELEASE, () => resolve(), { once: true }))
    : null
  let nextFailed = false
  worker.use(
    http.post('/api/admin/students/:id/points', async ({ request }) => {
      const requests = JSON.parse(sessionStorage.getItem(POINT_GRANT_REQUESTS) ?? '[]') as unknown[]
      requests.push(await request.json())
      sessionStorage.setItem(POINT_GRANT_REQUESTS, JSON.stringify(requests))
      return requests.length === 1 ? failure(500, 'internal') : new HttpResponse(null, { status: 204 })
    }),
    http.get('/api/classrooms', () => HttpResponse.json(scenario === 'no-classrooms' ? [] : rooms)),
    http.post('/api/classrooms/:id/roster/import', ({ params }) => {
      if (params.id !== ACTIVE_ROOM) return failure(404, 'not_found')
      return HttpResponse.json({
        added: 1, existing: 0, errors: 0, invalid: [],
        credentials: [{ student_number: ACCOUNT_NUMBER, temporary_password: ACCOUNT_PASSWORD }],
      })
    }),
    http.get('/api/classrooms/:id/students', async ({ params, request }) => {
      if (params.id === ARCHIVED_ROOM) return HttpResponse.json({ items: [rows[0]], next_cursor: null, total: 1 })
      if (firstRead) {
        await firstRead
        if (!sessionStorage.getItem('e2e-834-retry')) return failure(500, 'internal')
        return HttpResponse.json({ items: [], next_cursor: null, total: 0 })
      }
      const query = new URL(request.url).searchParams
      const q = query.get('q')?.toLowerCase()
      const cursor = query.get('cursor')
      if (cursor && cursor !== ACCOUNT_CURSOR) return failure(400, 'invalid_cursor')
      if (cursor && scenario === 'page-error' && !nextFailed) {
        nextFailed = true
        return failure(500, 'internal')
      }
      const matching = rows.filter((row) => !removed.has(row.id) &&
        (!q || [row.display_name, row.email].some((value) => value?.toLowerCase().includes(q))))
      const start = cursor ? 3 : 0
      return HttpResponse.json({ items: matching.slice(start, start + 3), total: matching.length, next_cursor: matching.length > start + 3 ? ACCOUNT_CURSOR : null })
    }),
    http.delete('/api/classrooms/:id/roster/:identifier', ({ params }) => {
      const student = rows.find(({ id, email }) => id === params.identifier || email === params.identifier)
      if (params.id !== ACTIVE_ROOM || !student) return failure(404, 'not_found')
      removed.add(student.id)
      return new HttpResponse(null, { status: 204 })
    }),
    http.delete<{ id: string }, { confirm_student_number: string }>('/api/students/:id', async ({ params, request }) => {
      const student = rows.find(({ id }) => id === params.id)
      if (!student) return failure(404, 'not_found')
      if ((await request.json()).confirm_student_number.toUpperCase() !== student.student_number) return failure(400, 'confirmation_mismatch')
      removed.add(student.id)
      return new HttpResponse(null, { status: 204 })
    }),
    http.put<{ id: string }, { disabled: boolean }>('/api/admin/users/:id/status', async ({ params, request }) => {
      const student = rows.find(({ id }) => id === params.id)
      if (!student) return failure(404, 'not_found')
      student.disabled = (await request.json()).disabled
      return new HttpResponse(null, { status: 204 })
    }),
    http.post('/api/admin/users/reset-password', async ({ request }) => {
      const { email } = await request.json() as { email?: string }
      return HttpResponse.json({ email: email ?? null, temporary_password: ACCOUNT_PASSWORD })
    }),
  )
}
