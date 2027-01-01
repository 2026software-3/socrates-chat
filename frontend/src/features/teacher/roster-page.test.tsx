import { act, fireEvent, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { describe, expect, it, vi } from 'vitest'
import { RosterPage } from '@/features/teacher/roster-page'
import { classroom, mockClassrooms, renderTeacherPage, ROOM_A, ROOM_B, student } from '@/features/teacher/test-helpers'
import type { StudentRow } from '@/lib/types'
import { apiError, findToast, makeMe, mockMe, pageOf, renderApp } from '@/test/render'
import { server } from '@/test/server'

const IMPORTED = { added: 1, existing: 0, errors: 0, invalid: [], credentials: [] }

const emails = ['alice@example.com', 'bob@example.com', 'carol@example.org']

const rows = (list: string[]) =>
  list.map((email, i) => ({ email, student_number: `1000000${i}A`, display_name: null, id: `11111111-1111-4111-8111-${String(i + 1).padStart(12, '0')}`, has_account: true, disabled: false, completed_conversations: 0 }))

const students = (room: string) => `/api/classrooms/${room}/students`

const studentPage = (list: string[], next: string | null = null, total = list.length) => pageOf(rows(list), next, { total })

function mockRoster(list: string[] = emails) {
  server.use(http.get(students(ROOM_A), () => studentPage(list)))
}

function setup() {
  mockClassrooms()
  return renderTeacherPage(<RosterPage />)
}

async function openImport() {
  await userEvent.click(await screen.findByRole('button', { name: '新增學生' }))
  return screen.findByRole('dialog', { name: '匯入學生名單' })
}

function delayedRosterFile() {
  const file = new File(['甲,12345678A'], 'first.csv', { type: 'text/csv' })
  let resolve!: (text: string) => void
  let reject!: (error: Error) => void
  const pending = new Promise<string>((done, fail) => {
    resolve = done
    reject = fail
  })
  Object.defineProperty(file, 'text', { value: () => pending })
  return { file, resolve, reject }
}

async function selectClassroom(name: string) {
  screen.getByRole('combobox', { name: '教室' }).focus()
  await userEvent.keyboard('{ArrowDown}')
  const option = await screen.findByRole('option', { name })
  option.focus()
  await userEvent.keyboard('{Enter}')
}

describe('RosterPage', () => {
  it('shows the count and the emails', async () => {
    mockRoster()
    setup()
    expect(await screen.findByText('alice@example.com')).toBeInTheDocument()
    expect(screen.getByText('學生人數：3')).toBeInTheDocument()
    expect(screen.getByText('carol@example.org')).toBeInTheDocument()
  })

  it('loads the next page on demand and shows the total from the server', async () => {
    const requests: string[] = []
    server.use(
      http.get(students(ROOM_A), ({ request }) => {
        const url = new URL(request.url)
        requests.push(url.search)
        return url.searchParams.get('cursor') === 'opaque+/='
          ? studentPage(['carol@example.org'], null, 3)
          : studentPage(['alice@example.com', 'bob@example.com'], 'opaque+/=', 3)
      }),
    )
    setup()
    expect(await screen.findByText('bob@example.com')).toBeInTheDocument()
    expect(screen.getByText('學生人數：3')).toBeInTheDocument()
    expect(screen.queryByText('carol@example.org')).not.toBeInTheDocument()
    expect(requests).toEqual([''])
    await userEvent.click(screen.getByRole('button', { name: '載入更多' }))
    expect(await screen.findByText('carol@example.org')).toBeInTheDocument()
    expect(screen.getByText('alice@example.com')).toBeInTheDocument()
    expect(requests).toEqual(['', '?cursor=opaque%2B%2F%3D'])
    expect(screen.queryByRole('button', { name: '載入更多' })).not.toBeInTheDocument()
  })

  it('keeps the loaded students and offers a retry when a later page fails', async () => {
    let calls = 0
    server.use(
      http.get(students(ROOM_A), () => {
        calls += 1
        if (calls === 2) return apiError(500, 'internal')
        return calls === 1 ? studentPage(['alice@example.com'], 'next', 2) : studentPage(['bob@example.com'], null, 2)
      }),
    )
    setup()
    await screen.findByText('alice@example.com')
    await userEvent.click(screen.getByRole('button', { name: '載入更多' }))
    expect(await screen.findByText('系統發生錯誤，請稍後再試。')).toBeInTheDocument()
    expect(screen.getByText('alice@example.com')).toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: '重試' }))
    expect(await screen.findByText('bob@example.com')).toBeInTheDocument()
    expect(screen.getByText('alice@example.com')).toBeInTheDocument()
  })

  it('sends the search to the backend, shows its total, and keeps the box when nothing matches', async () => {
    const queries: (string | null)[] = []
    server.use(
      http.get(students(ROOM_A), ({ request }) => {
        const q = new URL(request.url).searchParams.get('q')
        queries.push(q)
        if (q === 'EXAMPLE.org') return studentPage(['carol@example.org'], null, 1)
        if (q === 'zzz') return studentPage([], null, 0)
        return studentPage(emails, null, 3)
      }),
    )
    setup()
    await screen.findByText('alice@example.com')
    await userEvent.type(screen.getByLabelText('搜尋姓名、學號或電子郵件'), 'EXAMPLE.org{Enter}')
    expect(await screen.findByText('學生人數：1')).toBeInTheDocument()
    expect(screen.queryByText('alice@example.com')).not.toBeInTheDocument()
    expect(screen.getByText('carol@example.org')).toBeInTheDocument()
    await userEvent.clear(screen.getByLabelText('搜尋姓名、學號或電子郵件'))
    await userEvent.type(screen.getByLabelText('搜尋姓名、學號或電子郵件'), 'zzz')
    await userEvent.click(screen.getByRole('button', { name: '搜尋' }))
    expect(await screen.findByText('找不到符合搜尋條件的學生。')).toBeInTheDocument()
    expect(screen.getByLabelText('搜尋姓名、學號或電子郵件')).toBeInTheDocument()
    expect(queries).toEqual([null, 'EXAMPLE.org', 'zzz'])
  })

  it('shows loading, empty and error states', async () => {
    mockRoster([])
    setup()
    expect(screen.getByRole('status')).toBeInTheDocument()
    expect(await screen.findByText('這間教室沒有學生。請選擇「新增學生」匯入名單。')).toBeInTheDocument()
  })

  it('shows an error with retry', async () => {
    let calls = 0
    server.use(
      http.get(students(ROOM_A), () => {
        calls += 1
        return calls === 1 ? apiError(500, 'internal') : studentPage(emails)
      }),
    )
    setup()
    expect(await screen.findByText('系統發生錯誤，請稍後再試。')).toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: '重試' }))
    expect(await screen.findByText('alice@example.com')).toBeInTheDocument()
  })

  it('imports pasted text and shows added, existing and invalid lines', async () => {
    mockRoster()
    let body: unknown
    server.use(
      http.post(`/api/classrooms/${ROOM_A}/roster/import`, async ({ request }) => {
        body = await request.json()
        return HttpResponse.json({
          added: 2,
          existing: 1,
          errors: 2,
          invalid: [{ line: 4, reason: 'invalid_format' }, { line: 5, reason: 'classroom_owner' }],
          credentials: [],
        })
      }),
    )
    setup()
    await screen.findByText('alice@example.com')
    await openImport()
    await userEvent.type(screen.getByLabelText('名單（姓名,學號）'), '甲,12345678A')
    await userEvent.click(screen.getByRole('button', { name: '匯入' }))
    const result = await screen.findByRole('region', { name: '匯入結果' })
    expect(body).toEqual({ text: '甲,12345678A' })
    expect(within(result).getByText('新增：2')).toBeInTheDocument()
    expect(within(result).getByText('已在名單中：1')).toBeInTheDocument()
    expect(within(result).getByText('未匯入的行數：2')).toBeInTheDocument()
    expect(within(result).getByText(/^第 4 行：格式不正確：每行只能有姓名與學號兩欄/)).toBeInTheDocument()
    expect(within(result).getByText('第 5 行：教室的建立者不能加入自己的教室。')).toBeInTheDocument()
  })

  it('refuses to import empty text', async () => {
    mockRoster()
    setup()
    await screen.findByText('alice@example.com')
    await openImport()
    await userEvent.click(screen.getByRole('button', { name: '匯入' }))
    expect(await screen.findByText('請貼上至少一位學生。')).toBeInTheDocument()
  })

  it('does not double submit an import and surfaces errors', async () => {
    mockRoster()
    let count = 0
    let release!: () => void
    const pending = new Promise<void>((resolve) => { release = resolve })
    server.use(
      http.post(`/api/classrooms/${ROOM_A}/roster/import`, async () => {
        count += 1
        await pending
        return apiError(403, 'forbidden')
      }),
    )
    setup()
    await screen.findByText('alice@example.com')
    await openImport()
    await userEvent.type(screen.getByLabelText('名單（姓名,學號）'), '甲,12345678A')
    try {
      await userEvent.dblClick(screen.getByRole('button', { name: '匯入' }))
      await waitFor(() => expect(count).toBe(1))
    } finally {
      release()
    }
    expect(await screen.findByText('你沒有權限執行這個操作。')).toBeInTheDocument()
    expect(count).toBe(1)
  })

  it('fills the textarea from a chosen file without uploading the file', async () => {
    mockRoster()
    setup()
    await screen.findByText('alice@example.com')
    const file = new File(['email\ndan@example.com\n'], 'roster.csv', {
      type: 'text/csv',
    })
    await openImport()
    await userEvent.upload(screen.getByLabelText('從 .csv 或 .txt 檔載入'), file)
    await waitFor(() => expect(screen.getByLabelText('名單（姓名,學號）')).toHaveValue('email\ndan@example.com\n'))
  })

  it('does not submit the previous draft while a new file is being read', async () => {
    mockRoster([])
    setup()
    const dialog = within(await openImport())
    const box = dialog.getByLabelText('名單（姓名,學號）')
    await userEvent.type(box, '乙,12345679B')
    const first = delayedRosterFile()
    await userEvent.upload(dialog.getByLabelText('從 .csv 或 .txt 檔載入'), first.file)
    expect(dialog.getByRole('button', { name: '匯入' })).toBeDisabled()

    await act(async () => { first.resolve('甲,12345678A') })
    expect(box).toHaveValue('甲,12345678A')
    expect(dialog.getByRole('button', { name: '匯入' })).toBeEnabled()
  })

  it('keeps the newest roster file when the first file finishes reading last', async () => {
    mockRoster([])
    setup()
    const dialog = within(await openImport())
    const input = dialog.getByLabelText('從 .csv 或 .txt 檔載入')
    const box = dialog.getByLabelText('名單（姓名,學號）')
    const first = delayedRosterFile()
    await userEvent.upload(input, first.file)
    await userEvent.upload(input, new File(['乙,12345679B'], 'second.csv', { type: 'text/csv' }))
    await waitFor(() => expect(box).toHaveValue('乙,12345679B'))

    await act(async () => { first.resolve('甲,12345678A') })
    expect(box).toHaveValue('乙,12345679B')
    expect(dialog.getByText('second.csv')).toBeInTheDocument()
  })

  it.each(['succeeds', 'fails'])('keeps manual edits when an earlier file read %s', async (outcome) => {
    mockRoster([])
    setup()
    const dialog = within(await openImport())
    const box = dialog.getByLabelText('名單（姓名,學號）')
    const first = delayedRosterFile()
    await userEvent.upload(dialog.getByLabelText('從 .csv 或 .txt 檔載入'), first.file)
    await userEvent.type(box, '乙,12345679B')

    await act(async () => {
      if (outcome === 'succeeds') first.resolve('甲,12345678A')
      else first.reject(new Error('read failed'))
    })
    expect(box).toHaveValue('乙,12345679B')
    expect(dialog.queryByText('無法讀取這個檔案。')).not.toBeInTheDocument()
  })

  it('keeps a new roster draft typed while the previous import is pending', async () => {
    mockRoster([])
    let release!: () => void
    const pending = new Promise<void>((resolve) => { release = resolve })
    let body: unknown
    server.use(
      http.post(`/api/classrooms/${ROOM_A}/roster/import`, async ({ request }) => {
        body = await request.json()
        await pending
        return HttpResponse.json(IMPORTED)
      }),
    )
    setup()
    const dialog = within(await openImport())
    const box = dialog.getByLabelText('名單（姓名,學號）')
    await userEvent.type(box, '甲,12345678A')
    await userEvent.click(dialog.getByRole('button', { name: '匯入' }))
    try {
      await waitFor(() => expect(body).toEqual({ text: '甲,12345678A' }))
      await userEvent.clear(box)
      await userEvent.type(box, '乙,12345679B')
    } finally {
      release()
    }

    await dialog.findByRole('region', { name: '匯入結果' })
    expect(box).toHaveValue('乙,12345679B')
  })

  it('refuses a file that is not UTF-8 and keeps the current text', async () => {
    mockRoster()
    setup()
    await screen.findByText('alice@example.com')
    await openImport()
    // 「王小明」的 Big5 位元組
    const big5 = new Uint8Array([0xa4, 0xfd, 0xa4, 0x70, 0xa9, 0xfa])
    await userEvent.upload(screen.getByLabelText('從 .csv 或 .txt 檔載入'), new File([big5, ',12345678A'], 'big5.csv', { type: 'text/csv' }))
    expect(await screen.findByText(/請在 Excel 另存為「CSV UTF-8/)).toBeInTheDocument()
    expect(screen.getByLabelText('名單（姓名,學號）')).toHaveValue('')
  })

  it('refuses more than 500 students before sending', async () => {
    mockRoster()
    let count = 0
    server.use(http.post('/api/classrooms/:id/roster/import', () => { count += 1; return HttpResponse.json({}) }))
    setup()
    await screen.findByText('alice@example.com')
    await openImport()
    fireEvent.change(screen.getByLabelText('名單（姓名,學號）'), { target: { value: '甲,12345678A\n'.repeat(501) } })
    await userEvent.click(screen.getByRole('button', { name: '匯入' }))
    expect(await screen.findByText('一次最多匯入 500 位學生，請分批匯入。')).toBeInTheDocument()
    expect(count).toBe(0)
  })

  it('says how many invalid lines are not listed', async () => {
    mockRoster()
    server.use(http.post('/api/classrooms/:id/roster/import', () => HttpResponse.json({
      added: 0, existing: 0, errors: 45, credentials: [],
      invalid: Array.from({ length: 20 }, (_, i) => ({ line: i + 1, reason: 'invalid_format' })),
    })))
    setup()
    await screen.findByText('alice@example.com')
    await openImport()
    await userEvent.type(screen.getByLabelText('名單（姓名,學號）'), '甲')
    await userEvent.click(screen.getByRole('button', { name: '匯入' }))
    expect(await screen.findByText('未匯入的行數：45')).toBeInTheDocument()
    expect(screen.getByText('另有 25 行格式不正確。')).toBeInTheDocument()
  })

  // #794：原生檔案欄的文字跟著瀏覽器語言，改用自訂按鈕＋檔名提示，三語都經 i18n
  it.each([
    ['zh-TW', '新增學生', '瀏覽檔案', '未選擇檔案'],
    ['en', 'Add students', 'Browse files', 'No file selected'],
    ['es', 'Añadir estudiantes', 'Buscar archivo', 'Ningún archivo seleccionado'],
  ] as const)('labels the file picker in the interface language (%s)', async (lang, open, button, empty) => {
    mockRoster()
    mockClassrooms()
    renderTeacherPage(<RosterPage />, lang)
    await screen.findByText('alice@example.com')
    await userEvent.click(screen.getByRole('button', { name: open }))
    const browse = screen.getByRole('button', { name: button })
    expect(browse).toHaveAttribute('type', 'button')
    expect(screen.getByText(empty)).toBeInTheDocument()
    expect(browse).toHaveAccessibleDescription(empty)
  })

  it('shows the chosen file name and opens the picker from the button', async () => {
    mockRoster()
    setup()
    await screen.findByText('alice@example.com')
    await userEvent.click(screen.getByRole('button', { name: '新增學生' }))
    const input = screen.getByLabelText('從 .csv 或 .txt 檔載入')
    expect(input).toHaveAttribute('type', 'file')
    let opened = 0
    input.addEventListener('click', () => { opened += 1 })
    await userEvent.click(screen.getByRole('button', { name: '瀏覽檔案' }))
    expect(opened).toBe(1)
    await userEvent.upload(input, new File(['x'], 'section-b.csv', { type: 'text/csv' }))
    expect(await screen.findByText('section-b.csv')).toBeInTheDocument()
    expect(screen.queryByText('未選擇檔案')).not.toBeInTheDocument()
  })

  it('removes a student after confirmation and reloads', async () => {
    let list = [...emails]
    let deleted = ''
    server.use(
      http.get(students(ROOM_A), () => studentPage(list)),
      http.delete(`/api/classrooms/${ROOM_A}/roster/:email`, ({ request, params }) => {
        deleted = new URL(request.url).pathname
        list = list.filter((e) => e !== String(params.email))
        return new HttpResponse(null, { status: 204 })
      }),
    )
    setup()
    await screen.findByText('alice@example.com')
    await userEvent.click(screen.getByRole('button', { name: '移除 alice@example.com' }))
    const dialog = await screen.findByRole('alertdialog')
    expect(within(dialog).getByText(/學生已有的對話與總結資料會保留/)).toBeInTheDocument()
    await userEvent.click(within(dialog).getByRole('button', { name: '移除' }))
    expect(await findToast('已移出修課名單。')).toBeInTheDocument()
    expect(deleted).toBe(`/api/classrooms/${ROOM_A}/roster/alice%40example.com`)
    await waitFor(() => expect(screen.queryByText('alice@example.com')).not.toBeInTheDocument())
  })

  it('cancelling the confirm dialog sends nothing', async () => {
    let deleted = false
    server.use(
      http.delete(`/api/classrooms/${ROOM_A}/roster/:email`, () => {
        deleted = true
        return new HttpResponse(null, { status: 204 })
      }),
    )
    mockRoster()
    setup()
    await screen.findByText('alice@example.com')
    await userEvent.click(screen.getByRole('button', { name: '移除 bob@example.com' }))
    const dialog = await screen.findByRole('alertdialog')
    await userEvent.click(within(dialog).getByRole('button', { name: '取消' }))
    await waitFor(() => expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument())
    expect(deleted).toBe(false)
  })

  it('shows a translated message for a non-404 removal failure', async () => {
    server.use(
      http.get(students(ROOM_A), () => studentPage(emails)),
      http.delete(`/api/classrooms/${ROOM_A}/roster/:email`, () => apiError(500, 'internal')),
    )
    setup()
    await screen.findByText('bob@example.com')
    await userEvent.click(screen.getByRole('button', { name: '移除 bob@example.com' }))
    const dialog = await screen.findByRole('alertdialog')
    await userEvent.click(within(dialog).getByRole('button', { name: '移除' }))
    expect(await screen.findByText('系統發生錯誤，請稍後再試。')).toBeInTheDocument()
  })

  it('shows an error when the file cannot be read', async () => {
    mockRoster()
    setup()
    await screen.findByText('alice@example.com')
    const file = new File(['x'], 'roster.csv', { type: 'text/csv' })
    Object.defineProperty(file, 'text', {
      value: () => Promise.reject(new Error('boom')),
    })
    await openImport()
    await userEvent.upload(screen.getByLabelText('從 .csv 或 .txt 檔載入'), file)
    expect(await screen.findByText('無法讀取這個檔案。')).toBeInTheDocument()
  })

  it('clears the previous import result when a new import fails', async () => {
    mockRoster()
    let calls = 0
    server.use(
      http.post(`/api/classrooms/${ROOM_A}/roster/import`, () => {
        calls += 1
        return calls === 1 ? HttpResponse.json(IMPORTED) : apiError(403, 'forbidden')
      }),
    )
    setup()
    await screen.findByText('alice@example.com')
    await openImport()
    const box = screen.getByLabelText('名單（姓名,學號）')
    await userEvent.type(box, 'x@example.com')
    await userEvent.click(screen.getByRole('button', { name: '匯入' }))
    await screen.findByRole('region', { name: '匯入結果' })
    await userEvent.type(box, 'y@example.com')
    await userEvent.click(screen.getByRole('button', { name: '匯入' }))
    expect(await screen.findByText('你沒有權限執行這個操作。')).toBeInTheDocument()
    expect(screen.queryByRole('region', { name: '匯入結果' })).not.toBeInTheDocument()
  })

  it('shows an error with retry when a reload fails while old data is on screen', async () => {
    let calls = 0
    server.use(
      http.get(students(ROOM_A), () => {
        calls += 1
        return calls === 2 ? apiError(500, 'internal') : studentPage(emails)
      }),
      http.post(`/api/classrooms/${ROOM_A}/roster/import`, () => HttpResponse.json(IMPORTED)),
    )
    setup()
    await screen.findByText('alice@example.com')
    await openImport()
    await userEvent.type(screen.getByLabelText('名單（姓名,學號）'), '甲,12345678A')
    await userEvent.click(screen.getByRole('button', { name: '匯入' }))
    expect(await screen.findByText('系統發生錯誤，請稍後再試。')).toBeInTheDocument()
    expect(screen.getByText('alice@example.com')).toBeInTheDocument()
  })

  it('shows a translated message and refreshes when removal returns 404', async () => {
    let list = [...emails]
    server.use(
      http.get(students(ROOM_A), () => studentPage(list)),
      http.delete(`/api/classrooms/${ROOM_A}/roster/:email`, () => {
        list = list.filter((e) => e !== 'bob@example.com')
        return apiError(404, 'not_found')
      }),
    )
    setup()
    await screen.findByText('bob@example.com')
    await userEvent.click(screen.getByRole('button', { name: '移除 bob@example.com' }))
    const dialog = await screen.findByRole('alertdialog')
    await userEvent.click(within(dialog).getByRole('button', { name: '移除' }))
    expect(await screen.findByText('找不到資料。')).toBeInTheDocument()
    await waitFor(() => expect(screen.queryByText('bob@example.com')).not.toBeInTheDocument())
  })

  it('shows the temporary passwords of newly created accounts once', async () => {
    mockRoster([])
    server.use(
      http.post(`/api/classrooms/${ROOM_A}/roster/import`, () =>
        HttpResponse.json({
          added: 1,
          existing: 0,
          errors: 0,
          invalid: [],
          credentials: [{ student_number: '12345678A', temporary_password: 'ABCD2345WXYZ' }],
        }),
      ),
    )
    setup()
    await openImport()
    await userEvent.type(await screen.findByLabelText('名單（姓名,學號）'), 'new@example.com')
    await userEvent.click(screen.getByRole('button', { name: '匯入' }))
    expect(await screen.findByRole('heading', { name: '臨時密碼（新帳號）' })).toBeInTheDocument()
    expect(screen.getByText('12345678A')).toBeInTheDocument()
    expect(screen.getByText('ABCD2345WXYZ')).toBeInTheDocument()

    // Escape 不會直接丟掉密碼：先問，取消就留在原畫面
    await userEvent.keyboard('{Escape}')
    const confirm = await screen.findByRole('alertdialog', { name: '臨時密碼複製好了嗎？' })
    await userEvent.click(within(confirm).getByRole('button', { name: '取消' }))
    await waitFor(() => expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument())
    expect(screen.getByText('ABCD2345WXYZ')).toBeInTheDocument()

    await userEvent.click(screen.getByRole('button', { name: '關閉匯入學生名單' }))
    await userEvent.click(await screen.findByRole('button', { name: '已複製，關閉' }))
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument())
    expect(screen.queryByText('ABCD2345WXYZ')).not.toBeInTheDocument()
  })

  it('keeps earlier temporary passwords when importing again, even if that import fails', async () => {
    mockRoster([])
    let call = 0
    server.use(
      http.post(`/api/classrooms/${ROOM_A}/roster/import`, () => {
        call += 1
        if (call === 2) return apiError(500, 'internal')
        return HttpResponse.json({ ...IMPORTED, credentials: [{ student_number: `1234567${call}A`, temporary_password: `PASSWORD${call}` }] })
      }),
    )
    setup()
    await openImport()
    const importAgain = async () => {
      await userEvent.type(screen.getByLabelText('名單（姓名,學號）'), '甲,12345678A')
      await userEvent.click(screen.getByRole('button', { name: '匯入' }))
    }
    await importAgain()
    expect(await screen.findByText('PASSWORD1')).toBeInTheDocument()
    await importAgain()
    // 一則是密碼說明，另一則是這次的錯誤
    await waitFor(() => expect(screen.getAllByRole('alert')).toHaveLength(2))
    expect(screen.getByText('PASSWORD1')).toBeInTheDocument()
    await importAgain()
    expect(await screen.findByText('PASSWORD3')).toBeInTheDocument()
    expect(screen.getByText('PASSWORD1')).toBeInTheDocument()

    await userEvent.click(screen.getByRole('button', { name: '複製全部（CSV）' }))
    expect(await navigator.clipboard.readText()).toBe('12345671A,PASSWORD1\n12345673A,PASSWORD3')
    await userEvent.keyboard('{Escape}')
    expect(await screen.findByRole('alertdialog', { name: '臨時密碼複製好了嗎？' })).toBeInTheDocument()
  })

  it('stops saying copied once a later import adds passwords', async () => {
    mockRoster([])
    let call = 0
    server.use(
      http.post(`/api/classrooms/${ROOM_A}/roster/import`, () => {
        call += 1
        return HttpResponse.json({ ...IMPORTED, credentials: [{ student_number: `1234567${call}A`, temporary_password: `PASSWORD${call}` }] })
      }),
    )
    setup()
    await openImport()
    const field = screen.getByLabelText('名單（姓名,學號）')
    await userEvent.type(field, '甲')
    await userEvent.click(screen.getByRole('button', { name: '匯入' }))
    await userEvent.click(await screen.findByRole('button', { name: '複製全部（CSV）' }))
    expect(await screen.findByRole('button', { name: '已複製' })).toBeInTheDocument()

    await userEvent.type(field, '乙')
    await userEvent.click(screen.getByRole('button', { name: '匯入' }))
    await screen.findByText('PASSWORD2')
    expect(screen.queryByRole('button', { name: '已複製' })).not.toBeInTheDocument()

    // 瀏覽器拒絕寫入時也不能顯示已複製
    const write = vi.spyOn(navigator.clipboard, 'writeText').mockRejectedValueOnce(new Error('denied'))
    await userEvent.click(screen.getByRole('button', { name: '複製全部（CSV）' }))
    expect(write).toHaveBeenCalledOnce()
    expect(screen.queryByRole('button', { name: '已複製' })).not.toBeInTheDocument()
    write.mockRestore()
    await userEvent.click(screen.getByRole('button', { name: '複製全部（CSV）' }))
    expect(await screen.findByRole('button', { name: '已複製' })).toBeInTheDocument()
  })

  it('does not offer password reset to a plain teacher', async () => {
    mockRoster(['alice@example.com'])
    setup()
    await screen.findByText('alice@example.com')
    expect(screen.queryByRole('button', { name: '重設 alice@example.com 的密碼' })).not.toBeInTheDocument()
  })

  it('lets an admin reset a student password', async () => {
    mockClassrooms()
    mockRoster(['alice@example.com'])
    server.use(
      http.post('/api/admin/users/reset-password', () =>
        HttpResponse.json({ email: 'alice@example.com', temporary_password: 'ABCD2345WXYZ' }),
      ),
    )
    mockMe(makeMe({ admin: true }))
    renderApp(<RosterPage />)
    await userEvent.click(await screen.findByRole('button', { name: '重設 alice@example.com 的密碼' }))
    await userEvent.click(screen.getByRole('button', { name: '重設密碼' }))
    expect(await screen.findByLabelText('臨時密碼')).toHaveValue('ABCD2345WXYZ')
  })

  it('tells the admin to give the temporary password to the address the server reset', async () => {
    mockClassrooms()
    mockRoster(['alice@example.com'])
    server.use(
      http.post('/api/admin/users/reset-password', () =>
        HttpResponse.json({ email: 'normalized@example.com', temporary_password: 'ABCD2345WXYZ' }),
      ),
    )
    mockMe(makeMe({ admin: true }))
    renderApp(<RosterPage />)
    await userEvent.click(await screen.findByRole('button', { name: '重設 alice@example.com 的密碼' }))
    await userEvent.click(screen.getByRole('button', { name: '重設密碼' }))
    const dialog = await screen.findByRole('alertdialog')
    expect(within(dialog).getByText(/normalized@example\.com/)).toBeInTheDocument()
    expect(within(dialog).queryByText(/alice@example\.com/)).not.toBeInTheDocument()
  })

  const noEmailStudent = (over: Partial<StudentRow> = {}) =>
    pageOf(
      [
        student(null, {
          student_number: '11234567A',
          display_name: '王小明',
          id: '22222222-2222-4222-8222-222222222222',
          ...over,
        }),
      ],
      null,
      { total: 1 },
    )

  it('lets an admin reset a student without email by student ID after checking name and classroom', async () => {
    mockClassrooms()
    server.use(http.get(students(ROOM_A), () => noEmailStudent()))
    let sent: unknown
    server.use(
      http.post('/api/admin/users/reset-password', async ({ request }) => {
        sent = await request.json()
        return HttpResponse.json({ email: null, temporary_password: 'WXYZ2345ABCD' })
      }),
    )
    mockMe(makeMe({ admin: true }))
    renderApp(<RosterPage />)
    await userEvent.click(await screen.findByRole('button', { name: '重設學號 11234567A 的密碼' }))
    const dialog = await screen.findByRole('alertdialog')
    expect(within(dialog).getByText(/王小明（11234567A）/)).toBeInTheDocument()
    expect(within(dialog).getByText(/2026 春季班/)).toBeInTheDocument()
    expect(within(dialog).getByText(/整個帳號/)).toBeInTheDocument()
    await userEvent.click(within(dialog).getByRole('button', { name: '重設密碼' }))
    expect(await screen.findByLabelText('臨時密碼')).toHaveValue('WXYZ2345ABCD')
    expect(sent).toEqual({ student_number: '11234567A' })
  })

  it('shows the student-ID reset only to admins and only for students who have an account', async () => {
    mockClassrooms()
    server.use(http.get(students(ROOM_A), () => noEmailStudent()))
    setup()
    await screen.findByText('11234567A')
    expect(screen.queryByRole('button', { name: /重設學號/ })).not.toBeInTheDocument()
  })

  it('does not offer a student-ID reset for a student without an account', async () => {
    mockClassrooms()
    server.use(http.get(students(ROOM_A), () => noEmailStudent({ has_account: false })))
    mockMe(makeMe({ admin: true }))
    renderApp(<RosterPage />)
    await screen.findByText('11234567A')
    expect(screen.queryByRole('button', { name: /重設學號/ })).not.toBeInTheDocument()
  })

  it('loads the roster of the first classroom and names it', async () => {
    mockRoster()
    setup()
    expect(await screen.findByRole('combobox', { name: '教室' })).toHaveTextContent('2026 春季班')
    expect(await screen.findByText('alice@example.com')).toBeInTheDocument()
    expect(screen.getByRole('heading', { name: '2026 春季班 的學生名單' })).toBeInTheDocument()
  })

  it("switching classrooms loads that classroom's roster and import targets it", async () => {
    mockRoster()
    let target = ''
    server.use(
      http.get(students(ROOM_B), () => studentPage(['zoe@example.com'])),
      http.post('/api/classrooms/:id/roster/import', ({ params }) => {
        target = String(params.id)
        return HttpResponse.json(IMPORTED)
      }),
    )
    setup()
    await screen.findByText('alice@example.com')
    await userEvent.type(screen.getByRole('searchbox'), 'a')
    await selectClassroom('2026 秋季班')
    expect(screen.getByRole('searchbox')).toHaveValue('')
    expect(await screen.findByText('zoe@example.com')).toBeInTheDocument()
    await waitFor(() => expect(screen.getByRole('combobox', { name: '教室' })).toHaveFocus())
    expect(screen.queryByText('alice@example.com')).not.toBeInTheDocument()
    expect(screen.getByRole('heading', { name: '2026 秋季班 的學生名單' })).toBeInTheDocument()
    await openImport()
    await userEvent.type(screen.getByLabelText('名單（姓名,學號）'), 'new@example.com')
    await userEvent.click(screen.getByRole('button', { name: '匯入' }))
    await screen.findByRole('region', { name: '匯入結果' })
    expect(target).toBe(ROOM_B)
  })

  it('does not carry an import result over to another classroom', async () => {
    mockRoster()
    server.use(
      http.get(students(ROOM_B), () => studentPage([])),
      http.post(`/api/classrooms/${ROOM_A}/roster/import`, () => HttpResponse.json(IMPORTED)),
    )
    setup()
    await screen.findByText('alice@example.com')
    await openImport()
    await userEvent.type(screen.getByLabelText('名單（姓名,學號）'), '甲,12345678A')
    await userEvent.click(screen.getByRole('button', { name: '匯入' }))
    await screen.findByRole('region', { name: '匯入結果' })
    await userEvent.keyboard('{Escape}')
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument())
    await selectClassroom('2026 秋季班')
    await screen.findByText('這間教室沒有學生。請選擇「新增學生」匯入名單。')
    await openImport()
    expect(screen.queryByRole('region', { name: '匯入結果' })).not.toBeInTheDocument()
  })

  it('shows an empty state with a link when the teacher has no classroom yet', async () => {
    server.use(http.get('/api/classrooms', () => HttpResponse.json([])))
    renderTeacherPage(<RosterPage />)
    expect(await screen.findByText('你還沒有教室，請先建立教室再匯入修課名單。')).toBeInTheDocument()
    expect(screen.getByRole('link', { name: '前往教室管理' })).toHaveAttribute('href', '/teacher/classrooms')
    expect(screen.queryByLabelText('名單（姓名,學號）')).not.toBeInTheDocument()
  })

  it('tells an admin there is no classroom to manage', async () => {
    server.use(http.get('/api/classrooms', () => HttpResponse.json([])))
    renderTeacherPage(<RosterPage />, undefined, { admin: true })
    expect(await screen.findByText('目前沒有任何教室。')).toBeInTheDocument()
    expect(screen.queryByRole('link', { name: '前往教室管理' })).not.toBeInTheDocument()
  })

  it('shows an error with retry when the classroom list fails', async () => {
    let calls = 0
    mockRoster()
    server.use(
      http.get('/api/classrooms', () => {
        calls += 1
        return calls === 1 ? apiError(500, 'internal') : HttpResponse.json([classroom(ROOM_A, '2026 春季班')])
      }),
    )
    renderTeacherPage(<RosterPage />)
    expect(await screen.findByText('系統發生錯誤，請稍後再試。')).toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: '重試' }))
    expect(await screen.findByText('alice@example.com')).toBeInTheDocument()
  })

  it('says which classroom the student is removed from', async () => {
    mockRoster()
    setup()
    await screen.findByText('alice@example.com')
    await userEvent.click(screen.getByRole('button', { name: '移除 alice@example.com' }))
    const dialog = await screen.findByRole('alertdialog')
    expect(dialog).toHaveAccessibleDescription(/2026 春季班/)
    expect(within(dialog).getByText('2026 春季班')).toBeInTheDocument()
    expect(within(dialog).getByText(/其他教室/)).toBeInTheDocument()
  })
})
