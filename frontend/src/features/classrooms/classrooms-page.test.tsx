import { screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { afterEach, assert, describe, expect, it, vi } from 'vitest'
import type { Lang } from '@/i18n/define'
import type { Classroom } from '@/lib/types'
import { apiError, chooseMenuItem, findToast, makeMe, mockMe, renderApp } from '@/test/render'
import { server } from '@/test/server'

const existing: Classroom = {
  id: '00000000-0000-4000-8000-000000000101',
  name: '2026 春季班',
  year_label: '2026',
  description: '春季討論課',
  created_at: '2026-10-01T00:00:00Z',
  is_archived: false,
  updated_at: '2026-10-01T00:00:00Z',
  ai_model_missing: false,
  student_count: 0,
  active_activity_count: 0,
  next_closes_at: null,
}
const counts = { student_count: 0, joined_count: 0, never_logged_in_count: 0 }

function renderTeacher(lang: Lang = 'zh-TW') {
  mockMe(makeMe({ teacher: true }, { language: lang }))
  return renderApp(null, { route: '/teacher/classrooms', lang })
}

async function findCard(name: string) {
  const card = (await screen.findByRole('heading', { name })).closest<HTMLElement>('[data-vedute-plate-card]')
  assert(card, 'The classroom name should be inside a Vedute PlateCard')
  return card
}

describe('Vedute classroom list', () => {
  it('shows a classroom in a plate card with a link to its details', async () => {
    server.use(http.get('/api/classrooms', () => HttpResponse.json([existing])))
    renderTeacher()

    const title = await screen.findByText(existing.name)
    const card = title.closest<HTMLElement>('[data-vedute-plate-card]')
    assert(card, 'The classroom name should be inside a Vedute PlateCard')
    expect(within(card).getByRole('link', { name: /進入教室/ })).toHaveAttribute(
      'href', `/teacher/classrooms/${existing.id}`,
    )
  })

  it('lets a teacher reach the empty archived view with the keyboard', async () => {
    const user = userEvent.setup()
    server.use(http.get('/api/classrooms', () => HttpResponse.json([existing])))
    renderTeacher()

    await screen.findByText(existing.name)
    const tabs = within(screen.getByRole('tablist'))
    const active = tabs.getByRole('tab', { name: /使用中/, selected: true })
    const archived = tabs.getByRole('tab', { name: /已封存/ })
    active.focus()
    await user.keyboard('{ArrowRight}')
    expect(archived).toHaveFocus()
    await user.keyboard('{Enter}')

    expect(archived).toHaveAttribute('aria-selected', 'true')
    expect(await screen.findByText('沒有已封存的教室。')).toBeInTheDocument()
    expect(screen.queryByText(existing.name)).not.toBeInTheDocument()
  })

  it('displays a Vedute skeleton until the empty classroom list arrives', async () => {
    let release!: () => void
    const gate = new Promise<void>((resolve) => { release = resolve })
    server.use(http.get('/api/classrooms', async () => {
      await gate
      return HttpResponse.json([])
    }))
    const { container } = renderTeacher()

    const emptyMessage = '你還沒有教室，先建立一間吧。'
    await screen.findByRole('heading', { name: '我的教室' }).catch((error: unknown) => {
      release()
      throw error
    })
    const showedSkeleton = container.querySelector('.vedute-skeleton') !== null
    const showedEmptyMessage = screen.queryByText(emptyMessage) !== null
    release()

    expect(await screen.findByText(emptyMessage)).toBeInTheDocument()
    expect(showedSkeleton, 'A pending classroom request should show a Vedute skeleton').toBe(true)
    expect(showedEmptyMessage).toBe(false)
    expect(container.querySelector('.vedute-skeleton')).not.toBeInTheDocument()
  })

  it('presents a failed classroom request as a Vedute error alert', async () => {
    server.use(http.get('/api/classrooms', () => apiError(500, 'internal')))
    renderTeacher()

    const alert = await screen.findByRole('alert')
    expect(alert).toHaveClass('vedute-alert')
    expect(alert).toHaveAttribute('data-kind', 'error')
    expect(screen.getByRole('button', { name: '重試' })).toBeInTheDocument()
  })
})

describe('classroom card statistics', () => {
  const busy = { ...existing, student_count: 56, active_activity_count: 2, next_closes_at: '2026-11-26T04:00:00Z' }

  afterEach(() => vi.useRealTimers())

  function freezeDate() {
    vi.useFakeTimers({ toFake: ['Date'], now: new Date('2026-11-02T01:00:00Z') })
  }

  it.each([
    ['zh-TW', ['56 位學生', '2 個進行中活動', '下個截止 11/26']],
    ['en', ['Students: 56', 'Active activities: 2', 'Next deadline: 11/26']],
    ['es', ['Estudiantes: 56', 'Actividades en curso: 2', 'Próximo plazo: 26/11']],
  ] as const)('shows students, active activities and the next deadline in %s', async (lang, expected) => {
    freezeDate()
    server.use(http.get('/api/classrooms', () => HttpResponse.json([busy])))
    renderTeacher(lang)

    const card = await findCard(busy.name)
    for (const text of expected) expect(within(card).getByText(text)).toBeInTheDocument()
  })

  it('keeps zero counts and leaves out the deadline when there is none', async () => {
    server.use(http.get('/api/classrooms', () => HttpResponse.json([existing])))
    renderTeacher()

    const card = await findCard(existing.name)
    expect(within(card).getByText('0 位學生')).toBeInTheDocument()
    expect(within(card).getByText('0 個進行中活動')).toBeInTheDocument()
    expect(within(card).queryByText(/下個截止/)).not.toBeInTheDocument()
  })

  it('shows the deadline of a published activity that has not opened yet', async () => {
    freezeDate()
    server.use(http.get('/api/classrooms', () => HttpResponse.json([{ ...busy, active_activity_count: 0 }])))
    renderTeacher()

    const card = await findCard(busy.name)
    expect(within(card).getByText('0 個進行中活動')).toBeInTheDocument()
    expect(within(card).getByText('下個截止 11/26')).toBeInTheDocument()
  })

  it('still shows the statistics on an archived classroom', async () => {
    freezeDate()
    server.use(http.get('/api/classrooms', () => HttpResponse.json([{ ...busy, is_archived: true }])))
    renderTeacher()

    await userEvent.click(await screen.findByRole('tab', { name: /已封存/ }))
    const card = await findCard(busy.name)
    for (const text of ['56 位學生', '2 個進行中活動', '下個截止 11/26', '已封存（唯讀）']) {
      expect(within(card).getByText(text)).toBeInTheDocument()
    }
  })
})

describe('classroom management', () => {
  it('shows the teacher classrooms, creates another, and refreshes the list', async () => {
    const rows = [existing]
    const createdBodies: unknown[] = []
    server.use(
      http.get('/api/classrooms', () => HttpResponse.json(rows)),
      http.post('/api/classrooms', async ({ request }) => {
        const body = (await request.json()) as { name: string; year_label: string | null; description: string | null }
        createdBodies.push(body)
        rows.push({
          ...existing,
          id: '00000000-0000-4000-8000-000000000102',
          name: body.name,
          year_label: body.year_label,
          description: body.description,
        })
        return HttpResponse.json({ ...rows[1], ...counts }, { status: 201 })
      }),
    )
    renderTeacher()
    expect(await screen.findByText('2026 春季班')).toBeInTheDocument()

    await userEvent.click(screen.getByRole('button', { name: '+ 建立教室' }))
    const dialog = await screen.findByRole('dialog', { name: '建立新教室' })
    expect(within(dialog).getByRole('button', { name: '建立教室' })).toBeDisabled()
    await userEvent.type(within(dialog).getByLabelText('教室名稱'), '  2026 秋季班  ')
    await userEvent.click(within(dialog).getByRole('button', { name: '建立教室' }))

    expect(await screen.findByText('2026 秋季班')).toBeInTheDocument()
    expect(createdBodies).toEqual([{ name: '2026 秋季班', year_label: null, description: null }])
    expect(screen.getByText('2026 春季班')).toBeInTheDocument()
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
    expect(screen.getByRole('status')).toHaveTextContent('教室已建立。')
  })

  it('shows a loading state followed by the empty state', async () => {
    let release!: () => void
    const gate = new Promise<void>((resolve) => (release = resolve))
    server.use(
      http.get('/api/classrooms', async () => {
        await gate
        return HttpResponse.json([])
      }),
    )
    renderTeacher()
    await screen.findByRole('heading', { name: '我的教室' })
    expect(screen.getByRole('status')).toHaveTextContent('載入中…')
    release()
    expect(await screen.findByText('你還沒有教室，先建立一間吧。')).toBeInTheDocument()
  })

  it('shows a translated error and retry action when the classroom list fails', async () => {
    server.use(http.get('/api/classrooms', () => apiError(500, 'internal')))
    renderTeacher()
    expect(await screen.findByRole('alert')).toHaveTextContent('系統發生錯誤，請稍後再試。')
    server.use(http.get('/api/classrooms', () => HttpResponse.json([])))
    await userEvent.click(screen.getByRole('button', { name: '重試' }))
    expect(await screen.findByText('你還沒有教室，先建立一間吧。')).toBeInTheDocument()
  })

  it('shows a clear error when the classroom name is already taken', async () => {
    server.use(
      http.get('/api/classrooms', () => HttpResponse.json([])),
      http.post('/api/classrooms', () => apiError(409, 'classroom_name_taken')),
    )
    renderTeacher()
    await screen.findByText('你還沒有教室，先建立一間吧。')
    await userEvent.click(screen.getByRole('button', { name: '+ 建立教室' }))
    const dialog = await screen.findByRole('dialog', { name: '建立新教室' })
    await userEvent.type(within(dialog).getByLabelText('教室名稱'), '重複教室')
    await userEvent.click(within(dialog).getByRole('button', { name: '建立教室' }))
    expect(await within(dialog).findByRole('alert')).toHaveTextContent('已有同名教室，請使用其他名稱。')
  })

  it('lets a teacher edit their own classroom', async () => {
    let current = existing
    const patchBodies: unknown[] = []
    server.use(
      http.get('/api/classrooms', () => HttpResponse.json([current])),
      http.patch('/api/classrooms/:id', async ({ request }) => {
        const body = (await request.json()) as Partial<typeof existing>
        patchBodies.push(body)
        current = { ...current, ...body }
        return HttpResponse.json({ ...current, ...counts })
      }),
    )
    renderTeacher()
    const title = await screen.findByRole('heading', { name: existing.name })
    const card = title.closest<HTMLElement>('[data-vedute-plate-card]')
    assert(card, 'The edit action should be inside the matching classroom card')
    await chooseMenuItem(within(card).getByRole('button', { name: '2026 春季班的更多操作' }), '編輯教室')
    const dialog = await screen.findByRole('dialog')
    await userEvent.clear(within(dialog).getByLabelText('教室名稱'))
    await userEvent.type(within(dialog).getByLabelText('教室名稱'), '2026 春季哲學班')
    await userEvent.click(within(dialog).getByRole('button', { name: '儲存變更' }))
    await waitFor(() => expect(patchBodies).toEqual([{ name: '2026 春季哲學班', year_label: '2026', description: '春季討論課' }]))
    expect(await screen.findByText('2026 春季哲學班')).toBeInTheDocument()
  })

  it('warns a teacher on the list about classrooms without an AI model and links to their AI settings', async () => {
    server.use(
      http.get('/api/classrooms', () =>
        HttpResponse.json([existing, { ...existing, id: '00000000-0000-4000-8000-000000000103', name: '已設定班', ai_model_missing: false }, { ...existing, ai_model_missing: true }]),
      ),
    )
    renderTeacher()
    expect(await screen.findByRole('alert')).toHaveTextContent('有 1 間教室還沒有設定 AI 模型')
    const link = screen.getByRole('link', { name: '尚未設定 AI 模型，前往設定' })
    expect(link).toHaveAttribute('href', `/teacher/classrooms/${existing.id}/ai`)
    expect(screen.getAllByRole('link', { name: '尚未設定 AI 模型，前往設定' })).toHaveLength(1)
  })

  it('shows no missing-model warning when every classroom has a model', async () => {
    server.use(http.get('/api/classrooms', () => HttpResponse.json([{ ...existing, ai_model_missing: false }])))
    renderTeacher()
    expect(await screen.findByText('2026 春季班')).toBeInTheDocument()
    expect(screen.queryByRole('alert')).not.toBeInTheDocument()
  })

  it('allows admin-only users to manage classrooms without a create action', async () => {
    mockMe(makeMe({ admin: true }))
    server.use(http.get('/api/classrooms', () => HttpResponse.json([existing])))
    renderApp(null, { route: '/admin/classrooms' })
    expect(await screen.findByText('2026 春季班')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /建立教室/ })).not.toBeInTheDocument()
  })

  it('shows a neutral empty state to an admin who cannot create classrooms', async () => {
    mockMe(makeMe({ admin: true }))
    server.use(http.get('/api/classrooms', () => HttpResponse.json([])))
    renderApp(null, { route: '/admin/classrooms' })
    expect(await screen.findByText('目前沒有任何教室。')).toBeInTheDocument()
    expect(screen.queryByText('你還沒有教室，先建立一間吧。')).not.toBeInTheDocument()
  })
})

it('archives a classroom, moves it to the archived view and restores it', async () => {
  let row = { ...existing, is_archived: false }
  server.use(
    http.get('/api/classrooms', () => HttpResponse.json([row])),
    http.patch('/api/classrooms/:id', async ({ request }) => {
      row = { ...row, ...await request.json() as { is_archived: boolean } }
      return HttpResponse.json({ ...row, ...counts })
    }),
  )
  renderTeacher()
  await screen.findByText(existing.name)
  await chooseMenuItem(screen.getByRole('button', { name: `${existing.name}的更多操作` }), '封存教室')
  const confirm = await screen.findByRole('alertdialog')
  expect(confirm).toHaveTextContent(`確定要封存「${existing.name}」嗎？`)
  await userEvent.click(within(confirm).getByRole('button', { name: '封存' }))
  await waitFor(() => expect(screen.queryByText(existing.name)).not.toBeInTheDocument())
  await userEvent.click(screen.getByRole('tab', { name: /已封存/ }))
  expect(await screen.findByText('已封存（唯讀）')).toBeInTheDocument()
  await userEvent.click(screen.getByRole('button', { name: `${existing.name}的更多操作` }))
  // 已封存的教室唯讀：選單裡沒有編輯
  expect(screen.queryByRole('menuitem', { name: '編輯教室' })).not.toBeInTheDocument()
  await userEvent.click(screen.getByRole('menuitem', { name: '復原教室' }))
  await waitFor(() => expect(screen.queryByText('已封存（唯讀）')).not.toBeInTheDocument())
  expect(row.is_archived).toBe(false)
})

it('deletes a classroom only after its name is typed, even when archived', async () => {
  let rows = [{ ...existing, is_archived: true }]
  let body: unknown
  server.use(
    http.get('/api/classrooms', () => HttpResponse.json(rows)),
    http.delete('/api/classrooms/:id', async ({ request }) => {
      body = await request.json()
      rows = []
      return new HttpResponse(null, { status: 204 })
    }),
  )
  renderTeacher()
  await screen.findByText('你還沒有教室，先建立一間吧。')
  await userEvent.click(screen.getByRole('tab', { name: /已封存/ }))
  await chooseMenuItem(await screen.findByRole('button', { name: `${existing.name}的更多操作` }), '刪除教室')
  const confirm = screen.getByRole('button', { name: '永久刪除' })
  expect(confirm).toBeDisabled()
  await userEvent.type(screen.getByLabelText(`請輸入「${existing.name}」以確認`), existing.name)
  await userEvent.click(confirm)
  await waitFor(() => expect(body).toEqual({ confirm_name: existing.name }))
  expect(await findToast('教室已刪除。')).toBeInTheDocument()
})
