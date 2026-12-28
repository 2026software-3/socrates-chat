import { render } from '@testing-library/react'
import { expect, it } from 'vitest'
import { BookCover } from './book-cover'

const cover = (tintSeed?: string) => {
  const { container } = render(<BookCover tintSeed={tintSeed} />)
  return container.querySelector('[data-vedute-book-cover]')!.className
}

it('gives a work the same tint every time and spreads works over three tints without red', () => {
  expect(cover('work-1')).toBe(cover('work-1'))
  const seen = new Set(Array.from({ length: 30 }, (_, index) => cover(`work-${index}`)))
  expect(seen.size).toBe(3)
  for (const classes of seen) expect(classes).not.toContain('chalk')
})

it('stays paper without a seed', () => {
  expect(cover()).toContain('bg-paper-deep')
})
