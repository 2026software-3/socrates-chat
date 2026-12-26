import { act, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { PointsBalance } from './points-balance'

const rolling = () => document.querySelector('.vedute-points-rolling')
const format = (points: number) => `${points} 點`

beforeEach(() => {
  vi.useFakeTimers()
  vi.stubGlobal('matchMedia', () => ({ matches: false, addEventListener: () => {}, removeEventListener: () => {} }))
})
afterEach(() => { vi.useRealTimers(); vi.unstubAllGlobals() })

it('counts up to a higher balance while the final value stays in the text', () => {
  const { rerender } = render(<PointsBalance value={128} format={format} />)
  expect(rolling()).not.toBeInTheDocument()

  rerender(<PointsBalance value={133} format={format} />)
  expect(screen.getByText('133 點')).toBeInTheDocument()
  expect(rolling()).toHaveTextContent('128 點')
  expect(rolling()).toHaveAttribute('aria-hidden', 'true')

  act(() => { vi.advanceTimersByTime(3000) })
  expect(rolling()).not.toBeInTheDocument()
})

it('shows a lower balance directly', () => {
  const { rerender } = render(<PointsBalance value={128} format={format} />)
  rerender(<PointsBalance value={98} format={format} />)
  expect(screen.getByText('98 點')).toBeInTheDocument()
  expect(rolling()).not.toBeInTheDocument()
})

it('stops counting on any key or press', () => {
  const { rerender } = render(<PointsBalance value={128} format={format} />)
  rerender(<PointsBalance value={133} format={format} />)
  fireEvent.keyDown(document.body, { key: 'Escape' })
  expect(rolling()).not.toBeInTheDocument()
})
