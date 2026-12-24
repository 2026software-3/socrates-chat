import { http, HttpResponse } from 'msw'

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
