import { http, HttpResponse } from 'msw'
import type { SetupWorker } from 'msw/browser'
import type { Activity, Classroom, ListedActivity, Topic } from '@/lib/types'

import {
  ACTIVITY_CURSOR, ACTIVITY_ROOM, ACTIVITY_TITLES, ARCHIVED_ACTIVITY_ROOM, CLOSING_ACTIVITIES,
} from './e2e-classroom-activities-data'

const created = '2026-09-01T00:00:00Z'
const topics: Topic[] = ['電車難題', '自由意志與責任', '分配正義', '公共利益', '道德判斷'].map((title, index) => ({
  id: `00000000-0000-4000-8000-00000000032${index}`, title, description: '', is_active: true,
  title_pending: false, pending_questions: [],
}))
const rooms: Classroom[] = [ACTIVITY_ROOM, ARCHIVED_ACTIVITY_ROOM].map((id, index) => ({
  id, name: index ? '合成封存活動班' : '合成討論活動班', year_label: null, description: null,
  is_archived: Boolean(index), created_at: created, updated_at: created,
  ai_model_missing: false, student_count: 28, active_activity_count: index ? 0 : 1, next_closes_at: null,
}))
const states = ['draft', 'published', 'closed', 'archived', 'long'] as const
const PARTICIPATING = { draft: 0, published: 22, closed: 26, archived: 0, long: 0 } as const
const WRITABLE_FIELDS = ['title', 'description', 'topic_ids', 'opens_at', 'closes_at'] as const
type ActivityFields = Pick<Activity, typeof WRITABLE_FIELDS[number]>

export function mockClassroomActivities(worker: SetupWorker, scenario: string) {
  const activities: ListedActivity[] = states.map((state, index) => ({
    id: `00000000-0000-4000-8000-00000000033${index}`, classroom_id: ACTIVITY_ROOM,
    title: ACTIVITY_TITLES[state], description: state === 'long' ? '合成說明'.repeat(35) : '',
    topic_ids: topics.slice(0, state === 'long' ? 5 : index + 1).map(({ id }) => id),
    status: state === 'archived' || state === 'long' ? 'draft' : state,
    is_archived: state === 'archived', opens_at: null, created_at: created,
    closes_at: scenario === 'expires' && state === 'closed' ? '2026-11-02T02:00:00Z' : null,
    students_participating: PARTICIPATING[state], students_total: 28,
  }))
  activities.push({ ...activities[0]!, id: '00000000-0000-4000-8000-000000000339', classroom_id: ARCHIVED_ACTIVITY_ROOM })
  if (scenario === 'closing') {
    // 排在最後面，證明卡片不靠列表第一頁
    activities.push(...CLOSING_ACTIVITIES.map(([title, hours], index) => ({
      ...activities[1]!, id: `00000000-0000-4000-8000-00000000035${index}`, title,
      closes_at: new Date(Date.now() + hours * 3_600_000).toISOString(),
    })))
  }
  let failedPublish = false
  const error = (status: number, code: string) => HttpResponse.json({ error: { code, request_id: 'e2e-activities' } }, { status })
  worker.use(
    http.get('/api/classrooms/:id', ({ params }) => {
      const room = rooms.find((item) => item.id === params.id)
      if (!room) return new HttpResponse(null, { status: 404 })
      return HttpResponse.json({ ...room, student_count: 38, joined_count: 35, never_logged_in_count: 3 })
    }),
    http.get('/api/classrooms', () => HttpResponse.json(rooms)),
    http.get('/api/topics', () => HttpResponse.json(topics)),
    http.get('/api/summaries', () => HttpResponse.json({ items: [], next_cursor: null })),
    http.get('/api/activities', async ({ request }) => {
      const query = new URL(request.url).searchParams
      if (scenario === 'error-then-empty') {
        if (!sessionStorage.getItem('e2e-activities-loading')) {
          await new Promise<void>((resolve) => window.addEventListener('e2e-activities-resume', () => resolve(), { once: true }))
        }
        return sessionStorage.getItem('e2e-activities-retry')
          ? HttpResponse.json({ items: [], next_cursor: null })
          : error(500, 'internal')
      }
      const before = query.get('closes_before')
      if (before) {
        const closing = activities.filter((activity) => activity.classroom_id === query.get('classroom_id') &&
          activity.status === 'published' && !activity.is_archived && activity.closes_at !== null &&
          (activity.opens_at === null || Date.parse(activity.opens_at) <= Date.now()) &&
          Date.parse(activity.closes_at) > Date.now() && Date.parse(activity.closes_at) < Date.parse(before))
          .sort((a, b) => Date.parse(a.closes_at!) - Date.parse(b.closes_at!))
        return HttpResponse.json({ items: closing.slice(0, Number(query.get('limit') ?? 50)), next_cursor: null })
      }
      const cursor = query.get('cursor')
      if (cursor && cursor !== ACTIVITY_CURSOR) return error(400, 'invalid_cursor')
      const matches = activities.filter((activity) => activity.classroom_id === query.get('classroom_id') &&
        activity.is_archived === (query.get('archived') === 'true') &&
        (!query.has('status') || activity.status === query.get('status')))
      const page = matches.filter((activity) => cursor ? activity.title === ACTIVITY_TITLES.long : activity.title !== ACTIVITY_TITLES.long)
      return HttpResponse.json({
        items: query.has('limit') ? matches : page,
        next_cursor: !cursor && page.length < matches.length && !query.has('limit') ? ACTIVITY_CURSOR : null,
      })
    }),
    http.post('/api/activities', async ({ request }) => {
      const { classroom_id, ...fields } = await request.json() as Partial<ActivityFields> & Pick<Activity, 'classroom_id'>
      if (classroom_id !== ACTIVITY_ROOM) return error(400, 'invalid_classroom')
      const activity: ListedActivity = {
        id: '00000000-0000-4000-8000-000000000340', classroom_id, status: 'draft', is_archived: false, created_at: created,
        title: '', description: '', topic_ids: [], opens_at: null, closes_at: null,
        students_participating: 0, students_total: 28, ...fields,
      }
      activities.unshift(activity)
      return HttpResponse.json(activity, { status: 201 })
    }),
    http.patch('/api/activities/:id', async ({ params, request }) => {
      const activity = activities.find(({ id, classroom_id }) => id === params.id && classroom_id === ACTIVITY_ROOM)
      if (!activity) return error(404, 'not_found')
      Object.assign(activity, await request.json() as Partial<ActivityFields>)
      return HttpResponse.json(activity)
    }),
    http.post('/api/activities/:id/:action', ({ params }) => {
      const activity = activities.find(({ id, classroom_id }) => id === params.id && classroom_id === ACTIVITY_ROOM)
      if (!activity) return error(404, 'not_found')
      switch (params.action) {
        case 'publish':
          if (scenario === 'publish-fails' && !failedPublish) {
            failedPublish = true
            return error(500, 'internal')
          }
          activity.status = 'published'
          break
        case 'close': activity.status = 'closed'; break
        case 'archive': activity.is_archived = true; break
        case 'unarchive': activity.is_archived = false; break
        default: return error(404, 'not_found')
      }
      return HttpResponse.json(activity)
    }),
    http.delete('/api/activities/:id', async ({ params, request }) => {
      const index = activities.findIndex(({ id }) => id === params.id)
      const body = await request.json() as { confirm_title: string }
      if (activities[index]?.title !== body.confirm_title) return error(400, 'invalid_confirmation')
      activities.splice(index, 1)
      return new HttpResponse(null, { status: 204 })
    }),
  )
}
