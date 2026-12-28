import { act, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { describe, expect, it } from 'vitest'
import type { ArgumentNode } from '@/features/chat/argument-tree'
import { makeDetail, makeMessage } from '@/features/chat/test-data'
import { makeMe, mockMe, renderApp } from '@/test/render'
import { server } from '@/test/server'

const node = (label: string, round: number, evidence: string, children: ArgumentNode[] = [], extra: Partial<ArgumentNode> = {}): ArgumentNode => ({
  id: `TREE-"${label}"`, kind: 'premise', label, source_round: round, evidence, parent: 'TREE-x', relation: 'support', origin: 'user', children, ...extra,
})
const root = node('合成主張', 1, '我支持。', [
  node('可以聯絡老師', 2, '寫信到 [EMAIL] 就可以。', [node('老師會回信', 3, '老師都會回。')]),
  node('還在想費用', 3, '費用還不知道。', [], { kind: 'independent_judgment', relation: 'reflect' }),
], { kind: 'claim', parent: null, relation: null })
// 第 2 回合連續說了兩句，中間沒有 AI 訊息；第二句的電子郵件在摘要裡會被遮住
const messages = [
  makeMessage({ id: 'q1', role: 'ai', content: '你支持嗎？' }),
  makeMessage({ id: 's1', content: '我支持。' }),
  makeMessage({ id: 'q2', role: 'ai', content: '遇到問題怎麼辦？' }),
  makeMessage({ id: 's2', content: '等一下。' }),
  makeMessage({ id: 's3', content: '寫信到 teacher@example.org 就可以。' }),
  makeMessage({ id: 'q3', role: 'ai', content: '然後呢？' }),
  makeMessage({ id: 's4', content: '老師都會回。費用還不知道。' }),
]

function open(route: string, detail: Parameters<typeof makeDetail>[0] = {}) {
  mockMe(makeMe({ student: true }))
  server.use(
    http.get('/api/conversations/c1', () => HttpResponse.json(makeDetail({ status: 'ended', ...detail }, messages))),
    http.get('/api/conversations/c1/argument-tree', () => HttpResponse.json({
      status: 'ready', prompt_version: null, completed_at: '2026-11-10T00:00:00Z',
      tree: { topic_id: 'TREE', title: '', node_count: 4, review_status: '', root },
    })),
  )
  return renderApp(null, { route })
}
const card = (label: string) => waitFor(() => {
  const found = [...document.querySelectorAll<HTMLElement>('[data-card]')].find((item) => item.querySelector('[data-label]')?.textContent === label)
  if (!found) throw new Error(`no card: ${label}`)
  return found
})
/** 標出來的訊息，不含沒有標的。 */
const marked = () => [...document.querySelectorAll('[data-round] [data-role]')].map((item) => item.querySelector('.vedute-dialogue-text')?.textContent)
const jump = (round: number) => userEvent.click(screen.getByRole('link', { name: `回到第 ${round} 回合的對話` }))
const tree = '/conversations/c1/argument-tree'

describe('from a quote back to the conversation', () => {
  it('marks the whole round, even when it holds several messages or a masked address', async () => {
    const { router } = open(tree)
    await userEvent.click(await card('可以聯絡老師'))
    await jump(2)
    expect(await screen.findByText('第 2 回合・原句在這裡')).toHaveFocus()
    expect(marked()).toEqual(['遇到問題怎麼辦？', '等一下。', '寫信到 teacher@example.org 就可以。'])
    expect(router.state.location.pathname + router.state.location.search + router.state.location.hash).toBe('/conversations/c1#round-2')
  })

  it('keeps the quote and summary out of the address and the history', async () => {
    const { router } = open(tree)
    await userEvent.click(await card('可以聯絡老師'))
    await jump(2)
    await screen.findByText('第 2 回合・原句在這裡')
    expect(JSON.stringify(router.state.location)).not.toMatch(/EMAIL|聯絡/)
  })

  it.each([
    ['the header link', () => userEvent.click(screen.getByRole('link', { name: '返回邏輯樹' }))],
    ['the browser back button', null],
  ])('returns to the same thought with %s', async (_, back) => {
    const { router } = open(tree)
    await userEvent.click(await card('可以聯絡老師'))
    await userEvent.click(await card('老師會回信'))
    await jump(3)
    await screen.findByText('第 3 回合・原句在這裡')
    if (back) await back()
    else await act(() => router.navigate(-1))
    const thought = await card('老師會回信')
    await waitFor(() => expect(thought).toHaveFocus())
    expect(thought).toHaveAttribute('aria-expanded', 'true')
    expect(screen.getByText('老師都會回。')).toBeInTheDocument()
  })

  it('returns to the list with the same question chosen', async () => {
    open(tree)
    await userEvent.click(await screen.findByRole('button', { name: '改看清單' }))
    await userEvent.click(within(screen.getByRole('group', { name: '想看什麼' })).getByRole('button', { name: '還沒想清楚的' }))
    const chosen = await card('還在想費用')
    await userEvent.click(chosen)
    await userEvent.click(within(chosen.closest('details')!).getByText('回到第 3 回合的對話'))
    await screen.findByText('第 3 回合・原句在這裡')
    await userEvent.click(screen.getByRole('link', { name: '返回邏輯樹' }))
    const thought = await card('還在想費用')
    await waitFor(() => expect(thought).toHaveFocus())
    expect(thought.closest('details')).toHaveAttribute('open')
    expect((await card('可以聯絡老師')).closest('details')).not.toHaveAttribute('open')
    expect(screen.getByRole('button', { name: '改看樹' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: '還沒想清楚的' })).toHaveAttribute('aria-pressed', 'true')
  })
})

describe('opening a round directly', () => {
  it('works without coming from the tree', async () => {
    open('/conversations/c1#round-1')
    expect(await screen.findByText('第 1 回合・原句在這裡')).toHaveFocus()
    await userEvent.click(screen.getByRole('link', { name: '返回邏輯樹' }))
    expect(await card('合成主張')).toHaveAttribute('aria-expanded', 'false')
  })

  it.each(['#round-0', '#round-99', '#round-x'])('shows the conversation as usual for %s', async (hash) => {
    open(`/conversations/c1${hash}`)
    expect(await screen.findByText('老師都會回。費用還不知道。')).toBeInTheDocument()
    expect(marked()).toEqual([])
  })

  it('marks nothing while the conversation is still going', async () => {
    open('/conversations/c1#round-1', { status: 'active' })
    expect(await screen.findByText('老師都會回。費用還不知道。')).toBeInTheDocument()
    expect(marked()).toEqual([])
  })
})
