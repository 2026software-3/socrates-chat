import { describe, expect, it } from 'vitest'
import {
  TRACE_FILTERS_EMPTY,
  formatMs,
  isTraceId,
  layoutSpans,
  traceFiltersFromParams,
  traceFiltersToParams,
  type TraceSpan,
} from '@/features/admin/trace-model'

const T0 = Date.parse('2026-12-03T00:00:00.000Z')
const at = (ms: number) => new Date(T0 + ms).toISOString()

function span(id: string, parent: string | null, startMs: number, durationMs: number, extra: Partial<TraceSpan> = {}): TraceSpan {
  return {
    span_id: id,
    parent_span_id: parent,
    kind: parent === null ? 'request' : 'component',
    name: parent === null ? 'GET /api/x' : `child-${id}`,
    component: null,
    operation: null,
    target: null,
    route: null,
    http_status: null,
    status: 'ok',
    failure_class: null,
    started_at: at(startMs),
    duration_ms: durationMs,
    truncated: false,
    ...extra,
  }
}

describe('layoutSpans', () => {
  it('orders spans depth-first under their parent and indents by depth', () => {
    const rows = layoutSpans([
      span('c2', 'a', 300, 50),
      span('a', null, 0, 1000),
      span('c1', 'a', 100, 100),
      span('g1', 'c1', 120, 20),
    ])
    expect(rows.map((r) => [r.span.span_id, r.depth])).toEqual([
      ['a', 0],
      ['c1', 1],
      ['g1', 2],
      ['c2', 1],
    ])
  })

  it('positions each bar as a percentage of the whole trace', () => {
    const rows = layoutSpans([span('a', null, 0, 1000), span('c1', 'a', 250, 500)])
    expect(rows[0]).toMatchObject({ offsetPct: 0, widthPct: 100, offsetMs: 0 })
    expect(rows[1]).toMatchObject({ offsetPct: 25, widthPct: 50, offsetMs: 250 })
  })

  it('stretches the scale when a child ends after the root and never lets a bar overflow', () => {
    const rows = layoutSpans([span('a', null, 0, 100), span('c1', 'a', 50, 150)])
    expect(rows[0]?.widthPct).toBeCloseTo(50)
    expect(rows[1]?.offsetPct).toBeCloseTo(25)
    for (const row of rows) expect(row.offsetPct + row.widthPct).toBeLessThanOrEqual(100.0001)
  })

  it('keeps zero-length spans visible with a minimum width', () => {
    const rows = layoutSpans([span('a', null, 0, 1000), span('c1', 'a', 10, 0)])
    expect(rows[1]?.widthPct).toBeGreaterThan(0)
  })

  it('marks siblings whose time ranges overlap as parallel, and sequential ones as not', () => {
    const rows = layoutSpans([
      span('a', null, 0, 1000),
      span('p1', 'a', 100, 300),
      span('p2', 'a', 200, 300),
      span('s1', 'a', 700, 100),
    ])
    const byId = Object.fromEntries(rows.map((r) => [r.span.span_id, r.parallel]))
    expect(byId).toEqual({ a: false, p1: true, p2: true, s1: false })
  })

  it('treats spans whose parent was dropped (truncated trace) as roots instead of losing them', () => {
    const rows = layoutSpans([span('a', null, 0, 1000), span('orphan', 'missing', 400, 100)])
    expect(rows.map((r) => [r.span.span_id, r.depth])).toEqual([
      ['a', 0],
      ['orphan', 0],
    ])
  })

  it('returns nothing for an empty trace and does not loop on a self-parented span', () => {
    expect(layoutSpans([])).toEqual([])
    expect(layoutSpans([span('x', 'x', 0, 10)]).map((r) => r.span.span_id)).toEqual(['x'])
  })
})

describe('formatMs', () => {
  it('shows milliseconds below one second and seconds above', () => {
    expect(formatMs(0)).toBe('0 ms')
    expect(formatMs(842)).toBe('842 ms')
    expect(formatMs(2500)).toBe('2.50 s')
  })
})

describe('trace ids and filters', () => {
  it('accepts only 32 lowercase hex digits that are not all zero', () => {
    expect(isTraceId('4bf92f3577b34da6a3ce929d0e0e4736')).toBe(true)
    expect(isTraceId('4BF92F3577B34DA6A3CE929D0E0E4736')).toBe(false)
    expect(isTraceId('4bf92f3577b34da6a3ce929d0e0e473')).toBe(false)
    expect(isTraceId('0'.repeat(32))).toBe(false)
    expect(isTraceId('g'.repeat(32))).toBe(false)
  })

  it('round-trips filters through URL params and drops invalid values', () => {
    const filters = {
      from: '2026-12-01T00:00:00.000Z',
      to: '2026-12-03T00:00:00.000Z',
      route: '/api/x/{id}',
      status: 'error' as const,
      min_duration_ms: '500',
      sort: 'newest' as const,
    }
    expect(traceFiltersFromParams(traceFiltersToParams(filters))).toEqual(filters)
    const bad = traceFiltersFromParams(new URLSearchParams('status=weird&min_duration_ms=-3&sort=random'))
    expect(bad).toEqual(TRACE_FILTERS_EMPTY)
  })
})
