import { act, fireEvent, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import bronze from '@/assets/achievement-badges/dialogue_path-1.svg?no-inline'
import silver from '@/assets/achievement-badges/dialogue_path-2.svg?no-inline'
import lockedOwl from '@/assets/achievement-badges/locked/sharp_reasoner-1.svg?no-inline'
import owl from '@/assets/achievement-badges/sharp_reasoner-1.svg?no-inline'
import { makeMe, mockMe, renderApp } from '@/test/render'
import { server } from '@/test/server'
import { ACHIEVEMENTS } from '@/test/student-achievements-data'

const LATER = '2026-11-05T02:05:00Z'

function preferMotion(allowed: boolean) {
  vi.stubGlobal('matchMedia', (query: string) => ({
    matches: query.includes('prefers-reduced-motion') && !allowed,
    media: query,
    addEventListener: () => {},
    removeEventListener: () => {},
  }))
}

/** Replaces the observer; the returned callbacks bring one card each into view. */
function observeScreen(visible: boolean) {
  const shown: (() => void)[] = []
  vi.stubGlobal('IntersectionObserver', class {
    private readonly show: () => void
    constructor(callback: (entries: { isIntersecting: boolean }[]) => void) {
      this.show = () => callback([{ isIntersecting: true }])
      shown.push(this.show)
    }
    observe() { if (visible) this.show() }
    disconnect() {}
  })
  return shown
}

/** The synthetic achievements with one level unlocked at `at`, or still locked. */
const withLevel = (id: string, level: number, at: string | null) => ACHIEVEMENTS.map((item) => item.id === id
  ? { ...item, levels: item.levels.map((other) => other.level === level ? { ...other, unlocked_at: at } : other) }
  : item)
const serve = (items: unknown[]) => server.use(http.get('/api/achievements', () => HttpResponse.json(items)))
const unlocking = () => [...document.querySelectorAll('[data-unlocking]')].map((card) => card.querySelector('h3')!.textContent)
const faces = () => [...document.querySelectorAll('.vedute-achievement-change > *')].map((face) => face.getAttribute('src'))

const openTab = async (name: string) => { await userEvent.click(await screen.findByRole('tab', { name })) }
async function visit(id = '00000000-0000-4000-8000-000000000001') {
  mockMe(makeMe({ student: true }, { id }))
  const view = renderApp(null, { route: '/tasks' })
  await openTab('成就')
  await screen.findByRole('heading', { name: '初試問答' })
  return view
}

describe('achievement unlock effect', () => {
  beforeEach(() => {
    preferMotion(true)
    observeScreen(true)
    server.use(
      http.get('/api/tasks', () => HttpResponse.json([])),
      http.get('/api/points', () => HttpResponse.json({ balance: 128 })),
    )
  })
  afterEach(() => { vi.unstubAllGlobals() })

  it('colours every unlocked badge on the first visit and none on the next', async () => {
    serve(ACHIEVEMENTS)
    await visit()
    expect(unlocking()).toEqual(['初試問答', '思辨之路', '連續三天', '第一桶金', '時尚入門', '持之以恆', '任務達人'])

    await openTab('任務')
    await openTab('成就')
    await screen.findByRole('heading', { name: '初試問答' })
    expect(unlocking()).toEqual([])
  })

  it('colours only what was unlocked since the last visit, from locked to colour', async () => {
    serve(ACHIEVEMENTS)
    const first = await visit()
    first.unmount()

    serve(withLevel('sharp_reasoner', 1, LATER))
    await visit()
    expect(unlocking()).toEqual(['思辨高手'])
    expect(faces()).toEqual([lockedOwl, owl])
  })

  it('changes the badge of the level before into the new one', async () => {
    serve(withLevel('dialogue_path', 2, null))
    const first = await visit()
    first.unmount()

    serve(withLevel('dialogue_path', 2, LATER))
    await visit()
    expect(unlocking()).toEqual(['思辨之路'])
    expect(faces()).toEqual([bronze, silver])
  })

  it('remembers the visit for each student on a shared browser', async () => {
    serve(ACHIEVEMENTS)
    const first = await visit()
    first.unmount()

    await visit('00000000-0000-4000-8000-000000000002')
    expect(unlocking()).toHaveLength(7)
  })

  it('is skipped by any press', async () => {
    serve(ACHIEVEMENTS)
    await visit()
    // The press counts once the effect has started listening; left alone it would outlast this wait.
    await waitFor(() => {
      fireEvent.pointerDown(document.body)
      expect(unlocking()).toEqual([])
    }, { timeout: 1000 })
    expect(faces()).toEqual([])
  })

  it('still opens the details of a card that is pressed while it plays', async () => {
    serve(ACHIEVEMENTS)
    await visit()
    expect(unlocking()).toContain('思辨之路')
    await userEvent.click(screen.getByRole('button', { name: '思辨之路' }))
    expect(await screen.findByRole('dialog', { name: '思辨之路' })).toBeInTheDocument()
    expect(unlocking()).toEqual([])
  })

  it('waits for a badge outside the screen until it is scrolled into view', async () => {
    const shown = observeScreen(false)
    serve(ACHIEVEMENTS)
    await visit()
    const playing = () => document.querySelectorAll('[data-unlocking="playing"]')
    expect(unlocking()).toHaveLength(7)
    expect(playing()).toHaveLength(0)

    fireEvent.pointerDown(document.body)
    expect(unlocking()).toHaveLength(7)
    act(() => shown[0]!())
    expect(playing()).toHaveLength(1)
  })

  it('shows the result directly when the system prefers less motion', async () => {
    preferMotion(false)
    serve(ACHIEVEMENTS)
    await visit()
    expect(unlocking()).toEqual([])
    expect(screen.getAllByText(/^已解鎖/, { selector: 'p > span' })).toHaveLength(7)
  })
})
