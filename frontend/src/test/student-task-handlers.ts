import { http, HttpResponse } from 'msw'
import { ACHIEVEMENTS } from './student-achievements-data'

export const STUDENT_TASK_SCENARIO = 'socrates:e2e-student-tasks'
const CLAIMED = 'socrates:e2e-task-claimed'
const TASKS = [
  { id: 'daily_dialogue', period: 'daily', condition: 'conversations', period_start: '2026-11-02', goal: 1, reward: 5, progress: 1, claimed: false },
  { id: 'daily_second_dialogue', period: 'daily', condition: 'conversations', period_start: '2026-11-02', goal: 2, reward: 5, progress: 1, claimed: false },
  { id: 'daily_practice', period: 'daily', condition: 'practices', period_start: '2026-11-02', goal: 1, reward: 5, progress: 0, claimed: false },
  { id: 'weekly_dialogue', period: 'weekly', condition: 'conversations', period_start: '2026-11-02', goal: 5, reward: 20, progress: 2, claimed: false },
  { id: 'weekly_active_days', period: 'weekly', condition: 'active_days', period_start: '2026-11-02', goal: 3, reward: 10, progress: 2, claimed: false },
  { id: 'weekly_topics', period: 'weekly', condition: 'topics', period_start: '2026-11-02', goal: 3, reward: 15, progress: 2, claimed: false },
  { id: 'weekly_practice', period: 'weekly', condition: 'practices', period_start: '2026-11-02', goal: 3, reward: 10, progress: 0, claimed: false },
  { id: 'weekly_daily_tasks', period: 'weekly', condition: 'daily_task_claims', period_start: '2026-11-02', goal: 3, reward: 10, progress: 1, claimed: false },
]

const DAILY = [
  { date: '2026-10-27', earned: 10, spent: 0 },
  { date: '2026-10-28', earned: 20, spent: 0 },
  { date: '2026-10-29', earned: 0, spent: 0 },
  { date: '2026-10-30', earned: 10, spent: 40 },
  { date: '2026-10-31', earned: 30, spent: 0 },
  { date: '2026-11-01', earned: 25, spent: 3 },
  { date: '2026-11-02', earned: 10, spent: 0 },
]
const HISTORY = [
  { created_at: '2026-11-02T00:40:00Z', source: 'conversation', task_period: null, delta: 10, balance_after: 128 },
  { created_at: '2026-11-01T12:30:00Z', source: 'task', task_period: 'weekly', delta: 20, balance_after: 118 },
  { created_at: '2026-11-01T06:15:00Z', source: 'admin_adjustment', task_period: null, delta: -3, balance_after: 98 },
  { created_at: '2026-11-01T02:05:00Z', source: 'task', task_period: 'daily', delta: 5, balance_after: 101 },
  { created_at: '2026-10-31T08:20:00Z', source: 'achievement', task_period: null, delta: 30, balance_after: 96 },
  { created_at: '2026-10-30T09:00:00Z', source: 'purchase', task_period: null, delta: -40, balance_after: 66 },
  { created_at: '2026-10-30T03:10:00Z', source: 'conversation', task_period: null, delta: 10, balance_after: 106 },
]

function failure(requestId: string) {
  return HttpResponse.json({ error: { code: 'internal', request_id: requestId } }, { status: 500 })
}

function scenario() {
  return localStorage.getItem(STUDENT_TASK_SCENARIO)
}

export const studentTaskHandlers = [
  http.get('/api/tasks', () => {
    const current = scenario()
    if (!current) return
    if (current === 'error') {
      return HttpResponse.json({ error: { code: 'internal', request_id: 'e2e-tasks' } }, { status: 500 })
    }
    if (current === 'empty') return HttpResponse.json([])
    return HttpResponse.json(TASKS.map((task) =>
      task.id === 'daily_dialogue' && localStorage.getItem(CLAIMED) ? { ...task, claimed: true } : task,
    ))
  }),
  http.get('/api/points', () => {
    if (!scenario()) return
    return HttpResponse.json({ balance: localStorage.getItem(CLAIMED) ? 133 : 128 })
  }),
  http.get('/api/points/daily', () => {
    const current = scenario()
    if (!current) return
    if (current === 'history-error') return failure('e2e-daily')
    return HttpResponse.json(current === 'empty' ? DAILY.map((day) => ({ ...day, earned: 0, spent: 0 })) : DAILY)
  }),
  http.get('/api/points/history', ({ request }) => {
    const current = scenario()
    if (!current) return
    if (current === 'history-error') return failure('e2e-history')
    if (current === 'empty') return HttpResponse.json({ items: [], next_cursor: null })
    const params = new URL(request.url).searchParams
    const direction = params.get('direction')
    if (direction) {
      const items = HISTORY.filter(({ delta }) => direction === 'earned' ? delta > 0 : delta < 0)
      return HttpResponse.json({ items, next_cursor: null })
    }
    return HttpResponse.json(params.get('cursor')
      ? { items: HISTORY.slice(6), next_cursor: null }
      : { items: HISTORY.slice(0, 6), next_cursor: 'e2e-next' })
  }),
  http.get('/api/achievements', () => {
    const current = scenario()
    if (!current) return
    if (current === 'achievements-error') return failure('e2e-achievements')
    return HttpResponse.json(current === 'empty' ? [] : ACHIEVEMENTS)
  }),
  http.get('/api/parts', () => {
    if (scenario()) return HttpResponse.json([])
  }),
  http.post('/api/tasks/daily_dialogue/claim', async ({ request }) => {
    if (scenario() !== 'tasks') return
    const body = await request.json() as { period_start: string }
    const task = TASKS[0]!
    if (body.period_start !== task.period_start || localStorage.getItem(CLAIMED)) {
      return HttpResponse.json({ error: { code: 'conflict', request_id: 'e2e-claim' } }, { status: 409 })
    }
    localStorage.setItem(CLAIMED, 'true')
    return HttpResponse.json({ ...task, claimed: true })
  }),
]
