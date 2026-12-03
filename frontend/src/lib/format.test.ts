import { expect, it } from 'vitest'
import { formatDate, spaceCjk } from './format'

it('puts a space between numbers and Chinese characters', () => {
  expect(spaceCjk('2026年1月5日')).toBe('2026 年 1 月 5 日')
  expect(spaceCjk('還有3天')).toBe('還有 3 天')
  expect(spaceCjk('Jan 5, 2026')).toBe('Jan 5, 2026')
})

it('formats Chinese dates with the spacing applied', () => {
  expect(formatDate('2026-01-05T12:00:00Z', 'zh-TW')).toBe('2026 年 1 月 5 日')
  expect(formatDate(null, 'zh-TW')).toBe('')
})
