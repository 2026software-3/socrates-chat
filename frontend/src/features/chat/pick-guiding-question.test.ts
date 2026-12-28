import { describe, expect, it } from 'vitest'
import { pickGuidingQuestion } from '@/features/chat/guiding-question'

describe('pickGuidingQuestion', () => {
  it('is deterministic per conversation id and spreads across ids', () => {
    const qs = ['a', 'b', 'c', 'd', 'e']
    expect(pickGuidingQuestion('conv-1', qs)).toBe(pickGuidingQuestion('conv-1', qs))
    const picked = new Set(Array.from({ length: 40 }, (_, i) => pickGuidingQuestion(`conv-${i}`, qs)))
    expect(picked.size).toBeGreaterThan(1)
    expect(pickGuidingQuestion('conv-1', [])).toBeNull()
  })
})
