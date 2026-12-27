import { screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { describe, expect, it } from 'vitest'
import { makeConversation } from '@/features/chat/test-data'
import type { Conversation } from '@/lib/types'
import { apiError, makeMe, mockMe, renderApp } from '@/test/render'
import { server } from '@/test/server'

function setup(list: Conversation[] | 'error', language: 'zh-TW' | 'en' | 'es' = 'zh-TW') {
  mockMe(makeMe({ student: true }, { language }))
  server.use(
    http.get('/api/conversations', () => (list === 'error' ? apiError(500, 'internal') : HttpResponse.json({ items: list, next_cursor: null }))),
  )
}

describe('ConversationListPage', () => {
  it('keeps the student number when recent updates reorder conversations', async () => {
    setup([makeConversation({ conversation_number: 49 }), makeConversation({ id: 'c2', conversation_number: 3 })])
    renderApp(null, { route: '/conversations' })
    const stamps = await screen.findAllByText('TAV.')
    expect(stamps.map(stamp => stamp.nextElementSibling?.textContent)).toEqual(['XLIX', 'III'])
  })

  it('shows no stage indicator and gates deletion behind edit mode', async () => {
    setup([makeConversation()])
    renderApp(null, { route: '/conversations' })
    await screen.findByRole('link', { name: /繼續對話/ })
    expect(screen.queryByRole('list', { name: '追問階段' })).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /刪除對話/ })).not.toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: '編輯對話' }))
    expect(screen.getByRole('button', { name: /刪除對話/ })).toBeInTheDocument()
    expect(screen.queryByRole('link', { name: /繼續對話/ })).not.toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: '完成編輯' }))
    expect(screen.getByRole('link', { name: /繼續對話/ })).toBeInTheDocument()
  })

  it('links the title to the same place as the row button, outside edit mode only', async () => {
    setup([makeConversation()])
    renderApp(null, { route: '/conversations' })
    const heading = await screen.findByRole('heading', { name: '合成題目：電車難題' })
    const button = screen.getByRole('link', { name: /繼續對話/ })
    const title = within(heading).getByRole('link', { hidden: true })
    expect(title).toHaveAttribute('href', button.getAttribute('href'))
    // 鍵盤與螢幕閱讀器只停在按鈕
    expect(title).toHaveAttribute('tabindex', '-1')
    expect(within(heading).queryByRole('link')).not.toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: '編輯對話' }))
    expect(within(screen.getByRole('heading', { name: '合成題目：電車難題' })).queryByRole('link', { hidden: true })).not.toBeInTheDocument()
  })

  it('lists conversations with title, status, turns, date and a link', async () => {
    setup([
      makeConversation({ updated_at: new Date().toISOString() }),
      makeConversation({ id: 'c2', title: '合成題目：功利主義', status: 'ended', turn_count: 5 }),
    ])
    renderApp(null, { route: '/conversations' })
    const link = await screen.findByRole('link', { name: '繼續對話：合成題目：電車難題' })
    expect(link).toHaveAttribute('href', '/conversations/c1')
    const first = link.closest('li') as HTMLElement
    expect(within(first).getByText('進行中')).toBeInTheDocument()
    expect(within(first).getByText('3 回合')).toBeInTheDocument()
    expect(within(first).getByText('今天')).toBeInTheDocument()
    expect(within(first).getByText('1')).toBeInTheDocument()
    const second = screen.getByRole('link', { name: '回顧對話：合成題目：功利主義' }).closest('li') as HTMLElement
    expect(within(second).getByText('已結束')).toBeInTheDocument()
  })

  it('shows the source classroom name, personal practice, and an archived classroom note', async () => {
    setup([
      makeConversation({ id: 'c1', title: '合成題目：甲', activity_id: 'a1', classroom_name: '合成 A 班' }),
      makeConversation({ id: 'c2', title: '合成題目：乙', activity_id: 'a2', classroom_name: '合成 B 班', classroom_archived: true }),
      makeConversation({ id: 'c3', title: '合成題目：丙' }),
    ])
    renderApp(null, { route: '/conversations' })
    const row = async (title: string) =>
      (await screen.findByRole('link', { name: `繼續對話：${title}` })).closest('li') as HTMLElement
    expect(within(await row('合成題目：甲')).getByText('合成 A 班')).toBeInTheDocument()
    expect(within(await row('合成題目：乙')).getByText('合成 B 班（已封存）')).toBeInTheDocument()
    expect(within(await row('合成題目：丙')).getByText('個人練習')).toBeInTheDocument()
  })

  it('shows the classroom name together with the activity name', async () => {
    setup([
      makeConversation({ id: 'c1', title: '合成題目：甲', activity_id: 'a1', activity_title: '倫理學第一週', classroom_name: '合成 A 班' }),
      makeConversation({ id: 'c2', title: '合成題目：乙', activity_id: 'a2', activity_title: '倫理學第二週', classroom_name: '合成 B 班', classroom_archived: true }),
    ])
    renderApp(null, { route: '/conversations' })
    expect(await screen.findByText('合成 A 班・倫理學第一週')).toBeInTheDocument()
    expect(screen.getByText('合成 B 班（已封存）・倫理學第二週')).toBeInTheDocument()
    expect(screen.queryByText(/教室活動/)).not.toBeInTheDocument()
  })

  it('shows only the activity name in the source column for activity conversations', async () => {
    setup([
      makeConversation({ id: 'c1', activity_id: 'a1', activity_title: '倫理學第一週', title: '合成題目：電車難題' }),
      makeConversation({ id: 'c2', activity_id: null, activity_title: null, title: '合成題目：自由意志' }),
    ])
    renderApp(null, { route: '/conversations' })
    const activityRow = (await screen.findByRole('link', { name: '繼續對話：合成題目：電車難題' })).closest('li') as HTMLElement
    expect(within(activityRow).getByText('教室活動・倫理學第一週')).toBeInTheDocument()
    expect(within(activityRow).queryByText(/^題目：/)).not.toBeInTheDocument()
    const personalRow = screen.getByRole('link', { name: '繼續對話：合成題目：自由意志' }).closest('li') as HTMLElement
    expect(within(personalRow).getByText('個人練習')).toBeInTheDocument()
    expect(within(personalRow).queryByText(/教室活動/)).not.toBeInTheDocument()
    expect(within(personalRow).queryByText(/^題目：/)).not.toBeInTheDocument()
  })

  it('falls back to the plain source label when the activity name is missing', async () => {
    setup([makeConversation({ activity_id: 'a1', activity_title: null })])
    renderApp(null, { route: '/conversations' })
    const row = (await screen.findByRole('link', { name: /繼續對話/ })).closest('li') as HTMLElement
    expect(within(row).getByText('教室活動')).toBeInTheDocument()
  })

  it('translates the source labels', async () => {
    setup([makeConversation({ activity_id: 'a1', activity_title: 'Ethics week 1', title: 'Trolley problem' })], 'en')
    renderApp(null, { route: '/conversations', lang: 'en' })
    expect(await screen.findByText('Classroom activity・Ethics week 1')).toBeInTheDocument()
    expect(screen.queryByText(/^Topic:/)).not.toBeInTheDocument()
  })

  it.each([
    ['en', 'Edit', 'Questioning stage', 'Delete conversation:'],
    ['es', 'Editar', 'Etapa de preguntas', 'Eliminar conversación:'],
  ] as const)('localizes the edit control and row actions in %s', async (lang, edit, stage, remove) => {
    setup([makeConversation()], lang)
    renderApp(null, { route: '/conversations', lang })
    await screen.findByRole('heading', { name: '合成題目：電車難題' })
    expect(screen.queryByRole('list', { name: stage })).not.toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: edit }))
    expect(screen.getByRole('button', { name: `${remove} 合成題目：電車難題` })).toBeInTheDocument()
  })

  it('formats the date with the active language', async () => {
    setup([makeConversation({ updated_at: '2025-03-05T12:00:00Z' })], 'en')
    renderApp(null, { route: '/conversations', lang: 'en' })
    expect(await screen.findByText('Mar 5, 2025')).toBeInTheDocument()
  })

  it('shows an empty state that links to the topic chooser', async () => {
    setup([])
    renderApp(null, { route: '/conversations' })
    expect(await screen.findByText('你還沒有任何對話。')).toBeInTheDocument()
    expect(screen.getByRole('link', { name: '選擇題目開始討論' })).toHaveAttribute('href', '/')
  })

  it('shows a translated error with retry', async () => {
    setup('error')
    renderApp(null, { route: '/conversations' })
    expect(await screen.findByText('系統發生錯誤，請稍後再試。')).toBeInTheDocument()
    server.use(http.get('/api/conversations', () => HttpResponse.json({items: [makeConversation()], next_cursor: null})))
    await userEvent.click(screen.getByRole('button', { name: '重試' }))
    expect(await screen.findByRole('link', { name: /繼續對話/ })).toBeInTheDocument()
  })

  it('archives a conversation out of the list and restores it from the archived view', async () => {
    setup([makeConversation()])
    const calls: string[] = []
    server.use(
      http.post('/api/conversations/:id/:action', ({ params }) => {
        calls.push(`${String(params.action)}:${String(params.id)}`)
        return new HttpResponse(null, { status: 204 })
      }),
      http.get('/api/conversations', ({ request }) =>
        HttpResponse.json({
          items: new URL(request.url).searchParams.get('archived') === 'true'
            ? [makeConversation({ id: 'c9', title: '合成題目：舊對話', is_archived: true })]
            : [makeConversation()],
          next_cursor: null,
        }),
      ),
    )
    renderApp(null, { route: '/conversations' })
    await userEvent.click(await screen.findByRole('button', { name: '編輯對話' }))
    await userEvent.click(await screen.findByRole('button', { name: '封存 合成題目：電車難題' }))
    await waitFor(() => expect(screen.queryByRole('link', { name: /電車難題/ })).not.toBeInTheDocument())
    expect(calls).toEqual(['archive:c1'])
    await userEvent.click(screen.getByRole('tab', { name: '已封存' }))
    await userEvent.click(await screen.findByRole('button', { name: '編輯對話' }))
    await userEvent.click(await screen.findByRole('button', { name: '復原 合成題目：舊對話' }))
    await waitFor(() => expect(calls).toEqual(['archive:c1', 'unarchive:c9']))
  })

  it('keeps the tab buttons mounted when switching views so the underline can animate', async () => {
    setup([makeConversation()])
    renderApp(null, { route: '/conversations' })
    await screen.findByRole('button', { name: '編輯對話' })
    const tab = screen.getByRole('tab', { name: '已封存' })
    await userEvent.click(tab)
    await waitFor(() => expect(tab).toHaveAttribute('aria-selected', 'true'))
    expect(screen.getByRole('tab', { name: '已封存' })).toBe(tab)
    expect(tab).toHaveFocus()
  })

  it('opens on the archived view when asked by the URL', async () => {
    mockMe(makeMe({ student: true }))
    const queries: string[] = []
    server.use(
      http.get('/api/conversations', ({ request }) => {
        queries.push(new URL(request.url).search)
        return HttpResponse.json({ items: [makeConversation({ id: 'c9', title: '合成題目：舊對話', is_archived: true })], next_cursor: null })
      }),
    )
    renderApp(null, { route: '/conversations?archived=true' })
    expect(await screen.findByRole('tab', { name: '已封存' })).toHaveAttribute('aria-selected', 'true')
    await userEvent.click(await screen.findByRole('button', { name: '編輯對話' }))
    expect(await screen.findByRole('button', { name: '復原 合成題目：舊對話' })).toBeInTheDocument()
    expect(queries[0]).toContain('archived=true')
  })

  it('deletes only after confirmation and removes the row', async () => {
    setup([makeConversation(), makeConversation({ id: 'c2', title: '合成題目：功利主義' })])
    const deleted: string[] = []
    server.use(
      http.delete('/api/conversations/:id', ({ params }) => {
        deleted.push(String(params.id))
        return new HttpResponse(null, { status: 204 })
      }),
    )
    renderApp(null, { route: '/conversations' })
    await userEvent.click(await screen.findByRole('button', { name: '編輯對話' }))
    await userEvent.click(await screen.findByRole('button', { name: '刪除對話：合成題目：電車難題' }))
    const dialog = await screen.findByRole('alertdialog')
    expect(deleted).toEqual([])
    await userEvent.click(within(dialog).getByRole('button', { name: '刪除' }))
    await waitFor(() => expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument())
    await userEvent.click(screen.getByRole('button', { name: '完成編輯' }))
    expect(screen.queryByRole('link', { name: '繼續對話：合成題目：電車難題' })).not.toBeInTheDocument()
    expect(deleted).toEqual(['c1'])
    expect(screen.getByRole('link', { name: '繼續對話：合成題目：功利主義' })).toBeInTheDocument()
  })

  it('cancelling the confirmation deletes nothing', async () => {
    setup([makeConversation()])
    renderApp(null, { route: '/conversations' })
    await userEvent.click(await screen.findByRole('button', { name: '編輯對話' }))
    await userEvent.click(await screen.findByRole('button', { name: /刪除對話/ }))
    const dialog = await screen.findByRole('alertdialog')
    await userEvent.click(within(dialog).getByRole('button', { name: '取消' }))
    await waitFor(() => expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument())
    const trigger = screen.getByRole('button', { name: /刪除對話/ })
    await waitFor(() => expect(trigger).toHaveFocus())
    await userEvent.click(screen.getByRole('button', { name: '完成編輯' }))
    expect(screen.getByRole('link', { name: /繼續對話/ })).toBeInTheDocument()
  })

  it('shows the translated error inside the dialog when deleting fails and keeps the row', async () => {
    setup([makeConversation()])
    server.use(http.delete('/api/conversations/c1', () => apiError(500, 'internal')))
    renderApp(null, { route: '/conversations' })
    await userEvent.click(await screen.findByRole('button', { name: '編輯對話' }))
    await userEvent.click(await screen.findByRole('button', { name: /刪除對話/ }))
    const dialog = await screen.findByRole('alertdialog')
    await userEvent.click(within(dialog).getByRole('button', { name: '刪除' }))
    expect(await within(dialog).findByText('系統發生錯誤，請稍後再試。')).toBeInTheDocument()
    // 對話框開啟時背景是 aria-hidden
    expect(screen.getByText('合成題目：電車難題')).toBeInTheDocument()
  })

  it('treats a 404 on delete as success (already deleted elsewhere): removes the row and closes the dialog', async () => {
    setup([makeConversation()])
    server.use(http.delete('/api/conversations/c1', () => apiError(404, 'not_found')))
    renderApp(null, { route: '/conversations' })
    await userEvent.click(await screen.findByRole('button', { name: '編輯對話' }))
    await userEvent.click(await screen.findByRole('button', { name: /刪除對話/ }))
    const dialog = await screen.findByRole('alertdialog')
    await userEvent.click(within(dialog).getByRole('button', { name: '刪除' }))
    await waitFor(() => expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument())
    expect(screen.queryByText('合成題目：電車難題')).not.toBeInTheDocument()
  })

  it('omits the last updated date instead of rendering a blank value when the date is invalid', async () => {
    setup([makeConversation({ updated_at: 'not-a-date' })])
    renderApp(null, { route: '/conversations' })
    await screen.findByRole('link', { name: /繼續對話/ })
    expect(within(screen.getByRole('main')).queryByText(/2026/)).not.toBeInTheDocument()
  })
  it('navigates next and previous pages using the opaque cursor', async () => {
    mockMe(makeMe({ student: true }))
    const cursors: (string | null)[] = []
    server.use(http.get('/api/conversations', ({ request }) => {
      const cursor = new URL(request.url).searchParams.get('cursor')
      cursors.push(cursor)
      return HttpResponse.json(cursor
        ? { items: [makeConversation({ id: 'c2', title: 'Second page', conversation_number: 14 })], next_cursor: null }
        : { items: [makeConversation({ title: 'First page' })], next_cursor: 'opaque+/=' })
    }))
    renderApp(null, { route: '/conversations' })
    await screen.findByRole('link', { name: '繼續對話：First page' })
    await userEvent.click(screen.getByRole('button', { name: '下一頁' }))
    await screen.findByRole('link', { name: '繼續對話：Second page' })
    expect(screen.getByText('XIV')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: '下一頁' })).not.toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: '上一頁' }))
    await screen.findByRole('link', { name: '繼續對話：First page' })
    expect(cursors).toEqual([null, 'opaque+/=', null])
  })

  it('retries an invalid cursor from the first page instead of the same cursor', async () => {
    mockMe(makeMe({ student: true }))
    const cursors: (string | null)[] = []
    server.use(http.get('/api/conversations', ({ request }) => {
      const cursor = new URL(request.url).searchParams.get('cursor')
      cursors.push(cursor)
      return cursor
        ? apiError(400, 'invalid_cursor')
        : HttpResponse.json({ items: [makeConversation({ title: 'First page' })], next_cursor: 'stale' })
    }))
    renderApp(null, { route: '/conversations' })
    await userEvent.click(await screen.findByRole('button', { name: '下一頁' }))
    expect(await screen.findByText('分頁連結已失效，請重新開啟列表。')).toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: '重試' }))
    await screen.findByRole('link', { name: '繼續對話：First page' })
    expect(screen.queryByRole('button', { name: '上一頁' })).not.toBeInTheDocument()
    expect(cursors).toEqual([null, 'stale', null])
  })
})
