import { fireEvent, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { makeMe, mockMe, renderApp } from '@/test/render'
import { server } from '@/test/server'

const task = { period: 'daily', condition: 'conversations', goal: 1, reward: 5, period_start: '2026-12-21', progress: 1 }

const periodOf = (id: string) => id.startsWith('weekly') ? 'weekly' : 'daily'

function preferMotion(allowed: boolean) {
  vi.stubGlobal('matchMedia', (query: string) => ({
    matches: query.includes('prefers-reduced-motion') && !allowed,
    media: query,
    addEventListener: () => {},
    removeEventListener: () => {},
  }))
}

function serve(claimed: Record<string, boolean>, refuse = false) {
  server.use(
    http.get('/api/points', () => HttpResponse.json({ balance: 128 })),
    http.get('/api/tasks', () => HttpResponse.json(Object.entries(claimed).map(([id, done]) => ({ ...task, id, period: periodOf(id), claimed: done })))),
    http.post('/api/tasks/:id/claim', ({ params }) => {
      if (refuse) return HttpResponse.json({ error: { code: 'internal', request_id: 'r' } }, { status: 500 })
      const id = String(params.id)
      claimed[id] = true
      return HttpResponse.json({ ...task, id, period: periodOf(id), claimed: true })
    }),
  )
}

const effect = () => document.querySelector('.vedute-claim-effect')
const cardOf = (name: string) => screen.getByRole('heading', { name }).closest('article')!
const claimFirst = async () => userEvent.click((await screen.findAllByRole('button', { name: '領取獎勵' }))[0]!)
const celebrating = () => [...document.querySelectorAll<HTMLElement>('[data-celebrate]')]
  .map((card) => [within(card).getByRole('heading').textContent, card.style.getPropertyValue('--step')])
const announced = (text: string) => waitFor(() => {
  expect(screen.getAllByRole('status').some((status) => status.textContent === text)).toBe(true)
})

describe('claim effect', () => {
  beforeEach(() => { mockMe(makeMe({ student: true })) })
  afterEach(() => { vi.unstubAllGlobals() })

  it('throws coins and stamps the claimed card, hidden from assistive technology', async () => {
    preferMotion(true)
    serve({ daily_dialogue: false, daily_second_dialogue: false, daily_practice: false })
    renderApp(null, { route: '/tasks' })
    await claimFirst()

    await waitFor(() => expect(effect()).toBeInTheDocument())
    expect(effect()).toHaveAttribute('aria-hidden', 'true')
    const card = cardOf('每日對話')
    await waitFor(() => expect(card).toHaveAttribute('data-stamped'))
    expect(document.querySelectorAll('[data-stamped]')).toHaveLength(1)
    await announced('已領取獎勵，獲得 5 點。')
  })

  it('is skipped by any key or press', async () => {
    preferMotion(true)
    serve({ daily_dialogue: false, daily_practice: false })
    renderApp(null, { route: '/tasks' })
    await claimFirst()
    await waitFor(() => expect(effect()).toBeInTheDocument())

    fireEvent.pointerDown(document.body)
    expect(effect()).not.toBeInTheDocument()
    expect(document.querySelector('[data-stamped]')).not.toBeInTheDocument()
  })

  it('rings the daily cards in order when the last daily task is claimed', async () => {
    preferMotion(true)
    serve({ daily_dialogue: true, daily_second_dialogue: false, daily_practice: true, weekly_dialogue: true })
    renderApp(null, { route: '/tasks' })
    await claimFirst()

    await announced('今天的任務都完成了！獲得 5 點。')
    expect(celebrating()).toEqual([['每日對話', '0'], ['再想一題', '1'], ['自主練習', '2']])

    fireEvent.keyDown(document.body, { key: 'a' })
    expect(celebrating()).toEqual([])
    expect(effect()).not.toBeInTheDocument()
  })

  it.each([
    ['another daily task is still unclaimed', { daily_dialogue: false, daily_second_dialogue: false, daily_practice: true }],
    ['a weekly task is claimed', { daily_dialogue: true, daily_practice: true, weekly_dialogue: false }],
  ])('does not ring the cards when %s', async (_, claimed) => {
    preferMotion(true)
    serve(claimed)
    renderApp(null, { route: '/tasks' })
    await claimFirst()

    await waitFor(() => expect(effect()).toBeInTheDocument())
    expect(celebrating()).toEqual([])
  })

  it('does not ring the cards again after a reload', async () => {
    preferMotion(true)
    serve({ daily_dialogue: true, daily_second_dialogue: true, daily_practice: true })
    renderApp(null, { route: '/tasks' })

    expect(await screen.findAllByText('已領取')).toHaveLength(3)
    expect(celebrating()).toEqual([])
  })

  it('does not play when the server refuses the claim', async () => {
    preferMotion(true)
    serve({ daily_dialogue: true, daily_practice: false }, true)
    renderApp(null, { route: '/tasks' })
    await claimFirst()

    expect(await screen.findByRole('button', { name: '關閉通知' })).toBeInTheDocument()
    expect(effect()).not.toBeInTheDocument()
    expect(celebrating()).toEqual([])
  })

  it('shows the result directly when the system prefers less motion', async () => {
    preferMotion(false)
    serve({ daily_dialogue: true, daily_practice: false })
    renderApp(null, { route: '/tasks' })
    await claimFirst()

    await announced('今天的任務都完成了！獲得 5 點。')
    expect(await within(cardOf('自主練習')).findByText('已領取')).toBeInTheDocument()
    expect(effect()).not.toBeInTheDocument()
    expect(document.querySelector('[data-stamped]')).not.toBeInTheDocument()
    expect(celebrating()).toEqual([])
  })
})
