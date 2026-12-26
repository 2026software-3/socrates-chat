import { screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { beforeEach, describe, expect, it } from 'vitest'
import { mockMe, makeMe, renderApp } from '@/test/render'
import { server } from '@/test/server'

const tasks = [
  { id: 'daily_dialogue', period: 'daily', condition: 'conversations', goal: 1, reward: 5, period_start: '2026-11-07', progress: 1, claimed: false },
  { id: 'weekly_dialogue', period: 'weekly', condition: 'conversations', goal: 5, reward: 20, period_start: '2026-11-02', progress: 1, claimed: false },
]

const allTasks = [
  { id: 'daily_dialogue', period: 'daily', condition: 'conversations', goal: 1, reward: 5 },
  { id: 'daily_second_dialogue', period: 'daily', condition: 'conversations', goal: 2, reward: 5 },
  { id: 'daily_practice', period: 'daily', condition: 'practices', goal: 1, reward: 5 },
  { id: 'weekly_dialogue', period: 'weekly', condition: 'conversations', goal: 5, reward: 20 },
  { id: 'weekly_active_days', period: 'weekly', condition: 'active_days', goal: 3, reward: 10 },
  { id: 'weekly_topics', period: 'weekly', condition: 'topics', goal: 3, reward: 15 },
  { id: 'weekly_practice', period: 'weekly', condition: 'practices', goal: 3, reward: 10 },
  { id: 'weekly_daily_tasks', period: 'weekly', condition: 'daily_task_claims', goal: 3, reward: 10 },
]
const names = {
  'zh-TW': ['每日對話', '再想一題', '自主練習', '每週對話', '持續思考', '換個題目', '練習時光', '每日小成'],
  en: ['Daily Dialogue', 'One More Question', 'Solo Practice', 'Weekly Dialogue', 'Steady Thinking', 'Fresh Topics', 'Practice Time', 'Daily Habit'],
  es: ['Diálogo diario', 'Una pregunta más', 'Práctica personal', 'Diálogo semanal', 'Pensamiento constante', 'Nuevos temas', 'Tiempo de práctica', 'Hábito diario'],
} as const

// Vite may inline small SVGs, so compare with the imported asset instead of a file name.
async function iconOf(id: string) {
  const asset = await import(`../../assets/task-icons/${id}.svg`) as { default: string }
  return asset.default
}

describe('tasks', () => {
  beforeEach(() => { mockMe(makeMe({ student: true })) })

  it('groups tasks by period and counts tasks that reached their goal before claiming', async () => {
    server.use(http.get('/api/tasks', () => HttpResponse.json(tasks)))
    renderApp(null, { route: '/tasks' })

    const daily = await screen.findByRole('region', { name: '每日任務' })
    const weekly = screen.getByRole('region', { name: '每週任務' })
    expect(within(daily).getByRole('progressbar', { name: '每日任務完成進度' })).toHaveAttribute('value', '1')
    expect(within(weekly).getByRole('progressbar', { name: '每週任務完成進度' })).toHaveAttribute('value', '0')
    expect(within(weekly).getByRole('button', { name: '領取獎勵' })).toBeDisabled()
  })

  it.each(Object.entries(names))('names all eight tasks in order in %s', async (language, expected) => {
    mockMe(makeMe({ student: true }, { language: language as keyof typeof names }))
    server.use(http.get('/api/tasks', () => HttpResponse.json(allTasks.map((task) => (
      { ...task, period_start: '2026-12-21', progress: 0, claimed: false }
    )))))
    renderApp(null, { route: '/tasks' })

    await screen.findByRole('heading', { level: 3, name: expected[0] })
    expect(screen.getAllByRole('heading', { level: 3 }).map((heading) => heading.textContent)).toEqual(expected)
  })

  it('describes what each task counts next to its progress', async () => {
    server.use(http.get('/api/tasks', () => HttpResponse.json(allTasks.map((task) => (
      { ...task, period_start: '2026-12-21', progress: 1, claimed: false }
    )))))
    renderApp(null, { route: '/tasks' })

    await screen.findByText('每日對話')
    expect(screen.getAllByRole('article').map((card) => within(card).getByText(/\/\d/).textContent)).toEqual([
      '完成對話 1/1 場', '完成對話 1/2 場', '完成個人練習 1/1 場', '完成對話 1/5 場',
      '對話天數 1/3 天', '完成不同題目 1/3 題', '完成個人練習 1/3 場', '領取每日任務 1/3 次',
    ])
  })

  it('shows the decorative icon of each task in every state', async () => {
    server.use(http.get('/api/tasks', () => HttpResponse.json(allTasks.map((task, index) => (
      { ...task, period_start: '2026-12-21', progress: index % 3 ? task.goal : 0, claimed: index % 3 === 2 }
    )))))
    renderApp(null, { route: '/tasks' })

    await screen.findByText('每日對話')
    const cards = screen.getAllByRole('article')
    expect(cards).toHaveLength(allTasks.length)
    expect(cards.map((card) => within(card).getByRole('presentation').getAttribute('src')))
      .toEqual(await Promise.all(allTasks.map((task) => iconOf(task.id))))
    expect(new Set(cards.map((card) => within(card).getByRole('presentation').getAttribute('src'))).size).toBe(allTasks.length)
  })

  it('shows icons in single-column groups and none for a task it does not know', async () => {
    server.use(http.get('/api/tasks', () => HttpResponse.json([tasks[0], { ...tasks[0], id: 'daily_new' }])))
    renderApp(null, { route: '/tasks' })

    const [known, unknown] = await screen.findAllByRole('article')
    expect(within(known!).getByRole('presentation')).toHaveAttribute('src', await iconOf('daily_dialogue'))
    expect(within(unknown!).getByRole('heading', { name: '每日任務' })).toBeInTheDocument()
    expect(within(unknown!).queryByRole('presentation')).not.toBeInTheDocument()
  })

  it('caps the displayed progress at the goal and keeps the reward claimable', async () => {
    server.use(http.get('/api/tasks', () => HttpResponse.json([{ ...tasks[0], progress: 3 }])))
    renderApp(null, { route: '/tasks' })

    expect(await screen.findByText('完成對話 1/1 場')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: '領取獎勵' })).toBeEnabled()
  })

  it('hides the screens that have no data yet', async () => {
    server.use(http.get('/api/tasks', () => HttpResponse.json(tasks)))
    renderApp(null, { route: '/tasks' })

    expect(await screen.findByRole('region', { name: '每日任務' })).toBeInTheDocument()
    expect(screen.getAllByRole('tab').map((tab) => tab.textContent)).toEqual(['任務', '紀錄'])
  })

  it('does not serve the companion screens by URL', async () => {
    renderApp(null, { route: '/companion' })

    expect(await screen.findByRole('navigation', { name: '主導覽' })).toBeInTheDocument()
    expect(screen.queryByRole('img', { name: '蘇格拉底預設造型' })).not.toBeInTheDocument()
  })

  it('refreshes the existing balance and announces the reward after claiming', async () => {
    let claimed = false
    server.use(
      http.get('/api/points', () => HttpResponse.json({ balance: claimed ? 133 : 128 })),
      http.get('/api/tasks', () => HttpResponse.json([{ ...tasks[0], claimed }])),
      http.post('/api/tasks/daily_dialogue/claim', () => {
        claimed = true
        return HttpResponse.json({ ...tasks[0], claimed })
      }),
    )
    renderApp(null, { route: '/tasks' })

    const header = await screen.findByRole('banner')
    expect(await within(header).findByText('128')).toBeInTheDocument()
    await userEvent.click(await screen.findByRole('button', { name: '領取獎勵' }))
    expect(await within(header).findByText('133')).toBeInTheDocument()
    expect(screen.getAllByRole('status').some((status) => status.textContent === '已領取獎勵，獲得 5 點。')).toBe(true)
  })

  it('recovers from a claim conflict by fetching the current period before another claim', async () => {
    const periods: string[] = []
    server.use(
      http.get('/api/tasks', () => HttpResponse.json([{
        ...tasks[0], period_start: periods.length ? '2026-11-08' : '2026-11-07', claimed: periods.length > 1,
      }])),
      http.post('/api/tasks/daily_dialogue/claim', async ({ request }) => {
        const body = await request.json() as { period_start: string }
        periods.push(body.period_start)
        return periods.length === 1
          ? HttpResponse.json({ error: { code: 'conflict', request_id: 'stale-period' } }, { status: 409 })
          : HttpResponse.json({ ...tasks[0], period_start: body.period_start, claimed: true })
      }),
    )
    renderApp(null, { route: '/tasks' })
    const claim = await screen.findByRole('button', { name: '領取獎勵' })
    await userEvent.click(claim)
    expect(await screen.findByRole('button', { name: '關閉通知' })).toBeInTheDocument()
    await waitFor(() => expect(claim).toBeEnabled())
    await userEvent.click(claim)
    expect(await screen.findByText('已領取')).toBeInTheDocument()
    expect(periods).toEqual(['2026-11-07', '2026-11-08'])
  })

  it('shows progress and allows claiming a completed task once', async () => {
    let claimed = false
    server.use(
      http.get('/api/tasks', () => HttpResponse.json(tasks.map((task) => task.id === 'daily_dialogue' ? { ...task, claimed } : task))),
      http.post('/api/tasks/daily_dialogue/claim', async ({ request }) => {
        expect(await request.json()).toEqual({ period_start: '2026-11-07' })
        claimed = true
        return HttpResponse.json({ ...tasks[0], claimed: true })
      }),
    )
    renderApp(null, { route: '/tasks' })
    expect(await screen.findByText('每日對話')).toBeInTheDocument()
    await userEvent.click(within(screen.getByRole('region', { name: '每日任務' })).getByRole('button', { name: '領取獎勵' }))
    expect(await screen.findByText('已領取')).toBeInTheDocument()
    expect(screen.getByText('每週對話')).toBeInTheDocument()
  })
  it('shows a retryable loading error', async () => {
    server.use(http.get('/api/tasks', () => HttpResponse.json({ error: { code: 'internal', request_id: 't' } }, { status: 500 })))
    renderApp(null, { route: '/tasks' })
    await waitFor(() => expect(screen.getByRole('button', { name: '重試' })).toBeInTheDocument())
  })

  it('keeps the claim button disabled until the refreshed status arrives', async () => {
    let claimed = false
    let refreshing = false
    let finishRefresh = () => {}
    const refresh = new Promise<void>((resolve) => { finishRefresh = resolve })
    server.use(
      http.get('/api/tasks', async () => {
        if (claimed) {
          refreshing = true
          await refresh
        }
        return HttpResponse.json([{ ...tasks[0], claimed }])
      }),
      http.post('/api/tasks/daily_dialogue/claim', () => {
        claimed = true
        return HttpResponse.json({ ...tasks[0], claimed })
      }),
    )
    renderApp(null, { route: '/tasks' })
    const claimButton = await screen.findByRole('button', { name: '領取獎勵' })
    const enabledAfterClaim: boolean[] = []
    const observer = new MutationObserver((records) => {
      if (claimed && records.some((record) => record.oldValue !== null)) enabledAfterClaim.push(true)
    })
    observer.observe(claimButton, { attributes: true, attributeFilter: ['disabled'], attributeOldValue: true })
    await userEvent.click(claimButton)
    try {
      await waitFor(() => expect(refreshing).toBe(true))
      expect(screen.getByRole('button', { name: '領取獎勵' })).toBeDisabled()
    } finally {
      finishRefresh()
    }
    expect(await screen.findByText('已領取')).toBeInTheDocument()
    observer.disconnect()
    expect(enabledAfterClaim).toEqual([])
  })

  it('keeps the claim button disabled and offers retry when the refresh fails after claiming', async () => {
    let claimed = false
    server.use(
      http.get('/api/tasks', () => claimed
        ? HttpResponse.json({ error: { code: 'internal', request_id: 't' } }, { status: 500 })
        : HttpResponse.json([{ ...tasks[0], claimed }])),
      http.post('/api/tasks/daily_dialogue/claim', () => {
        claimed = true
        return HttpResponse.json({ ...tasks[0], claimed })
      }),
    )
    renderApp(null, { route: '/tasks' })
    await userEvent.click(await screen.findByRole('button', { name: '領取獎勵' }))
    expect(await screen.findByRole('button', { name: '重試' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: '領取獎勵' })).toBeDisabled()
  })

  it('shows the empty state when there are no tasks', async () => {
    server.use(http.get('/api/tasks', () => HttpResponse.json([])))
    renderApp(null, { route: '/tasks' })
    expect(await screen.findByText('目前沒有任務。')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: '領取獎勵' })).not.toBeInTheDocument()
  })
})

describe('task settings', () => {
  it('names every task and labels its target by what it counts', async () => {
    mockMe(makeMe({ admin: true }))
    server.use(http.get('/api/admin/tasks', () => HttpResponse.json(allTasks)))
    renderApp(null, { route: '/admin/tasks' })

    await screen.findByRole('form', { name: '每日對話' })
    const forms = screen.getAllByRole('form')
    expect(forms.map((form) => within(form).getByRole('heading').textContent)).toEqual(names['zh-TW'])
    expect(forms.map((form) => within(form).getAllByRole('spinbutton')[0])).toEqual([
      '完成場數目標', '完成場數目標', '個人練習場數目標', '完成場數目標',
      '思考天數目標', '不同題目數目標', '個人練習場數目標', '領取每日任務次數目標',
    ].map((label, index) => within(forms[index]!).getByLabelText(label)))
    expect(within(forms[2]!).getByText('每日任務')).toBeInTheDocument()
    expect(within(forms[7]!).getByText('每週任務')).toBeInTheDocument()
  })

  it('allows an administrator to update the target and reward', async () => {
    mockMe(makeMe({ admin: true }))
    server.use(
      http.get('/api/admin/tasks', () => HttpResponse.json([tasks[0]])),
      http.patch('/api/admin/tasks/daily_dialogue', async ({ request }) => {
        expect(await request.json()).toEqual({ goal: 2, reward: 8 })
        return HttpResponse.json({ ...tasks[0], goal: 2, reward: 8 })
      }),
    )
    renderApp(null, { route: '/admin/tasks' })
    const goal = await screen.findByLabelText('完成場數目標')
    const reward = screen.getByLabelText('獎勵點數')
    await userEvent.clear(goal); await userEvent.type(goal, '2')
    await userEvent.clear(reward); await userEvent.type(reward, '8')
    await userEvent.click(screen.getByRole('button', { name: '儲存' }))
    expect(await screen.findByText('設定已儲存。')).toBeInTheDocument()
  })
})
