import { fireEvent, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { toast } from 'sonner'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { ActivitiesPanel } from '@/features/teacher/activities-page'
import { classroom, mockClassrooms, ROOM_A, renderTeacherPage } from '@/features/teacher/test-helpers'
import type { Activity, ListedActivity, Topic } from '@/lib/types'
import { apiError, chooseMenuItem, makeMe, mockMe, pageOf, renderApp } from '@/test/render'
import { server } from '@/test/server'

const pendingless = { title_pending: false, pending_questions: [] }

const topics: Topic[] = [
  {
    id: 't1',
    title: '電車難題',
    description: '',
    is_active: true,
    ...pendingless,
  },
  {
    id: 't2',
    title: '自由意志',
    description: '',
    is_active: true,
    ...pendingless,
  },
]

const topics3: Topic[] = [
  ...topics,
  { id: 't3', title: '正義是什麼', description: '', is_active: true, ...pendingless },
]

function act(over: Partial<ListedActivity> = {}): ListedActivity {
  return {
    students_participating: 0,
    students_total: 0,
    id: 'a1',
    classroom_id: 'aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa',
    title: '第一週討論',
    description: '請討論公平',
    topic_ids: ['t1'],
    opens_at: null,
    closes_at: null,
    status: 'draft',
    is_archived: false,
    created_at: '2026-03-01T08:00:00Z',
    ...over,
  }
}

// sonner 的 toast 狀態是全域的，避免前一個測試的 toast 殘留
afterEach(() => {
  toast.dismiss()
})

function mockList(list: Activity[]) {
  server.use(
    http.get('/api/activities', () => pageOf(list)),
    http.get('/api/topics', () => HttpResponse.json(topics)),
  )
}

function setup() {
  mockClassrooms()
  return renderTeacherPage(<ActivitiesPanel />)
}

async function confirmAs(name: string) {
  const dialog = await screen.findByRole('alertdialog')
  await userEvent.click(within(dialog).getByRole('button', { name }))
}

async function openTopicPicker(scope?: HTMLElement) {
  const query = scope ? within(scope) : screen
  const trigger = await query.findByRole('combobox', { name: '新增題目' })
  await waitFor(() => expect(trigger).toBeEnabled())
  trigger.focus()
  await userEvent.keyboard('{Enter}')
  return screen.findByRole('listbox')
}

/** 在表單的「新增題目」下拉選一個題目並按「加入題目」。 */
async function addTopic(title: string, scope?: HTMLElement) {
  const picker = await openTopicPicker(scope)
  await userEvent.click(within(picker).getByRole('option', { name: title }))
  await userEvent.click((scope ? within(scope) : screen).getByRole('button', { name: '加入題目' }))
}

async function openCreate() {
  await userEvent.click(screen.getByRole('button', { name: '+ 建立活動' }))
  await screen.findByRole('dialog', { name: '建立討論活動' })
}

describe('Vedute classroom activity management', () => {
  const activityBase = `/teacher/classrooms/${ROOM_A}/activities`

  function setupInClassroom() {
    mockClassrooms()
    return renderTeacherPage(<ActivitiesPanel classroomId={ROOM_A} detailBase={activityBase} />)
  }

  it('renders a directory row and status chip for each activity with only its applicable lifecycle action', async () => {
    const states = [
      { title: '合成草稿', status: 'draft', label: '草稿', action: '發布' },
      { title: '合成已發布', status: 'published', label: '進行中', action: '停止開放' },
      { title: '合成已停止', status: 'closed', label: '已結束', action: '重新開放' },
    ] as const
    mockList(states.map(({ title, status }, index) => act({ id: `activity-${index}`, title, status })))
    setupInClassroom()

    const items = []
    for (const { title, label, action } of states) {
      const link = await screen.findByRole('link', { name: title })
      const item = link.closest<HTMLElement>('tr, [data-vedute-directory-row]')
      if (!item) throw new Error(`Missing activity item for ${title}`)
      const view = within(item)
      if (action === '停止開放') {
        // Figma E31：進行中的列只放「查看」，停止開放收在「更多」
        expect(view.queryAllByRole('button', { name: /^(發布|重新開放)$/ })).toHaveLength(0)
        await userEvent.click(view.getByRole('button', { name: /的更多操作$/ }))
        expect(await screen.findByRole('menuitem', { name: action })).toBeEnabled()
        await userEvent.keyboard('{Escape}')
      } else {
        expect(view.getByRole('button', { name: action })).toBeEnabled()
        expect(view.getAllByRole('button', { name: /^(發布|停止開放|重新開放)$/ })).toHaveLength(1)
      }
      items.push({ item, status: view.getByText(label, { exact: true }) })
    }
    for (const { item, status } of items) {
      expect.soft(item).toHaveAttribute('data-vedute-directory-row')
      expect.soft(status).toHaveClass('vedute-status-chip')
    }
  })

  it('shows a Vedute skeleton until the activity list resolves to its empty state', async () => {
    let started = false
    let release!: () => void
    const gate = new Promise<void>((resolve) => { release = resolve })
    mockList([])
    server.use(http.get('/api/activities', async () => {
      started = true
      await gate
      return pageOf([])
    }))
    const { container } = setupInClassroom()

    await waitFor(() => expect(started).toBe(true)).catch((error: unknown) => {
      release()
      throw error
    })
    const showedSkeleton = container.querySelector('.vedute-skeleton') !== null
    release()
    expect(await screen.findByText('還沒有任何討論活動，請先建立一個。')).toBeInTheDocument()
    expect(showedSkeleton, 'A pending activity list should show a Vedute skeleton').toBe(true)
    expect(container.querySelector('.vedute-skeleton')).not.toBeInTheDocument()
  })

  it('retries a failed classroom request in the same scope through a Vedute error alert', async () => {
    const rooms: (string | null)[] = []
    mockList([])
    server.use(http.get('/api/activities', ({ request }) => {
      const query = new URL(request.url).searchParams
      if (query.has('closes_before')) return pageOf([])
      rooms.push(query.get('classroom_id'))
      return rooms.length === 1 ? apiError(500, 'internal') : pageOf([act()])
    }))
    setupInClassroom()

    const alert = await screen.findByRole('alert')
    expect(alert).toHaveTextContent('系統發生錯誤，請稍後再試。')
    await userEvent.click(within(alert).getByRole('button', { name: '重試' }))
    expect(await screen.findByRole('link', { name: '第一週討論' })).toHaveAttribute('href', `${activityBase}/a1`)
    expect(rooms).toEqual([ROOM_A, ROOM_A])
    expect(alert).toHaveClass('vedute-alert')
  })

  it('validates Vedute schedule fields and saves a draft scoped to its classroom and chosen topic', async () => {
    const bodies: unknown[] = []
    mockList([])
    server.use(http.post('/api/activities', async ({ request }) => {
      bodies.push(await request.json())
      return HttpResponse.json(act({ title: '合成排程草稿' }), { status: 201 })
    }))
    setupInClassroom()
    await userEvent.click(screen.getByRole('button', { name: '+ 建立活動' }))
    const title = await screen.findByLabelText('活動標題')
    const opens = screen.getByLabelText('開始時間（選填）')
    const closes = screen.getByLabelText('結束時間（選填）')
    expect(opens).toHaveAttribute('type', 'datetime-local')
    expect(closes).toHaveAttribute('type', 'datetime-local')
    const year = new Date().getFullYear() + 1
    const start = `${year}-01-15T10:00`
    const end = `${year}-01-15T11:00`
    await userEvent.type(title, '合成排程草稿')
    await addTopic('電車難題')
    fireEvent.change(opens, { target: { value: start } })
    fireEvent.change(closes, { target: { value: start } })
    await userEvent.click(screen.getByRole('button', { name: '儲存草稿' }))
    expect(await screen.findByText('結束時間必須晚於開始時間。')).toBeInTheDocument()
    expect(bodies).toEqual([])

    fireEvent.change(closes, { target: { value: end } })
    await userEvent.click(screen.getByRole('button', { name: '儲存草稿' }))
    await waitFor(() => expect(bodies).toEqual([{
      title: '合成排程草稿', classroom_id: ROOM_A, topic_ids: ['t1'],
      opens_at: new Date(start).toISOString(), closes_at: new Date(end).toISOString(),
    }]))
    for (const input of [title, opens, closes]) expect.soft(input).toHaveClass('vedute-input')
  })
})

describe('ActivitiesPanel', () => {
  /** 照後端的 `status`／`archived`／`cursor` 語意回應，並記下每次的查詢字串。 */
  function serveActivities(all: ListedActivity[], pageSize = 50) {
    const queries: string[] = []
    const setStatus = (id: string, status: Activity['status']) => {
      const target = all.find((a) => a.id === id)!
      target.status = status
      return HttpResponse.json(target)
    }
    server.use(
      http.get('/api/topics', () => HttpResponse.json(topics)),
      http.get('/api/activities', ({ request }) => {
        const url = new URL(request.url)
        queries.push(url.search)
        const status = url.searchParams.get('status')
        const matches = all.filter((a) => a.is_archived === (url.searchParams.get('archived') === 'true') && (!status || a.status === status))
        const start = Number(url.searchParams.get('cursor') ?? 0)
        const end = start + pageSize
        return pageOf(matches.slice(start, end), end < matches.length ? String(end) : null)
      }),
      http.post('/api/activities/:id/publish', ({ params }) => setStatus(String(params.id), 'published')),
      http.post('/api/activities/:id/close', ({ params }) => setStatus(String(params.id), 'closed')),
    )
    return queries
  }

  const statusTab = (name: string) => screen.getByRole('tab', { name })
  const titles = () => within(screen.getByRole('list', { name: '所有活動' })).getAllByText(/^合成/).map((el) => el.textContent)

  it('asks the server for each E31 status tab, so a draft beyond the first page needs no load more', async () => {
    const queries = serveActivities([
      act({ id: 'p1', title: '合成進行中一', status: 'published' }),
      act({ id: 'p2', title: '合成進行中二', status: 'published' }),
      act({ id: 'c', title: '合成已結束', status: 'closed' }),
      act({ id: 'd', title: '合成草稿' }),
    ], 2)
    setup()
    await waitFor(() => expect(titles()).toEqual(['合成進行中一', '合成進行中二']))
    expect(screen.getAllByRole('tab').map((tab) => tab.textContent)).toEqual(['全部', '進行中', '草稿', '已結束', '已封存'])
    for (const [name, expected] of [['草稿', '合成草稿'], ['已結束', '合成已結束']] as const) {
      await userEvent.click(statusTab(name))
      await waitFor(() => expect(titles()).toEqual([expected]))
      expect(screen.queryByRole('button', { name: '載入更多' })).not.toBeInTheDocument()
    }
    await userEvent.click(statusTab('進行中'))
    await waitFor(() => expect(titles()).toEqual(['合成進行中一', '合成進行中二']))
    await userEvent.click(statusTab('全部'))
    await waitFor(() => expect(titles()).toHaveLength(2))
    expect(queries).toEqual(['', '?status=draft', '?status=closed', '?status=published', ''])
  })

  it('loads more within the same status without repeating or mixing activities', async () => {
    const queries = serveActivities([
      act({ id: 'd1', title: '合成草稿一' }),
      act({ id: 'p1', title: '合成進行中一', status: 'published' }),
      act({ id: 'd2', title: '合成草稿二' }),
      act({ id: 'c1', title: '合成已結束一', status: 'closed' }),
      act({ id: 'd3', title: '合成草稿三' }),
    ], 2)
    setup()
    await screen.findByText('合成草稿一')
    await userEvent.click(statusTab('草稿'))
    await waitFor(() => expect(titles()).toEqual(['合成草稿一', '合成草稿二']))
    await userEvent.click(screen.getByRole('button', { name: '載入更多' }))
    await waitFor(() => expect(titles()).toEqual(['合成草稿一', '合成草稿二', '合成草稿三']))
    expect(queries.at(-1)).toBe('?status=draft&cursor=2')
    expect(screen.queryByRole('button', { name: '載入更多' })).not.toBeInTheDocument()
  })

  it('keeps the current tab when the previous tab answers late', async () => {
    let release!: () => void
    const gate = new Promise<void>((resolve) => { release = resolve })
    let lateAnswered = false
    server.use(
      http.get('/api/topics', () => HttpResponse.json(topics)),
      http.get('/api/activities', async ({ request }) => {
        const status = new URL(request.url).searchParams.get('status')
        if (status === 'published') {
          await gate
          lateAnswered = true
          return pageOf([act({ id: 'p', title: '合成進行中', status: 'published' })])
        }
        return pageOf([act({ id: status ?? 'all', title: status === 'draft' ? '合成草稿' : '合成全部' })])
      }),
    )
    setup()
    await screen.findByText('合成全部')
    await userEvent.click(statusTab('進行中'))
    await userEvent.click(statusTab('草稿'))
    await screen.findByText('合成草稿')
    release()
    await waitFor(() => expect(lateAnswered).toBe(true))
    await new Promise((resolve) => setTimeout(resolve, 0))
    expect(titles()).toEqual(['合成草稿'])
  })

  it('updates the current tab after publishing, closing and reopening', async () => {
    serveActivities([act({ id: 'a', title: '合成活動' })])
    setup()
    await screen.findByText('合成活動')
    await userEvent.click(statusTab('草稿'))
    await userEvent.click(await screen.findByRole('button', { name: '發布' }))
    await confirmAs('確認發布')
    expect(await screen.findByText('這個分類目前沒有活動。')).toBeVisible()

    await userEvent.click(statusTab('進行中'))
    await chooseMenuItem(await screen.findByRole('button', { name: /的更多操作$/ }), '停止開放')
    await confirmAs('確認停止開放')
    expect(await screen.findByText('這個分類目前沒有活動。')).toBeVisible()

    await userEvent.click(statusTab('已結束'))
    await userEvent.click(await screen.findByRole('button', { name: '重新開放' }))
    await confirmAs('確認重新開放')
    expect(await screen.findByText('這個分類目前沒有活動。')).toBeVisible()
    await userEvent.click(statusTab('進行中'))
    await waitFor(() => expect(titles()).toEqual(['合成活動']))
  })

  it('shows a skeleton without the previous tab error while another status loads', async () => {
    let release!: () => void
    const gate = new Promise<void>((resolve) => { release = resolve })
    server.use(
      http.get('/api/topics', () => HttpResponse.json(topics)),
      http.get('/api/activities', async ({ request }) => {
        if (!new URL(request.url).searchParams.has('status')) return apiError(500, 'internal')
        await gate
        return pageOf([act({ title: '合成草稿' })])
      }),
    )
    const { container } = setup()
    expect(await screen.findByRole('alert')).toHaveTextContent('系統發生錯誤')
    await userEvent.click(statusTab('草稿'))
    expect(container.querySelector('.vedute-skeleton')).toBeInTheDocument()
    expect(screen.queryByRole('alert')).not.toBeInTheDocument()
    release()
    expect(await screen.findByText('合成草稿')).toBeVisible()
  })

  describe('participation', () => {
    const show = async (over: Partial<ListedActivity>) => {
      mockList([act({ status: 'published', ...over })])
      setup()
      const row = (await screen.findByText('第一週討論')).closest<HTMLElement>('[data-vedute-directory-row]')!
      const segments = [...row.querySelectorAll<HTMLElement>('[data-vedute-segment]')]
        .map((el) => [el.dataset.tone, Number(el.style.flexGrow)])
      return { row: within(row), segments }
    }

    it('shows 22 of 28 students and a proportional bar', async () => {
      const { row, segments } = await show({ students_participating: 22, students_total: 28 })
      expect(row.getByText('22／28')).toBeVisible()
      expect(row.getByRole('img', { name: '28 位學生中有 22 位已參與' })).toBeInTheDocument()
      expect(segments.map(([tone]) => tone)).toEqual(['caeruleum', 'track'])
      expect(Number(segments[0]![1]) / Number(segments[1]![1])).toBeCloseTo(22 / 6)
    })

    it('shows 0 of 0 with an empty bar when the classroom has no students', async () => {
      const { row, segments } = await show({ students_participating: 0, students_total: 0 })
      expect(row.getByText('0／0')).toBeVisible()
      expect(segments).toEqual([])
      expect(row.queryByText(/NaN|Infinity/)).not.toBeInTheDocument()
    })

    it('has nothing filled when nobody has started', async () => {
      const { row, segments } = await show({ students_participating: 0, students_total: 28 })
      expect(row.getByText('0／28')).toBeVisible()
      expect(segments.map(([tone]) => tone)).toEqual(['track'])
    })

    it('leaves participation out of a draft, which students cannot join yet', async () => {
      const { row, segments } = await show({ status: 'draft', students_total: 28 })
      expect(row.getByText('尚未發布')).toBeVisible()
      expect(row.queryByRole('img')).not.toBeInTheDocument()
      expect(row.queryByText(/／28/)).not.toBeInTheDocument()
      expect(segments).toEqual([])
    })
  })

  it.each([
    ['en', '22 of 28 students have participated'],
    ['es', 'Han participado 22 de 28 estudiantes'],
  ] as const)('labels participation in %s', async (lang, name) => {
    mockClassrooms()
    mockMe(makeMe({ teacher: true }, { language: lang }))
    mockList([act({ status: 'published', students_participating: 22, students_total: 28 })])
    renderApp(<ActivitiesPanel />, { lang })
    expect(await screen.findByRole('img', { name })).toBeInTheDocument()
    expect(screen.getByText('22/28')).toBeVisible()
  })

  it('keeps an administrator able to manage a filtered activity and an archived classroom read-only', async () => {
    serveActivities([act({ id: 'd', title: '合成草稿' })])
    mockClassrooms()
    const { unmount } = renderTeacherPage(<ActivitiesPanel classroomId={ROOM_A} />, undefined, { admin: true })
    await screen.findByText('合成草稿')
    await userEvent.click(statusTab('草稿'))
    await waitFor(() => expect(screen.getByRole('button', { name: '發布' })).toBeEnabled())
    unmount()

    mockClassrooms([{ ...classroom(ROOM_A, '合成封存班'), is_archived: true }])
    renderTeacherPage(<ActivitiesPanel classroomId={ROOM_A} />)
    await screen.findByText('合成草稿')
    await userEvent.click(statusTab('草稿'))
    expect(await screen.findByRole('button', { name: '發布' })).toBeDisabled()
    await userEvent.click(screen.getByRole('button', { name: /的更多操作$/ }))
    expect(await screen.findByRole('menuitem', { name: '編輯' })).toHaveAttribute('aria-disabled', 'true')
    expect(screen.getByRole('menuitem', { name: '封存' })).toHaveAttribute('aria-disabled', 'true')
  })

  it('says a status tab is empty without claiming the classroom has no activities', async () => {
    serveActivities([act({ id: 'd', title: '合成草稿活動' })])
    setup()
    await screen.findByText('合成草稿活動')
    await userEvent.click(statusTab('已結束'))
    expect(await screen.findByText('這個分類目前沒有活動。')).toBeVisible()
    expect(screen.queryByText('還沒有任何討論活動，請先建立一個。')).not.toBeInTheDocument()
  })

  it('lists activities with status badge and topic title', async () => {
    mockList([act(), act({ id: 'a2', title: '第二週', status: 'published', topic_ids: ['t2'] })])
    setup()
    expect(await screen.findByText('第一週討論')).toBeInTheDocument()
    // 狀態頁籤也叫「草稿」「進行中」，晶片要在清單裡找
    const rows = within(screen.getByRole('list', { name: '所有活動' }))
    expect(rows.getByText('草稿')).toBeInTheDocument()
    expect(rows.getByText('進行中')).toBeInTheDocument()
    expect(within(screen.getByRole('list', { name: '所有活動' })).getByText('電車難題')).toBeInTheDocument()
    expect(within(screen.getByRole('list', { name: '所有活動' })).getByText('自由意志')).toBeInTheDocument()
  })

  it('shows translated activity and topic text in the classroom list', async () => {
    mockClassrooms()
    mockMe(makeMe({ teacher: true }, { language: 'en' }))
    mockList([act({ translations: { en: { title: 'Week one', description: 'Discuss fairness' } } })])
    server.use(http.get('/api/topics', () => HttpResponse.json([
      { ...topics[0], translations: { en: { title: 'Trolley problem' } } },
    ])))
    renderApp(<ActivitiesPanel classroomId={ROOM_A} detailBase="/teacher/classrooms/room/activities" />, { lang: 'en' })
    expect(await screen.findByRole('link', { name: 'Week one' })).toBeInTheDocument()
    expect(screen.getByText('Discuss fairness')).toBeInTheDocument()
    expect(await screen.findByText('Trolley problem')).toBeInTheDocument()
  })

  it('loads the next page of activities on demand', async () => {
    const cursors: (string | null)[] = []
    server.use(
      http.get('/api/topics', () => HttpResponse.json(topics)),
      http.get('/api/activities', ({ request }) => {
        const cursor = new URL(request.url).searchParams.get('cursor')
        cursors.push(cursor)
        return cursor === 'next' ? pageOf([act({ id: 'a2', title: '第二頁的活動' })]) : pageOf([act()], 'next')
      }),
    )
    setup()
    expect(await screen.findByText('第一週討論')).toBeInTheDocument()
    expect(screen.queryByText('第二頁的活動')).not.toBeInTheDocument()
    expect(cursors).toEqual([null])
    await userEvent.click(screen.getByRole('button', { name: '載入更多' }))
    expect(await screen.findByText('第二頁的活動')).toBeInTheDocument()
    expect(screen.getByText('第一週討論')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: '載入更多' })).not.toBeInTheDocument()
  })

  it('restarts from the first page when load more hits an invalid cursor', async () => {
    const cursors: (string | null)[] = []
    server.use(
      http.get('/api/topics', () => HttpResponse.json(topics)),
      http.get('/api/activities', ({ request }) => {
        const cursor = new URL(request.url).searchParams.get('cursor')
        cursors.push(cursor)
        return cursor ? apiError(400, 'invalid_cursor') : pageOf([act()], 'stale')
      }),
    )
    setup()
    expect(await screen.findByText('第一週討論')).toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: '載入更多' }))
    expect(await screen.findByText('分頁連結已失效，請重新開啟列表。')).toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: '重試' }))
    await waitFor(() => expect(screen.queryByText('分頁連結已失效，請重新開啟列表。')).not.toBeInTheDocument())
    expect(screen.getByText('第一週討論')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: '載入更多' })).toBeInTheDocument()
    expect(cursors).toEqual([null, 'stale', null])
  })

  it('shows loading, then an empty state', async () => {
    mockList([])
    setup()
    expect(screen.getByRole('status')).toBeInTheDocument()
    expect(await screen.findByText('還沒有任何討論活動，請先建立一個。')).toBeInTheDocument()
  })

  it('shows a translated error and retries', async () => {
    let calls = 0
    server.use(
      http.get('/api/topics', () => HttpResponse.json(topics)),
      http.get('/api/activities', () => {
        calls += 1
        return calls === 1 ? apiError(500, 'internal') : pageOf([act()])
      }),
    )
    setup()
    expect(await screen.findByText('系統發生錯誤，請稍後再試。')).toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: '重試' }))
    expect(await screen.findByText('第一週討論')).toBeInTheDocument()
  })

  it('does not send an activity without a topic and asks for one', async () => {
    mockList([])
    let posted = false
    server.use(
      http.post('/api/activities', () => {
        posted = true
        return HttpResponse.json(act(), { status: 201 })
      }),
    )
    setup()
    await screen.findByText('還沒有任何討論活動，請先建立一個。')
    await openCreate()
    await userEvent.type(screen.getByLabelText('活動標題'), '新活動')
    await userEvent.click(screen.getByRole('button', { name: '儲存草稿' }))
    expect(await screen.findByText('請至少加入一個題目。')).toBeInTheDocument()
    expect(posted).toBe(false)
  })

  it('rejects an empty title on the client without calling the server', async () => {
    mockList([])
    let posted = false
    server.use(
      http.post('/api/activities', () => {
        posted = true
        return HttpResponse.json(act(), { status: 201 })
      }),
    )
    setup()
    await screen.findByText('還沒有任何討論活動，請先建立一個。')
    await openCreate()
    await userEvent.type(screen.getByLabelText('活動標題'), '   ')
    await userEvent.click(screen.getByRole('button', { name: '儲存草稿' }))
    expect(await screen.findByText('請輸入活動標題。')).toBeInTheDocument()
    expect(posted).toBe(false)
  })

  it('does not submit a title or description over the limit', async () => {
    let posted = false
    server.use(
      http.get('/api/topics', () => HttpResponse.json(topics)),
      http.get('/api/activities', () => pageOf([])),
      http.post('/api/activities', () => { posted = true; return HttpResponse.json(act(), { status: 201 }) }),
    )
    setup()
    await screen.findByText('還沒有任何討論活動，請先建立一個。')
    await openCreate()
    const title = screen.getByLabelText('活動標題')
    fireEvent.change(title, { target: { value: '活'.repeat(101) } })
    await userEvent.click(screen.getByRole('button', { name: '儲存草稿' }))
    expect(title).toHaveAccessibleDescription('目前 101 字，最多 100 字，請縮短後再送出。')
    expect(title).toHaveValue('活'.repeat(101))
    expect(posted).toBe(false)
  })

  it('creates an activity with the chosen topic and shows it as a draft', async () => {
    let list: Activity[] = []
    let body: unknown
    server.use(
      http.get('/api/topics', () => HttpResponse.json(topics)),
      http.get('/api/activities', () => pageOf(list)),
      http.post('/api/activities', async ({ request }) => {
        body = await request.json()
        list = [act({ title: '新活動', topic_ids: ['t2'] })]
        return HttpResponse.json(list[0], { status: 201 })
      }),
    )
    setup()
    await screen.findByText('還沒有任何討論活動，請先建立一個。')
    await openCreate()
    await userEvent.type(screen.getByLabelText('活動標題'), '新活動')
    await addTopic('自由意志')
    await userEvent.click(screen.getByRole('button', { name: '儲存草稿' }))
    expect(await screen.findByText('活動已建立（草稿）。')).toBeInTheDocument()
    expect(body).toEqual({ title: '新活動', topic_ids: ['t2'], classroom_id: ROOM_A })
    expect(await within(await screen.findByRole('list', { name: '所有活動' })).findByText('草稿')).toBeInTheDocument()
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
  })

  it('does not double submit while creating', async () => {
    mockList([])
    let count = 0
    server.use(
      http.post('/api/activities', async () => {
        count += 1
        await new Promise((r) => setTimeout(r, 60))
        return HttpResponse.json(act(), { status: 201 })
      }),
    )
    setup()
    await screen.findByText('還沒有任何討論活動，請先建立一個。')
    await openCreate()
    await userEvent.type(screen.getByLabelText('活動標題'), 'X')
    await addTopic('電車難題')
    const btn = screen.getByRole('button', { name: '儲存草稿' })
    await userEvent.dblClick(btn)
    await waitFor(() => expect(btn).toBeDisabled())
    await waitFor(() => expect(btn).toBeEnabled())
    expect(count).toBe(1)
  })

  it('shows the server error for a failed create', async () => {
    mockList([])
    server.use(http.post('/api/activities', () => apiError(400, 'invalid_topic')))
    setup()
    await screen.findByText('還沒有任何討論活動，請先建立一個。')
    await openCreate()
    await userEvent.type(screen.getByLabelText('活動標題'), 'X')
    await addTopic('電車難題')
    await userEvent.click(screen.getByRole('button', { name: '儲存草稿' }))
    expect(await screen.findByText('題目不存在、重複，或超過上限。')).toBeInTheDocument()
  })

  it('archives an activity out of the default list and deletes it after typing the title', async () => {
    let list = [act()]
    const calls: string[] = []
    let deleteBody: unknown
    server.use(
      http.get('/api/topics', () => HttpResponse.json(topics)),
      http.get('/api/activities', ({ request }) => {
        calls.push(`list:${new URL(request.url).searchParams.get('archived') ?? ''}`)
        return pageOf(list)
      }),
      http.post('/api/activities/a1/archive', () => {
        list = []
        return HttpResponse.json(act({ is_archived: true }))
      }),
      http.delete('/api/activities/a1', async ({ request }) => {
        deleteBody = await request.json()
        return new HttpResponse(null, { status: 204 })
      }),
    )
    setup()
    await screen.findByText('第一週討論')
    await chooseMenuItem(screen.getByRole('button', { name: /的更多操作$/ }), '封存')
    await confirmAs('封存活動')
    expect(await screen.findByText('還沒有任何討論活動，請先建立一個。')).toBeInTheDocument()
    list = [act({ is_archived: true })]
    await userEvent.click(screen.getByRole('tab', { name: '已封存' }))
    await screen.findByText('第一週討論')
    expect(calls.at(-1)).toBe('list:true')
    await chooseMenuItem(screen.getByRole('button', { name: /的更多操作$/ }), '刪除')
    const confirm = screen.getByRole('button', { name: '永久刪除' })
    expect(confirm).toBeDisabled()
    await userEvent.type(screen.getByLabelText('請輸入「第一週討論」以確認'), '第一週討論')
    await userEvent.click(confirm)
    await waitFor(() => expect(deleteBody).toEqual({ confirm_title: '第一週討論' }))
    expect(await screen.findByText('活動已刪除。')).toBeInTheDocument()
  })

  it('does not keep showing the old rows while the archived view is loading', async () => {
    let release: () => void = () => {}
    const gate = new Promise<void>((resolve) => { release = resolve })
    server.use(
      http.get('/api/topics', () => HttpResponse.json(topics)),
      http.get('/api/activities', async ({ request }) => {
        if (new URL(request.url).searchParams.get('archived') === 'true') {
          await gate
          return pageOf([])
        }
        return pageOf([act()])
      }),
    )
    setup()
    await screen.findByText('第一週討論')
    await userEvent.click(screen.getByRole('tab', { name: '已封存' }))
    await waitFor(() => expect(screen.queryByText('第一週討論')).not.toBeInTheDocument())
    release()
    expect(await screen.findByText('沒有已封存的活動。')).toBeInTheDocument()
  })

  it('edits an activity in a dialog and sends the changed fields', async () => {
    let list = [act()]
    let body: unknown
    server.use(
      http.get('/api/topics', () => HttpResponse.json(topics)),
      http.get('/api/activities', () => pageOf(list)),
      http.patch('/api/activities/a1', async ({ request }) => {
        body = await request.json()
        list = [act({ title: '改名', topic_ids: ['t2'] })]
        return HttpResponse.json(list[0])
      }),
    )
    setup()
    await screen.findByText('第一週討論')
    await chooseMenuItem(screen.getByRole('button', { name: /的更多操作$/ }), '編輯')
    const dialog = await screen.findByRole('dialog', { name: '編輯活動' })
    const title = within(dialog).getByLabelText('活動標題')
    expect(title).toHaveValue('第一週討論')
    await userEvent.clear(title)
    await userEvent.type(title, '改名')
    await userEvent.click(within(dialog).getByRole('button', { name: '移除「電車難題」' }))
    await addTopic('自由意志', dialog)
    await userEvent.click(within(dialog).getByRole('button', { name: '儲存' }))
    await userEvent.click(within(await screen.findByRole('alertdialog')).getByRole('button', { name: '儲存' }))
    expect(await screen.findByText('活動已更新。')).toBeInTheDocument()
    expect(body).toEqual({
      title: '改名',
      description: '請討論公平',
      topic_ids: ['t2'],
    })
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument())
    expect(await screen.findByText('改名')).toBeInTheDocument()
  })

  it('omits topic_ids when the topics are unchanged', async () => {
    let body: unknown
    server.use(
      http.get('/api/topics', () => HttpResponse.json(topics)),
      http.get('/api/activities', () => pageOf([act()])),
      http.patch('/api/activities/a1', async ({ request }) => {
        body = await request.json()
        return HttpResponse.json(act())
      }),
    )
    setup()
    await screen.findByText('第一週討論')
    await chooseMenuItem(screen.getByRole('button', { name: /的更多操作$/ }), '編輯')
    const dialog = await screen.findByRole('dialog', { name: '編輯活動' })
    await userEvent.click(within(dialog).getByRole('button', { name: '儲存' }))
    expect(await screen.findByText('活動已更新。')).toBeInTheDocument()
    expect(body).toEqual({ title: '第一週討論', description: '請討論公平' })
  })

  it('shows the saved topics of an activity in order and keeps the picker for the rest', async () => {
    server.use(
      http.get('/api/topics', () => HttpResponse.json(topics3)),
      http.get('/api/activities', () => pageOf([act({ topic_ids: ['t2', 't1'] })])),
    )
    setup()
    await screen.findByText('第一週討論')
    await chooseMenuItem(screen.getByRole('button', { name: /的更多操作$/ }), '編輯')
    const dialog = await screen.findByRole('dialog', { name: '編輯活動' })
    await waitFor(() => expect(within(dialog).getAllByRole('listitem')).toHaveLength(2))
    const [first, second] = within(dialog).getAllByRole('listitem')
    expect(first).toHaveTextContent('自由意志')
    expect(second).toHaveTextContent('電車難題')
    // 已選的題目不會再出現在「新增題目」下拉
    const picker = await openTopicPicker(dialog)
    expect(within(picker).queryByRole('option', { name: '電車難題' })).not.toBeInTheDocument()
    expect(within(picker).getByRole('option', { name: '正義是什麼' })).toBeInTheDocument()
  })

  it('lists every topic of an activity in order in the activity row', async () => {
    server.use(
      http.get('/api/topics', () => HttpResponse.json(topics3)),
      http.get('/api/activities', () => pageOf([act({ topic_ids: ['t3', 't1', 'gone'] })])),
    )
    setup()
    const list = await screen.findByRole('list', { name: '所有活動' })
    const row = within(list).getByText('第一週討論').closest('[data-vedute-directory-row]')
    if (!row) throw new Error('row not found')
    const items = await within(within(row as HTMLElement).getByRole('list')).findAllByRole('listitem')
    expect(items.map((c) => c.textContent)).toEqual(['1. 正義是什麼', '2. 電車難題', '3. （已停用或無法載入的題目）'])
  })

  it('creates an activity with several topics in the chosen order', async () => {
    let body: unknown
    server.use(
      http.get('/api/topics', () => HttpResponse.json(topics3)),
      http.get('/api/activities', () => pageOf([])),
      http.post('/api/activities', async ({ request }) => {
        body = await request.json()
        return HttpResponse.json(act({ topic_ids: ['t3', 't2', 't1'] }), { status: 201 })
      }),
    )
    setup()
    await screen.findByText('還沒有任何討論活動，請先建立一個。')
    await openCreate()
    await userEvent.type(screen.getByLabelText('活動標題'), '多題活動')
    await addTopic('電車難題')
    await addTopic('自由意志')
    await addTopic('正義是什麼')
    // [t1, t2, t3] → 把 t3 上移兩次 → [t3, t1, t2]
    await userEvent.click(screen.getByRole('button', { name: '上移「正義是什麼」' }))
    await userEvent.click(screen.getByRole('button', { name: '上移「正義是什麼」' }))
    const order = () => within(screen.getByRole('dialog')).getAllByRole('listitem').map((li) => li.textContent)
    expect(order()).toEqual([
      expect.stringContaining('正義是什麼'),
      expect.stringContaining('電車難題'),
      expect.stringContaining('自由意志'),
    ])
    await userEvent.click(screen.getByRole('button', { name: '下移「電車難題」' }))
    await userEvent.click(screen.getByRole('button', { name: '儲存草稿' }))
    expect(await screen.findByText('活動已建立（草稿）。')).toBeInTheDocument()
    expect(body).toEqual({ title: '多題活動', topic_ids: ['t3', 't2', 't1'], classroom_id: ROOM_A })
  })

  it('removes a chosen topic and offers it again in the picker', async () => {
    mockList([])
    setup()
    await screen.findByText('還沒有任何討論活動，請先建立一個。')
    await openCreate()
    await addTopic('電車難題')
    await userEvent.click(screen.getByRole('button', { name: '移除「電車難題」' }))
    expect(within(screen.getByRole('dialog')).queryByRole('listitem')).not.toBeInTheDocument()
    const picker = await openTopicPicker()
    expect(within(picker).getByRole('option', { name: '電車難題' })).toBeInTheDocument()
  })

  it('disables moving the first topic up and the last topic down', async () => {
    mockList([])
    setup()
    await screen.findByText('還沒有任何討論活動，請先建立一個。')
    await openCreate()
    await addTopic('電車難題')
    await addTopic('自由意志')
    expect(screen.getByRole('button', { name: '上移「電車難題」' })).toBeDisabled()
    expect(screen.getByRole('button', { name: '下移「電車難題」' })).toBeEnabled()
    expect(screen.getByRole('button', { name: '上移「自由意志」' })).toBeEnabled()
    expect(screen.getByRole('button', { name: '下移「自由意志」' })).toBeDisabled()
  })

  it('stops at five topics and explains the limit', async () => {
    const many: Topic[] = ['1', '2', '3', '4', '5', '6'].map((n) => ({
      id: `m${n}`, title: `題目${n}`, description: '', is_active: true, ...pendingless,
    }))
    server.use(
      http.get('/api/topics', () => HttpResponse.json(many)),
      http.get('/api/activities', () => pageOf([])),
    )
    setup()
    await screen.findByText('還沒有任何討論活動，請先建立一個。')
    await openCreate()
    for (const n of ['1', '2', '3', '4']) await addTopic(`題目${n}`)
    expect(screen.queryByText('最多只能加入 5 個題目。')).not.toBeInTheDocument()
    await addTopic('題目5')
    expect(await screen.findByText('最多只能加入 5 個題目。')).toBeInTheDocument()
    expect(screen.getByLabelText('新增題目')).toBeDisabled()
    expect(screen.getByRole('button', { name: '加入題目' })).toBeDisabled()
    await userEvent.click(screen.getByRole('button', { name: '移除「題目5」' }))
    expect(screen.getByLabelText('新增題目')).toBeEnabled()
  })

  it('confirms replacing a topic and cancels without saving its independent list removal', async () => {
    let patches = 0
    mockList([act()])
    server.use(http.patch('/api/activities/a1', () => { patches++; return HttpResponse.json(act({ topic_ids: ['t2'] })) }))
    setup()
    await chooseMenuItem(await screen.findByRole('button', { name: /的更多操作$/ }), '編輯')
    const dialog = await screen.findByRole('dialog', { name: '編輯活動' })
    await userEvent.click(within(dialog).getByRole('button', { name: '移除「電車難題」' }))
    await addTopic('自由意志', dialog)
    await userEvent.click(within(dialog).getByRole('button', { name: '儲存' }))
    const confirmation = await screen.findByRole('alertdialog')
    expect(confirmation).toHaveTextContent('獨立書單')
    expect(patches).toBe(0)
    await userEvent.click(within(confirmation).getByRole('button', { name: '取消' }))
    expect(patches).toBe(0)
    await userEvent.click(within(dialog).getByRole('button', { name: '儲存' }))
    await userEvent.click(within(await screen.findByRole('alertdialog')).getByRole('button', { name: '儲存' }))
    await waitFor(() => expect(patches).toBe(1))
  })

  it('shows the locked-topic message, keeps the saved topics fixed and still allows adding', async () => {
    const bodies: unknown[] = []
    server.use(
      http.get('/api/topics', () => HttpResponse.json(topics3)),
      http.get('/api/activities', () => pageOf([act({ topic_ids: ['t1', 't2'] })])),
      http.patch('/api/activities/a1', async ({ request }) => {
        bodies.push(await request.json())
        return bodies.length === 1 ? apiError(409, 'activity_topic_locked') : HttpResponse.json(act({ topic_ids: ['t1', 't2', 't3'] }))
      }),
    )
    setup()
    await screen.findByText('第一週討論')
    await chooseMenuItem(screen.getByRole('button', { name: /的更多操作$/ }), '編輯')
    const dialog = await screen.findByRole('dialog', { name: '編輯活動' })
    await waitFor(() => expect(within(dialog).getAllByRole('listitem')).toHaveLength(2))
    await userEvent.click(within(dialog).getByRole('button', { name: '移除「電車難題」' }))
    await userEvent.click(within(dialog).getByRole('button', { name: '儲存' }))
    await userEvent.click(within(await screen.findByRole('alertdialog')).getByRole('button', { name: '儲存' }))
    expect(await within(dialog).findAllByText(/此活動已有學生開始對話，既有題目不能移除、更換或調整順序/)).not.toHaveLength(0)
    expect(screen.queryByText('activity_topic_locked')).not.toBeInTheDocument()
    const items = within(dialog).getAllByRole('listitem')
    expect(items.map((li) => li.textContent)).toEqual([expect.stringContaining('電車難題'), expect.stringContaining('自由意志')])
    for (const title of ['電車難題', '自由意志']) {
      expect(within(dialog).getByRole('button', { name: `移除「${title}」` })).toBeDisabled()
      expect(within(dialog).getByRole('button', { name: `上移「${title}」` })).toBeDisabled()
      expect(within(dialog).getByRole('button', { name: `下移「${title}」` })).toBeDisabled()
    }
    // 仍可新增，新增的題目可以自由移除
    await addTopic('正義是什麼', dialog)
    expect(within(dialog).getByRole('button', { name: '移除「正義是什麼」' })).toBeEnabled()
    await userEvent.click(within(dialog).getByRole('button', { name: '儲存' }))
    expect(await screen.findByText('活動已更新。')).toBeInTheDocument()
    expect(bodies[1]).toEqual({ title: '第一週討論', description: '請討論公平', topic_ids: ['t1', 't2', 't3'] })
  })

  it('does not let an added topic move above a locked one', async () => {
    server.use(
      http.get('/api/topics', () => HttpResponse.json(topics3)),
      http.get('/api/activities', () => pageOf([act({ topic_ids: ['t1'] })])),
      http.patch('/api/activities/a1', () => apiError(409, 'activity_topic_locked')),
    )
    setup()
    await screen.findByText('第一週討論')
    await chooseMenuItem(screen.getByRole('button', { name: /的更多操作$/ }), '編輯')
    const dialog = await screen.findByRole('dialog', { name: '編輯活動' })
    await waitFor(() => expect(within(dialog).getAllByRole('listitem')).toHaveLength(1))
    // 先送出一次（後端回 409）讓清單鎖定，已儲存的題目固定在最前面
    await addTopic('自由意志', dialog)
    await userEvent.click(within(dialog).getByRole('button', { name: '儲存' }))
    await waitFor(() => expect(within(dialog).getByRole('button', { name: '移除「電車難題」' })).toBeDisabled())
    expect(within(dialog).getAllByRole('listitem')).toHaveLength(1)
    await addTopic('自由意志', dialog)
    await addTopic('正義是什麼', dialog)
    expect(within(dialog).getByRole('button', { name: '上移「自由意志」' })).toBeDisabled()
    expect(within(dialog).getByRole('button', { name: '上移「正義是什麼」' })).toBeEnabled()
    expect(within(dialog).getByRole('button', { name: '下移「自由意志」' })).toBeEnabled()
  })

  it('blocks saving an edit that removes every topic', async () => {
    let patched = false
    server.use(
      http.get('/api/topics', () => HttpResponse.json(topics3)),
      http.get('/api/activities', () => pageOf([act()])),
      http.patch('/api/activities/a1', () => {
        patched = true
        return HttpResponse.json(act())
      }),
    )
    setup()
    await screen.findByText('第一週討論')
    await chooseMenuItem(screen.getByRole('button', { name: /的更多操作$/ }), '編輯')
    const dialog = await screen.findByRole('dialog', { name: '編輯活動' })
    await userEvent.click(await within(dialog).findByRole('button', { name: '移除「電車難題」' }))
    await userEvent.click(within(dialog).getByRole('button', { name: '儲存' }))
    expect(await within(dialog).findByText('請至少加入一個題目。')).toBeInTheDocument()
    expect(patched).toBe(false)
  })

  it('keeps an inactive topic in the list, labelled as unavailable, and lets it be removed', async () => {
    mockList([act({ topic_ids: ['gone', 't1'] })])
    setup()
    await chooseMenuItem(await screen.findByRole('button', { name: /的更多操作$/ }), '編輯')
    const dialog = await screen.findByRole('dialog', { name: '編輯活動' })
    await waitFor(() => expect(within(dialog).getAllByRole('listitem')).toHaveLength(2))
    expect(within(dialog).getAllByRole('listitem')[0]).toHaveTextContent('（已停用或無法載入的題目）')
    expect(within(dialog).getByRole('button', { name: '移除「（已停用或無法載入的題目）」' })).toBeEnabled()
  })

  it('only offers active topics even though /api/topics lists every topic', async () => {
    server.use(
      http.get('/api/activities', () => pageOf([act({ topic_ids: ['t3'] })])),
      http.get('/api/topics', () =>
        HttpResponse.json([...topics, { id: 't3', title: '已停用題目', description: '', is_active: false, ...pendingless }]),
      ),
    )
    setup()
    expect(await within(await screen.findByRole('list', { name: '所有活動' })).findByText('（已停用或無法載入的題目）')).toBeInTheDocument()
    await openCreate()
    const select = await openTopicPicker()
    expect(within(select).getByRole('option', { name: '電車難題' })).toBeInTheDocument()
    expect(within(select).queryByRole('option', { name: '已停用題目' })).not.toBeInTheDocument()
  })

  it('keeps the dialog open and shows the error when saving fails', async () => {
    server.use(
      http.get('/api/topics', () => HttpResponse.json(topics)),
      http.get('/api/activities', () => pageOf([act()])),
      http.patch('/api/activities/a1', () => apiError(400, 'invalid_topic')),
    )
    setup()
    await screen.findByText('第一週討論')
    await chooseMenuItem(screen.getByRole('button', { name: /的更多操作$/ }), '編輯')
    const dialog = await screen.findByRole('dialog', { name: '編輯活動' })
    await userEvent.click(within(dialog).getByRole('button', { name: '儲存' }))
    expect(await within(dialog).findByText('題目不存在、重複，或超過上限。')).toBeInTheDocument()
    expect(screen.getByRole('dialog')).toBeInTheDocument()
  })

  it('shows an error with retry when a reload fails while old data is on screen', async () => {
    let calls = 0
    server.use(
      http.get('/api/topics', () => HttpResponse.json(topics)),
      http.get('/api/activities', () => {
        calls += 1
        return calls === 2 ? apiError(500, 'internal') : pageOf([act()])
      }),
      http.post('/api/activities/a1/publish', () => HttpResponse.json(act({ status: 'published' }))),
    )
    setup()
    await screen.findByText('第一週討論')
    await userEvent.click(screen.getByRole('button', { name: '發布' }))
    await confirmAs('確認發布')
    expect(await screen.findByText('系統發生錯誤，請稍後再試。')).toBeInTheDocument()
    expect(screen.getByText('第一週討論')).toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: '重試' }))
    await waitFor(() => expect(screen.queryByText('系統發生錯誤，請稍後再試。')).not.toBeInTheDocument())
  })

  it('validates an empty title in the edit dialog', async () => {
    mockList([act()])
    setup()
    await screen.findByText('第一週討論')
    await chooseMenuItem(screen.getByRole('button', { name: /的更多操作$/ }), '編輯')
    const dialog = await screen.findByRole('dialog')
    await userEvent.clear(within(dialog).getByLabelText('活動標題'))
    await userEvent.click(within(dialog).getByRole('button', { name: '儲存' }))
    expect(await within(dialog).findByText('請輸入活動標題。')).toBeInTheDocument()
  })

  it('publishes a draft, closes it, and reopens it', async () => {
    let status: Activity['status'] = 'draft'
    const calls: string[] = []
    server.use(
      http.get('/api/topics', () => HttpResponse.json(topics)),
      http.get('/api/activities', () => pageOf([act({ status })])),
      http.post('/api/activities/a1/publish', () => {
        calls.push('publish')
        status = 'published'
        return HttpResponse.json(act({ status }))
      }),
      http.post('/api/activities/a1/close', () => {
        calls.push('close')
        status = 'closed'
        return HttpResponse.json(act({ status }))
      }),
    )
    setup()
    await screen.findByText('第一週討論')
    await userEvent.click(screen.getByRole('button', { name: '發布' }))
    await confirmAs('確認發布')
    expect(await screen.findByText('活動已發布。')).toBeInTheDocument()
    await chooseMenuItem(await screen.findByRole('button', { name: /的更多操作$/ }), '停止開放')
    await confirmAs('確認停止開放')
    expect(await screen.findByText('活動已停止開放。')).toBeInTheDocument()
    await userEvent.click(await screen.findByRole('button', { name: '重新開放' }))
    await confirmAs('確認重新開放')
    await waitFor(() => expect(calls).toEqual(['publish', 'close', 'publish']))
    expect(await within(screen.getByRole('list', { name: '所有活動' })).findByText('進行中')).toBeInTheDocument()
  })

  it('rechecks the deadline if the teacher waits before confirming reopening', async () => {
    vi.useFakeTimers({ now: new Date('2026-11-02T01:00:00Z'), toFake: ['Date'] })
    try {
      const deadline = '2026-11-02T02:00:00Z'
      mockList([act({ status: 'closed', closes_at: deadline })])
      setup()
      await userEvent.click(await screen.findByRole('button', { name: '重新開放' }))
      await screen.findByRole('button', { name: '確認重新開放' })
      vi.setSystemTime(new Date(deadline))
      await confirmAs('確認重新開放')
      const warning = await screen.findByRole('alertdialog', { name: '截止時間已過' })
      expect(within(warning).getByRole('button', { name: '取消' })).toHaveFocus()
    } finally {
      vi.useRealTimers()
    }
  })

  it.each([
    { status: 'closed' as const, button: '重新開放' },
    { status: 'draft' as const, button: '發布' },
  ])('asks for a new deadline before $button when the closing time has passed', async ({ status, button }) => {
    let closesAt: string | null = '2020-02-01T00:00:00Z'
    let published = 0
    let body: unknown
    server.use(
      http.get('/api/topics', () => HttpResponse.json(topics)),
      http.get('/api/activities', () => pageOf([act({ status, closes_at: closesAt, title: closesAt ? '第一週討論' : '已清除截止' })])),
      http.patch('/api/activities/a1', async ({ request }) => {
        body = await request.json()
        closesAt = null
        return HttpResponse.json(act({ status, closes_at: closesAt }))
      }),
      http.post('/api/activities/a1/publish', () => {
        published += 1
        return HttpResponse.json(act({ status: 'published' }))
      }),
    )
    setup()
    await screen.findByText('第一週討論')
    await userEvent.click(screen.getByRole('button', { name: button }))
    const warning = await screen.findByRole('alertdialog', { name: '截止時間已過' })
    expect(within(warning).queryByRole('button', { name: `確認${button}` })).not.toBeInTheDocument()
    await userEvent.click(within(warning).getByRole('button', { name: '修改時間' }))

    const editor = await screen.findByRole('dialog', { name: '編輯活動' })
    expect(within(editor).getByLabelText('結束時間（選填）')).toHaveFocus()
    fireEvent.change(within(editor).getByLabelText('結束時間（選填）'), { target: { value: '' } })
    await userEvent.click(within(editor).getByRole('button', { name: '儲存' }))
    await waitFor(() => expect(body).toMatchObject({ closes_at: null }))
    expect(published).toBe(0)

    await screen.findByText('已清除截止')
    await userEvent.click(screen.getByRole('button', { name: button }))
    await confirmAs(`確認${button}`)
    await waitFor(() => expect(published).toBe(1))
  })

  it('disables the row button while a status change is pending and shows errors', async () => {
    let count = 0
    server.use(
      http.get('/api/topics', () => HttpResponse.json(topics)),
      http.get('/api/activities', () => pageOf([act()])),
      http.post('/api/activities/a1/publish', async () => {
        count += 1
        await new Promise((r) => setTimeout(r, 60))
        return apiError(409, 'conflict')
      }),
    )
    setup()
    await screen.findByText('第一週討論')
    const btn = screen.getByRole('button', { name: '發布' })
    await userEvent.click(btn)
    const dialog = await screen.findByRole('alertdialog')
    await userEvent.dblClick(within(dialog).getByRole('button', { name: '確認發布' }))
    await waitFor(() => expect(btn).toBeDisabled())
    const row = btn.closest<HTMLElement>('[data-vedute-directory-row]')
    if (!row) throw new Error('row not found')
    expect(await within(row).findByRole('alert')).toBeInTheDocument()
    expect(count).toBe(1)
  })

  it('shows the frontend-raised message when every classroom is archived', async () => {
    mockList([])
    mockClassrooms([{ ...classroom(ROOM_A, '2026 春季班'), is_archived: true }])
    let posted = false
    server.use(
      http.post('/api/activities', () => {
        posted = true
        return HttpResponse.json(act(), { status: 201 })
      }),
    )
    renderTeacherPage(<ActivitiesPanel />)
    await screen.findByText('還沒有任何討論活動，請先建立一個。')
    await openCreate()
    await userEvent.type(screen.getByLabelText('活動標題'), '新活動')
    await addTopic('電車難題')
    await userEvent.click(screen.getByRole('button', { name: '儲存草稿' }))
    expect(await screen.findByText('請先建立或選擇未封存的教室。')).toBeInTheDocument()
    expect(posted).toBe(false)
  })

  it('treats a classroom that failed to load as not editable', async () => {
    server.use(
      http.get('/api/classrooms', () => apiError(500, 'internal')),
      http.get('/api/topics', () => HttpResponse.json(topics)),
      http.get('/api/activities', () => pageOf([act()])),
    )
    renderTeacherPage(<ActivitiesPanel />)
    await screen.findByText('第一週討論')
    expect(screen.getByRole('button', { name: '發布' })).toBeDisabled()
    await userEvent.click(screen.getByRole('button', { name: /的更多操作$/ }))
    expect(await screen.findByRole('menuitem', { name: '編輯' })).toHaveAttribute('aria-disabled', 'true')
  })

  it('explains a failed topic list and still blocks creating without a topic', async () => {
    let posted = false
    server.use(
      http.get('/api/activities', () => pageOf([])),
      http.get('/api/topics', () => apiError(500, 'internal')),
      http.post('/api/activities', () => {
        posted = true
        return HttpResponse.json(act(), { status: 201 })
      }),
    )
    setup()
    await screen.findByText('還沒有任何討論活動，請先建立一個。')
    await openCreate()
    expect(await screen.findByText('無法載入題目清單，請重新整理頁面後再試。')).toBeInTheDocument()
    await userEvent.type(screen.getByLabelText('活動標題'), 'X')
    await userEvent.click(screen.getByRole('button', { name: '儲存草稿' }))
    expect(await screen.findByText('請至少加入一個題目。')).toBeInTheDocument()
    expect(posted).toBe(false)
  })
})

describe('activity schedules', () => {
  it('rejects an end at or before the start without posting', async () => {
    mockList([])
    let posted = false
    server.use(http.post('/api/activities', () => { posted = true; return HttpResponse.json(act()) }))
    setup()
    await openCreate()
    await screen.findByLabelText('新增題目')
    await userEvent.type(screen.getByLabelText('活動標題'), 'scheduled')
    await addTopic('電車難題')
    fireEvent.change(screen.getByLabelText('開始時間（選填）'), { target: { value: '2030-01-01T10:00' } })
    fireEvent.change(screen.getByLabelText('結束時間（選填）'), { target: { value: '2030-01-01T10:00' } })
    await userEvent.click(screen.getByRole('button', { name: '儲存草稿' }))
    expect(await screen.findByText('結束時間必須晚於開始時間。')).toBeInTheDocument()
    expect(posted).toBe(false)
  })

  it('rejects newly picked schedule times in the past and sets min to now', async () => {
    mockList([])
    let posted = false
    server.use(http.post('/api/classrooms/:id/activities', () => { posted = true; return HttpResponse.json(act()) }))
    setup()
    await openCreate()
    await screen.findByLabelText('活動標題')
    const opens = screen.getByLabelText('開始時間（選填）') as HTMLInputElement
    const closes = screen.getByLabelText('結束時間（選填）') as HTMLInputElement
    expect(opens.min).toMatch(/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}$/)
    expect(new Date(opens.min).getTime()).toBeGreaterThan(Date.now() - 2 * 60000)
    expect(new Date(opens.min).getTime()).toBeLessThanOrEqual(Date.now())
    await userEvent.type(screen.getByLabelText('活動標題'), 'past')
    await addTopic('電車難題')
    fireEvent.change(opens, { target: { value: '2020-01-01T10:00' } })
    fireEvent.change(closes, { target: { value: '2030-01-01T10:00' } })
    await userEvent.click(screen.getByRole('button', { name: '儲存草稿' }))
    expect(await screen.findByText('開始與結束時間不可早於現在。')).toBeInTheDocument()
    expect(posted).toBe(false)
    fireEvent.change(opens, { target: { value: '' } })
    fireEvent.change(closes, { target: { value: '2020-01-01T10:00' } })
    await userEvent.click(screen.getByRole('button', { name: '儲存草稿' }))
    expect(await screen.findByText('開始與結束時間不可早於現在。')).toBeInTheDocument()
    expect(posted).toBe(false)
  })

  it('keeps unchanged past times saveable when editing', async () => {
    mockList([act({ opens_at: '2020-01-01T00:00:00Z', closes_at: '2020-02-01T00:00:00Z' })])
    let body: unknown
    server.use(http.patch('/api/activities/a1', async ({ request }) => {
      body = await request.json()
      return HttpResponse.json(act())
    }))
    setup()
    await screen.findByText('第一週討論')
    await chooseMenuItem(screen.getByRole('button', { name: /的更多操作$/ }), '編輯')
    const dialog = await screen.findByRole('dialog')
    await userEvent.click(within(dialog).getByRole('button', { name: '儲存' }))
    await waitFor(() => expect(body).toBeDefined())
  })

  it('loads browser-local times and clears a schedule with null', async () => {
    const opens = '2030-01-01T00:00:00Z'
    mockList([act({ opens_at: opens, closes_at: null })])
    let body: unknown
    server.use(http.patch('/api/activities/a1', async ({ request }) => {
      body = await request.json()
      return HttpResponse.json(act())
    }))
    setup()
    await screen.findByText('第一週討論')
    await chooseMenuItem(screen.getByRole('button', { name: /的更多操作$/ }), '編輯')
    const dialog = await screen.findByRole('dialog')
    const input = within(dialog).getByLabelText('開始時間（選填）') as HTMLInputElement
    expect(new Date(input.value).toISOString()).toBe(opens.replace('Z', '.000Z'))
    fireEvent.change(input, { target: { value: '' } })
    await userEvent.click(within(dialog).getByRole('button', { name: '儲存' }))
    await waitFor(() => expect(body).toMatchObject({ opens_at: null }))
  })

  it('edits schedules at minute precision and drops stored seconds', async () => {
    mockList([act({ opens_at: '2030-01-01T00:00:45Z', closes_at: null })])
    setup()
    await screen.findByText('第一週討論')
    await chooseMenuItem(screen.getByRole('button', { name: /的更多操作$/ }), '編輯')
    const input = within(await screen.findByRole('dialog')).getByLabelText('開始時間（選填）') as HTMLInputElement
    expect(input).toHaveAttribute('step', '60')
    expect(input.value).toMatch(/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}$/)
    expect(new Date(input.value).toISOString()).toBe('2030-01-01T00:00:00.000Z')
  })

  it('shows scheduled times, closed availability, and translated schedule errors', async () => {
    mockList([act({ status: 'published', opens_at: '2100-01-01T00:00:00Z', closes_at: null })])
    server.use(http.patch('/api/activities/a1', () => apiError(400, 'invalid_schedule')))
    setup()
    // 已發布但還沒到開放時間：列上寫開放日
    expect(await screen.findByText(/2100.*開放/)).toBeInTheDocument()
    await chooseMenuItem(screen.getByRole('button', { name: /的更多操作$/ }), '編輯')
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: '儲存' }))
    expect(await screen.findByText('結束時間必須晚於開始時間。')).toBeInTheDocument()
  })
})

describe('publishing while creating', () => {
  it('creates the activity and then publishes it with 發布活動', async () => {
    const calls: string[] = []
    server.use(
      http.get('/api/topics', () => HttpResponse.json(topics)),
      http.get('/api/activities', () => pageOf([])),
      http.post('/api/activities', () => {
        calls.push('create')
        return HttpResponse.json(act({ id: 'new1', title: '新活動' }), { status: 201 })
      }),
      http.post('/api/activities/:id/publish', ({ params }) => {
        calls.push(`publish:${String(params.id)}`)
        return HttpResponse.json(act({ id: 'new1', status: 'published' }))
      }),
    )
    setup()
    await screen.findByText('還沒有任何討論活動，請先建立一個。')
    await openCreate()
    await userEvent.type(screen.getByLabelText('活動標題'), '新活動')
    await addTopic('電車難題')
    await userEvent.click(screen.getByRole('button', { name: '發布活動' }))
    expect(await screen.findByText('活動已發布。')).toBeInTheDocument()
    expect(calls).toEqual(['create', 'publish:new1'])
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
  })
})
