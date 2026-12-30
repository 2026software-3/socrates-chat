import { act, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { describe, expect, it } from 'vitest'
import { wakeAiJobs } from '@/lib/ai-jobs-events'
import { classroom, ROOM_A, ROOM_B, student } from '@/features/teacher/test-helpers'
import type { Lang } from '@/i18n/define'
import type { Roles, ListedActivity, ActivityDistribution, ClaimGroup, AdminClassDashboard, ClassDashboard, TeacherClassDashboard, TeacherSummary } from '@/lib/types'
import { apiError, makeMe, mockMe, pageOf, renderApp } from '@/test/render'
import { server } from '@/test/server'

const ACT = 'act-1'
const STUDENT = 'stu-1'

const group = (name: string, count: number, over: Partial<ClaimGroup> = {}): ClaimGroup => ({
  name,
  other: false,
  no_position: false,
  count,
  reasons: [],
  ...over,
})

const distribution = (over: Partial<ActivityDistribution['topics'][number]> = {}): ActivityDistribution => ({
  activity_id: ACT,
  title: '第一週討論',
  completed: 20,
  topics: [{ topic_id: 't1', title: '電車難題', completed: 20, students_participating: 20, students_without_position: 0, claims: [
    group('拉桿', 12, { reasons: ['救五人比救一人重要', '結果最重要'] }),
    group('不拉桿', 6, { reasons: ['不能把人當工具'] }),
    { ...group('', 2), name: null, other: true },
  ],
  ungrouped: 0,
  ...over,
  }],
})

const dashboard: TeacherClassDashboard = {
  masked: false,
  students_total: 30,
  students_participating: 12,
  completed: 20,
  activities: [distribution()],
}

/** 和後端給管理者的回應一樣：只有參與人數。 */
const adminDashboard: AdminClassDashboard = {
  masked: true,
  students_total: 30,
  students_participating: 12,
  activities: [{ activity_id: ACT, title: '第一週討論', topics: [{ topic_id: 't1', title: '電車難題', students_participating: 20 }] }],
}

const activity: ListedActivity = {
  students_participating: 12,
  students_total: 30,
  id: ACT,
  title: '第一週討論',
  description: '電車難題',
  topic_ids: ['t1'],
  opens_at: null,
  closes_at: null,
  classroom_id: ROOM_A,
  status: 'published',
  is_archived: false,
  created_at: '2026-01-01T00:00:00Z',
}

const summary: TeacherSummary = {
  conversation_id: 'c1',
  classroom_id: ROOM_A,
  activity_id: null,
  topic_id: null,
  activity_completed: false,
  title: '電車難題',
  ended_at: '2026-03-05T10:00:00Z',
  student_user_id: STUDENT,
  student_name: '王小明',
  student_email: 'ming@example.com',
  language: 'zh-TW',
  stance: '應該拉桿',
  reasons: '拯救較多人',
  translation_pending: false,
}

const seen: URL[] = []

const detailRoom = {
  ...classroom(ROOM_A, '2026 春季班'),
  student_count: 27, joined_count: 19, never_logged_in_count: 8,
}

function mockApi(data: ClassDashboard = dashboard) {
  server.use(
    http.get('/api/classrooms/:id', ({ params }) =>
      params.id === ROOM_A ? HttpResponse.json(detailRoom) : apiError(404, 'not_found')),
    http.get('/api/classrooms', () => HttpResponse.json([classroom(ROOM_A, '2026 春季班')])),
    http.get('/api/topics', () => HttpResponse.json([])),
    http.get('/api/activities', ({ request }) => {
      const url = new URL(request.url)
      seen.push(url)
      return pageOf(url.searchParams.get('archived') === 'true' ? [] : [activity])
    }),
    http.get('/api/dashboard/class', ({ request }) => {
      seen.push(new URL(request.url))
      return HttpResponse.json(data)
    }),
    http.get('/api/summaries', ({ request }) => {
      const url = new URL(request.url)
      seen.push(url)
      return pageOf([summary])
    }),
  )
}

function renderAt(route: string, roles: Partial<Roles> = { teacher: true }, lang: Lang = 'zh-TW') {
  seen.length = 0
  mockMe(makeMe(roles, { language: lang }))
  return renderApp(null, { route, lang })
}

async function openClassroomLink(name: string) {
  const heading = await screen.findByRole('heading', { name })
  const card = heading.closest('article')
  if (!card) throw new Error(`Missing classroom card for ${name}`)
  return within(card).getByRole('link', { name: '進入教室' })
}

describe('classroom statistics', () => {
  it.each(['teacher', 'admin'])('shows current roster counts independently of completed conversations for %s', async (role) => {
    mockApi(role === 'admin' ? adminDashboard : dashboard)
    renderAt(`/${role}/classrooms/${ROOM_A}`, { [role]: true })
    expect((await screen.findByText('學生人數')).parentElement).toHaveTextContent('27')
    expect(screen.getByText('已加入').parentElement).toHaveTextContent('19')
    expect(screen.getByText('尚未登入').parentElement).toHaveTextContent('8')
    expect((await screen.findByText('完成過對話的學生')).parentElement).toHaveTextContent('12')
  })

  it('retries a classroom read and shows zero counts even when archived', async () => {
    mockApi()
    server.use(
      http.get('/api/classrooms/:id', () => apiError(500, 'internal'), { once: true }),
      http.get('/api/classrooms/:id', () => HttpResponse.json({
        ...detailRoom, is_archived: true, student_count: 0, joined_count: 0, never_logged_in_count: 0,
      })),
    )
    renderAt(`/teacher/classrooms/${ROOM_A}`)
    await userEvent.click(await screen.findByRole('button', { name: '重試' }))
    for (const label of ['學生人數', '已加入', '尚未登入']) {
      expect((await screen.findByText(label)).parentElement).toHaveTextContent('0')
    }
  })

  it.each([
    ['zh-TW', '完成過對話的學生', '30 位學生中有 13 位已參與'],
    ['en', 'Students with a completed conversation', '13 of 30 students have participated'],
    ['es', 'Con alguna conversación completada', undefined],
  ] as const)('does not call students with a finished summary "participating" in %s', async (lang, label, participation) => {
    // 總結已產生的 12 人與開始過對話的 13 人是兩種算法，用字要分開（#814、#1110）
    mockApi()
    server.use(http.get('/api/activities', () => pageOf([{ ...activity, students_participating: 13 }])))
    renderAt(`/teacher/classrooms/${ROOM_A}`, { teacher: true }, lang)
    const term = await screen.findByText(label)
    expect(term.parentElement).toHaveTextContent('12')
    if (participation) expect(await screen.findByRole('img', { name: participation })).toBeInTheDocument()
  })
})

describe('student summary detail', () => {
  it('keeps each discussion separate and offers a return to the teacher summary list', async () => {
    mockApi()
    server.use(http.get('/api/summaries', () => pageOf([
      summary, { ...summary, conversation_id: 'c2', title: '自由意志', claim: '保留選擇' },
    ])))
    renderAt(`/teacher/classrooms/${ROOM_A}/students/${STUDENT}`)
    const list = await screen.findByRole('region', { name: '學習總結' })
    expect(within(list).getAllByRole('heading', { level: 3 }).map(h => h.textContent)).toEqual(['電車難題', '自由意志'])
    expect(screen.getByRole('link', { name: '返回學生總結' })).toHaveAttribute('href', '/teacher/summaries')
    expect(screen.getByRole('link', { name: '返回學生總結' })).toHaveClass('vedute-button')
    expect(screen.getByText('保留選擇')).toBeVisible()
    expect(screen.getAllByRole('link', { name: '查看完整對話' }).map(link => link.getAttribute('href')))
      .toEqual([`/teacher/classrooms/${ROOM_A}/conversations/c1`, `/teacher/classrooms/${ROOM_A}/conversations/c2`])
  })

  it.each([
    ['teacher', `/teacher/classrooms/${ROOM_A}/students/${STUDENT}`, '學習總結說明', '總結由 AI 產生。已結束的活動對話可以打開看原文。'],
    ['admin', `/admin/classrooms/${ROOM_A}/students/${STUDENT}`, '學習總結說明', '總結由 AI 產生。'],
    ['teacher', `/teacher/classrooms/${ROOM_A}/activities/act-1`, '學生總結說明', '總結由 AI 產生。已結束的活動對話可以打開看原文。'],
    ['admin', `/admin/classrooms/${ROOM_A}/activities/act-1`, '學生總結說明', '總結由 AI 產生。'],
  ])('keeps the AI note behind an icon and never offers the original text to an administrator (%s %s)', async (role, route, name, note) => {
    mockApi()
    renderAt(route, { [role]: true })
    const icon = await screen.findByRole('button', { name })
    expect(icon).toHaveAttribute('data-vedute-info-hint', 'ai')
    expect(screen.queryByText(/總結由 AI 產生/)).toBeNull()
    await userEvent.click(icon)
    expect((await screen.findByRole('tooltip')).textContent).toBe(note)
  })

  it('restores the filters and page of the summary list without putting them in the URL', async () => {
    mockApi()
    const queries: URLSearchParams[] = []
    server.use(http.get('/api/summaries', ({ request }) => {
      const params = new URL(request.url).searchParams
      if (!params.has('student')) queries.push(params)
      return HttpResponse.json({ items: [summary], next_cursor: params.has('cursor') ? null : 'next' })
    }))
    const { router } = renderAt('/teacher/summaries')
    await userEvent.type(await screen.findByLabelText('搜尋學生或題目'), '小明{enter}')
    await userEvent.click(await screen.findByRole('button', { name: '下一頁' }))
    await waitFor(() => expect(queries.at(-1)?.get('cursor')).toBe('next'))
    expect(router.state.location.search).toBe('')

    const expectRestored = async () => {
      expect(await screen.findByLabelText('搜尋學生或題目')).toHaveValue('小明')
      await waitFor(() => expect(queries.at(-1)?.get('cursor')).toBe('next'))
      expect(queries.at(-1)?.get('q')).toBe('小明')
      expect(screen.getByRole('button', { name: '上一頁' })).toBeVisible()
    }
    const openStudent = async () => {
      await userEvent.click(await screen.findByRole('link', { name: summary.student_name! }))
      await screen.findByRole('link', { name: '返回學生總結' })
      queries.length = 0
    }
    await openStudent()
    await userEvent.click(screen.getByRole('link', { name: '返回學生總結' }))
    await expectRestored()
    await openStudent()
    await act(() => router.navigate(-1))
    await expectRestored()
    expect(router.state.location.search).toBe('')
  })

  it('keeps a masked administrator view and its diagnostics link', async () => {
    mockApi()
    server.use(http.get('/api/summaries', () => pageOf([
      { ...summary, stance: 'message', reasons: 'message', claim: 'message' },
    ])))
    renderAt(`/admin/classrooms/${ROOM_A}/students/${STUDENT}`, { admin: true })
    expect(await screen.findAllByText('message')).toHaveLength(3)
    expect(screen.queryByText('應該拉桿')).not.toBeInTheDocument()
    expect(screen.getByRole('link', { name: '查看完整對話' }))
      .toHaveAttribute('href', `/admin/classrooms/${ROOM_A}/conversations/c1`)
    expect(screen.getByRole('link', { name: '查看診斷紀錄' })).toBeVisible()
  })
})

describe('classroom → activity → student navigation', () => {
  it('walks from the classroom list down to a student, keeping every request scoped', async () => {
    mockApi()
    renderAt('/teacher/classrooms')

    await userEvent.click(await openClassroomLink('2026 春季班'))
    expect(await screen.findByRole('heading', { level: 1, name: '2026 春季班' })).toBeInTheDocument()
    expect(await screen.findByText('27')).toBeInTheDocument()
    const activityLink = await screen.findByRole('link', { name: '第一週討論' })
    expect(seen.some((u) => u.pathname === '/api/activities' && u.searchParams.get('classroom_id') === ROOM_A)).toBe(true)

    await userEvent.click(activityLink)
    expect(await screen.findAllByTestId('claim-group')).toHaveLength(3)
    await screen.findByText('王小明')
    const call = seen.find((u) => u.pathname === '/api/summaries')!
    expect(call.searchParams.get('activity')).toBe(ACT)
    expect(call.searchParams.get('classroom_id')).toBe(ROOM_A)

    await userEvent.click(screen.getByRole('link', { name: '王小明' }))
    expect(await screen.findByRole('heading', { level: 1, name: '王小明' })).toBeInTheDocument()
    await screen.findByText('應該拉桿')
    const studentCall = seen.filter((u) => u.pathname === '/api/summaries').at(-1)!
    expect(studentCall.searchParams.get('classroom_id')).toBe(ROOM_A)
    expect(studentCall.searchParams.get('student')).toBe(STUDENT)
    expect(studentCall.searchParams.get('activity')).toBeNull()
  })

  it.each([
    { base: '/teacher/classrooms', roles: { teacher: true } },
    { base: '/admin/classrooms', roles: { admin: true } },
  ])('switches classrooms and scopes requests from $base', async ({ base, roles }) => {
    const rooms = [
      { id: ROOM_A, name: '春季班', title: '春季活動', email: 'spring@example.com', count: 31 },
      { id: ROOM_B, name: '秋季班', title: '秋季活動', email: 'fall@example.com', count: 42 },
    ]
    const findRoom = (request: Request) => {
      const id = new URL(request.url).searchParams.get('classroom_id')
      return rooms.find((room) => room.id === id)
    }
    server.use(
      http.get('/api/classrooms/:id', ({ params }) => {
        const room = rooms.find((item) => item.id === params.id)
        return room ? HttpResponse.json({
          ...classroom(room.id, room.name), student_count: room.count, joined_count: 1, never_logged_in_count: room.count - 1,
        }) : apiError(404, 'not_found')
      }),
      http.get('/api/classrooms', () => HttpResponse.json(rooms.map(({ id, name }) => classroom(id, name)))),
      http.get('/api/topics', () => HttpResponse.json([])),
      http.get('/api/activities', ({ request }) => {
        const room = findRoom(request)
        if (!room) return apiError(404, 'not_found')
        const archived = new URL(request.url).searchParams.get('archived') === 'true'
        return pageOf(archived ? [] : [{ ...activity, id: room.id, classroom_id: room.id, title: room.title }])
      }),
      http.get('/api/dashboard/class', ({ request }) => {
        const room = findRoom(request)
        if (!room) return apiError(404, 'not_found')
        return HttpResponse.json({ ...dashboard, students_total: room.count, activities: [] })
      }),
      http.get('/api/classrooms/:id/students', ({ params }) => {
        const room = rooms.find(({ id }) => id === params.id)
        return room ? pageOf([student(room.email)], null, { total: 1 }) : apiError(404, 'not_found')
      }),
      http.get('/api/summaries', ({ request }) => {
        const room = findRoom(request)
        const studentId = new URL(request.url).searchParams.get('student')
        if (!room || studentId !== student(room.email).id) return apiError(404, 'not_found')
        return pageOf([{ ...summary, classroom_id: room.id, title: room.title }])
      }),
    )
    renderAt(base, roles)
    const user = userEvent.setup()

    for (const room of rooms) {
      await user.click(await openClassroomLink(room.name))
      expect(await screen.findByRole('heading', { level: 1, name: room.name })).toBeInTheDocument()
      expect(await screen.findByRole('link', { name: room.title })).toHaveAttribute('href', `${base}/${room.id}/activities/${room.id}`)
      expect(await screen.findByText(String(room.count))).toBeInTheDocument()
      await user.click(screen.getByRole('tab', { name: '學生名單' }))
      const studentLink = await screen.findByRole('link', { name: room.email })
      expect(studentLink).toHaveAttribute('href', `${base}/${room.id}/students/${student(room.email).id}`)
      await user.click(studentLink)
      expect(await screen.findByText(room.title)).toBeInTheDocument()

      const crumbs = screen.getByRole('navigation', { name: 'breadcrumb' })
      await user.click(within(crumbs).getByRole('link', { name: '教室管理' }))
    }
  })

  it('offers breadcrumbs back up the hierarchy', async () => {
    mockApi()
    renderAt(`/teacher/classrooms/${ROOM_A}/activities/${ACT}`)
    const crumbs = await screen.findByRole('navigation', { name: 'breadcrumb' })
    await userEvent.click(within(crumbs).getByRole('link', { name: '2026 春季班' }))
    expect(await screen.findByRole('heading', { level: 1, name: '2026 春季班' })).toBeInTheDocument()
  })

  it('shows not found for a classroom that is not in the list', async () => {
    mockApi()
    renderAt('/teacher/classrooms/00000000-0000-4000-8000-000000000000')
    expect(await screen.findByRole('link', { name: '回到教室列表' })).toBeInTheDocument()
  })

  it('links roster students to their own page, only when they have an account', async () => {
    mockApi()
    server.use(
      http.get(`/api/classrooms/${ROOM_A}/students`, () =>
        pageOf(
          [
            { id: STUDENT, email: 'ming@example.com', student_number: '12345678A', display_name: '王小明', has_account: true, disabled: false, completed_conversations: 1 },
            { id: '22222222-2222-4222-8222-222222222222', email: 'new@example.com', student_number: '12345679B', display_name: null, has_account: false, disabled: false, completed_conversations: 0 },
          ],
          null,
          { total: 2 },
        ),
      ),
    )
    renderAt(`/teacher/classrooms/${ROOM_A}/students`)
    // Figma E03：名冊列以姓名連到學生頁
    const link = await screen.findByRole('link', { name: '王小明' })
    expect(link).toHaveAttribute('href', `/teacher/classrooms/${ROOM_A}/students/${STUDENT}`)
    expect(screen.queryByRole('link', { name: 'new@example.com' })).not.toBeInTheDocument()
  })

  it('shows an empty state for a student with no finished conversations', async () => {
    mockApi()
    server.use(http.get('/api/summaries', () => pageOf([])))
    renderAt(`/teacher/classrooms/${ROOM_A}/students/${STUDENT}`)
    expect(await screen.findByText(/還沒有完成的對話/u)).toBeInTheDocument()
  })

  it('lets admins open the related diagnostics from a classroom and from a student', async () => {
    mockApi()
    renderAt(`/admin/classrooms/${ROOM_A}`, { admin: true })
    const classroomLink = await screen.findByRole('link', { name: '查看診斷紀錄' })
    expect(classroomLink).toHaveAttribute('href', `/admin/diagnostics?classroom_id=${ROOM_A}`)
  })

  it('links a student page to the diagnostics of that account for admins only', async () => {
    mockApi()
    const admin = renderAt(`/admin/classrooms/${ROOM_A}/students/${STUDENT}`, { admin: true })
    const link = await screen.findByRole('link', { name: '查看診斷紀錄' })
    expect(link).toHaveAttribute('href', `/admin/diagnostics?user_id=${STUDENT}`)
    admin.unmount()

    renderAt(`/teacher/classrooms/${ROOM_A}/students/${STUDENT}`)
    await screen.findByText('應該拉桿')
    expect(screen.queryByRole('link', { name: '查看診斷紀錄' })).not.toBeInTheDocument()
  })

  it('does not show the diagnostics link on a teacher classroom page', async () => {
    mockApi()
    renderAt(`/teacher/classrooms/${ROOM_A}`)
    await screen.findByRole('heading', { level: 1, name: '2026 春季班' })
    expect(screen.queryByRole('link', { name: '查看診斷紀錄' })).not.toBeInTheDocument()
  })
})

describe('Vedute classroom detail and student roster', () => {
  const detail = `/teacher/classrooms/${ROOM_A}`
  const rosterPath = `/api/classrooms/${ROOM_A}/students`
  const enrolledEmail = 'enrolled@example.com'
  const enrolled = student(enrolledEmail)

  it('offers all three detail tabs within the classroom page', async () => {
    mockApi()
    renderAt(detail)
    await screen.findByRole('heading', { level: 1, name: '2026 春季班' })

    const tabs = within(screen.getAllByRole('tablist')[0]!)
    expect(tabs.getAllByRole('tab')).toHaveLength(3)
    expect(tabs.getByRole('tab', { name: '討論活動' })).toBeInTheDocument()
    const distributionTab = tabs.getByRole('tab', { name: /論點分[布佈]/ })
    expect(distributionTab).toBeInTheDocument()
    expect(tabs.getByRole('tab', { name: '學生名單' })).toBeInTheDocument()
    await userEvent.click(distributionTab)
    const panel = screen.getByRole('tabpanel', { name: /論點分[布佈]/ })
    expect(await within(panel).findByRole('link', { name: '第一週討論' })).toHaveAttribute('href', `${detail}/activities/${ACT}`)
  })

  it('opens the classroom roster with the tab keyboard controls', async () => {
    mockApi()
    server.use(http.get(rosterPath, () => pageOf([enrolled], null, { total: 1 })))
    const user = userEvent.setup()
    renderAt(detail)
    await screen.findByRole('heading', { level: 1, name: '2026 春季班' })

    const tabs = within(screen.getAllByRole('tablist')[0]!)
    const roster = tabs.getByRole('tab', { name: '學生名單' })
    act(() => tabs.getByRole('tab', { name: /論點分[布佈]/ }).focus())
    await user.keyboard('{ArrowRight}')
    expect(roster).toHaveFocus()
    await user.keyboard('{Enter}')
    expect(roster).toHaveAttribute('aria-selected', 'true')
    const panel = screen.getByRole('tabpanel', { name: '學生名單' })
    expect(await within(panel).findByRole('link', { name: enrolledEmail })).toHaveAttribute(
      'href', `${detail}/students/${enrolled.id}`,
    )
  })

  it('corrects a student number from the roster row menu', async () => {
    mockApi()
    let body: unknown
    server.use(
      http.get(rosterPath, () => pageOf([{ ...enrolled, student_number: '11234567A' }], null, { total: 1 })),
      http.put(`/api/students/${enrolled.id}/student-number`, async ({ request }) => {
        body = await request.json()
        return new HttpResponse(null, { status: 204 })
      }),
    )
    renderAt(`${detail}/students`)
    await userEvent.click(await screen.findByRole('button', { name: /的更多操作$/ }))
    await userEvent.click(await screen.findByRole('menuitem', { name: '更正學號' }))
    const dialog = await screen.findByRole('alertdialog')
    const input = within(dialog).getByRole('textbox', { name: '新學號' })
    await userEvent.clear(input)
    await userEvent.type(input, '87654321b')
    await userEvent.click(within(dialog).getByRole('button', { name: '儲存' }))
    await waitFor(() => expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument())
    expect(body).toEqual({ student_number: '87654321b' })
  })

  it('disables student number correction in an archived classroom', async () => {
    mockApi()
    server.use(
      http.get('/api/classrooms/:id', () => HttpResponse.json({ ...detailRoom, is_archived: true })),
      http.get(rosterPath, () => pageOf([enrolled], null, { total: 1 })),
    )
    renderAt(`${detail}/students`)
    await userEvent.click(await screen.findByRole('button', { name: /的更多操作$/ }))
    expect(await screen.findByRole('menuitem', { name: '更正學號' })).toHaveAttribute('aria-disabled', 'true')
  })

  it('searches from a placeholder-labelled field and imports the roster from an E04 dialog', async () => {
    mockApi()
    const bodies: unknown[] = []
    server.use(
      http.get(rosterPath, () => pageOf([enrolled], null, { total: 1 })),
      http.get('/api/classrooms/:id', () => HttpResponse.json({
        ...detailRoom, student_count: 27 + bodies.length, never_logged_in_count: 8 + bodies.length,
      })),
      http.post(`/api/classrooms/${ROOM_A}/roster/import`, async ({ request }) => {
        bodies.push(await request.json())
        return HttpResponse.json({ added: 1, existing: 0, errors: 0, invalid: [], credentials: [] })
      }),
    )
    renderAt(`${detail}/students`)
    const search = await screen.findByRole('searchbox', { name: '搜尋姓名、學號或電子郵件' })
    expect(search).toHaveAttribute('placeholder', '搜尋姓名、學號或電子郵件')
    expect(screen.queryByRole('button', { name: '搜尋' })).not.toBeInTheDocument()
    // 匯入表單不在頁面上，按「匯入學生名單」才開彈出視窗
    expect(screen.queryByLabelText('名單（姓名,學號）')).not.toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: '匯入學生名單' }))
    const dialog = await screen.findByRole('dialog', { name: '匯入學生名單' })
    expect(within(dialog).getByText(/將學生名單匯入「2026 春季班」/)).toBeVisible()
    await userEvent.type(within(dialog).getByLabelText('名單（姓名,學號）'), '合成學生,12345678A')
    await userEvent.click(within(dialog).getByRole('button', { name: '匯入' }))
    expect(await within(dialog).findByText('匯入結果')).toBeVisible()
    expect(bodies).toEqual([{ text: '合成學生,12345678A' }])
    expect(await screen.findByText('28')).toBeInTheDocument()
    expect(screen.getByText('尚未登入').parentElement).toHaveTextContent('9')
  })

  it.each([
    { prefix: '/teacher', roles: { teacher: true } },
    { prefix: '/admin', roles: { admin: true } },
  ])('opens the roster tab from the existing $prefix roster URL and preserves the student link', async ({ prefix, roles }) => {
    mockApi()
    const pendingStudent = student('pending@example.com', { id: '22222222-2222-4222-8222-222222222222', student_number: '12345678B', has_account: false })
    server.use(http.get(rosterPath, () => pageOf([enrolled, pendingStudent], null, { total: 2 })))
    const base = `${prefix}/classrooms/${ROOM_A}`
    renderAt(`${base}/students`, roles)

    expect(await screen.findByRole('link', { name: enrolledEmail })).toHaveAttribute('href', `${base}/students/${enrolled.id}`)
    expect(screen.getByText('pending@example.com')).toBeInTheDocument()
    expect(screen.queryByRole('link', { name: 'pending@example.com' })).not.toBeInTheDocument()
    expect(screen.getByRole('tab', { name: '學生名單', selected: true })).toBeInTheDocument()
    const crumbs = screen.getByRole('navigation', { name: 'breadcrumb' })
    const classroomCrumb = within(crumbs).getByRole('link', { name: '2026 春季班' })
    expect(classroomCrumb).toHaveAttribute('href', base)
    await userEvent.click(classroomCrumb)
    expect(screen.getByRole('tab', { name: '討論活動', selected: true })).toBeInTheDocument()
  })

  it('keeps search, cursor pagination and links in the addressed classroom', async () => {
    const requests: Array<[string, string | null, string | null]> = []
    const match = student('match@example.com', { id: '22222222-2222-4222-8222-222222222222', student_number: '12345678B', display_name: '合成搜尋學生' })
    const next = student('next@example.com', { id: '33333333-3333-4333-8333-333333333333', student_number: '12345678C', display_name: '合成搜尋學生二' })
    mockApi()
    server.use(
      http.get('/api/classrooms', () => HttpResponse.json([classroom(ROOM_A, '2026 春季班'), classroom(ROOM_B, '合成另一間教室')])),
      http.get('/api/classrooms/:id/students', ({ params, request }) => {
        const { searchParams } = new URL(request.url)
        const query = searchParams.get('q')
        const cursor = searchParams.get('cursor')
        requests.push([String(params.id), query, cursor])
        if (params.id !== ROOM_A) return apiError(404, 'not_found')
        if (!query) return pageOf([enrolled], 'previous-query', { total: 2 })
        return cursor ? pageOf([next], null, { total: 2 }) : pageOf([match], 'search+/=', { total: 2 })
      }),
    )
    const user = userEvent.setup()
    renderAt(`${detail}/students`)
    await screen.findByRole('link', { name: enrolledEmail })
    const search = screen.getByRole('searchbox', { name: /搜尋/ })
    await user.type(search, '合成搜尋學生{Enter}')
    await screen.findByRole('link', { name: '合成搜尋學生' })
    expect(screen.queryByRole('link', { name: enrolledEmail })).not.toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: '載入更多' }))
    expect(await screen.findByRole('link', { name: '合成搜尋學生二' })).toHaveAttribute('href', `${detail}/students/${next.id}`)
    expect(screen.getByRole('link', { name: '合成搜尋學生' })).toBeInTheDocument()
    expect(requests).toEqual([
      [ROOM_A, null, null],
      [ROOM_A, '合成搜尋學生', null],
      [ROOM_A, '合成搜尋學生', 'search+/='],
    ])
    expect(search).toHaveClass('vedute-input')
  })

  it('shows a Vedute skeleton before the classroom roster resolves', async () => {
    let started = false
    let release!: () => void
    const gate = new Promise<void>((resolve) => { release = resolve })
    mockApi()
    server.use(http.get(rosterPath, async () => {
      started = true
      await gate
      return pageOf([enrolled], null, { total: 1 })
    }))
    const { container } = renderAt(`${detail}/students`)
    await waitFor(() => expect(started).toBe(true)).catch((error: unknown) => {
      release()
      throw error
    })
    const showedSkeleton = container.querySelector('main .vedute-skeleton') !== null
    release()

    await screen.findByRole('link', { name: enrolledEmail })
    expect(showedSkeleton, 'A pending roster request should show a Vedute skeleton').toBe(true)
    expect(container.querySelector('main .vedute-skeleton')).not.toBeInTheDocument()
  })

  it('retries a Vedute roster error within the same classroom and shows the empty state', async () => {
    const ids: string[] = []
    mockApi()
    server.use(http.get('/api/classrooms/:id/students', ({ params }) => {
      ids.push(String(params.id))
      return ids.length === 1 ? apiError(500, 'internal') : pageOf([], null, { total: 0 })
    }))
    renderAt(`${detail}/students`)

    const alert = await screen.findByRole('alert')
    expect(alert).toHaveTextContent('系統發生錯誤，請稍後再試。')
    await userEvent.click(within(alert).getByRole('button', { name: '重試' }))
    expect(await screen.findByText(/名單是空的/)).toBeInTheDocument()
    expect(screen.queryByRole('alert')).not.toBeInTheDocument()
    expect(ids).toEqual([ROOM_A, ROOM_A])
    expect(alert).toHaveClass('vedute-alert')
  })

  it('refreshes membership counts after removing a student', async () => {
    mockApi()
    let removed = false
    server.use(
      http.get('/api/classrooms/:id', () => HttpResponse.json(removed
        ? { ...detailRoom, student_count: 26, joined_count: 18 } : detailRoom)),
      http.get(rosterPath, () => pageOf(removed ? [] : [enrolled], null, { total: removed ? 0 : 1 })),
      http.delete('/api/classrooms/:id/roster/:student', () => {
        removed = true
        return new HttpResponse(null, { status: 204 })
      }),
    )
    renderAt(`${detail}/students`)
    await userEvent.click(await screen.findByRole('button', { name: /的更多操作$/ }))
    await userEvent.click(await screen.findByRole('menuitem', { name: '移除' }))
    const dialog = await screen.findByRole('alertdialog')
    await userEvent.click(within(dialog).getByRole('button', { name: '移除' }))
    expect(await screen.findByText('26')).toBeVisible()
    expect(screen.getByText('已加入').parentElement).toHaveTextContent('18')
  })

  it('keeps the archived roster readable without offering enabled roster mutations', async () => {
    mockApi()
    server.use(
      http.get('/api/classrooms/:id', () => HttpResponse.json({ ...detailRoom, is_archived: true })),
      http.get(rosterPath, () => pageOf([enrolled], null, { total: 1 })),
    )
    renderAt(`${detail}/students`)

    expect(await screen.findByRole('link', { name: enrolledEmail })).toHaveAttribute('href', `${detail}/students/${enrolled.id}`)
    expect(screen.getByRole('searchbox', { name: /搜尋/ })).toBeEnabled()
    const mutations = screen.queryAllByRole('button', { name: /匯入|移除 enrolled@example\.com/ })
    expect(mutations.filter((button) => !button.matches(':disabled, [aria-disabled="true"]'))
      .map((button) => button.getAttribute('aria-label') ?? button.textContent)).toEqual([])
  })

  it('denies a student direct access to a staff roster without fetching it', async () => {
    let rosterReads = 0
    mockApi()
    server.use(http.get(rosterPath, () => {
      rosterReads += 1
      return pageOf([enrolled], null, { total: 1 })
    }))
    renderAt(`${detail}/students`, { student: true })

    expect(await screen.findByRole('heading', { name: '你沒有權限執行這個操作。' })).toBeInTheDocument()
    expect(screen.queryByText(enrolledEmail)).not.toBeInTheDocument()
    expect(rosterReads).toBe(0)
  })
})

describe('classroom activity management tab', () => {
  it.each([
    { prefix: '/teacher', roles: { teacher: true } },
    { prefix: '/admin', roles: { admin: true } },
  ])('uses the classroom-scoped activity list and existing details URL from $prefix tabs', async ({ prefix, roles }) => {
    const base = `${prefix}/classrooms/${ROOM_A}`
    mockApi()
    server.use(http.get(`/api/classrooms/${ROOM_A}/students`, () => pageOf([], null, { total: 0 })))
    renderAt(`${base}/students`, roles)
    await screen.findByRole('tab', { name: '學生名單', selected: true })
    await userEvent.click(screen.getByRole('tab', { name: '討論活動' }))
    const panel = screen.getByRole('tabpanel', { name: '討論活動' })
    const activityLink = await within(panel).findByRole('link', { name: '第一週討論' })
    expect(activityLink).toHaveAttribute('href', `${base}/activities/${ACT}`)
    const requests = seen.filter((url) => url.pathname === '/api/activities')
    expect(requests.length).toBeGreaterThan(0)
    expect(new Set(requests.map((url) => url.searchParams.get('classroom_id')))).toEqual(new Set([ROOM_A]))
    const hasDirectoryRow = activityLink.closest('[data-vedute-directory-row]') !== null
    await userEvent.click(activityLink)
    expect(await screen.findByRole('heading', { level: 1, name: '第一週討論' })).toBeInTheDocument()
    expect(hasDirectoryRow, 'The link to the existing activity should be inside a Vedute directory row').toBe(true)
  })

  it('keeps activity details readable when classroom edits and lifecycle actions are disabled by archive', async () => {
    const base = `/teacher/classrooms/${ROOM_A}`
    mockApi()
    server.use(http.get('/api/classrooms/:id', () => HttpResponse.json({ ...detailRoom, is_archived: true })))
    server.use(http.get('/api/classrooms', () => HttpResponse.json([{ ...classroom(ROOM_A, '合成封存教室'), is_archived: true }])))
    renderAt(base)

    expect(await screen.findByText('已封存（唯讀）', { exact: true })).toBeInTheDocument()
    const panel = screen.getByRole('tabpanel', { name: '討論活動' })
    const activityLink = await within(panel).findByRole('link', { name: '第一週討論' })
    expect(activityLink).toHaveAttribute('href', `${base}/activities/${ACT}`)
    // 操作收在「更多」：封存教室裡全部停用
    await userEvent.click(within(panel).getByRole('button', { name: /的更多操作$/ }))
    for (const name of ['編輯', '停止開放', '封存']) {
      expect(await screen.findByRole('menuitem', { name })).toHaveAttribute('aria-disabled', 'true')
    }
  })

  it('denies a student direct access to the teacher activity list without fetching activities', async () => {
    mockApi()
    renderAt(`/teacher/classrooms/${ROOM_A}`, { student: true })

    expect(await screen.findByRole('heading', { name: '你沒有權限執行這個操作。' })).toBeInTheDocument()
    expect(screen.queryByRole('tab', { name: '討論活動' })).not.toBeInTheDocument()
    expect(seen.filter((url) => url.pathname === '/api/activities')).toEqual([])
  })
})

describe('activity claim distribution', () => {
  const path = `/teacher/classrooms/${ROOM_A}/activities/${ACT}`

  it('shows each claim with its count and share, the smallest merged into other', async () => {
    mockApi()
    renderAt(path)
    const groups = await screen.findAllByTestId('claim-group')
    expect(groups[0]).toHaveTextContent('拉桿12(60%)')
    expect(groups[1]).toHaveTextContent('不拉桿6(30%)')
    expect(groups[2]).toHaveTextContent('其他2(10%)')
    expect(screen.getByText('20 人完成')).toBeInTheDocument()
  })

  it('opens a claim group to show its core reasons', async () => {
    mockApi()
    renderAt(path)
    const first = (await screen.findAllByTestId('claim-group'))[0]
    await userEvent.click(within(first!).getByText('拉桿'))
    expect(within(first!).getByText('救五人比救一人重要')).toBeInTheDocument()
  })

  it('draws no radar chart and mentions no ethical school', async () => {
    mockApi()
    renderAt(path)
    await screen.findAllByTestId('claim-group')
    expect(screen.queryByTestId('radar-chart')).not.toBeInTheDocument()
    expect(screen.queryByText(/效益主義|義務論|德行倫理|契約論|關懷倫理|存在主義|論證傾向/)).not.toBeInTheDocument()
  })

  it('shows separate ordered sections for every topic, including an empty topic', async () => {
    mockApi({ ...dashboard, activities: [{ activity_id: ACT, title: '第一週討論', completed: 2, topics: [
      { topic_id: 't2', title: '第二題', completed: 2, students_participating: 2, students_without_position: 0, claims: [group('第二題主張', 2)], ungrouped: 0 },
      { topic_id: 't1', title: '第一題', completed: 0, students_participating: 0, students_without_position: 0, claims: [], ungrouped: 0 },
    ] }] })
    renderAt(path)
    await screen.findByRole('heading', { name: '第二題' })
    expect(screen.getByRole('heading', { name: '第一題' })).toBeInTheDocument()
    expect(within(screen.getByTestId('claim-group')).getByText('第二題主張')).toBeInTheDocument()
    expect(screen.getAllByRole('heading', { level: 3 }).map((h) => h.textContent)).toEqual(['第二題', '第一題'])
  })

  it('groups student summaries by topic in the order of the distribution when an activity has several topics', async () => {
    mockApi({ ...dashboard, activities: [{ activity_id: ACT, title: '第一週討論', completed: 3, topics: [
      { topic_id: 't1', title: '第一題', completed: 2, students_participating: 2, students_without_position: 0, claims: [group('甲', 2)], ungrouped: 0 },
      { topic_id: 't2', title: '第二題', completed: 1, students_participating: 1, students_without_position: 0, claims: [group('乙', 1)], ungrouped: 0 },
    ] }] })
    const row = (id: string, topic: string, title: string, name: string) =>
      ({ ...summary, conversation_id: id, topic_id: topic, title, student_name: name })
    server.use(http.get('/api/summaries', () => pageOf([
      row('c1', 't2', '第二題', '學生甲'),
      row('c2', 't1', '第一題', '學生乙'),
      row('c3', 't2', '第二題', '學生丙'),
    ])))
    renderAt(path)
    const first = await screen.findByRole('region', { name: '學生總結：第一題' })
    const second = screen.getByRole('region', { name: '學生總結：第二題' })
    expect(within(first).getAllByRole('link', { name: /^學生[甲乙丙]$/ }).map((link) => link.textContent)).toEqual(['學生乙'])
    expect(within(second).getAllByRole('link', { name: /^學生[甲乙丙]$/ }).map((link) => link.textContent)).toEqual(['學生甲', '學生丙'])
    await screen.findAllByTestId('claim-group')
    expect(first.compareDocumentPosition(second) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
  })

  it('keeps the topic sections stable while loading more, and puts deleted topics last', async () => {
    mockApi()
    const row = (id: string, topic: string | null, title: string, name: string) =>
      ({ ...summary, conversation_id: id, topic_id: topic, title, student_name: name })
    server.use(
      http.get('/api/activities', () => pageOf([{ ...activity, topic_ids: ['t1', 't2'] }])),
      http.get('/api/summaries', ({ request }) => new URL(request.url).searchParams.has('cursor')
        ? pageOf([row('c2', null, '已刪除的題目', '學生乙'), row('c3', 't1', '第一題', '學生丙')])
        : pageOf([row('c1', 't2', '第二題', '學生甲')], 'next')),
    )
    renderAt(path)
    const second = await screen.findByRole('region', { name: '學生總結：第二題' })
    expect(within(second).getAllByText('第二題')).toHaveLength(1)
    await userEvent.click(screen.getByRole('button', { name: '載入更多' }))
    await screen.findByText('學生丙')
    expect(screen.getAllByRole('region', { name: /^學生總結：/ }).map((r) => r.getAttribute('aria-label')))
      .toEqual(['學生總結：第一題', '學生總結：第二題', '學生總結：已刪除的題目'])
  })

  it('does not add topic sections to a single-topic activity', async () => {
    mockApi()
    renderAt(path)
    expect(await screen.findByRole('link', { name: summary.student_name! })).toBeVisible()
    expect(screen.queryByRole('region', { name: /^學生總結：/ })).not.toBeInTheDocument()
  })

  it('confirms and regroups only the selected topic when several topics have claims', async () => {
    let body: unknown
    mockApi({ ...dashboard, activities: [{ activity_id: ACT, title: '第一週討論', completed: 2, topics: [
      { topic_id: 't1', title: '第一題', completed: 1, students_participating: 1, students_without_position: 0, claims: [group('甲', 1)], ungrouped: 0 },
      { topic_id: 't2', title: '第二題', completed: 1, students_participating: 1, students_without_position: 0, claims: [group('乙', 1)], ungrouped: 0 },
    ] }] })
    server.use(http.post('/api/dashboard/class/regroup', async ({ request }) => {
      body = await request.json()
      return new HttpResponse(null, { status: 204 })
    }))
    renderAt(path)
    const buttons = await screen.findAllByRole('button', { name: '重新分組' })
    expect(buttons).toHaveLength(2)
    await userEvent.click(buttons[1]!)
    expect(body).toBeUndefined()
    const confirm = await screen.findByRole('alertdialog')
    await userEvent.click(within(confirm).getByRole('button', { name: '重新分組' }))
    await waitFor(() => expect(body).toEqual({ activity_id: ACT, topic_id: 't2' }))
    expect(within(screen.getAllByTestId('claim-group')[0]!).getByText('甲')).toBeInTheDocument()
  })

  it.each(['here', 'another tab'])('shows a failed regroup job and clears the error on retry from %s', async (source) => {
    let attempts = 0
    let failed = false
    let ready = false
    const job = () => ({
      id: `regroup-${attempts}`, kind: 'regroup', status: failed ? 'failed' : ready ? 'ready' : 'pending', label_key: 'jobs.regroup',
      scope: { classroom_id: ROOM_A, activity_id: ACT, topic_id: 't1' },
      started_at: new Date().toISOString(), finished_at: failed || ready ? new Date().toISOString() : null, retryable: false,
      error_code: failed ? 'ai_unavailable' : null,
    })
    mockApi()
    server.use(
      http.post('/api/dashboard/class/regroup', () => {
        attempts += 1
        failed = false
        return HttpResponse.json({ job_id: job().id, status: 'pending' }, { status: 202 })
      }),
      http.get('/api/ai-jobs/active', () => HttpResponse.json({ jobs: attempts ? [job()] : [] })),
      http.get('/api/ai-jobs/:id', () => HttpResponse.json(job())),
    )
    renderAt(path)
    async function submit() {
      const button = await screen.findByRole('button', { name: '重新分組' })
      expect(button).toBeEnabled()
      await userEvent.click(button)
      await userEvent.click(within(await screen.findByRole('alertdialog')).getByRole('button', { name: '重新分組' }))
      expect(await screen.findByRole('button', { name: '分組中…' })).toBeDisabled()
    }
    await submit()
    await screen.findByRole('button', { name: /AI 工作中/ })
    failed = true
    const message = 'AI 暫時無法回覆。'
    expect(await screen.findByText(message, {}, { timeout: 6000 })).toBeVisible()
    if (source === 'here') {
      await submit()
    } else {
      attempts += 1
      failed = false
      wakeAiJobs()
      await screen.findByRole('button', { name: '分組中…' })
      ready = true
      await screen.findByRole('button', { name: '重新分組' }, { timeout: 6000 })
    }
    expect(attempts).toBe(2)
    expect(screen.queryByText(message)).toBeNull()
  }, 15_000)

  it('regroups as a background job: shows it running until the job ends, then reloads (S-20)', async () => {
    let loads = 0
    let polls = 0
    let registered = false
    const job = (status: string) => ({
      id: 'j1', kind: 'regroup', status, label_key: 'jobs.regroup',
      scope: { classroom_id: ROOM_A, activity_id: ACT, topic_id: 't1' },
      started_at: new Date().toISOString(), finished_at: status === 'pending' ? null : new Date().toISOString(), retryable: false,
    })
    mockApi()
    server.use(
      http.get('/api/dashboard/class', () => {
        loads += 1
        return HttpResponse.json({ ...dashboard, activities: [distribution({ ungrouped: loads < 3 ? 2 : 0 })] })
      }),
      http.post('/api/dashboard/class/regroup', () => {
        registered = true
        return HttpResponse.json({ job_id: 'j1', status: 'pending' }, { status: 202 })
      }),
      http.get('/api/ai-jobs/j1', () => HttpResponse.json(job(polls < 2 ? 'pending' : 'ready'))),
      http.get('/api/ai-jobs/active', () => HttpResponse.json({ jobs: !registered ? [] : polls++ < 2 ? [job('pending')] : [job('ready')] })),
    )
    renderAt(path)
    expect(await screen.findByText('2 場的主張還沒有歸群。')).toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: '重新分組' }))
    await userEvent.click(within(await screen.findByRole('alertdialog')).getByRole('button', { name: '重新分組' }))
    expect(await screen.findByRole('button', { name: '分組中…' })).toBeDisabled()
    expect(await screen.findByRole('button', { name: /AI 工作中/ })).toBeInTheDocument()
    await waitFor(() => expect(screen.queryByText('2 場的主張還沒有歸群。')).not.toBeInTheDocument(), { timeout: 8000 })
    await waitFor(() => expect(screen.queryByRole('button', { name: /AI 工作中/ })).toBeNull())
  }, 15_000)

  it('regroups by activity_id and topic_id on request and reloads', async () => {
    let body: unknown
    let loads = 0
    mockApi()
    server.use(
      http.get('/api/dashboard/class', () => {
        loads += 1
        return HttpResponse.json({ ...dashboard, activities: [distribution({ ungrouped: loads === 1 ? 2 : 0 })] })
      }),
      http.post('/api/dashboard/class/regroup', async ({ request }) => {
        body = await request.json()
        return new HttpResponse(null, { status: 204 })
      }),
    )
    renderAt(path)
    expect(await screen.findByText('2 場的主張還沒有歸群。')).toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: '重新分組' }))
    const confirm = await screen.findByRole('alertdialog')
    expect(confirm).toHaveTextContent('確定要重新分組這道題目的主張嗎？')
    expect(confirm).toHaveTextContent('不會傳送姓名或對話原文給 AI')
    expect(body).toBeUndefined()
    await userEvent.click(within(confirm).getByRole('button', { name: '重新分組' }))
    await waitFor(() => expect(screen.queryByText('2 場的主張還沒有歸群。')).not.toBeInTheDocument())
    expect(body).toEqual({ activity_id: ACT, topic_id: 't1' })
  })

  it('keeps the groups and shows a translated message when regrouping is refused', async () => {
    mockApi()
    server.use(http.post('/api/dashboard/class/regroup', () => apiError(429, 'ai_usage_exceeded')))
    renderAt(path)
    await userEvent.click(await screen.findByRole('button', { name: '重新分組' }))
    await userEvent.click(within(await screen.findByRole('alertdialog')).getByRole('button', { name: '重新分組' }))
    expect(await screen.findByText('AI 用量已達上限，請稍後再試。')).toBeInTheDocument()
    expect(screen.getAllByTestId('claim-group')).toHaveLength(3)
  })

  it('shows an empty state before anyone has finished the activity', async () => {
    mockApi({ ...dashboard, completed: 0, students_participating: 0, activities: [] })
    renderAt(path)
    expect(await screen.findByText(/還沒有學生完成對話/u)).toBeInTheDocument()
  })

  it('tells admins that analysis results are hidden', async () => {
    mockApi(adminDashboard)
    renderAt(`/admin/classrooms/${ROOM_A}/activities/${ACT}`, { admin: true })
    expect(await screen.findByText(/管理者看不到分析結果/u)).toBeInTheDocument()
    expect(screen.queryByTestId('claim-group')).not.toBeInTheDocument()
  })
})

describe('Vedute argument distribution', () => {
  const roomPath = `/teacher/classrooms/${ROOM_A}`
  const activityPath = `${roomPath}/activities/${ACT}`

  it('uses a Vedute chart for the selected activity and keeps each topic’s data separate', async () => {
    const first = distribution({ ungrouped: 3 }).topics[0]!
    const second = { topic_id: 't2', title: '合成第二題', completed: 0, students_participating: 0, students_without_position: 0, claims: [], ungrouped: 0 }
    mockApi({ ...dashboard, activities: [
      { ...distribution(), topics: [first, second] },
      { activity_id: 'other-activity', title: '另一活動', completed: 7, topics: [
        { ...first, title: '另一活動的題目', claims: [group('不得混入的主張', 7)] },
      ] },
    ] })
    renderAt(activityPath)
    await screen.findByRole('heading', { name: '電車難題', level: 3 })
    expect(screen.getByRole('heading', { name: '合成第二題' })).toBeVisible()
    expect(screen.queryByRole('heading', { name: '另一活動的題目' })).not.toBeInTheDocument()
    expect(screen.queryByText('不得混入的主張')).not.toBeInTheDocument()
    expect(screen.getByText('3 場的主張還沒有歸群。')).toBeVisible()
    expect(seen.filter((url) => url.pathname === '/api/dashboard/class').map((url) => url.searchParams.get('classroom_id')))
      .toContain(ROOM_A)
    expect(document.querySelector('[data-vedute-stack-bar]')).not.toBeNull()
  })

  it('shows the scoped Vedute loading state and then the existing empty state', async () => {
    mockApi()
    let resolveDashboard!: () => void
    const pending = new Promise<void>((resolve) => { resolveDashboard = resolve })
    server.use(http.get('/api/dashboard/class', async () => {
      await pending
      return HttpResponse.json({ ...dashboard, activities: [], completed: 0 })
    }))
    renderAt(activityPath)
    let usedVeduteSkeleton = false
    try {
      const heading = await screen.findByRole('heading', { name: '論點分佈' })
      const region = within(heading.closest('section')!)
      await region.findByRole('status')
      usedVeduteSkeleton = Boolean(heading.closest('section')?.querySelector('[aria-busy="true"] .vedute-skeleton'))
    } finally {
      resolveDashboard()
    }
    expect(await screen.findByText('還沒有學生完成對話，完成後這裡會顯示論點分布。')).toBeVisible()
    expect(screen.queryByRole('button', { name: '重新分組' })).not.toBeInTheDocument()
    expect(usedVeduteSkeleton).toBe(true)
  })

  it('uses a Vedute error alert and retries the same classroom dashboard', async () => {
    mockApi()
    let retry = false
    const rooms: (string | null)[] = []
    server.use(http.get('/api/dashboard/class', ({ request }) => {
      rooms.push(new URL(request.url).searchParams.get('classroom_id'))
      return retry ? HttpResponse.json(dashboard) : apiError(500, 'internal')
    }))
    renderAt(activityPath)
    const heading = await screen.findByRole('heading', { name: '論點分佈' })
    const alert = await within(heading.closest('section')!).findByRole('alert')
    retry = true
    await userEvent.click(within(alert).getByRole('button', { name: '重試' }))
    expect(within((await screen.findAllByTestId('claim-group'))[0]!).getByText('拉桿', { exact: true })).toBeVisible()
    expect(rooms.length).toBeGreaterThanOrEqual(2)
    expect(new Set(rooms)).toEqual(new Set([ROOM_A]))
    expect(alert).toHaveClass('vedute-alert')
  })

  it('uses a quiet Vedute action while keeping explicit confirmation scoped to the topic', async () => {
    mockApi()
    const bodies: unknown[] = []
    server.use(http.post('/api/dashboard/class/regroup', async ({ request }) => {
      bodies.push(await request.json())
      return apiError(429, 'ai_usage_exceeded')
    }))
    renderAt(activityPath)
    const trigger = await screen.findByRole('button', { name: '重新分組' })
    await userEvent.click(trigger)
    const confirm = await screen.findByRole('alertdialog')
    expect(bodies).toEqual([])
    await userEvent.click(within(confirm).getByRole('button', { name: '重新分組' }))
    expect(await within(confirm).findByText('AI 用量已達上限，請稍後再試。')).toBeVisible()
    expect(bodies).toEqual([{ activity_id: ACT, topic_id: 't1' }])
    expect(trigger).toHaveAttribute('data-vedute-variant', 'quiet')
  })

  it('follows the existing distribution tab link to the activity and toggles the existing reason list', async () => {
    mockApi()
    renderAt(`${roomPath}?tab=distribution`)
    expect(await screen.findByRole('tab', { name: '論點分佈', selected: true })).toBeVisible()
    const link = await screen.findByRole('link', { name: activity.title })
    expect(link).toHaveAttribute('href', activityPath)
    await userEvent.click(link)
    expect(await screen.findByRole('heading', { name: activity.title, level: 1 })).toBeVisible()
    const first = (await screen.findAllByTestId('claim-group'))[0]!
    // 平板以上各主張一欄、理由直接展開（DESIGN.md E12）
    expect(within(first).getByText('救五人比救一人重要')).toBeVisible()
    expect(within(first).queryByRole('button', { name: /拉桿/ })).not.toBeInTheDocument()
  })

  it('shows one E11 card per topic with the claim split, the ungrouped count and a link to that topic', async () => {
    mockApi({ ...dashboard, activities: [distribution({ ungrouped: 3 })] })
    renderAt(`${roomPath}?tab=distribution`)
    const title = await screen.findByRole('heading', { name: '電車難題', level: 4 })
    const card = within(title.closest('article')!)
    expect(card.getByText('20 人完成')).toBeVisible()
    expect(within(card.getByRole('group', { name: '論點分布' })).queryByText('未表態')).not.toBeInTheDocument()
    const legend = card.getByRole('group', { name: '論點分布' })
    for (const [label, count] of [['拉桿', '12'], ['不拉桿', '6'], ['其他', '2']] as const) {
      const item = within(legend).getByText(label, { exact: true }).closest('li')!
      expect(item).toHaveTextContent(count)
    }
    expect(within(legend).getAllByRole('listitem')).toHaveLength(3)
    expect(card.getByText('3 場的主張還沒有歸群。')).toBeVisible()
    expect(card.getByRole('link', { name: '查看主張與理由：電車難題' }))
      .toHaveAttribute('href', `${activityPath}#topic-t1`)
  })

  describe('students without a clear position', () => {
    /** 28 人完成：24 人已歸群、1 人尚未分組、3 人未表態（其中 1 人還沒歸群，所以不在 claims 裡）。 */
    const mixed = distribution({
      completed: 28, students_participating: 28, students_without_position: 3, ungrouped: 1,
      claims: [
        group('拉桿', 14, { reasons: ['救五人比救一人重要'] }),
        group('不拉桿', 8),
        { ...group('', 2), name: null, other: true },
        group('未明確表態', 1, { no_position: true, reasons: ['不得顯示的理由'] }),
        group('No clear position', 1, { no_position: true }),
      ],
    })
    const legendOf = async () => {
      const chart = await screen.findByRole('group', { name: '論點分布' })
      return within(chart).getAllByRole('listitem').map((item) => item.textContent)
    }

    it('draws them once, as the last E11 segment and apart from ungrouped claims', async () => {
      mockApi({ ...dashboard, activities: [mixed] })
      renderAt(`${roomPath}?tab=distribution`)
      expect(await screen.findByText('28 人完成')).toBeVisible()
      expect(await legendOf()).toEqual(['拉桿14', '不拉桿8', '其他2', '未表態3'])
      expect(screen.getByText('1 場的主張還沒有歸群。')).toBeVisible()
      const segments = [...document.querySelectorAll('[data-vedute-segment]')]
      expect(segments.at(-1)).toHaveAttribute('data-tone', 'neutral')
    })

    it('adds the E12 segment without giving them a claim column', async () => {
      mockApi({ ...dashboard, activities: [mixed] })
      renderAt(activityPath)
      expect(await screen.findByText('28 人完成')).toBeVisible()
      expect(await legendOf()).toEqual(['拉桿14', '不拉桿8', '其他2', '未表態3'])
      const columns = screen.getAllByTestId('claim-group')
      expect(columns.map((column) => column.textContent)).toEqual([
        expect.stringContaining('拉桿14(52%)'), expect.stringContaining('不拉桿8(30%)'), expect.stringContaining('其他2(7%)'),
      ])
      expect(screen.queryByText('不得顯示的理由')).not.toBeInTheDocument()
      expect(screen.getByText('1 場的主張還沒有歸群。')).toBeVisible()
    })

    it.each([
      ['E11', `${roomPath}?tab=distribution`],
      ['E12', activityPath],
    ])('gives six claims, other and no position a different look each in %s', async (_, path) => {
      mockApi({ ...dashboard, activities: [distribution({
        completed: 30, students_participating: 30, students_without_position: 2, ungrouped: 0,
        claims: [
          ...['一', '二', '三', '四', '五', '六'].map((n, index) => group(`主張${n}`, 9 - index, { reasons: [`理由${n}`] })),
          { ...group('', 1), name: null, other: true },
        ],
      })] })
      renderAt(path)
      await legendOf()
      const tones = [...document.querySelectorAll('[data-vedute-segment]')].map((segment) => segment.getAttribute('data-tone'))
      expect(tones).toEqual(['caeruleum', 'ochra', 'aerugo', 'caeruleum-hatch', 'ochra-hatch', 'aerugo-hatch', 'ink-hatch', 'neutral'])
    })

    it('says claims are waiting to be grouped instead of calling the E11 card empty', async () => {
      mockApi({ ...dashboard, activities: [distribution({ completed: 2, students_participating: 2, claims: [], ungrouped: 2 })] })
      renderAt(`${roomPath}?tab=distribution`)
      expect(await screen.findByText('2 場的主張還沒有歸群。')).toBeVisible()
      expect(screen.queryByText('這道題目還沒有主張資料。')).not.toBeInTheDocument()
    })

    it('shows the segment instead of the empty state when nobody took a position', async () => {
      mockApi({ ...dashboard, activities: [distribution({
        completed: 2, students_participating: 2, students_without_position: 2,
        claims: [group('Sin postura clara', 1, { no_position: true })],
      })] })
      renderAt(activityPath)
      expect(await legendOf()).toEqual(['未表態2'])
      expect(screen.queryByTestId('claim-group')).not.toBeInTheDocument()
      expect(screen.queryByText('這道題目還沒有主張資料。')).not.toBeInTheDocument()
    })

    it.each([
      ['en', 'Students completed: 28', 'No clear position3'],
      ['es', 'Estudiantes que completaron: 28', 'Sin postura clara3'],
    ] as const)('labels the count and the segment in %s', async (lang, completed, segment) => {
      mockApi({ ...dashboard, activities: [mixed] })
      renderAt(`${roomPath}?tab=distribution`, { teacher: true }, lang)
      expect(await screen.findByText(completed)).toBeVisible()
      expect(document.querySelector('[data-vedute-stack-bar] li:last-child')).toHaveTextContent(segment)
    })
  })

  it('collapses claim columns on phones with only the first one open', async () => {
    const original = window.matchMedia
    window.matchMedia = ((query: string) => ({
      matches: false, media: query, onchange: null,
      addEventListener: () => {}, removeEventListener: () => {}, addListener: () => {}, removeListener: () => {}, dispatchEvent: () => false,
    })) as typeof window.matchMedia
    try {
      mockApi()
      renderAt(activityPath)
      const [first, second] = await screen.findAllByTestId('claim-group')
      const toggle = within(first!).getByRole('button', { name: /拉桿/ })
      expect(toggle).toHaveAttribute('aria-expanded', 'true')
      expect(within(first!).getByText('救五人比救一人重要')).toBeVisible()
      expect(within(second!).getByRole('button', { name: /不拉桿/ })).toHaveAttribute('aria-expanded', 'false')
      await userEvent.click(toggle)
      expect(toggle).toHaveAttribute('aria-expanded', 'false')
      expect(within(first!).queryByText('救五人比救一人重要')).not.toBeInTheDocument()
    } finally {
      window.matchMedia = original
    }
  })

  it('keeps claims readable in an archived classroom without exposing regroup', async () => {
    mockApi()
    server.use(http.get('/api/classrooms', () => HttpResponse.json([
      { ...classroom(ROOM_A, '合成封存教室'), is_archived: true },
    ])))
    renderAt(activityPath)
    expect(within((await screen.findAllByTestId('claim-group'))[0]!).getByText('拉桿', { exact: true })).toBeVisible()
    expect(screen.queryByRole('button', { name: '重新分組' })).not.toBeInTheDocument()
  })

  it('keeps regroup out of an admin deep link and guards a student deep link before it fetches the dashboard', async () => {
    mockApi(adminDashboard)
    const admin = renderAt(`/admin/classrooms/${ROOM_A}/activities/${ACT}`, { admin: true })
    expect(await screen.findByText(/管理者看不到分析結果/u)).toBeVisible()
    expect(screen.queryByTestId('claim-group')).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: '重新分組' })).not.toBeInTheDocument()
    admin.unmount()

    renderAt(activityPath, { student: true })
    expect(await screen.findByRole('heading', { name: '你沒有權限執行這個操作。' })).toBeVisible()
    expect(seen.some((url) => url.pathname === '/api/dashboard/class')).toBe(false)
  })
})

describe('admin classroom participation overview (Vedute migration)', () => {
  it('shows icon stat cards and Pompeiian blue proportion bars per topic without claims or student links', async () => {
    mockApi(adminDashboard)
    renderAt(`/admin/classrooms/${ROOM_A}?tab=distribution`, { admin: true })

    const totalCard = (await screen.findByText('學生人數')).closest('[data-vedute-stat-card]') as HTMLElement
    expect(totalCard).not.toBeNull()
    expect(within(totalCard).getByText('27')).toBeInTheDocument()
    expect(totalCard.querySelector('svg')).not.toBeNull()

    const participatingCard = (await screen.findByText('完成過對話的學生')).closest('[data-vedute-stat-card]') as HTMLElement
    expect(participatingCard).not.toBeNull()
    expect(within(participatingCard).getByText('12')).toBeInTheDocument()
    expect(participatingCard.querySelector('svg')).not.toBeNull()

    // 每題顯示參與人數與龐貝藍比例長條（caeruleum + track）
    const panel = screen.getByRole('tabpanel')
    expect(await within(panel).findByText('電車難題')).toBeInTheDocument()
    expect(within(panel).getByText('20 / 30 人')).toBeInTheDocument()
    const bar = panel.querySelector('[data-vedute-stack-bar]') as HTMLElement
    expect(bar).not.toBeNull()
    expect(bar.querySelector('[data-tone="caeruleum"]')).not.toBeNull()
    expect(bar.querySelector('[data-tone="track"]')).not.toBeNull()

    // 管理者參與概況只顯示人數，不顯示主張標籤、不顯示「查看主張與理由」、不顯示個別學生
    expect(within(panel).queryByText('拉桿')).not.toBeInTheDocument()
    expect(within(panel).queryByText('不拉桿')).not.toBeInTheDocument()
    expect(within(panel).queryByRole('link', { name: /查看主張與理由/ })).not.toBeInTheDocument()
    expect(within(panel).queryByText('王小明')).not.toBeInTheDocument()
  })

  it('shows real zeros and says there are no activities yet', async () => {
    mockApi({ ...adminDashboard, students_participating: 0, activities: [] })
    renderAt(`/admin/classrooms/${ROOM_A}?tab=distribution`, { admin: true })

    const card = (await screen.findByText('完成過對話的學生')).closest('[data-vedute-stat-card]') as HTMLElement
    expect(within(card).getByText('0')).toBeInTheDocument()
    expect(screen.getByRole('tab', { name: '參與概況' })).toHaveAttribute('aria-selected', 'true')
    expect(within(screen.getByRole('tabpanel')).getByText('這間教室還沒有活動。')).toBeInTheDocument()
  })

  it('shows a topic nobody has joined and one with students who later left the roster', async () => {
    const [week] = adminDashboard.activities
    mockApi({ ...adminDashboard, students_total: 2, activities: [{ ...week!, topics: [
      { topic_id: 't1', title: '電車難題', students_participating: 0 },
      { topic_id: 't2', title: '說謊可以嗎', students_participating: 3 },
    ] }] })
    renderAt(`/admin/classrooms/${ROOM_A}?tab=distribution`, { admin: true })
    expect(await screen.findByText('0 / 2 人')).toBeInTheDocument()
    expect(screen.getByText('3 / 2 人')).toBeInTheDocument()
  })

  it('shows a Vedute skeleton while participation overview is loading', async () => {
    let release!: () => void
    const gate = new Promise<void>((resolve) => { release = resolve })
    mockApi(adminDashboard)
    server.use(
      http.get('/api/dashboard/class', async () => {
        await gate
        return HttpResponse.json(adminDashboard)
      }),
    )

    const { container } = renderAt(`/admin/classrooms/${ROOM_A}?tab=distribution`, { admin: true })
    await waitFor(() => expect(container.querySelector('main .vedute-skeleton')).not.toBeNull())
    release()
    await screen.findByText('20 / 30 人')
    expect(container.querySelector('main .vedute-skeleton')).not.toBeInTheDocument()
  })
})
