import { expect, it } from 'vitest'
import { daysFromToday, formatDate, formatRelativeDay, formatShortDate, spaceCjk } from './format'

it('puts a space between numbers and Chinese characters', () => {
  expect(spaceCjk('2026年1月5日')).toBe('2026 年 1 月 5 日')
  expect(spaceCjk('還有3天')).toBe('還有 3 天')
  expect(spaceCjk('Jan 5, 2026')).toBe('Jan 5, 2026')
})

it('formats Chinese dates with the spacing applied', () => {
  expect(formatDate('2026-01-05T12:00:00Z', 'zh-TW')).toBe('2026 年 1 月 5 日')
  expect(formatDate(null, 'zh-TW')).toBe('')
})

it('uses month and day for dates in the current year', () => {
  const now = Date.parse('2026-12-03T12:00:00')
  expect(formatShortDate('2026-11-30T12:00:00', 'zh-TW', now)).toBe('11/30')
  expect(formatShortDate('2027-01-01T12:00:00', 'zh-TW', now)).toBe('2027 年 1 月 1 日')
})

it('says today or yesterday and falls back to the short date', () => {
  const now = Date.parse('2026-12-03T12:00:00')
  expect(formatRelativeDay('2026-12-03T08:00:00', 'zh-TW', now)).toBe('今天')
  expect(formatRelativeDay('2026-12-02T23:00:00', 'zh-TW', now)).toBe('昨天')
  expect(formatRelativeDay('2026-11-30T08:00:00', 'zh-TW', now)).toBe('11/30')
  expect(formatRelativeDay('2026-11-20T08:00:00', 'zh-TW', now)).toBe('11/20')
  expect(daysFromToday('2026-12-10T01:00:00', now)).toBe(7)
})
