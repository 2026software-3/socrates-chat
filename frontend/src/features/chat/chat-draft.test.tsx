import { screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { Link, Route, Routes } from 'react-router'
import { describe, expect, it, vi } from 'vitest'
import { useAuth } from '@/auth/auth-context'
import { ConversationPage } from '@/features/chat/conversation-page'
import { makeDetail, makeMessage, makeSummary } from '@/features/chat/test-data'
import { makeMe, mockMe, renderApp } from '@/test/render'
import { server } from '@/test/server'

const ALICE = '00000000-0000-4000-8000-00000000000a'
const BOB = '00000000-0000-4000-8000-00000000000b'
const DRAFT = '我覺得責任取決於'

function LogoutButton() {
  const auth = useAuth()
  return <button onClick={() => void auth.logout()}>登出測試</button>
}

function open(userId = ALICE, id = 'c1') {
  mockMe(makeMe({ student: true }, { id: userId }))
  server.use(
    http.get('/api/conversations/:id', ({ params }) => HttpResponse.json(makeDetail({ id: String(params.id) }))),
    http.post('/api/auth/logout', () => new HttpResponse(null, { status: 204 })),
  )
  return renderApp(
    <>
      <LogoutButton />
      <Link to="/">離開</Link>
      <Link to="/conversations/c1">對話一</Link>
      <Link to="/conversations/c2">對話二</Link>
      <Routes>
        <Route path="/" element={<p>首頁</p>} />
        <Route path="/conversations/:id" element={<ConversationPage pollMs={5} maxPollMs={400} />} />
      </Routes>
    </>,
    { route: `/conversations/${id}` },
  )
}

const input = () => screen.findByRole('textbox', { name: '訊息輸入' })
const stored = () => JSON.stringify({ ...localStorage })

describe('unsent answer', () => {
  it('comes back after a reload', async () => {
    const page = open()
    await userEvent.type(await input(), DRAFT)
    page.unmount()
    open()
    await waitFor(async () => expect(await input()).toHaveValue(DRAFT))
  })

  it('comes back after leaving the page and stays with its own conversation', async () => {
    open()
    await userEvent.type(await input(), DRAFT)
    await userEvent.click(screen.getByRole('link', { name: '離開' }))
    await screen.findByText('首頁')
    await userEvent.click(screen.getByRole('link', { name: '對話二' }))
    expect(await input()).toHaveValue('')
    await userEvent.type(await input(), '另一題')
    await userEvent.click(screen.getByRole('link', { name: '對話一' }))
    await waitFor(async () => expect(await input()).toHaveValue(DRAFT))
  })

  it('is forgotten once sent, and what is typed during the reply is kept', async () => {
    server.use(http.post('/api/conversations/c1/messages', () =>
      new HttpResponse(new ReadableStream({
        start(c) {
          const sent = { ...makeMessage({ id: 'srv-1', content: DRAFT }), auto_ended: false }
          c.enqueue(new TextEncoder().encode(`event: message\ndata: ${JSON.stringify(sent)}\n\n`))
        },
      }), { headers: { 'Content-Type': 'text/event-stream' } })))
    const page = open()
    await userEvent.type(await input(), DRAFT)
    expect(stored()).toContain(DRAFT)
    await userEvent.click(screen.getByRole('button', { name: '送出' }))
    await waitFor(() => expect(stored()).not.toContain(DRAFT))
    await userEvent.type(await input(), '接著想說')
    page.unmount()
    open()
    await waitFor(async () => expect(await input()).toHaveValue('接著想說'))
  })

  it('is forgotten when the student clears it', async () => {
    open()
    await userEvent.type(await input(), DRAFT)
    expect(stored()).toContain('chat-draft')
    await userEvent.clear(await input())
    expect(stored()).not.toContain('chat-draft')
  })

  it('is forgotten when the discussion ends', async () => {
    server.use(
      http.post('/api/conversations/c1/end', () => new HttpResponse(null, { status: 204 })),
      http.get('/api/conversations/c1/summary', () => HttpResponse.json(makeSummary())),
    )
    open()
    await userEvent.type(await input(), DRAFT)
    expect(stored()).toContain(DRAFT)
    await userEvent.click(screen.getByRole('button', { name: '結束討論' }))
    await userEvent.click(await screen.findByRole('button', { name: '結束並產生總結' }))
    await waitFor(() => expect(stored()).not.toContain(DRAFT))
  })

  it('is removed from the device on logout', async () => {
    open()
    await userEvent.type(await input(), DRAFT)
    expect(stored()).toContain(DRAFT)
    await userEvent.click(screen.getByRole('button', { name: '登出測試' }))
    await waitFor(() => expect(stored()).not.toContain(DRAFT))
  })

  it('never shows to another account, and is removed when that account signs in', async () => {
    const page = open(ALICE)
    await userEvent.type(await input(), DRAFT)
    expect(stored()).toContain(DRAFT)
    page.unmount()
    open(BOB)
    expect(await input()).toHaveValue('')
    expect(stored()).not.toContain(DRAFT)
  })

  it('leaves typing usable when storage is unavailable', async () => {
    const broken = vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => { throw new Error('denied') })
    try {
      open()
      await userEvent.type(await input(), DRAFT)
      expect(await input()).toHaveValue(DRAFT)
    } finally {
      broken.mockRestore()
    }
  })
})
