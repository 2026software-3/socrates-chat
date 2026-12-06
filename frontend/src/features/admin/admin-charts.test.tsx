import { screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it } from 'vitest'
import {
  HorizontalBreakdownChart,
  TimeSeriesBarChart,
  UptimeTimelineStrip,
} from '@/features/admin/admin-charts'
import { renderApp } from '@/test/render'

describe('admin-charts', () => {
  it('renders TimeSeriesBarChart with stacked segments, peak label, and empty state', async () => {
    const user = userEvent.setup()
    const { unmount } = renderApp(
      <TimeSeriesBarChart
        points={[
          {
            bucket: '2026-12-06T10:00:00Z',
            total: 10,
            segments: [
              { key: '2xx', label: '2xx', value: 8, tone: 'aerugo' },
              { key: '5xx', label: '5xx', value: 2, tone: 'error' },
            ],
            overlayValue: 120,
          },
          {
            bucket: '2026-12-06T11:00:00Z',
            total: 0,
            segments: [
              { key: '2xx', label: '2xx', value: 0, tone: 'aerugo' },
              { key: '5xx', label: '5xx', value: 0, tone: 'error' },
            ],
            overlayValue: 0,
          },
        ]}
        bucket="hour"
        ariaLabel="請求趨勢"
        overlayLabel="p95"
      />,
    )

    expect(screen.getByRole('img', { name: '請求趨勢' })).toBeInTheDocument()
    expect(screen.getByText(/最高 10/)).toBeInTheDocument()

    const firstBar = screen.getByTestId('ts-bar-0')
    await user.hover(firstBar)
    expect(screen.getByRole('status')).toHaveTextContent('2xx 8 / 5xx 2')

    unmount()
    renderApp(
      <TimeSeriesBarChart
        points={[]}
        bucket="hour"
        ariaLabel="請求趨勢"
        emptyLabel="尚無趨勢資料"
      />,
    )
    expect(screen.getByText('尚無趨勢資料')).toBeInTheDocument()
  })

  it('renders UptimeTimelineStrip slots reflecting status transitions', async () => {
    const user = userEvent.setup()
    const now = Date.now()
    renderApp(
      <UptimeTimelineStrip
        period="24h"
        status="healthy"
        statusSince={new Date(now - 12 * 3_600_000).toISOString()}
        historyAvailable
        events={[
          { status: 'unhealthy', occurred_at: new Date(now - 3 * 3_600_000).toISOString(), failure: 'timeout' },
          { status: 'healthy', occurred_at: new Date(now - 2 * 3_600_000).toISOString(), failure: null },
        ]}
      />,
    )

    const timeline = screen.getByRole('img', { name: '狀態時間軸' })
    const slots = timeline.querySelectorAll('g[data-testid^="uptime-slot-"]')
    expect(slots.length).toBe(24)
    await user.hover(slots[23]!)
    expect(screen.getByRole('status')).toHaveTextContent('正常')
  })

  it('renders HorizontalBreakdownChart links with counts and percentages', () => {
    renderApp(
      <HorizontalBreakdownChart
        items={[
          {
            key: 'ai:timeout',
            label: '逾時',
            sublabel: 'AI',
            count: 3,
            tone: 'error',
            to: '/admin/diagnostics?kind=ai&failure_class=timeout',
          },
        ]}
        emptyLabel="無失敗"
      />,
    )

    const link = screen.getByRole('link', { name: /逾時/ })
    expect(link).toHaveAttribute('href', '/admin/diagnostics?kind=ai&failure_class=timeout')
    expect(link).toHaveTextContent('3 (100%)')
  })
})
