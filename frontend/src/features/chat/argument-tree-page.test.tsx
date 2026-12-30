import { screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { makeDetail, makeMessage } from '@/features/chat/test-data'
import type { Lang } from '@/i18n/define'
import { apiError, makeMe, mockMe, renderApp } from '@/test/render'
import { server } from '@/test/server'

const route = '/conversations/c1/argument-tree'
const api = '/api/conversations/c1/argument-tree'
const root = {
  id: 'TREE-C0', kind: 'claim', label: '合成主張：支持使用工具', source_round: 1, evidence: '我支持。',
  parent: null, relation: null, origin: 'user', children: [],
}
const ready = {
  status: 'ready', prompt_version: 'main-argument-tree-v3.0.0/es', completed_at: '2026-11-10T00:00:00Z',
  tree: { topic_id: 'TREE', title: '保存時的題目', node_count: 1, review_status: 'unreviewed', root },
}
const view = (status: string) => ({ status, tree: null, prompt_version: null, completed_at: null })

let posts = 0
function mockTree(get: () => Response, post: () => Response = () => HttpResponse.json(view('pending'), { status: 202 })) {
  server.use(http.get(api, get), http.post(api, () => { posts++; return post() }))
}
function open({ detail = {}, messages, lang }: { detail?: Parameters<typeof makeDetail>[0]; messages?: Parameters<typeof makeDetail>[1]; lang?: Lang } = {}) {
  mockMe(makeMe({ student: true }, lang ? { language: lang } : {}))
  server.use(http.get('/api/conversations/c1', () => HttpResponse.json(makeDetail({ status: 'ended', ...detail }, messages))))
  return renderApp(null, { route, lang })
}

beforeEach(() => { posts = 0 })
afterEach(() => { vi.restoreAllMocks() })

describe('argument tree page', () => {
  it('opens a saved result directly without generating it again', async () => {
    mockTree(() => HttpResponse.json(ready))
    open()
    expect(await screen.findByText('合成主張：支持使用工具')).toBeInTheDocument()
    expect(screen.getByRole('heading', { level: 1, name: '合成題目：電車難題' })).toBeInTheDocument()
    expect(screen.getByRole('link', { name: '返回對話' })).toHaveAttribute('href', '/conversations/c1#summary')
    expect(posts).toBe(0)
  })

  it('marks the summary with the language it was written in', async () => {
    mockTree(() => HttpResponse.json(ready))
    open()
    expect(await screen.findByText('合成主張：支持使用工具')).toHaveAttribute('lang', 'es')
  })

  it('starts generating only when nothing is saved, then shows the result', async () => {
    let done = false
    mockTree(() => HttpResponse.json(done ? ready : view(posts ? 'pending' : 'missing')))
    open()
    expect(await screen.findByText('正在整理你的想法')).toBeInTheDocument()
    expect(screen.getByText(/通常需要兩到三分鐘。你可以先離開/)).toBeInTheDocument()
    expect(document.querySelector('[aria-busy="true"]')).toBeInTheDocument()
    done = true
    expect(await screen.findByText('合成主張：支持使用工具', {}, { timeout: 5000 })).toBeInTheDocument()
    expect(document.querySelector('[aria-busy="true"]')).toBeNull()
    expect(posts).toBe(1)
  })

  it('retries a failed attempt only after the student asks', async () => {
    mockTree(() => HttpResponse.json(view('failed')), () => HttpResponse.json(ready))
    open()
    const alert = await screen.findByRole('alert')
    expect(alert).toHaveTextContent('這次沒有整理成功')
    expect(posts).toBe(0)
    await userEvent.click(within(alert).getByRole('button', { name: '重試' }))
    expect(await screen.findByText('合成主張：支持使用工具')).toBeInTheDocument()
    expect(posts).toBe(1)
  })

  it('keeps keyboard focus in the content when the retry button disappears', async () => {
    mockTree(() => HttpResponse.json(view(posts ? 'pending' : 'failed')))
    open()
    await userEvent.click(await screen.findByRole('button', { name: '重試' }))
    const pending = await screen.findByText('正在整理你的想法')
    expect(document.activeElement).not.toBe(document.body)
    expect(document.activeElement).toContainElement(pending)
  })

  it('stops waiting after the polling limit and lets the student check again', async () => {
    mockTree(() => HttpResponse.json(view('pending')))
    let now = Date.now()
    const clock = vi.spyOn(Date, 'now').mockImplementation(() => (now += 16 * 60 * 1000))
    open()
    expect(await screen.findByText('比平常久一點')).toBeInTheDocument()
    clock.mockRestore()
    mockTree(() => HttpResponse.json(ready))
    await userEvent.click(screen.getByRole('button', { name: '再看一次' }))
    expect(await screen.findByText('合成主張：支持使用工具')).toBeInTheDocument()
    expect(posts).toBe(0)
  })

  it('explains a reached AI quota without offering a retry', async () => {
    mockTree(() => HttpResponse.json(view('missing')), () => apiError(429, 'ai_usage_exceeded'))
    open()
    expect(await screen.findByText('AI 用量暫時已滿')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: '重試' })).not.toBeInTheDocument()
  })

  it('explains an archived classroom that has no saved tree', async () => {
    mockTree(() => HttpResponse.json(view('missing')), () => apiError(409, 'classroom_archived'))
    open({ detail: { classroom_archived: true } })
    expect(await screen.findByText('教室已封存')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: '重試' })).not.toBeInTheDocument()
  })

  it('offers no retry for a failed attempt once the classroom is archived', async () => {
    mockTree(() => HttpResponse.json(view('failed')))
    open({ detail: { classroom_archived: true } })
    expect(await screen.findByText('教室已封存')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: '重試' })).not.toBeInTheDocument()
    expect(screen.getByRole('link', { name: '回顧對話' })).toHaveAttribute('href', '/conversations/c1')
    expect(posts).toBe(0)
  })

  it('offers no retry when the conversation can never be analysed', async () => {
    mockTree(() => HttpResponse.json(view('missing')), () => apiError(409, 'argument_tree_input_invalid'))
    open()
    expect(await screen.findByText('這場對話的訊息格式無法分析。')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: '重試' })).not.toBeInTheDocument()
    expect(screen.getByRole('link', { name: '回顧對話' })).toHaveAttribute('href', '/conversations/c1')
  })

  it('still shows a tree that was saved before the classroom was archived', async () => {
    mockTree(() => HttpResponse.json(ready))
    open({ detail: { classroom_archived: true } })
    expect(await screen.findByText('合成主張：支持使用工具')).toBeInTheDocument()
  })

  it('shows an empty state and never asks the AI when the student said nothing', async () => {
    let reads = 0
    mockTree(() => { reads++; return HttpResponse.json(view('missing')) })
    open({ messages: [makeMessage({ role: 'ai' })] })
    expect(await screen.findByText('還沒有可以整理的內容')).toBeInTheDocument()
    expect(screen.getByRole('link', { name: '回到我的對話' })).toHaveAttribute('href', '/conversations')
    expect(reads + posts).toBe(0)
  })

  it('asks the student to finish an active conversation first', async () => {
    let reads = 0
    mockTree(() => { reads++; return HttpResponse.json(view('missing')) })
    open({ detail: { status: 'active' } })
    expect(await screen.findByText('請先結束對話，再產生邏輯樹。')).toBeInTheDocument()
    expect(reads + posts).toBe(0)
  })

  it('shows unexpected errors with a request ID and reads the saved state again on retry', async () => {
    let fail = true
    mockTree(() => fail ? apiError(500, 'internal') : HttpResponse.json(ready))
    open()
    const alert = await screen.findByRole('alert')
    expect(alert).toHaveTextContent('req-test-1')
    fail = false
    await userEvent.click(within(alert).getByRole('button', { name: '重試' }))
    expect(await screen.findByText('合成主張：支持使用工具')).toBeInTheDocument()
    expect(posts).toBe(0)
  })

  it('does not reveal a conversation that belongs to someone else', async () => {
    let reads = 0
    mockTree(() => { reads++; return apiError(404, 'not_found') })
    mockMe(makeMe({ student: true }))
    server.use(http.get('/api/conversations/c1', () => apiError(404, 'not_found')))
    renderApp(null, { route })
    expect(await screen.findByText('找不到這場對話，或它不屬於你。')).toBeInTheDocument()
    expect(reads + posts).toBe(0)
  })

  it('sends a teacher away without reading the tree', async () => {
    let reads = 0
    mockTree(() => { reads++; return HttpResponse.json(ready) })
    mockMe(makeMe({ teacher: true }))
    server.use(http.get('/api/classrooms', () => HttpResponse.json({ items: [], next_cursor: null })))
    renderApp(null, { route })
    await waitFor(() => expect(screen.queryByRole('link', { name: '返回對話' })).not.toBeInTheDocument())
    expect(reads + posts).toBe(0)
  })

  it.each([['en', 'Mapping your thinking'], ['es', 'Ordenando tus ideas']] as const)('explains the wait in %s', async (lang, text) => {
    mockTree(() => HttpResponse.json(view('pending')))
    open({ lang })
    expect(await screen.findByText(text)).toBeInTheDocument()
  })
})

describe('teacher tree', () => {
  const teacherRoute = '/teacher/classrooms/r1/conversations/c1/argument-tree'
  const saved = '/api/summaries/c1/argument-tree'

  it.each([{ student: true }, { teacher: true, admin: true }])('blocks a deep link for %j before reading', async (roles) => {
    mockMe(makeMe(roles))
    let reads = 0
    server.use(http.get(saved, () => { reads++; return HttpResponse.json(ready) }))
    renderApp(null, { route: teacherRoute })
    expect(await screen.findByRole('heading', { name: /權限/ })).toBeVisible()
    expect(reads).toBe(0)
  })

  it('shows a saved tree and its evidence without student-only round links', async () => {
    mockMe(makeMe({ teacher: true }))
    server.use(http.get(saved, () => HttpResponse.json(ready)))
    renderApp(null, { route: teacherRoute })
    await userEvent.click(await screen.findByText(root.label))
    expect(await screen.findByText(root.evidence)).toBeVisible()
    expect(screen.queryByRole('link', { name: /回到第/ })).toBeNull()
  })

  it('only checks saved results again when the tree is pending', async () => {
    mockMe(makeMe({ teacher: true }))
    let reads = 0
    server.use(http.get(saved, () => HttpResponse.json(view(reads++ ? 'failed' : 'pending'))))
    renderApp(null, { route: teacherRoute })
    await userEvent.click(await screen.findByRole('button', { name: '再看一次' }))
    expect(await screen.findByText('邏輯樹產生失敗。')).toBeVisible()
    expect(screen.queryByRole('button', { name: '重試' })).toBeNull()
  })
})
