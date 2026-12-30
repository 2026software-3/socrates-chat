import { screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { Route, Routes } from 'react-router'
import { describe, expect, it } from 'vitest'
import { ConversationPage } from '@/features/chat/conversation-page'
import { makeDetail, makeMessage, makeSummary } from '@/features/chat/test-data'
import type { ConversationDetail, StreamDone } from '@/lib/types'
import { apiError, makeMe, mockMe, renderApp } from '@/test/render'
import { server } from '@/test/server'

const enc = new TextEncoder()

function sse(...frames: string[]) {
  const body = new ReadableStream<Uint8Array>({
    start(c) {
      for (const f of frames) c.enqueue(enc.encode(f))
      c.close()
    },
  })
  return new HttpResponse(body, { headers: { 'Content-Type': 'text/event-stream' } })
}
const delta = (text: string) => `event: delta\ndata: ${JSON.stringify({ text })}\n\n`
const doneFrame = (over: Partial<StreamDone> = {}) =>
  `event: done\ndata: ${JSON.stringify({ message_id: 'ai-new', question_type: 'clarify', suggest_end: false, ...over })}\n\n`
const errorFrame = (code: string) => `event: error\ndata: ${JSON.stringify({ code })}\n\n`
const editedFrame = (id: string, content: string) =>
  `event: message\ndata: ${JSON.stringify({ ...makeMessage({ id, content }), auto_ended: false })}\n\n`

const history = [
  makeMessage({ id: 'm1', role: 'student', content: '第一個回答' }),
  makeMessage({ id: 'm2', role: 'ai', content: '第一個追問', question_type: 'clarify' }),
  makeMessage({ id: 'm3', role: 'student', content: '第二個回答' }),
  makeMessage({ id: 'm4', role: 'ai', content: '第二個追問', question_type: 'clarify' }),
]

function mockDetail(detail: ConversationDetail) {
  server.use(http.get('/api/conversations/c1', () => HttpResponse.json(detail)))
}

/** 記下編輯送出的請求；預設回改寫好的訊息與新回覆。 */
function mockEdit(respond?: (id: string, body: { content: string }) => Response) {
  const calls: { id: string; body: { content: string; last_message_id: string; language?: string } }[] = []
  server.use(
    http.post('/api/conversations/c1/messages/:messageId/edit', async ({ request, params }) => {
      const body = (await request.json()) as (typeof calls)[number]['body']
      const id = String(params.messageId)
      calls.push({ id, body })
      return respond?.(id, body) ?? sse(editedFrame(id, body.content), delta('新的追問'), doneFrame())
    }),
  )
  return calls
}

function renderPage() {
  mockMe(makeMe({ student: true }))
  return renderApp(
    <Routes>
      <Route path="/conversations/:id" element={<ConversationPage pollMs={5} maxPollMs={400} />} />
    </Routes>,
    { route: '/conversations/c1' },
  )
}

const studentMessage = (text: string) => screen.getByText(text).closest('[data-role="student"]') as HTMLElement

async function startEditing(text: string) {
  await screen.findByText(text)
  await userEvent.click(within(studentMessage(text)).getByRole('button', { name: '編輯' }))
  return screen.findByRole('textbox', { name: '修改訊息' })
}

async function replaceWith(input: HTMLElement, text: string) {
  await userEvent.clear(input)
  await userEvent.type(input, text)
}

describe('message edit: entry', () => {
  it('offers edit on each student message but not on Socrates', async () => {
    mockDetail(makeDetail({}, history))
    renderPage()
    await screen.findByText('第二個追問')
    expect(screen.getAllByRole('button', { name: '編輯' })).toHaveLength(2)
    const ai = screen.getByText('第一個追問').closest('[data-role="ai"]') as HTMLElement
    expect(within(ai).queryByRole('button', { name: '編輯' })).not.toBeInTheDocument()
  })

  it('offers no edit once the conversation has ended', async () => {
    mockDetail(makeDetail({ status: 'ended', ended_at: '2026-03-05T09:00:00Z' }, history))
    server.use(http.get('/api/conversations/c1/summary', () => HttpResponse.json(makeSummary({ status: 'pending', stance: null, reasons: null, completed_at: null }))))
    renderPage()
    await screen.findByText('第二個追問')
    expect(screen.queryByRole('button', { name: '編輯' })).not.toBeInTheDocument()
  })

  it('offers no edit in an archived classroom', async () => {
    mockDetail(makeDetail({ classroom_name: '合成教室', classroom_archived: true }, history))
    renderPage()
    await screen.findByText('第二個追問')
    expect(screen.queryByRole('button', { name: '編輯' })).not.toBeInTheDocument()
  })

  it('disables edit while Socrates is replying', async () => {
    mockDetail(makeDetail({}, history))
    let release: () => void = () => undefined
    server.use(
      http.post('/api/conversations/c1/messages', () => {
        const body = new ReadableStream<Uint8Array>({
          start(c) {
            c.enqueue(enc.encode(`event: message\ndata: ${JSON.stringify({ ...makeMessage({ id: 'm5', content: '新的回答' }), auto_ended: false })}\n\n`))
            c.enqueue(enc.encode(delta('回覆')))
            release = () => {
              c.enqueue(enc.encode(doneFrame({ message_id: 'm6' })))
              c.close()
            }
          },
        })
        return new HttpResponse(body, { headers: { 'Content-Type': 'text/event-stream' } })
      }),
    )
    renderPage()
    await userEvent.type(await screen.findByRole('textbox', { name: '訊息輸入' }), '新的回答')
    await userEvent.click(screen.getByRole('button', { name: '送出' }))
    await screen.findByText('新的回答')
    for (const button of screen.queryAllByRole('button', { name: '編輯' })) expect(button).toBeDisabled()
    release()
    await waitFor(() => expect(screen.getAllByRole('button', { name: '編輯' })).toHaveLength(3))
    for (const button of screen.getAllByRole('button', { name: '編輯' })) await waitFor(() => expect(button).toBeEnabled())
  })
})

describe('message edit: edit mode', () => {
  it('enters edit mode with the original text, without deleting or confirming anything', async () => {
    mockDetail(makeDetail({}, history))
    const calls = mockEdit()
    renderPage()
    const input = await startEditing('第一個回答')
    expect(input).toHaveValue('第一個回答')
    expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument()
    expect(screen.getByText('第二個追問')).toBeInTheDocument()
    expect(calls).toHaveLength(0)
  })

  it('disables the other edit buttons while one message is being edited', async () => {
    mockDetail(makeDetail({}, history))
    renderPage()
    await startEditing('第一個回答')
    expect(within(studentMessage('第二個回答')).getByRole('button', { name: '編輯' })).toBeDisabled()
  })

  it('cancelling leaves the conversation as it was', async () => {
    mockDetail(makeDetail({}, history))
    const calls = mockEdit()
    renderPage()
    const input = await startEditing('第一個回答')
    await replaceWith(input, '改到一半')
    await userEvent.click(screen.getByRole('button', { name: '取消編輯' }))
    expect(screen.queryByRole('textbox', { name: '修改訊息' })).not.toBeInTheDocument()
    expect(screen.getByText('第一個回答')).toBeInTheDocument()
    expect(screen.queryByText('改到一半')).not.toBeInTheDocument()
    expect(screen.getByText('第二個追問')).toBeInTheDocument()
    expect(calls).toHaveLength(0)
  })

  it('does not send an edit over 4000 characters', async () => {
    mockDetail(makeDetail({}, history))
    const calls = mockEdit()
    renderPage()
    const input = await startEditing('第一個回答')
    await userEvent.clear(input)
    await userEvent.paste('字'.repeat(4001))
    expect(screen.getByText('目前 4001 字，最多 4000 字，請縮短後再送出。')).toBeInTheDocument()
    await userEvent.keyboard('{Enter}')
    expect(calls).toHaveLength(0)
    expect(input).toHaveValue('字'.repeat(4001))
  })

  it('Escape also cancels editing', async () => {
    mockDetail(makeDetail({}, history))
    renderPage()
    const input = await startEditing('第二個回答')
    await userEvent.type(input, '{Escape}')
    expect(screen.queryByRole('textbox', { name: '修改訊息' })).not.toBeInTheDocument()
    expect(screen.getByText('第二個回答')).toBeInTheDocument()
  })
})

describe('message edit: sending', () => {
  it('asks before deleting later messages; cancelling goes back to editing without a request', async () => {
    mockDetail(makeDetail({}, history))
    const calls = mockEdit()
    renderPage()
    const input = await startEditing('第一個回答')
    await replaceWith(input, '修改後的回答{Enter}')
    const dialog = await screen.findByRole('alertdialog', { name: '刪除之後的對話並送出？' })
    expect(within(dialog).getByText(/之後的所有訊息.*永久刪除/)).toBeInTheDocument()
    await userEvent.click(within(dialog).getByRole('button', { name: '取消' }))
    await waitFor(() => expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument())
    expect(screen.getByRole('textbox', { name: '修改訊息' })).toHaveValue('修改後的回答')
    expect(screen.getByText('第二個追問')).toBeInTheDocument()
    expect(calls).toHaveLength(0)
  })

  it('after confirming, sends the edit, drops later messages and streams the new reply', async () => {
    mockDetail(makeDetail({}, history))
    const calls = mockEdit()
    renderPage()
    const input = await startEditing('第一個回答')
    await replaceWith(input, '修改後的回答{Enter}')
    const dialog = await screen.findByRole('alertdialog')
    await userEvent.click(within(dialog).getByRole('button', { name: '刪除並送出' }))
    expect(await screen.findByText('新的追問')).toBeInTheDocument()
    expect(calls).toEqual([{ id: 'm1', body: expect.objectContaining({ content: '修改後的回答', last_message_id: 'm4' }) }])
    expect(screen.getByText('修改後的回答')).toBeInTheDocument()
    for (const gone of ['第一個回答', '第一個追問', '第二個回答', '第二個追問']) {
      expect(screen.queryByText(gone)).not.toBeInTheDocument()
    }
    expect(screen.getByText('回合：1')).toBeInTheDocument()
  })

  it('recounts the rounds after an edit drops voice follow-ups from the same round', async () => {
    // 即時語音的同一回合有三則學生訊息，後端只算一回合
    const voiceRound = [
      makeMessage({ id: 'v1', role: 'student', content: '第一句', source: 'speech-openai' }),
      makeMessage({ id: 'v2', role: 'student', content: '接著說', source: 'speech-openai' }),
      makeMessage({ id: 'v3', role: 'student', content: '再補一句', source: 'speech-openai' }),
      makeMessage({ id: 'v4', role: 'ai', content: '語音的追問', question_type: 'clarify' }),
    ]
    mockDetail(makeDetail({ turn_count: 1 }, voiceRound))
    mockEdit((id, body) => {
      // 後端改寫訊息時把回合數設回這則訊息所在的回合
      mockDetail(makeDetail({ turn_count: 1 }, [makeMessage({ id, content: body.content })]))
      return sse(editedFrame(id, body.content), delta('新的追問'), doneFrame())
    })
    renderPage()
    await screen.findByText('語音的追問')
    expect(screen.getByText('回合：1')).toBeInTheDocument()
    const input = await startEditing('第一句')
    await replaceWith(input, '改過的第一句{Enter}')
    await userEvent.click(within(await screen.findByRole('alertdialog')).getByRole('button', { name: '刪除並送出' }))
    await screen.findByText('新的追問')
    await waitFor(() => expect(screen.getByText('回合：1')).toBeInTheDocument())
    expect(screen.queryByText(/回合：-/)).not.toBeInTheDocument()
  })

  it('recounts from the refreshed conversation alone when the student sends again before it arrives', async () => {
    const voiceRound = [
      makeMessage({ id: 'v1', role: 'student', content: '第一句', source: 'speech-openai' }),
      makeMessage({ id: 'v2', role: 'student', content: '接著說', source: 'speech-openai' }),
      makeMessage({ id: 'v4', role: 'ai', content: '語音的追問', question_type: 'clarify' }),
    ]
    mockDetail(makeDetail({ turn_count: 1 }, voiceRound))
    let release: () => void = () => undefined
    let served = false
    const arrived = new Promise<void>((resolve) => { release = resolve })
    mockEdit((id, body) => {
      // 重新取得的對話狀態是編輯當下的快照，晚一點才回來
      const snapshot = makeDetail({ turn_count: 1 }, [
        makeMessage({ id, content: body.content }),
        makeMessage({ id: 'ai-new', role: 'ai', content: '新的追問', question_type: 'clarify' }),
      ])
      server.use(http.get('/api/conversations/c1', async () => {
        await arrived
        served = true
        return HttpResponse.json(snapshot)
      }))
      return sse(editedFrame(id, body.content), delta('新的追問'), doneFrame())
    })
    server.use(
      http.post('/api/conversations/c1/messages', () =>
        sse(`event: message\ndata: ${JSON.stringify({ ...makeMessage({ id: 'm9', content: '再說一次' }), auto_ended: false })}\n\n`,
          delta('再一個追問'), doneFrame({ message_id: 'm10' }))),
    )
    renderPage()
    const input = await startEditing('第一句')
    await replaceWith(input, '改過的第一句{Enter}')
    await userEvent.click(within(await screen.findByRole('alertdialog')).getByRole('button', { name: '刪除並送出' }))
    await screen.findByText('新的追問')
    await userEvent.type(await screen.findByRole('textbox', { name: '訊息輸入' }), '再說一次')
    await userEvent.click(screen.getByRole('button', { name: '送出' }))
    await screen.findByText('再一個追問')
    expect(screen.getByText('回合：2')).toBeInTheDocument()
    release()
    await waitFor(() => expect(served).toBe(true))
    // 快照裡一則學生訊息、一回合：沒有要扣的接話，之後送出的那則照樣算一回合
    await new Promise((resolve) => setTimeout(resolve, 50))
    expect(screen.getByText('回合：2')).toBeInTheDocument()
  })

  it('sends straight away when nothing follows the message', async () => {
    mockDetail(makeDetail({}, history.slice(0, 3)))
    const calls = mockEdit()
    renderPage()
    await screen.findByText('蘇格拉底還沒有回覆你的最後一則訊息。')
    const input = await startEditing('第二個回答')
    await replaceWith(input, '重寫的第二個回答{Enter}')
    expect(await screen.findByText('新的追問')).toBeInTheDocument()
    expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument()
    expect(calls).toEqual([{ id: 'm3', body: expect.objectContaining({ content: '重寫的第二個回答', last_message_id: 'm3' }) }])
  })

  it('can edit a message sent in this session, using the ids the server returned', async () => {
    mockDetail(makeDetail({}, history))
    server.use(
      http.post('/api/conversations/c1/messages', () =>
        sse(`event: message\ndata: ${JSON.stringify({ ...makeMessage({ id: 'm5', content: '第三個回答' }), auto_ended: false })}\n\n`,
          delta('第三個追問'), doneFrame({ message_id: 'm6' }))),
    )
    const calls = mockEdit()
    renderPage()
    await userEvent.type(await screen.findByRole('textbox', { name: '訊息輸入' }), '第三個回答')
    await userEvent.click(screen.getByRole('button', { name: '送出' }))
    await screen.findByText('第三個追問')
    const input = await startEditing('第二個回答')
    await replaceWith(input, '新的第二個回答{Enter}')
    await userEvent.click(within(await screen.findByRole('alertdialog')).getByRole('button', { name: '刪除並送出' }))
    await screen.findByText('新的追問')
    expect(calls[0]).toEqual({ id: 'm3', body: expect.objectContaining({ last_message_id: 'm6' }) })
  })

  it('does not send blank content', async () => {
    mockDetail(makeDetail({}, history))
    const calls = mockEdit()
    renderPage()
    const input = await startEditing('第二個回答')
    await userEvent.clear(input)
    await userEvent.type(input, '{Enter}')
    expect(screen.getByRole('button', { name: '送出修改' })).toBeDisabled()
    expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument()
    expect(calls).toHaveLength(0)
  })

  it('shows the failure with retry when the new reply fails; retry only re-opens the stream', async () => {
    mockDetail(makeDetail({}, history))
    mockEdit((id, body) => sse(editedFrame(id, body.content), errorFrame('ai_unavailable')))
    let streams = 0
    server.use(
      http.post('/api/conversations/c1/stream', () => {
        streams += 1
        return sse(delta('重試後的追問'), doneFrame())
      }),
    )
    renderPage()
    const input = await startEditing('第一個回答')
    await replaceWith(input, '修改後的回答{Enter}')
    await userEvent.click(within(await screen.findByRole('alertdialog')).getByRole('button', { name: '刪除並送出' }))
    expect(await screen.findByText('AI 暫時無法回覆。')).toBeInTheDocument()
    expect(screen.queryByText('第二個回答')).not.toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: '重試' }))
    expect(await screen.findByText('重試後的追問')).toBeInTheDocument()
    expect(streams).toBe(1)
  })

  it('asks to reload when another tab changed the conversation, deleting nothing', async () => {
    mockDetail(makeDetail({}, history))
    mockEdit(() => apiError(409, 'conversation_changed'))
    renderPage()
    const input = await startEditing('第一個回答')
    await replaceWith(input, '修改後的回答{Enter}')
    await userEvent.click(within(await screen.findByRole('alertdialog')).getByRole('button', { name: '刪除並送出' }))
    expect(await screen.findByText('對話已經更新，請重新載入頁面。')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: '重新載入' })).toBeInTheDocument()
    expect(screen.getByText('第二個追問')).toBeInTheDocument()
    expect(screen.getByText('第二個回答')).toBeInTheDocument()
  })

  it('keeps editing with the reason when the server refuses the message', async () => {
    mockDetail(makeDetail({}, history))
    mockEdit(() => apiError(409, 'message_not_editable'))
    renderPage()
    const input = await startEditing('第二個回答')
    await replaceWith(input, '修改{Enter}')
    await userEvent.click(within(await screen.findByRole('alertdialog')).getByRole('button', { name: '刪除並送出' }))
    expect(await screen.findByText('這則訊息不能編輯。')).toBeInTheDocument()
    expect(screen.getByRole('textbox', { name: '修改訊息' })).toHaveValue('修改')
    expect(screen.getByText('第二個追問')).toBeInTheDocument()
  })

  it('opens a conversation with HTML codes and edits the student text as typed', async () => {
    const typed = '我打的是 &amp; 和 &#9999999;'
    mockDetail(makeDetail({ id: 'c1' }, [
      makeMessage({ id: 'm1', role: 'student', content: typed }),
      makeMessage({ id: 'm2', role: 'ai', content: '你說的 &#9999999; 是什麼？', question_type: 'clarify' }),
    ]))
    renderPage()
    expect(await screen.findByText('你說的 &#9999999; 是什麼？')).toBeInTheDocument()
    expect(await startEditing(typed)).toHaveValue(typed)
  })
})
