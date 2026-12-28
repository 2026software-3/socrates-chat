import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { flyTo } from '@/lib/fly-to'

let view: HTMLElement
let reduced = false
beforeEach(() => {
  reduced = false
  vi.useFakeTimers({ toFake: ['requestAnimationFrame', 'cancelAnimationFrame', 'performance'] })
  vi.stubGlobal('matchMedia', () => ({ matches: reduced }))
  view = document.createElement('div')
  view.scrollTo = ((x: number, y: number) => { view.scrollLeft = x; view.scrollTop = y }) as typeof view.scrollTo
})
afterEach(() => { vi.useRealTimers(); vi.unstubAllGlobals() })

it('moves there smoothly', () => {
  flyTo(view, 0, 300)
  vi.advanceTimersByTime(200)
  expect(view.scrollTop).toBeGreaterThan(0)
  expect(view.scrollTop).toBeLessThan(300)
  vi.advanceTimersByTime(1000)
  expect(view.scrollTop).toBe(300)
})

it('jumps straight there when the system asks for less motion', () => {
  reduced = true
  flyTo(view, 0, 300)
  expect(view.scrollTop).toBe(300)
})

it.each(['pointerdown', 'wheel', 'touchstart'])('gives way as soon as the student moves the view (%s)', (event) => {
  flyTo(view, 0, 300)
  vi.advanceTimersByTime(200)
  view.dispatchEvent(new Event(event))
  const stopped = view.scrollTop
  vi.advanceTimersByTime(1000)
  expect(view.scrollTop).toBe(stopped)
})

it.each(['ArrowUp', 'Tab', 'PageDown'])('gives way when the student moves on with the keyboard (%s)', (key) => {
  flyTo(view, 0, 300)
  vi.advanceTimersByTime(200)
  document.dispatchEvent(new KeyboardEvent('keydown', { key }))
  const stopped = view.scrollTop
  vi.advanceTimersByTime(1000)
  expect(view.scrollTop).toBe(stopped)
})

it('keeps moving when a key does not move anything', () => {
  flyTo(view, 0, 300)
  vi.advanceTimersByTime(200)
  document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Shift' }))
  vi.advanceTimersByTime(1000)
  expect(view.scrollTop).toBe(300)
})

it('can be stopped, so two moves never fight', () => {
  const stop = flyTo(view, 0, 300)
  vi.advanceTimersByTime(100)
  stop()
  const stopped = view.scrollTop
  vi.advanceTimersByTime(1000)
  expect(view.scrollTop).toBe(stopped)
})
