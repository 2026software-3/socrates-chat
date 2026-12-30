import { http, HttpResponse } from 'msw'
import type { Classroom, ClassroomListItem } from '@/lib/types'
import type { SetupWorker } from 'msw/browser'

const createdAt = '2026-09-01T00:00:00Z'
const statistics = { student_count: 0, joined_count: 0, never_logged_in_count: 0 }

type CardStatistics = Pick<ClassroomListItem, 'student_count' | 'active_activity_count' | 'next_closes_at'>
type Scenario = 'management' | 'long-text' | 'error-then-empty'

function classroom(index: number, name: string, archived = false, card: Partial<CardStatistics> = {}): ClassroomListItem {
  return {
    id: `00000000-0000-4000-8000-00000000010${index}`,
    name,
    year_label: null,
    description: null,
    is_archived: archived,
    created_at: createdAt,
    updated_at: createdAt,
    ai_model_missing: false,
    student_count: 0,
    active_activity_count: 0,
    next_closes_at: null,
    ...card,
  }
}

const busy = { student_count: 56, active_activity_count: 2, next_closes_at: '2026-11-26T04:00:00Z' }

/** 各情境的初始教室：合成 B 班是新建的空教室，合成 C 班只有尚未開放的活動。 */
const initialRooms: Record<Scenario, () => ClassroomListItem[]> = {
  management: () => [
    classroom(1, '合成 A 班', false, busy),
    classroom(2, '合成 B 班'),
    classroom(3, '合成 C 班', false, { student_count: 38, next_closes_at: '2026-12-05T04:00:00Z' }),
    classroom(4, '合成封存班', true, { ...busy, student_count: 42 }),
  ],
  'long-text': () => [
    {
      ...classroom(1, `合成長名稱${'教室'.repeat(20)}${'LongClassroomName'.repeat(4)}`, false, {
        student_count: 123456, active_activity_count: 1234, next_closes_at: '2027-12-30T04:00:00Z',
      }),
      description: `${'合成說明'.repeat(20)}${'LongDescription'.repeat(6)}`,
    },
    classroom(2, '合成短名稱班'),
    classroom(3, '合成 C 班', false, busy),
  ],
  'error-then-empty': () => [],
}

/** 每個 Playwright 頁面各自持有一份合成教室資料。 */
export function mockClassrooms(worker: SetupWorker, scenario: Scenario) {
  const rooms = initialRooms[scenario]()
  let nextId = 5
  const error = (status: number, code: string) =>
    HttpResponse.json({ error: { code, request_id: 'e2e-classrooms' } }, { status })

  worker.use(
    http.get('/api/classrooms/:id', ({ params }) => {
      const room = rooms.find((item) => item.id === params.id)
      if (!room) return new HttpResponse(null, { status: 404 })
      return HttpResponse.json({ ...room, ...statistics })
    }),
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
