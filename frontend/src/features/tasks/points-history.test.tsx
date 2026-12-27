import { screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { beforeEach, describe, expect, it } from 'vitest'
import type { Lang } from '@/i18n/define'
import { makeMe, mockMe, renderApp } from '@/test/render'
import { server } from '@/test/server'

const DAY = 86_400_000
const taipeiDate = (time: number) => new Intl.DateTimeFormat('en-CA', { timeZone: 'Asia/Taipei' }).format(time)

/** Noon in Taipei, so the entry stays on that day in every time zone the tests run in. */
const at = (daysAgo: number) => new Date(`${taipeiDate(Date.now() - daysAgo * DAY)}T12:00:00+08:00`).toISOString()

const entry = (source: string, delta: number, balance: number, daysAgo: number, period: string | null = null) =>
  ({ source, delta, balance_after: balance, created_at: at(daysAgo), task_period: period })

const entries = [
  entry('task', 5, 1285, 0, 'daily'),
  entry('purchase', -40, 1280, 0),
  entry('task', 20, 1320, 1, 'weekly'),
  entry('achievement', 10, 1300, 3),
  entry('admin_adjustment', -3, 1290, 3),
  entry('conversation', 10, 1293, 3),
]

const days = (values: Record<number, [number, number]> = {}) => Array.from({ length: 7 }, (_, i) => {
  const [earned, spent] = values[6 - i] ?? [0, 0]
  return { date: taipeiDate(Date.now() - (6 - i) * DAY), earned, spent }
})

const page = (items: unknown[], next_cursor: string | null = null) => HttpResponse.json({ items, next_cursor })
const failure = () => HttpResponse.json({ error: { code: 'internal', request_id: 'history-test' } }, { status: 500 })

async function openHistory(lang: Lang = 'zh-TW', tab = '紀錄') {
  mockMe(makeMe({ student: true }, { language: lang }))
  renderApp(null, { route: '/tasks', lang })
  await userEvent.click(await screen.findByRole('tab', { name: tab }))
  return screen.getByRole('tabpanel')
}

describe('points history', () => {
  beforeEach(() => {
    server.use(
      http.get('/api/tasks', () => HttpResponse.json([])),
      http.get('/api/points', () => HttpResponse.json({ balance: 1285 })),
      http.get('/api/points/daily', () => HttpResponse.json(days({ 0: [5, 40], 3: [20, 3] }))),
      http.get('/api/points/history', () => page(entries)),
    )
  })

  it('groups entries by day with their category, change and balance', async () => {
    const panel = await openHistory()

    const today = await within(panel).findByRole('region', { name: /^今天 · / })
    const rows = within(today).getAllByRole('listitem')
    expect(rows).toHaveLength(2)
    expect(rows[0]).toHaveTextContent(/每日任務.*12:00.*\+ 5.*餘額 1,285/)
    expect(rows[1]).toHaveTextContent(/商店兌換.*− 40.*餘額 1,280/)
    expect(within(panel).getByRole('region', { name: /^昨天 · / })).toHaveTextContent(/每週任務.*\+ 20/)
    const older = within(panel).getAllByRole('region').at(-1)!
    expect(older).toHaveTextContent(/成就解鎖.*點數調整.*− 3.*完成對話/)
    expect(within(panel).getAllByRole('region')).toHaveLength(3)
  })

  it('describes the earned and spent points of each of the last seven days', async () => {
    const panel = await openHistory()

    const chart = await within(panel).findByRole('list', { name: '近七天點數走勢' })
    const items = within(chart).getAllByRole('listitem')
    expect(items).toHaveLength(7)
    expect(items[6]).toHaveTextContent(/獲得 5.*花費 40/)
    expect(items[3]).toHaveTextContent(/獲得 20.*花費 3/)
  })

  it('asks the server for only earned or spent entries', async () => {
    server.use(http.get('/api/points/history', ({ request }) => {
      const direction = new URL(request.url).searchParams.get('direction')
      return page(entries.filter((e) => direction === null || (direction === 'earned' ? e.delta > 0 : e.delta < 0)))
    }))
    const panel = await openHistory()
    expect(await within(panel).findByText('完成對話')).toBeInTheDocument()

    await userEvent.click(within(panel).getByRole('button', { name: '花費' }))
    await waitFor(() => expect(within(panel).queryByText('完成對話')).not.toBeInTheDocument())
    expect(await within(panel).findByText('商店兌換')).toBeInTheDocument()
    expect(within(panel).getByRole('button', { name: '花費' })).toHaveAttribute('aria-pressed', 'true')

    await userEvent.click(within(panel).getByRole('button', { name: '獲得' }))
    expect(await within(panel).findByText('完成對話')).toBeInTheDocument()
    expect(within(panel).queryByText('商店兌換')).not.toBeInTheDocument()
  })

  it('loads older entries into the same day group', async () => {
    server.use(http.get('/api/points/history', ({ request }) =>
      new URL(request.url).searchParams.get('cursor') === 'next' ? page(entries.slice(1, 2)) : page(entries.slice(0, 1), 'next')))
    const panel = await openHistory()

    await userEvent.click(await within(panel).findByRole('button', { name: '載入更多' }))
    expect(await within(panel).findByText('商店兌換')).toBeInTheDocument()
    expect(within(panel).getAllByRole('region')).toHaveLength(1)
    expect(within(panel).queryByRole('button', { name: '載入更多' })).not.toBeInTheDocument()
  })

  it('shows an empty state without empty day groups', async () => {
    server.use(
      http.get('/api/points/daily', () => HttpResponse.json(days())),
      http.get('/api/points/history', () => page([])),
    )
    const panel = await openHistory()

    expect(await within(panel).findByText('還沒有點數紀錄。完成一場對話就會獲得點數。')).toBeInTheDocument()
    expect(within(panel).queryByRole('region')).not.toBeInTheDocument()

    await userEvent.click(within(panel).getByRole('button', { name: '花費' }))
    expect(await within(panel).findByText('沒有符合篩選的紀錄。')).toBeInTheDocument()
  })

  it('offers a retry when the entries or the chart cannot be loaded', async () => {
    let broken = true
    server.use(
      http.get('/api/points/daily', () => broken ? failure() : HttpResponse.json(days())),
      http.get('/api/points/history', () => broken ? failure() : page(entries)),
    )
    const panel = await openHistory()

    await waitFor(() => expect(within(panel).getAllByRole('alert')).toHaveLength(2))
    expect(within(panel).queryByText(/還沒有點數紀錄/)).not.toBeInTheDocument()
    broken = false
    for (const retry of within(panel).getAllByRole('button', { name: '重試' })) await userEvent.click(retry)
    expect(await within(panel).findByText('完成對話')).toBeInTheDocument()
    expect(await within(panel).findByRole('list', { name: '近七天點數走勢' })).toBeInTheDocument()
    expect(within(panel).queryByRole('alert')).not.toBeInTheDocument()
  })

  it.each([
    ['en', 'History', 'Dialogue completed', 'Balance 1,293'],
    ['es', 'Historial', 'Diálogo completado', 'Saldo 1293'],
  ] as const)('translates the entries into %s', async (lang, tab, label, balance) => {
    const panel = await openHistory(lang, tab)
    expect(await within(panel).findByText(label)).toBeInTheDocument()
    expect(within(panel).getByText(balance)).toBeInTheDocument()
  })
})
