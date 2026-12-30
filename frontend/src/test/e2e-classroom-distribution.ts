import { http, HttpResponse } from 'msw'
import type { SetupWorker } from 'msw/browser'
import type { ActivityDistribution, AdminClassDashboard, TeacherClassDashboard, TopicDistribution } from '@/lib/types'
import type { ActiveJob } from '@/features/jobs/active-jobs'
import { ACTIVITY_ROOM, ACTIVITY_TITLES, ARCHIVED_ACTIVITY_ROOM } from './e2e-classroom-activities-data'
import { mockClassroomActivities } from './e2e-classroom-activities'
import {
  ARCHIVED_ROOM_ACTIVITY, DISTRIBUTION_ACTIVITY, DISTRIBUTION_TOPIC, LONG_CLAIM, LONG_REASON, OTHER_ACTIVITY,
} from './e2e-classroom-distribution-data'

/** 14 人完成：10 人已歸群、2 人尚未分組、2 人未表態（其中 1 人還沒歸群，不在 claims 裡）。 */
const firstTopic: TopicDistribution = {
  topic_id: DISTRIBUTION_TOPIC, title: '電車難題', completed: 14, students_participating: 14, students_without_position: 2, ungrouped: 2,
  claims: [
    { name: LONG_CLAIM, other: false, no_position: false, count: 6, reasons: [LONG_REASON, '合成理由：也要衡量對其他人的影響。'] },
    { name: '優先保護個人權利', other: false, no_position: false, count: 3, reasons: ['合成理由：尊重每個人的選擇。'] },
    { name: null, other: true, no_position: false, count: 1, reasons: [] },
    { name: '未明確表態', other: false, no_position: true, count: 1, reasons: ['合成理由：都可以。'] },
  ],
}
/** 後端最多列 6 群實質主張，其餘併成「其他」；每段都要分得出來。 */
const manyClaimsTopic: TopicDistribution = {
  ...firstTopic, completed: 34, students_participating: 34, students_without_position: 3, ungrouped: 2,
  claims: [
    ...['救更多人比較重要', '不能主動傷害人', '看有沒有其他辦法', '由當事人自己決定', '應該照規定處理', '沒有人該負責'].map((name, index) => ({
      name, other: false, no_position: false, count: 7 - index, reasons: [`合成理由：支持「${name}」。`],
    })),
    { name: null, other: true, no_position: false, count: 2, reasons: ['合成理由：其他想法。'] },
  ],
}
const secondTopic: TopicDistribution = {
  topic_id: '00000000-0000-4000-8000-000000000321', title: '自由意志與責任', completed: 0, students_participating: 0, students_without_position: 0, claims: [], ungrouped: 0,
}
const activities: ActivityDistribution[] = [
  { activity_id: DISTRIBUTION_ACTIVITY, title: ACTIVITY_TITLES.published, completed: 14, topics: [firstTopic, secondTopic] },
  { activity_id: OTHER_ACTIVITY, title: ACTIVITY_TITLES.closed, completed: 4, topics: [{
    ...firstTopic, completed: 4, students_participating: 4, students_without_position: 0, ungrouped: 0, claims: [{ name: '另一活動的合成主張', other: false, no_position: false, count: 4, reasons: [] }],
  }] },
]

export function mockClassroomDistribution(worker: SetupWorker, scenario: string, admin: boolean) {
  mockClassroomActivities(worker, 'management')
  let registered = false
  const jobStatus = () => {
    const status = sessionStorage.getItem('e2e-distribution-job')
    return status === 'ready' || status === 'failed' ? status : 'pending'
  }
  const error = (status: number, code: string) => HttpResponse.json({ error: { code, request_id: 'e2e-distribution' } }, { status })

  const job = (): ActiveJob => ({
    id: 'e2e-regroup', kind: 'regroup', status: jobStatus(), label_key: 'jobs.regroup',
    scope: { classroom_id: ACTIVITY_ROOM, activity_id: DISTRIBUTION_ACTIVITY, topic_id: DISTRIBUTION_TOPIC },
    started_at: '2026-11-02T01:00:00Z', finished_at: jobStatus() !== 'pending' ? '2026-11-02T01:01:00Z' : null, retryable: false,
  })

  worker.use(
    http.get('/api/dashboard/class', async ({ request }) => {
      const room = new URL(request.url).searchParams.get('classroom_id')
      if (scenario === 'read-error') {
        if (!sessionStorage.getItem('e2e-distribution-read')) {
          await new Promise<void>((resolve) => window.addEventListener('e2e-distribution-release', () => resolve(), { once: true }))
        }
        if (sessionStorage.getItem('e2e-distribution-read') !== 'retry') return error(500, 'internal')
      }
      if (admin) {
        const participation: AdminClassDashboard = {
          masked: true, students_total: 18, students_participating: 14,
          activities: activities.map(({ activity_id, title, topics }) => ({
            activity_id, title,
            topics: topics.map(({ topic_id, title, students_participating }) => ({ topic_id, title, students_participating })),
          })),
        }
        return HttpResponse.json(participation)
      }
      const dashboard: TeacherClassDashboard = { masked: false, students_total: 18, students_participating: 0, completed: 0, activities: [] }
      if (scenario === 'read-error') return HttpResponse.json(dashboard)
      if (room === ARCHIVED_ACTIVITY_ROOM) {
        return HttpResponse.json({ ...dashboard, completed: 14, students_participating: 14, activities: [
          { activity_id: ARCHIVED_ROOM_ACTIVITY, title: ACTIVITY_TITLES.draft, completed: 14, topics: [firstTopic] },
        ] })
      }
      if (room !== ACTIVITY_ROOM) return error(404, 'not_found')
      const [first, second] = activities
      if (scenario === 'many-claims') {
        return HttpResponse.json({ ...dashboard, students_total: 40, completed: 34, students_participating: 34, activities: [{ ...first, topics: [manyClaimsTopic, secondTopic] }] })
      }
      const updated = registered && jobStatus() === 'ready'
      return HttpResponse.json({ ...dashboard, completed: 18, students_participating: 14, activities: [
        { ...first, topics: [{ ...firstTopic, ungrouped: updated ? 0 : 2 }, secondTopic] }, second,
      ] })
    }),
    http.post('/api/dashboard/class/regroup', async ({ request }) => {
      const input = await request.json() as { activity_id: string; topic_id: string }
      if (admin) return error(403, 'no_permission')
      if (input.activity_id !== DISTRIBUTION_ACTIVITY || input.topic_id !== DISTRIBUTION_TOPIC) return error(404, 'not_found')
      if (scenario === 'regroup-error') return error(429, 'ai_usage_exceeded')
      registered = true
      return HttpResponse.json({ job_id: 'e2e-regroup', status: 'pending' }, { status: 202 })
    }),
    http.get('/api/ai-jobs/e2e-regroup', () => HttpResponse.json({
      ...job(), error_code: jobStatus() === 'failed' ? 'ai_unavailable' : null,
    })),
    http.get('/api/ai-jobs/active', () => HttpResponse.json({ jobs: registered ? [job()] : [] })),
  )
}
