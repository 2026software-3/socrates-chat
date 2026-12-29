import { act as reactAct, fireEvent, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { toast } from 'sonner'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { ActivitiesPanel } from '@/features/teacher/activities-page'
import { classroom, mockClassrooms, ROOM_A, renderTeacherPage } from '@/features/teacher/test-helpers'
import type { ListedActivity } from '@/lib/types'
import { apiError, chooseMenuItem, pageOf } from '@/test/render'
import { server } from '@/test/server'

const NOW = new Date('2026-12-28T10:00:00')
const iso = (local: string) => new Date(local).toISOString()
const base = `/teacher/classrooms/${ROOM_A}/activities`

// 只固定日期；請求與等待仍用真的計時器
beforeEach(() => { vi.useFakeTimers({ now: NOW, toFake: ['Date'] }) })
afterEach(() => {
  vi.useRealTimers()
  toast.dismiss()
})

function act(id: string, closesAt: string | null, over: Partial<ListedActivity> = {}): ListedActivity {
  return {
    id, title: `合成活動${id}`, description: '', classroom_id: ROOM_A, topic_ids: ['t1'], status: 'published',
    is_archived: false, opens_at: null, closes_at: closesAt && iso(closesAt), created_at: '2026-03-01T08:00:00Z',
    students_participating: 22, students_total: 28, ...over,
  }
}

/** 照後端 `closes_before` 的語意回應；`listed` 是一般列表第一頁看得到的活動。 */
function serve(all: ListedActivity[], listed = all) {
  const closing: URLSearchParams[] = []
  server.use(
    http.get('/api/topics', () => HttpResponse.json([
      { id: 't1', title: '電車難題', description: '', is_active: true, title_pending: false, pending_questions: [] },
    ])),
    http.get('/api/activities', ({ request }) => {
      const query = new URL(request.url).searchParams
      const before = query.get('closes_before')
      if (!before) return pageOf(listed)
      closing.push(query)
      return pageOf(all
        .filter((a) => a.status === 'published' && (!a.opens_at || Date.parse(a.opens_at) <= Date.now()) && a.closes_at && Date.parse(a.closes_at) > Date.now() && a.closes_at < before)
        .sort((a, b) => a.closes_at!.localeCompare(b.closes_at!))
        .slice(0, Number(query.get('limit'))))
    }),
    http.patch('/api/activities/:id', async ({ params, request }) => {
      const target = all.find((a) => a.id === params.id)!
      return HttpResponse.json(Object.assign(target, await request.json()))
    }),
    http.post('/api/activities/:id/close', ({ params }) => {
      const target = all.find((a) => a.id === params.id)!
      target.status = 'closed'
      return HttpResponse.json(target)
    }),
  )
  return closing
}

function setup(lang?: 'en' | 'es', roles?: { admin: true }) {
  mockClassrooms()
  return renderTeacherPage(<ActivitiesPanel classroomId={ROOM_A} detailBase={base} />, lang, roles)
}

/** 離開再切回分頁會立刻觸發一次定時更新，不必等 30 秒。 */
function comeBack() {
  const hidden = vi.spyOn(document, 'hidden', 'get')
  for (const value of [true, false]) {
    hidden.mockReturnValue(value)
    reactAct(() => { document.dispatchEvent(new Event('visibilitychange')) })
  }
  hidden.mockRestore()
}

const card = () => screen.findByRole('region', { name: '待處理' })
const noCard = () => expect(screen.queryByRole('region', { name: '待處理' })).not.toBeInTheDocument()
const cardTitles = async () => within(await card()).getAllByRole('heading', { level: 3 }).map((h) => h.textContent)

it('asks the server for at most three open activities of this classroom closing within three calendar days', async () => {
  const closing = serve([
    act('4', '2026-12-31T09:00:00'), act('3', '2026-12-30T09:00:00'),
    act('1', '2026-12-28T10:30:00'), act('2', '2026-12-29T09:00:00'),
  ], [])
  setup()
  // 列表第一頁沒有這些活動，卡片仍依截止時間由近到遠列出三個
  expect(await cardTitles()).toEqual(['合成活動1', '合成活動2', '合成活動3'])
  expect(closing.map((q) => Object.fromEntries(q))).toEqual([
    { classroom_id: ROOM_A, closes_before: iso('2027-01-01T00:00:00'), limit: '3' },
  ])
})

it.each([
  ['less than an hour', '2026-12-28T10:30:00', '今天 上午 10:30 截止'],
  ['just past midnight', '2026-12-29T00:10:00', /還有 1 天$/],
  ['exactly three days', '2026-12-31T10:00:00', /截止 12\/31 上午 10:00・還有 3 天$/],
  ['the end of the third day', '2026-12-31T23:59:00', /還有 3 天$/],
])('shows the time left, participation and actions for a deadline %s away', async (_, closesAt, label) => {
  serve([act('1', closesAt)])
  setup()
  const view = within(await card())
  expect(view.getByText(label)).toBeVisible()
  expect(view.getByText('22／28')).toBeVisible()
  expect(view.getByRole('img', { name: '28 位學生中有 22 位已參與' })).toBeInTheDocument()
  expect(view.getByRole('link', { name: '查看活動：合成活動1' })).toHaveAttribute('href', `${base}/1`)
  await waitFor(() => expect(view.getByRole('button', { name: '延長截止：合成活動1' })).toBeEnabled())
})

it('has no card when nothing closes soon, even if the list has other activities', async () => {
  const closing = serve([act('a', null), act('b', '2027-01-01T00:00:00'), act('c', '2026-12-28T09:59:00')])
  setup()
  await screen.findByRole('link', { name: '合成活動a' })
  await waitFor(() => expect(closing).toHaveLength(1))
  noCard()
})

it('extends the deadline through the existing edit dialog and refreshes the card and the list', async () => {
  const activities = [act('1', '2026-12-29T09:00:00'), act('2', '2026-12-30T09:00:00')]
  serve(activities)
  setup()
  const extend = within(await card()).getByRole('button', { name: '延長截止：合成活動1' })
  await waitFor(() => expect(extend).toBeEnabled())
  await userEvent.click(extend)
  const dialog = await screen.findByRole('dialog', { name: '編輯活動' })
  const closes = within(dialog).getByLabelText('結束時間（選填）')
  expect(closes).toHaveFocus()
  expect(closes).toHaveValue('2026-12-29T09:00')
  fireEvent.change(closes, { target: { value: '2027-01-20T09:00' } })
  await userEvent.click(within(dialog).getByRole('button', { name: '儲存' }))
  await waitFor(async () => expect(await cardTitles()).toEqual(['合成活動2']))
  expect(activities[0]!.closes_at).toBe(iso('2027-01-20T09:00:00'))
  expect(await within(screen.getByRole('list', { name: '所有活動' })).findByText(/2027年1月20日/)).toBeVisible()
})

it('keeps the title focused when the same dialog is opened from the row menu', async () => {
  serve([act('1', '2026-12-29T09:00:00')])
  setup()
  await card()
  await chooseMenuItem(await screen.findByRole('button', { name: /的更多操作$/ }), '編輯')
  const dialog = await screen.findByRole('dialog', { name: '編輯活動' })
  await waitFor(() => expect(within(dialog).getByLabelText('活動標題')).toHaveFocus())
})

it('removes the card after its only activity is closed from the list', async () => {
  serve([act('1', '2026-12-29T09:00:00')])
  setup()
  await card()
  await chooseMenuItem(await screen.findByRole('button', { name: /的更多操作$/ }), '停止開放')
  await userEvent.click(within(await screen.findByRole('alertdialog')).getByRole('button', { name: '確認停止開放' }))
  await waitFor(noCard)
})

it('drops an activity once its deadline passes and lets the next one in', async () => {
  serve([
    act('1', '2026-12-28T10:30:00'), act('2', '2026-12-29T09:00:00'),
    act('3', '2026-12-30T09:00:00'), act('4', '2026-12-31T09:00:00'),
  ])
  setup()
  expect(await cardTitles()).toHaveLength(3)
  vi.setSystemTime(new Date('2026-12-28T10:30:00'))
  comeBack()
  await waitFor(async () => expect(await cardTitles()).toEqual(['合成活動2', '合成活動3', '合成活動4']))
})

it('shows the card once a scheduled activity opens while the page stays open', async () => {
  const closing = serve([act('1', '2026-12-29T09:00:00', { opens_at: iso('2026-12-28T10:05:00') })])
  setup()
  await screen.findByRole('link', { name: '合成活動1' })
  await waitFor(() => expect(closing).toHaveLength(1))
  noCard()
  vi.setSystemTime(new Date('2026-12-28T10:05:00'))
  comeBack()
  expect(await cardTitles()).toEqual(['合成活動1'])
})

it('adds a newly opened activity by deadline, still at most three', async () => {
  serve([
    act('1', '2026-12-28T12:00:00'), act('3', '2026-12-30T09:00:00'), act('4', '2026-12-31T09:00:00'),
    act('2', '2026-12-29T09:00:00', { opens_at: iso('2026-12-28T10:05:00') }),
  ])
  setup()
  expect(await cardTitles()).toEqual(['合成活動1', '合成活動3', '合成活動4'])
  vi.setSystemTime(new Date('2026-12-28T10:05:00'))
  comeBack()
  await waitFor(async () => expect(await cardTitles()).toEqual(['合成活動1', '合成活動2', '合成活動3']))
})

it('keeps the card without an error when a background refresh fails, then recovers', async () => {
  const activities = [act('1', '2026-12-29T09:00:00')]
  serve(activities)
  setup()
  const heading = within(await card()).getByRole('heading', { level: 3 })
  let failures = 0
  let failing = true
  server.use(http.get('/api/activities', ({ request }) => {
    if (!failing || !new URL(request.url).searchParams.has('closes_before')) return undefined
    failures += 1
    return apiError(500, 'internal')
  }))
  for (const count of [1, 2]) {
    // 前一次還沒結束時不會重送，所以重複觸發到下一次失敗為止
    await waitFor(() => { comeBack(); expect(failures).toBeGreaterThanOrEqual(count) })
    expect(heading).toBeVisible()
    expect(screen.queryByRole('alert')).not.toBeInTheDocument()
  }
  failing = false
  activities.push(act('2', '2026-12-30T09:00:00'))
  await waitFor(async () => { comeBack(); expect(await cardTitles()).toEqual(['合成活動1', '合成活動2']) })
  expect(heading).toBeInTheDocument()
})

it('does not overlap background requests and keeps the card while one is pending', async () => {
  serve([act('1', '2026-12-29T09:00:00')])
  setup()
  const heading = within(await card()).getByRole('heading', { level: 3 })
  let requests = 0
  let release = () => {}
  const released = new Promise<void>((resolve) => { release = resolve })
  server.use(http.get('/api/activities', async ({ request }) => {
    if (!new URL(request.url).searchParams.has('closes_before')) return undefined
    requests += 1
    await released
    return pageOf([act('2', '2026-12-30T09:00:00')])
  }))
  comeBack()
  await waitFor(() => expect(requests).toBe(1))
  comeBack()
  comeBack()
  expect(heading).toBeVisible()
  release()
  await waitFor(async () => expect(await cardTitles()).toEqual(['合成活動2']))
  expect(requests).toBe(1)
})

it('asks once with the new range after midnight', async () => {
  const closing = serve([act('1', '2026-12-30T09:00:00'), act('2', '2027-01-01T09:00:00')])
  setup()
  expect(await cardTitles()).toEqual(['合成活動1'])
  vi.setSystemTime(new Date('2026-12-29T00:00:10'))
  comeBack()
  await waitFor(async () => expect(await cardTitles()).toEqual(['合成活動1', '合成活動2']))
  expect(closing.map((q) => q.get('closes_before'))).toEqual([iso('2027-01-01T00:00:00'), iso('2027-01-02T00:00:00')])
})

it('lets an administrator extend, but not when the classroom is archived', async () => {
  serve([act('1', '2026-12-29T09:00:00')])
  const { unmount } = setup(undefined, { admin: true })
  const extend = () => screen.findByRole('button', { name: '延長截止：合成活動1' })
  await waitFor(async () => expect(await extend()).toBeEnabled())
  unmount()
  mockClassrooms([{ ...classroom(ROOM_A, '合成封存班'), is_archived: true }])
  renderTeacherPage(<ActivitiesPanel classroomId={ROOM_A} detailBase={base} />)
  await screen.findByRole('button', { name: /的更多操作$/ })
  expect(await extend()).toBeDisabled()
})

it('reports a failed card request once and retries it', async () => {
  let failed = false
  serve([act('1', '2026-12-29T09:00:00')])
  server.use(http.get('/api/activities', ({ request }) => {
    if (failed || !new URL(request.url).searchParams.has('closes_before')) return undefined
    failed = true
    return apiError(500, 'internal')
  }))
  setup()
  const alert = await screen.findByRole('alert')
  await userEvent.click(within(alert).getByRole('button', { name: '重試' }))
  await card()
  expect(screen.queryByRole('alert')).not.toBeInTheDocument()
})

it.each([
  ['en', 'To do', /days left: 1$/, 'Extend deadline: 合成活動1'],
  ['es', 'Pendiente', /días restantes: 1$/, 'Ampliar plazo: 合成活動1'],
] as const)('is translated in %s', async (lang, name, left, extend) => {
  serve([act('1', '2026-12-29T09:00:00')])
  setup(lang)
  const view = within(await screen.findByRole('region', { name }))
  expect(view.getByText(left)).toBeVisible()
  expect(view.getByRole('button', { name: extend })).toBeInTheDocument()
})
