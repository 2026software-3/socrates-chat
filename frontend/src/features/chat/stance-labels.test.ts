import { describe, expect, it } from 'vitest'
import { labelLines } from './stance-labels'

describe('labelLines', () => {
  it('keeps short names on one line', () => {
    expect(labelLines('立場1')).toEqual(['立場1'])
    expect(labelLines('Position 1')).toEqual(['Position 1'])
  })

  // staging 2026-12-08：六個維度都以「允許AI」開頭，只留前 7 字時看不出差別
  it('wraps names that share a prefix onto two lines so they stay distinguishable', () => {
    const a = labelLines('允許AI協助發想大綱與結構')
    const b = labelLines('允許AI生成核心論點但需標註來源與修改痕跡')
    const c = labelLines('允許AI僅用於除錯程式或驗證數學步驟')
    expect(a).toEqual(['允許AI協助發想', '大綱與結構'])
    expect(b).toEqual(['允許AI生成核心', '論點但需標註來…'])
    expect(new Set([a.join(''), b.join(''), c.join('')]).size).toBe(3)
    for (const lines of [a, b, c]) {
      expect(lines.length).toBeLessThanOrEqual(2)
      for (const line of lines) expect(Array.from(line).length).toBeLessThanOrEqual(8)
    }
  })

  it('wraps space-separated names by word', () => {
    expect(labelLines('Allow AI to brainstorm outlines and structure')).toEqual(['Allow AI to', 'brainstorm…'])
    expect(labelLines('Allow AI for polishing')).toEqual(['Allow AI for', 'polishing'])
  })
})
