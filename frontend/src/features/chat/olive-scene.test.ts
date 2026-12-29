import { describe, expect, it } from 'vitest'
import { readTree, type ArgumentNode, type KeyedNode } from '@/features/chat/argument-tree'
import type { Point } from '@/features/chat/olive-drawing'
import { buildScene, planCards, TURN, type Drawing } from '@/features/chat/olive-scene'

const leaf = (label: string, children: ArgumentNode[] = [], kind: ArgumentNode['kind'] = 'premise'): ArgumentNode => ({
  id: 'TREE-"x"', kind, label, source_round: 1, evidence: label, parent: 'TREE-x', relation: 'support', origin: 'user', children,
})
const claim = (children: ArgumentNode[]): ArgumentNode => ({ ...leaf('主張', children, 'claim'), parent: null, relation: null })
const deep = (n: number): ArgumentNode[] => n === 0 ? [] : [leaf(`第 ${n} 層`, deep(n - 1))]
const many = (n: number, below = 0) => Array.from({ length: n }, (_, i) => leaf(`理由 ${i}`, many2(below)))
const many2 = (n: number) => Array.from({ length: n }, (_, i) => leaf(`細節 ${i}`))
const read = (root: ArgumentNode, original?: ArgumentNode) => readTree({
  topic_id: 'TREE', title: '', node_count: 1, review_status: '', root,
  ...(original ? { original_root: original, transitions: [{ from_root: 'a', to_root: 'b', source_round: 2, evidence: '改變', label: '改變' }] } : {}),
})
const walk = (node: KeyedNode): KeyedNode[] => [node, ...node.children.flatMap(walk)]

/** 箭頭從起初的主張出發，穿過「想法轉變」，停在目前的主張下緣；立場沒變就沒有箭頭。 */
function expectTurnArrow({ turn, places, origin }: Drawing) {
  if (!places[TURN]) return expect(turn).toBeNull()
  const { from, to } = turn!
  const at = ([x, y]: Point) => [x + origin[0], y + origin[1]] as const
  const across = (key: string, x: number) => x > places[key]!.x && x < places[key]!.x + places[key]!.width
  const [startX, startY] = at(from)
  const [endX, endY] = at(to)
  expect(startY).toBeCloseTo(places.original!.y)
  expect(endY).toBeCloseTo(places.current!.y + places.current!.height)
  expect([across('original', startX), across(TURN, startX), across(TURN, endX), across('current', endX)]).toEqual([true, true, true, true])
}

const trees = {
  '30 side by side': read(claim(many(30))),
  '15 levels deep': read(claim(deep(15))),
  '150 thoughts with a first claim': read(claim(many(20, 5)), claim(many(9, 2))),
  'a typical tree': read(claim([leaf('a', many2(3)), leaf('b'), leaf('c', [], 'boundary')]), claim([leaf('d', many2(1))])),
}
const views = [{ width: 320, height: 380 }, { width: 375, height: 460 }, { width: 712, height: 620 }, { width: 1100, height: 640 }]

describe.each(Object.entries(trees))('olive scene: %s', (_, tree) => {
  it.each(views)('keeps every step readable at $width wide', (view) => {
    const nodes = [...walk(tree.current), ...(tree.original ? walk(tree.original) : [])].map((node) => node.key)
    for (const focus of [...nodes, ...(tree.transition ? [TURN] : [])]) {
      const plan = planCards(tree, focus, view.width)
      // 目前的卡片附原句，比較高；其他卡片高度不一
      const heights = Object.fromEntries([...plan.keys()].map((key, i) => [key, key === focus ? 200 : 66 + (i % 3) * 22]))
      const scene = buildScene({ tree, focus, plan, heights, view })
      const shown = [...plan].filter(([, card]) => card.visible).map(([key]) => ({ key, ...scene.places[key]! }))
      for (const a of shown) {
        expect(a.x).toBeGreaterThanOrEqual(0)
        expect(a.y).toBeGreaterThanOrEqual(0)
        expect(a.x + a.width).toBeLessThanOrEqual(scene.width)
        expect(a.y + a.height).toBeLessThanOrEqual(scene.height)
        for (const b of shown) {
          if (a.key >= b.key) continue
          const apart = a.x + a.width <= b.x || b.x + b.width <= a.x || a.y + a.height <= b.y || b.y + b.height <= a.y
          if (!apart) throw new Error(`${focus}: ${a.key} overlaps ${b.key}`)
        }
      }
      expectTurnArrow(scene)
      const box = { left: scene.target.x, top: scene.target.y, right: scene.target.x + view.width, bottom: scene.target.y + view.height }
      const card = scene.places[focus]!
      expect(card.x).toBeGreaterThanOrEqual(box.left)
      expect(card.x + card.width).toBeLessThanOrEqual(box.right)
      expect(card.y).toBeGreaterThanOrEqual(box.top)
      expect(card.y + card.height).toBeLessThanOrEqual(box.bottom)
      // 還有下一層時，一定露出一截
      const next = shown.filter((place) => place.key.startsWith(`${focus}-`))
      if (next.length > 0) expect(next.some((place) => place.y + place.height > box.top + 20 && place.y < box.bottom - 20)).toBe(true)
    }
  })
})

it('shows only the way back and the next level, so a big tree never loads at once', () => {
  const tree = trees['150 thoughts with a first claim']
  const visible = (focus: string) => [...planCards(tree, focus, 375)].filter(([, card]) => card.visible).map(([key]) => key)
  expect(visible('current-3')).toEqual(['current', 'current-3', 'current-3-0', 'current-3-1', 'current-3-2', 'current-3-3', 'current-3-4', TURN, 'original'])
  expect(planCards(tree, 'current-3', 375).size).toBeLessThan(30)
})

it('draws the same tree every time', () => {
  const tree = trees['a typical tree']
  const draw = () => {
    const plan = planCards(tree, 'current', 375)
    return JSON.stringify(buildScene({ tree, focus: 'current', plan, heights: {}, view: views[1]! }))
  }
  expect(draw()).toBe(draw())
  expect(draw()).not.toMatch(/NaN|Infinity|null/)
})
