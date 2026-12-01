import { http, HttpResponse } from 'msw'

export const STUDENT_TASK_SCENARIO = 'socrates:e2e-student-tasks'
const CLAIMED = 'socrates:e2e-task-claimed'
const TASKS = ['daily', 'weekly'].flatMap((period) =>
  [3, 0, 3, 3, 1].map((progress, i) => ({
    id: `${period}-${i}`,
    period,
    period_start: '2026-11-02',
    goal: 3,
    reward: 10 + i,
    progress,
    claimed: i === 2 || i === 3,
  })),
)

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
      task.id === 'daily-0' && localStorage.getItem(CLAIMED) ? { ...task, claimed: true } : task,
    ))
  }),
  http.get('/api/points', () => {
    if (!scenario()) return
    return HttpResponse.json({ balance: localStorage.getItem(CLAIMED) ? 138 : 128 })
  }),
  http.get('/api/parts', () => {
    if (scenario()) return HttpResponse.json([])
  }),
  http.post('/api/tasks/daily-0/claim', async ({ request }) => {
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
