import { describe, expect, it } from 'vitest'
import { readTree, type ArgumentNode, type KeyedNode, type Lens } from '@/features/chat/argument-tree'
import { TURN } from '@/features/chat/olive-scene'
import { buildWhole, planWhole } from '@/features/chat/olive-whole'

const leaf = (label: string, children: ArgumentNode[] = [], kind: ArgumentNode['kind'] = 'premise'): ArgumentNode => ({
  id: 'TREE-"x"', kind, label, source_round: 1, evidence: label, parent: 'TREE-x', relation: 'support', origin: 'user', children,
})
const claim = (children: ArgumentNode[]): ArgumentNode => ({ ...leaf('主張', children, 'claim'), parent: null, relation: null })
const few = (n: number, below: ArgumentNode[] = []) => Array.from({ length: n }, (_, i) => leaf(`想法 ${i}`, below))
const deep = (n: number): ArgumentNode[] => n === 0 ? [] : [leaf(`第 ${n} 層`, deep(n - 1))]
const read = (root: ArgumentNode, original?: ArgumentNode) => readTree({
  topic_id: 'TREE', title: '', node_count: 1, review_status: '', root,
  ...(original ? { original_root: original, transitions: [{ from_root: 'a', to_root: 'b', source_round: 2, evidence: '改變', label: '改變' }] } : {}),
})
const walk = (node: KeyedNode): KeyedNode[] => [node, ...node.children.flatMap(walk)]

const fitting = {
  'a typical tree': read(claim([leaf('a', few(2)), leaf('b', [], 'opposing_proposition'), leaf('c', [], 'boundary')]), claim([leaf('d', few(1))])),
  'four side by side': read(claim(few(4)), claim(few(4))),
  'four levels': read(claim(deep(4)), claim(deep(6))),
  'a first claim without thoughts': read(claim(few(3)), claim([])),
  'no first claim': read(claim(few(2, few(2)))),
}

describe.each(Object.entries(fitting))('whole olive tree: %s', (_, tree) => {
  // 一般、很短、很長（不同語言與字數）的卡片
  it.each([[900, 80], [976, 200], [1152, 80], [1152, 420]])('keeps every thought apart at %i wide with cards up to %i tall', (width, tallest) => {
    const plan = planWhole(tree, width)!
    const keys = [...walk(tree.current), ...(tree.original ? walk(tree.original) : [])].map((node) => node.key)
    expect([...plan.keys()].sort()).toEqual([...keys, ...(tree.transition ? [TURN] : [])].sort())
    const heights = Object.fromEntries([...plan.keys()].map((key, i) => [key, 60 + ((i * 53) % (tallest - 59))]))
    const scene = buildWhole({ tree, plan, heights, width })
    expect(scene.width).toBe(width)
    const places = Object.entries(scene.places)
    expect(places).toHaveLength(plan.size)
    places.forEach(([key, a], i) => {
      expect(a.width).toBeGreaterThanOrEqual(164)
      expect(Math.min(a.x, a.y)).toBeGreaterThanOrEqual(0)
      expect(a.x + a.width).toBeLessThanOrEqual(width)
      expect(a.y + a.height).toBeLessThanOrEqual(scene.height)
      for (const [other, b] of places.slice(i + 1)) {
        const apart = a.x + a.width <= b.x || b.x + b.width <= a.x || a.y + a.height <= b.y || b.y + b.height <= a.y
        if (!apart) throw new Error(`${key} overlaps ${other}`)
      }
    })
    expect(JSON.stringify(scene)).not.toMatch(/NaN|Infinity/)
  })
})

describe('choosing between the whole tree and the camera', () => {
  it('needs enough width, whatever the device', () => {
    expect(planWhole(fitting['a typical tree'], 899)).toBeNull()
    expect(planWhole(fitting['a typical tree'], 900)).not.toBeNull()
  })

  it('leaves wide trees to the camera, so words stay readable', () => {
    expect(planWhole(read(claim(few(6))), 1152)).not.toBeNull()
    expect(planWhole(read(claim(few(6))), 1000)).toBeNull()
    expect(planWhole(read(claim(few(2)), claim(few(30))), 1152)).toBeNull()
  })

  it('leaves tall trees to the camera, so the current claim is not pushed far down the page', () => {
    expect(planWhole(read(claim(deep(5))), 1152)).toBeNull()
  })
})

it('grows the current claim above the soil and keeps the first claim in it', () => {
  const tree = fitting['a typical tree']
  const plan = planWhole(tree, 1152)!
  const { places, soil, origin } = buildWhole({ tree, plan, heights: Object.fromEntries([...plan.keys()].map((key) => [key, 80])), width: 1152 })
  const bottom = (key: string) => places[key]!.y + places[key]!.height
  const ground = soil.y + origin[1]
  expect(bottom('current-0-0')).toBeLessThan(places['current-0']!.y)
  expect(bottom('current-0')).toBeLessThan(places.current!.y)
  expect(bottom('current')).toBeLessThan(places[TURN]!.y)
  expect(bottom(TURN)).toBeLessThan(ground)
  expect(places.original!.y).toBeGreaterThan(ground)
  expect(places['original-0']!.y).toBeGreaterThan(bottom('original'))
})

it('points an arrow from the first claim, through the change of mind, to the current claim', () => {
  const draw = (tree: ReturnType<typeof read>, lens?: Lens) => {
    const plan = planWhole(tree, 1152)!
    return buildWhole({ tree, plan, heights: Object.fromEntries([...plan.keys()].map((key) => [key, 80])), width: 1152, lens })
  }
  const { turn, places, origin } = draw(fitting['a typical tree'])
  const { from, to } = turn!
  expect(from[1] + origin[1]).toBeCloseTo(places.original!.y)
  expect(to[1] + origin[1]).toBeCloseTo(places.current!.y + places.current!.height)
  for (const [x] of [from, to]) for (const key of ['original', TURN, 'current']) {
    expect(x + origin[0]).toBeGreaterThan(places[key]!.x)
    expect(x + origin[0]).toBeLessThan(places[key]!.x + places[key]!.width)
  }
  expect(turn!.faint).toBe(false)
  expect(draw(fitting['a typical tree'], 'change').turn!.faint).toBe(false)
  expect(draw(fitting['a typical tree'], 'support').turn!.faint).toBe(true)
  expect(draw(fitting['no first claim']).turn).toBeNull()
})
