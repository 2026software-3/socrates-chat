import { fireEvent, render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it } from 'vitest'
import { I18nProvider } from '@/i18n'
import { RequestChart } from '@/features/admin/request-chart'
import type { HourlyRequestPoint } from '@/features/admin/service-health-model'
import { renderApp } from '@/test/render'

const point = (hour: number, overrides: Partial<HourlyRequestPoint> = {}): HourlyRequestPoint => ({
  bucket: `2026-12-03T0${hour}:00:00Z`,
  total: 50, status_2xx: 45, status_3xx: 2, status_4xx: 2, status_5xx: 1, p95_ms: 420,
  ...overrides,
})
const POINTS = [
  point(1),
  point(2, { total: 0, status_2xx: 0, status_3xx: 0, status_4xx: 0, status_5xx: 0, p95_ms: 0 }),
  point(3, { total: 1200, status_2xx: 1200, status_3xx: 0, status_4xx: 0, status_5xx: 0, p95_ms: 900 }),
]
const chart = () => screen.getByRole('slider', { name: '請求與延遲趨勢' })

describe('RequestChart', () => {
  it('reads every bucket with the keyboard', async () => {
    const user = userEvent.setup()
    renderApp(<RequestChart points={POINTS} bucket="hour" />)
    expect(screen.getByText(/共 1,250 次請求/)).toBeInTheDocument()

    await user.tab()
    expect(screen.getByRole('button', { name: '請求與延遲趨勢說明' })).toHaveFocus()
    expect(await screen.findByRole('tooltip')).toHaveTextContent('用左右方向鍵看每一格')
    await user.tab()
    await user.tab()
    expect(chart()).toHaveFocus()
    await user.keyboard('{ArrowLeft}')
    expect(chart()).toHaveAttribute('aria-valuenow', '2')
    expect(chart().getAttribute('aria-valuetext')).toMatch(/0 次請求.*p95 尚無資料/)
    await user.keyboard('{Home}')
    expect(chart().getAttribute('aria-valuetext')).toMatch(/50 次請求.*4xx 2.*5xx 1.*p95 420 毫秒/)
    await user.keyboard('{ArrowLeft}')
    expect(chart()).toHaveAttribute('aria-valuenow', '1')
    await user.keyboard('{End}')
    expect(chart()).toHaveAttribute('aria-valuenow', '3')
    await user.keyboard('{Escape}')
    expect(screen.getByText(/共 1,250 次請求/)).toBeInTheDocument()
  })

  it('reads a bucket by touch or pointer', () => {
    renderApp(<RequestChart points={POINTS} bucket="hour" />)
    fireEvent.pointerDown(chart(), { clientX: 60 })
    expect(chart()).toHaveAttribute('aria-valuenow', '1')
  })

  it('offers the same numbers as a table', async () => {
    const user = userEvent.setup()
    renderApp(<RequestChart points={POINTS} bucket="hour" />)
    expect(screen.queryByRole('table')).not.toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: '看表格' }))
    const rows = within(screen.getByRole('table', { name: '請求與延遲趨勢' })).getAllByRole('row')
    expect(rows).toHaveLength(4)
    expect(within(rows[1]!).getAllByRole('cell').map((cell) => cell.textContent)).toEqual(['50', '47', '2', '1', '420'])
    expect(within(rows[2]!).getAllByRole('cell').at(-1)).toHaveTextContent('–')
    await user.click(screen.getByRole('button', { name: '收起表格' }))
    expect(screen.queryByRole('table')).not.toBeInTheDocument()
  })

  it('says so when there were no requests', () => {
    renderApp(<RequestChart points={[]} bucket="hour" />)
    expect(screen.getByText('期間內尚無請求統計。')).toBeInTheDocument()
    expect(screen.queryByRole('slider')).not.toBeInTheDocument()
  })

  it('keeps the bars of a background refresh, and draws another period again', () => {
    const chart = (total: number, range: number) => (
      <I18nProvider>
        <RequestChart bucket="hour" range={range} points={POINTS.map((point) => ({ ...point, total }))} />
      </I18nProvider>
    )
    const { container, rerender } = render(chart(3, 1))
    const bar = container.querySelector('.vedute-chart-rise')
    expect(bar).not.toBeNull()
    rerender(chart(8, 1))
    expect(container.querySelector('.vedute-chart-rise')).toBe(bar)
    rerender(chart(8, 7))
    expect(container.querySelector('.vedute-chart-rise')).not.toBe(bar)
  })
})
