import { describe, expect, it } from 'vitest'
import { readTree, roundsOf, treeLanguage, type ArgumentNode, type ArgumentTree, type KeyedNode } from '@/features/chat/argument-tree'
import { makeMessage } from '@/features/chat/test-data'

const ai = (id: string) => makeMessage({ id, role: 'ai' })
const student = (id: string) => makeMessage({ id })
const ids = (messages: ReturnType<typeof makeMessage>[]) => roundsOf(messages).map((round) => round.map((m) => m.id))

const node = (id: string, children: ArgumentNode[] = []): ArgumentNode => ({
  id, kind: 'claim', label: id, source_round: 1, evidence: '合成引文', parent: null, relation: null, origin: 'user', children,
})
const tree = (overrides: Partial<ArgumentTree> = {}): ArgumentTree => ({
  topic_id: 'TREE', title: '合成題目', node_count: 1, review_status: 'unreviewed', root: node('TREE-C0'), ...overrides,
})

// 規則同後端 backend/src/summary/main_argument_tree.rs 的 parse_transcript
describe('roundsOf', () => {
  it('starts a round at each student message and includes the question before it', () => {
    expect(ids([ai('a1'), student('s1'), ai('a2'), student('s2')])).toEqual([['a1', 's1'], ['a2', 's2']])
  })

  it('merges consecutive student messages, so the round is not the turn count', () => {
    expect(ids([ai('a1'), student('s1'), student('s2'), ai('a2'), student('s3')])).toEqual([['a1', 's1', 's2'], ['a2', 's3']])
  })

  it('collects consecutive AI messages into the next round', () => {
    expect(ids([ai('a1'), ai('a2'), student('s1')])).toEqual([['a1', 'a2', 's1']])
  })

  it('starts at round one when the student speaks first', () => {
    expect(ids([student('s1'), ai('a1'), student('s2')])).toEqual([['s1'], ['a1', 's2']])
  })

  it('does not count a closing AI message or a conversation without student messages', () => {
    expect(ids([student('s1'), ai('a1')])).toEqual([['s1']])
    expect(ids([ai('a1')])).toEqual([])
    expect(ids([])).toEqual([])
  })
})

describe('treeLanguage', () => {
  it.each([
    ['main-argument-tree-v3.0.0/zh-TW', 'zh-TW'],
    ['main-argument-tree-v3.0.0/en', 'en'],
    ['main-argument-tree-v3.0.0/es', 'es'],
    ['main-argument-tree-precision-v2.1.1', 'zh-TW'],
    [null, 'zh-TW'],
  ])('reads the language of %s as %s', (version, lang) => {
    expect(treeLanguage(version)).toBe(lang)
  })
})

describe('readTree', () => {
  it('reads a saved tree from before views and transitions existed', () => {
    const result = readTree(tree())
    expect(result.current.label).toBe('TREE-C0')
    expect(result.original).toBeNull()
    expect(result.transition).toBeNull()
  })

  it('reads both positions and the change between them', () => {
    const transition = { from_root: 'TREE-H0', to_root: 'TREE-C0', source_round: 2, evidence: '合成引文', label: '改變' }
    const result = readTree(tree({ original_root: node('TREE-H0'), transitions: [transition] }))
    expect(result.original?.label).toBe('TREE-H0')
    expect(result.transition).toEqual(transition)
  })

  it('numbers every node itself, because model IDs may contain quotes or spaces', () => {
    const odd = 'TREE-"a b"/#1'
    const result = readTree(tree({
      root: node('TREE-C0', [node(odd, [node('TREE-P2')]), node('TREE-P3')]),
      original_root: node('TREE-H0'),
    }))
    const flat = (n: KeyedNode): KeyedNode[] => [n, ...n.children.flatMap(flat)]
    const nodes = [...flat(result.current), ...flat(result.original!)]
    expect(nodes).toHaveLength(5)
    expect(new Set(nodes.map((n) => n.key)).size).toBe(5)
    for (const { key } of nodes) expect(key).toMatch(/^[a-z0-9-]+$/)
    expect(nodes.map((n) => n.id)).toContain(odd)
  })
})
