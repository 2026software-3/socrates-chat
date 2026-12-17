import { act, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { Route, Routes } from 'react-router'
import { describe, expect, it } from 'vitest'
import { ConversationPage } from '@/features/chat/conversation-page'
import { makeDetail, makeMessage } from '@/features/chat/test-data'
import { useI18n } from '@/i18n'
import { makeMe, mockMe, renderApp } from '@/test/render'
import { server } from '@/test/server'

const enc = new TextEncoder()
const frame = (event: string, data: unknown) => enc.encode(`event: ${event}\ndata: ${JSON.stringify(data)}\n\n`)
const done = { message_id: 'ai-new', question_type: 'clarify', stage: 1, suggest_end: false }

function SwitchToEnglish() {
  const { setLang } = useI18n()
  return (
    <button type="button" onClick={() => setLang('en')}>
      switch-to-en
    </button>
  )
}

describe('switching the interface language while a reply is generating', () => {
  it('lets the current reply finish and keeps the conversation usable', async () => {
    const posts: unknown[] = []
    const detailUrls: string[] = []
    const streams: number[] = []
    let stream: ReadableStreamDefaultController<Uint8Array> | undefined
    let saved = false
    server.use(
      http.get('/api/conversations/c1', ({ request }) => {
        detailUrls.push(new URL(request.url).search)
        // 切換語言後重新載入時，伺服器上已有學生訊息、回覆還在產生
        return HttpResponse.json(
          saved
            ? makeDetail({ generating: true }, [makeMessage({ id: 'srv-1', role: 'student', content: '新的想法' })])
            : makeDetail({}, []),
        )
      }),
      http.get('/api/conversations/c1/stream', () => {
        streams.push(1)
        return HttpResponse.json({ error: { code: 'nothing_to_reply', request_id: 'r' } }, { status: 409 })
      }),
      http.post('/api/conversations/c1/messages', async ({ request }) => {
        posts.push(await request.json())
        saved = true
        const body = new ReadableStream<Uint8Array>({
          start(c) {
            stream = c
            c.enqueue(frame('message', { ...makeMessage({ id: 'srv-1', content: '新的想法' }), auto_ended: false }))
            c.enqueue(frame('delta', { text: '那你' }))
          },
        })
        return new HttpResponse(body, { headers: { 'Content-Type': 'text/event-stream' } })
      }),
    )
    mockMe(makeMe({ student: true }))
    renderApp(
      <Routes>
        <Route
          path="/conversations/:id"
          element={
            <>
              <SwitchToEnglish />
              <ConversationPage />
            </>
          }
        />
      </Routes>,
      { route: '/conversations/c1' },
    )

    await userEvent.type(await screen.findByRole('textbox', { name: '訊息輸入' }), '新的想法')
    await userEvent.click(screen.getByRole('button', { name: '送出' }))
    await screen.findByText('那你')

    await userEvent.click(screen.getByRole('button', { name: 'switch-to-en' }))
    await waitFor(() => expect(detailUrls).toContain('?language=en'))

    await act(async () => {
      stream?.enqueue(frame('delta', { text: '為什麼這樣想？' }))
      stream?.enqueue(frame('done', done))
      stream?.close()
    })
    expect(await screen.findByText('那你為什麼這樣想？')).toBeInTheDocument()
    expect(screen.getAllByText('新的想法')).toHaveLength(1)
    expect(streams).toEqual([])

    server.use(
      http.post('/api/conversations/c1/messages', async ({ request }) => {
        posts.push(await request.json())
        return new HttpResponse(
          new ReadableStream<Uint8Array>({
            start(c) {
              c.enqueue(frame('message', { ...makeMessage({ id: 'srv-2', content: 'Because' }), auto_ended: false }))
              c.enqueue(frame('delta', { text: 'Why?' }))
              c.enqueue(frame('done', done))
              c.close()
            },
          }),
          { headers: { 'Content-Type': 'text/event-stream' } },
        )
      }),
    )
    await userEvent.type(screen.getByRole('textbox', { name: 'Message input' }), 'Because')
    await userEvent.click(screen.getByRole('button', { name: 'Send' }))
    expect(await screen.findByText('Why?')).toBeInTheDocument()
    expect(posts).toEqual([
      expect.objectContaining({ content: '新的想法' }),
      expect.objectContaining({ content: 'Because' }),
    ])
  })
})
