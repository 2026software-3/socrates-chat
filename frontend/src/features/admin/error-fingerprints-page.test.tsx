import { screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { describe, expect, it } from 'vitest'
import { ErrorFingerprintsPage } from '@/features/admin/error-fingerprints-page'
import type { ErrorFingerprintItem, ErrorFingerprintList } from '@/features/admin/trace-model'
import { apiError, makeMe, mockMe, renderApp } from '@/test/render'
import { server } from '@/test/server'

const TRACE_ID = '4bf92f3577b34da6a3ce929d0e0e4736'

const hot: ErrorFingerprintItem = {
  fingerprint: '0123456789abcdef',
  level: 'error',
  target: 'socrates_chat_backend::ai',
  location: 'src/ai.rs:412',
  class: 'timeout',
  error_code: 'ai_unavailable',
  first_seen: '2026-12-01T00:00:00Z',
  last_seen: '2026-12-03T02:00:00Z',
  total: 12,
  last_trace_id: TRACE_ID,
  trend: [
    { bucket: '2026-12-03T00:00:00Z', count: 5 },
    { bucket: '2026-12-03T01:00:00Z', count: 0 },
    { bucket: '2026-12-03T02:00:00Z', count: 7 },
  ],
}

const quiet: ErrorFingerprintItem = {
  fingerprint: 'fedcba9876543210',
  level: 'warn',
  target: 'socrates_chat_backend::mail',
  location: 'src/mail.rs:88',
  class: null,
  error_code: null,
  first_seen: '2026-12-02T00:00:00Z',
  last_seen: '2026-12-02T05:00:00Z',
  total: 1234,
  last_trace_id: null,
  trend: [],
}

function mockFingerprints(respond: (period: string, level: string | null) => Response) {
  const requests: { period: string; level: string | null }[] = []
  server.use(
    http.get('/api/admin/error-fingerprints', ({ request }) => {
      const sp = new URL(request.url).searchParams
      const period = sp.get('period') ?? ''
      const level = sp.get('level')
      requests.push({ period, level })
      return respond(period, level)
    }),
  )
  return requests
}

const body = (period: ErrorFingerprintList['period'], items: ErrorFingerprintItem[], bucket: 'hour' | 'day' = 'hour') =>
  HttpResponse.json({ period, bucket, items })

describe('ErrorFingerprintsPage', () => {
  it('lists fingerprints with counts, labels, trend and a link to the latest trace', async () => {
    mockMe(makeMe({ admin: true }))
    mockFingerprints((period) => body(period as '24h', [hot, quiet]))

    renderApp(<ErrorFingerprintsPage />, { route: '/admin/diagnostics/fingerprints' })

    expect(await screen.findByRole('heading', { level: 1, name: '錯誤指紋' })).toBeInTheDocument()
    const list = await screen.findByRole('list', { name: '錯誤指紋' })
    const [first, second] = within(list).getAllByRole('listitem')
    expect(within(first!).getByText('src/ai.rs:412')).toBeInTheDocument()
    const errorBadge = within(first!).getByText('ERROR')
    expect(errorBadge).toBeInTheDocument()
    expect(errorBadge.className).toContain('text-error')
    expect(within(first!).getByText('12 次')).toBeInTheDocument()
    expect(within(first!).getByText('timeout · ai_unavailable')).toBeInTheDocument()
    expect(within(first!).getByRole('img', { name: '逐小時趨勢，單小時最高 7 次' })).toBeInTheDocument()
    expect(within(first!).getByRole('link', { name: '查看最近一次追蹤' })).toHaveAttribute(
      'href',
      `/admin/traces/${TRACE_ID}`,
    )

    const warnBadge = within(second!).getByText('WARN')
    expect(warnBadge).toBeInTheDocument()
    expect(warnBadge.className).toContain('text-ochra')
    expect(within(second!).getByText('1,234 次')).toBeInTheDocument()
    expect(within(second!).queryByRole('link', { name: '查看最近一次追蹤' })).not.toBeInTheDocument()
    expect(within(second!).queryByRole('img')).not.toBeInTheDocument()
  })

  it('describes a daily trend for the 30-day view and refetches when the period or level changes', async () => {
    mockMe(makeMe({ admin: true }))
    const requests = mockFingerprints((period, level) => {
      const items = level === 'warn' ? [quiet] : [hot]
      return period === '30d' ? body('30d', items, 'day') : body(period as '24h', items)
    })
    const user = userEvent.setup()

    renderApp(<ErrorFingerprintsPage />, { route: '/admin/diagnostics/fingerprints' })
    await screen.findByRole('list', { name: '錯誤指紋' })
    expect(requests.map((r) => r.period)).toEqual(['24h'])

    await user.click(screen.getByRole('button', { name: '最近 7 天' }))
    await waitFor(() => expect(requests.map((r) => r.period)).toContain('7d'))

    await user.click(screen.getByRole('button', { name: '最近 30 天' }))
    expect(await screen.findByRole('img', { name: '逐日趨勢，單日最高 7 次' })).toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: '僅 WARN' }))
    await waitFor(() => expect(requests[requests.length - 1]).toEqual({ period: '30d', level: 'warn' }))
    expect(await screen.findByText('src/mail.rs:88')).toBeInTheDocument()
  })

  it('restores the period from the URL and ignores unknown values', async () => {
    mockMe(makeMe({ admin: true }))
    const requests = mockFingerprints((period) => body(period as '7d', [hot]))

    const first = renderApp(<ErrorFingerprintsPage />, { route: '/admin/diagnostics/fingerprints?period=7d&level=error' })
    await screen.findByRole('list', { name: '錯誤指紋' })
    expect(requests).toEqual([{ period: '7d', level: 'error' }])
    first.unmount()

    renderApp(<ErrorFingerprintsPage />, { route: '/admin/diagnostics/fingerprints?period=forever&level=debug' })
    await waitFor(() =>
      expect(requests).toEqual([
        { period: '7d', level: 'error' },
        { period: '24h', level: null },
      ]),
    )
  })

  it('shows an empty state, and the note says only counts and locations are kept', async () => {
    mockMe(makeMe({ admin: true }))
    mockFingerprints((period) => body(period as '24h', []))

    renderApp(<ErrorFingerprintsPage />, { route: '/admin/diagnostics/fingerprints' })

    expect(await screen.findByText('這段期間沒有 WARN 或 ERROR 事件。')).toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: '錯誤指紋說明' }))
    expect(await screen.findByRole('tooltip')).toHaveTextContent(/只記次數與位置/)
  })

  it('shows the request ID on failure and recovers on retry', async () => {
    mockMe(makeMe({ admin: true }))
    let calls = 0
    mockFingerprints((period) =>
      ++calls === 1 ? apiError(500, 'internal_error', 'req-fp-1') : body(period as '24h', [hot]),
    )
    const user = userEvent.setup()

    renderApp(<ErrorFingerprintsPage />, { route: '/admin/diagnostics/fingerprints' })

    expect(await screen.findByText(/req-fp-1/)).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: '重試' }))
    expect(await screen.findByRole('list', { name: '錯誤指紋' })).toBeInTheDocument()
  })
})
