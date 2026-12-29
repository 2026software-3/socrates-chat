import { useRef, useState } from 'react'
import { fireEvent, render, screen } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { RequestChart } from '@/features/admin/request-chart'
import { I18nProvider } from '@/i18n'
import { startingShares, useChartMotion } from './chart-motion'
import { Expand } from './expand'
import { StackBar } from './stack-bar'
import { SkeletonRegion } from './skeleton'
import { SlidingList } from './sliding-list'

type Call = { element: Element; frames: Keyframe[]; animation: { onfinish?: () => void } }
let calls: Call[]
let reduced: boolean

beforeEach(() => {
  calls = []
  reduced = false
  vi.stubGlobal('matchMedia', () => ({ matches: reduced, addEventListener() {}, removeEventListener() {} }))
  Element.prototype.animate = function (this: Element, frames: Keyframe[]) {
    const animation: Call['animation'] & { cancel: () => void; playState: string } = { cancel() {}, playState: 'running' }
    calls.push({ element: this, frames, animation })
    return animation
  } as unknown as Element['animate']
  Element.prototype.getAnimations = () => []
  return () => {
    vi.unstubAllGlobals()
    vi.restoreAllMocks()
    Reflect.deleteProperty(Element.prototype, 'animate')
  }
})

describe('startingShares', () => {
  it('keeps the total when a part is gone, and starts a new part at zero', () => {
    const before = new Map([['blue', 40], ['ochre', 35], ['green', 25]])
    expect(startingShares(before, ['blue', 'ochre'])).toEqual([40, 60])
    expect(startingShares(before, ['blue', 'ochre', 'green', 'grey'])).toEqual([40, 35, 25, 0])
  })
})

describe('Expand', () => {
  function Example() {
    const [open, setOpen] = useState(false)
    return <><button onClick={() => setOpen(!open)}>切換</button><Expand open={open}>說明</Expand></>
  }

  it('leaves the page only after the closing motion, and cannot be used meanwhile', () => {
    render(<Example />)
    fireEvent.click(screen.getByRole('button'))
    expect(screen.getByText('說明')).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button'))
    expect(screen.getByText('說明').parentElement).toHaveAttribute('inert')
    calls.at(-1)!.animation.onfinish!()
    return vi.waitFor(() => expect(screen.queryByText('說明')).not.toBeInTheDocument())
  })

  it('opens and closes at once with reduced motion', () => {
    reduced = true
    render(<Example />)
    fireEvent.click(screen.getByRole('button'))
    fireEvent.click(screen.getByRole('button'))
    expect(screen.queryByText('說明')).not.toBeInTheDocument()
    expect(calls).toHaveLength(0)
  })
})

describe('SkeletonRegion', () => {
  function load(waited: number) {
    const clock = vi.spyOn(performance, 'now').mockReturnValue(1000)
    const page = (ready: boolean) => <section>{ready ? <p>內容</p> : <SkeletonRegion loadingLabel="載入中"><i /></SkeletonRegion>}</section>
    const { rerender } = render(page(false))
    clock.mockReturnValue(1000 + waited)
    rerender(page(true))
  }

  it('fades in what replaces it, but not after a very quick load', async () => {
    load(900)
    await Promise.resolve()
    expect(calls.map(({ element }) => element)).toEqual([screen.getByText('內容')])
    calls = []
    document.body.replaceChildren()
    load(100)
    await Promise.resolve()
    expect(calls).toHaveLength(0)
  })
})

describe('SlidingList', () => {
  it('fades in new rows and leaves an unchanged list alone', () => {
    const list = (rows: string[]) => <SlidingList>{rows.map((row) => <li key={row}>{row}</li>)}</SlidingList>
    const { rerender } = render(list(['a', 'b']))
    rerender(list(['a', 'b']))
    expect(calls).toHaveLength(0)
    rerender(list(['a', 'c', 'b']))
    expect(calls.map(({ element }) => element.textContent)).toEqual(['c'])
  })
  it('leaves rows that did not move alone when more are loaded', () => {
    const list = (rows: string[]) => <SlidingList>{rows.map((row) => <li key={row}><button>{row}</button></li>)}</SlidingList>
    const { rerender } = render(list(['a', 'b']))
    screen.getByRole('button', { name: 'b' }).focus()
    rerender(list(['a', 'b', 'c', 'd']))
    expect(calls.map(({ element }) => element.textContent)).toEqual(['c', 'd'])
    expect(screen.getByRole('button', { name: 'b' })).toHaveFocus()
  })

  it('does not move anything with reduced motion', () => {
    reduced = true
    const { rerender } = render(<SlidingList><li key="a">a</li></SlidingList>)
    rerender(<SlidingList><li key="b">b</li><li key="a">a</li></SlidingList>)
    expect(calls).toHaveLength(0)
  })
})

describe('charts', () => {
  function Dot({ x }: { x: number }) {
    const chart = useRef<SVGSVGElement>(null)
    useChartMotion(chart)
    return <svg ref={chart}><circle data-testid="dot" data-chart-mark="" cx={x} cy={5} /></svg>
  }

  it('continues from where a mark is now when the value changes again', () => {
    let progress = 0.5
    Element.prototype.animate = (() => ({
      cancel() {}, effect: { getComputedTiming: () => ({ progress }) },
    })) as unknown as Element['animate']
    const { rerender } = render(<Dot x={0} />)
    rerender(<Dot x={100} />)
    expect(screen.getByTestId('dot')).toHaveAttribute('cx', '50.0')
    progress = 0
    rerender(<Dot x={20} />)
    expect(screen.getByTestId('dot')).toHaveAttribute('cx', '50.0')
  })

  it('shows the new value at once with reduced motion', () => {
    reduced = true
    const { rerender } = render(<Dot x={0} />)
    rerender(<Dot x={100} />)
    expect(screen.getByTestId('dot')).toHaveAttribute('cx', '100')
    expect(calls).toHaveLength(0)
  })

  it('keeps the bars of a background refresh, and draws another period again', () => {
    const chart = (total: number, range: number) => (
      <I18nProvider>
        <RequestChart bucket="hour" range={range} points={[{ bucket: '2026-11-02T00:00:00Z', total, status_2xx: total, status_3xx: 0, status_4xx: 0, status_5xx: 0, p95_ms: 10 }]} />
      </I18nProvider>
    )
    const { container, rerender } = render(chart(3, 1))
    const bar = container.querySelector('.vedute-chart-rise')
    rerender(chart(8, 1))
    expect(container.querySelector('.vedute-chart-rise')).toBe(bar)
    rerender(chart(8, 7))
    expect(container.querySelector('.vedute-chart-rise')).not.toBe(bar)
  })

  it('does not move a proportion bar when a refresh brings the same numbers', () => {
    const bar = (first: number) => (
      <StackBar segments={[{ label: 'a', value: first, tone: 'caeruleum' }, { label: 'b', value: 1, tone: 'ochra' }]} />
    )
    const { rerender } = render(bar(1))
    rerender(bar(1))
    expect(calls).toHaveLength(0)
    rerender(bar(3))
    expect(calls).toHaveLength(2)
  })
})
