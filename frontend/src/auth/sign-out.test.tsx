import { act, render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { toast } from 'sonner'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { Toaster } from '@/components/ui/sonner'
import { readChatDraft, saveChatDraft } from '@/lib/chat-drafts'
import { apiError, gatewayError, makeMe, mockMe, renderApp } from '@/test/render'
import { server } from '@/test/server'

const me = makeMe({ student: true })
const done = () => new HttpResponse(null, { status: 204 })
const home = () => screen.queryByRole('heading', { level: 1, name: '我的教室' })
const loginForm = () => screen.findByLabelText('學號或電子郵件')

afterEach(() => {
  act(() => { toast.dismiss() })
  vi.restoreAllMocks()
})

async function open() {
  mockMe(me)
  server.use(http.get('/api/catalog', () => HttpResponse.json({ activities: [], topics: [] })))
  renderApp(null, { route: '/' })
  render(<Toaster />)
  await screen.findByRole('heading', { level: 1, name: '我的教室' })
  saveChatDraft(me.id, 'c1', '還沒送出')
}

async function pressLogout() {
  await userEvent.click(await within(screen.getByRole('banner')).findByRole('button', { name: 'Test User' }))
  await userEvent.click(await screen.findByRole('button', { name: '登出' }))
}

describe('a sign-out the server did not confirm', () => {
  it.each([
    ['no connection', () => HttpResponse.error(), '無法連線到伺服器，請檢查網路後再試。'],
    ['429', () => gatewayError(429, 'rate_limited'), '請求過於頻繁，請稍後再試。'],
    ['500', () => apiError(500, 'internal'), '系統發生錯誤，請稍後再試。'],
    ['503', () => gatewayError(503, 'server_busy'), '系統忙碌中，請稍後再試。'],
  ])('keeps the student signed in and lets them retry: %s', async (_, answer, message) => {
    await open()
    server.use(http.post('/api/auth/logout', answer))
    await pressLogout()
    expect(await screen.findByText(message)).toBeInTheDocument()
    expect(home()).toBeInTheDocument()
    expect(readChatDraft(me.id, 'c1')).toBe('還沒送出')

    // 重試又失敗時，訊息留著
    await userEvent.click(screen.getByRole('button', { name: '重試' }))
    expect(await screen.findByText(message)).toBeInTheDocument()
    expect(home()).toBeInTheDocument()

    server.use(http.post('/api/auth/logout', done))
    await userEvent.click(screen.getByRole('button', { name: '重試' }))
    expect(await loginForm()).toBeInTheDocument()
    expect(readChatDraft(me.id, 'c1')).toBe('')
    await waitFor(() => expect(screen.queryByText(message)).not.toBeInTheDocument())
  })

  it('gives up on a server that never answers', async () => {
    await open()
    const limit = new AbortController()
    vi.spyOn(AbortSignal, 'timeout').mockReturnValue(limit.signal)
    let asked = false
    server.use(http.post('/api/auth/logout', () => {
      asked = true
      return new Promise<never>(() => {})
    }))
    await pressLogout()
    await waitFor(() => expect(asked).toBe(true))
    expect(home()).toBeInTheDocument()
    act(() => limit.abort(new DOMException('timed out', 'TimeoutError')))
    expect(await screen.findByText('無法連線到伺服器，請檢查網路後再試。')).toBeInTheDocument()
    expect(home()).toBeInTheDocument()
  })

  it('treats 401 as already signed out', async () => {
    await open()
    server.use(http.post('/api/auth/logout', () => gatewayError(401, 'unauthorized')))
    await pressLogout()
    expect(await loginForm()).toBeInTheDocument()
  })

  it('asks the server once when pressed twice', async () => {
    await open()
    let asked = 0, answer = () => {}
    const held = new Promise<void>((resolve) => { answer = resolve })
    server.use(http.post('/api/auth/logout', async () => {
      asked++
      await held
      return done()
    }))
    await pressLogout()
    await pressLogout()
    await waitFor(() => expect(asked).toBe(1))
    answer()
    expect(await loginForm()).toBeInTheDocument()
    expect(asked).toBe(1)
  })

  it('does not tell other tabs about an account change', async () => {
    await open()
    const setItem = vi.spyOn(Storage.prototype, 'setItem')
    server.use(http.post('/api/auth/logout', () => apiError(500, 'internal')))
    await pressLogout()
    await screen.findByText('系統發生錯誤，請稍後再試。')
    expect(setItem).not.toHaveBeenCalledWith('signed-in-account', expect.anything())
    act(() => { window.dispatchEvent(new StorageEvent('storage', { key: 'signed-in-account', newValue: me.id })) })
    expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument()
    expect(home()).toBeInTheDocument()
  })

  it.each([
    ['the pending page', () => mockMe(makeMe()), '改用其他帳號登入'],
    ['the disabled page', () => server.use(http.get('/api/me', () => apiError(403, 'account_disabled'))), '返回登入'],
  ])('stays on %s with the reason', async (_, arrange, button) => {
    arrange()
    server.use(http.post('/api/auth/logout', () => apiError(500, 'internal')))
    renderApp(null, { route: '/' })
    render(<Toaster />)
    await userEvent.click(await screen.findByRole('button', { name: button }))
    expect(await screen.findByText('系統發生錯誤，請稍後再試。')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: button })).toBeInTheDocument()
  })
})
