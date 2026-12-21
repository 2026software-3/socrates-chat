import { http, HttpResponse } from 'msw'
import type { Classroom } from '@/lib/types'
import type { SetupWorker } from 'msw/browser'

const createdAt = '2026-09-01T00:00:00Z'
const statistics = { student_count: 0, joined_count: 0, never_logged_in_count: 0 }

function classroom(index: number, name: string, archived = false): Classroom {
  return {
    id: `00000000-0000-4000-8000-00000000010${index}`,
    name,
    year_label: null,
    description: null,
    is_archived: archived,
    created_at: createdAt,
    updated_at: createdAt,
  }
}

/** 每個 Playwright 頁面各自持有一份合成教室資料。 */
export function mockClassrooms(worker: SetupWorker, scenario: 'management' | 'error-then-empty') {
  const rooms = scenario === 'management'
    ? [classroom(1, '合成 A 班'), classroom(2, '合成 B 班'), classroom(3, '合成 C 班'), classroom(4, '合成封存班', true)]
    : []
  let nextId = 5
  const error = (status: number, code: string) =>
    HttpResponse.json({ error: { code, request_id: 'e2e-classrooms' } }, { status })

  worker.use(
    http.get('/api/classrooms', () => {
      if (scenario === 'error-then-empty' && sessionStorage.getItem('e2e-classrooms-retry') !== 'ready') {
        return error(500, 'internal')
      }
      return HttpResponse.json(rooms)
    }),
    http.post<never, { name: string }>('/api/classrooms', async ({ request }) => {
      const { name } = await request.json()
      if (rooms.some((room) => room.name === name)) return error(409, 'classroom_name_taken')
      const room = classroom(nextId++, name)
      rooms.push(room)
      return HttpResponse.json({ ...room, ...statistics }, { status: 201 })
    }),
    http.patch<{ id: string }, Partial<Pick<Classroom, 'name' | 'year_label' | 'description' | 'is_archived'>>>(
      '/api/classrooms/:id', async ({ params, request }) => {
        const room = rooms.find(({ id }) => id === params.id)
        if (!room) return error(404, 'not_found')
        Object.assign(room, await request.json())
        return HttpResponse.json({ ...room, ...statistics })
      },
    ),
    http.delete<{ id: string }, { confirm_name: string }>('/api/classrooms/:id', async ({ params, request }) => {
      const index = rooms.findIndex(({ id }) => id === params.id)
      const room = rooms[index]
      if (!room) return error(404, 'not_found')
      if ((await request.json()).confirm_name !== room.name) return error(400, 'invalid_confirmation')
      rooms.splice(index, 1)
      return new HttpResponse(null, { status: 204 })
    }),
  )
}
