import { inLens, type KeyedNode, type Lens, type ReadTree } from '@/features/chat/argument-tree'
import {
  addLeavesAlong, addSprig, buds, emptyFoliage, ground, knot, limb, randomFrom, rope, round, seedShell, turnArrow, type Rect,
} from '@/features/chat/olive-drawing'
import { TURN, type Branch, type Drawing, type PlannedCard } from '@/features/chat/olive-scene'

/** 窄於這個寬度，或每張卡窄於 `MIN_CARD`，就放不下整棵樹。 */
const MIN_WIDTH = 900
const MIN_CARD = 164
/** 主張上面超過這麼多層，主張就會被推到很下面，改用鏡頭。 */
const MAX_LEVELS = 4
const GAP = 22
const ROW_GAP = 62
/** 第一層離主張遠一點，留位置給外側壓低的枝。 */
const FIRST_GAP = ROW_GAP + 56

/** 一個想法連同底下的想法要佔幾欄。 */
const slots = (node: KeyedNode): number => node.children.length ? node.children.reduce((sum, child) => sum + slots(child), 0) : 1
const levels = (node: KeyedNode): number => node.children.reduce((most, child) => Math.max(most, levels(child) + 1), 0)

/** 放得下整棵樹時，決定每張卡多寬；放不下時是 null。 */
export function planWhole(tree: ReadTree, width: number): Map<string, PlannedCard> | null {
  const { current, original, transition } = tree
  const columns = Math.max(slots(current), original ? slots(original) : 1, 3)
  const card = Math.min(212, (width - (columns - 1) * GAP) / columns)
  if (width < MIN_WIDTH || card < MIN_CARD || levels(current) > MAX_LEVELS) return null
  const plan = new Map<string, PlannedCard>()
  const add = (node: KeyedNode) => {
    plan.set(node.key, { width: node.root ? Math.min(330, width / 3) : card, visible: true })
    node.children.forEach(add)
  }
  add(current)
  if (transition) plan.set(TURN, { width: 250, visible: true })
  if (original) add(original)
  return plan
}

/** 算出整棵樹每張卡的位置與枝幹：樹冠往上長，根往下長，外側的枝壓低成弧形。 */
export function buildWhole({ tree, plan, heights, width, lens = 'all' }: {
  tree: ReadTree
  plan: Map<string, PlannedCard>
  heights: Record<string, number>
  width: number
  lens?: Lens
}): Drawing {
  const { current, original } = tree
  const spots = new Map<string, Rect>()
  const spot = (key: string) => spots.get(key)!
  const tall = (key: string) => heights[key] ?? 0

  // x 以樹幹為 0；dir -1 往上長，1 往下長
  const place = (root: KeyedNode, start: number, dir: -1 | 1) => {
    const rows: number[] = []
    const measure = (node: KeyedNode, depth: number) => {
      rows[depth] = Math.max(rows[depth] ?? 0, tall(node.key))
      for (const child of node.children) measure(child, depth + 1)
    }
    measure(root, 0)
    const random = randomFrom(root.key)
    const step = plan.get(root.children[0]?.key ?? '')?.width ?? 0
    const left = -(slots(root) * (step + GAP) - GAP) / 2
    const spread = (node: KeyedNode, depth: number, column: number, reach: number, droop: number) => {
      let at = column
      for (const child of node.children) {
        const span = slots(child)
        const x = left + at * (step + GAP) + (span * (step + GAP) - GAP - step) / 2
        const drop = depth ? droop + (random() - 0.5) * 14 : ((x + step / 2) / (width / 2)) ** 2 * 74 + (random() - 0.5) * 12
        const near = reach + (depth ? ROW_GAP : FIRST_GAP)
        const height = tall(child.key)
        spots.set(child.key, { x, y: dir < 0 ? start - near + drop - height : start + near - drop, width: step, height })
        spread(child, depth + 1, at, near + (rows[depth + 1] ?? 0), drop)
        at += span
      }
    }
    spread(root, 0, 0, 0, 0)
  }
  const putRoot = (node: KeyedNode, y: number) => {
    const size = plan.get(node.key)!.width
    spots.set(node.key, { x: -size / 2, y, width: size, height: tall(node.key) })
  }

  place(current, 0, -1)
  putRoot(current, 46)
  const claimEnd = 46 + tall(current.key)
  const turn = plan.get(TURN)
  const soil = claimEnd + (turn ? Math.max(150, tall(TURN) + 74) : 90)
  if (turn) spots.set(TURN, { x: 84, y: soil - tall(TURN) - 44, width: turn.width, height: tall(TURN) })
  if (original) {
    putRoot(original, soil + 74)
    place(original, soil + 74 + tall(original.key) + 26, 1)
  }
  const all = [...spots.values()]
  const top = Math.min(...all.map((p) => p.y)) - 60
  const bottom = Math.max(soil + 70, ...all.map((p) => p.y + p.height)) + 56

  // ---- 枝幹 ----
  const branches: Branch[] = []
  const leaves = emptyFoliage()
  const faintLeaves = emptyFoliage()
  let knots = ''
  let ropes = ''
  let rootlets = ''
  let budStems = ''
  let budHeads = ''
  const add = (key: string, points: Parameters<typeof limb>[0], from: number, to: number, wood: Branch['wood'] = 'branch', tone: Branch['tone'] = 'plain') => {
    const made = limb(points, from, to, key)
    branches.push({ key, outline: made.outline, grain: made.grain, wood, tone })
    return made
  }
  const grow = (node: KeyedNode, x: number, y: number, dir: -1 | 1, thick: number, depth: number) => {
    node.children.forEach((child, index) => {
      const card = spot(child.key)
      const count = node.children.length
      const endX = card.x + card.width / 2
      const endY = dir < 0 ? card.y + card.height : card.y
      const startX = x + (index - (count - 1) / 2) * Math.min(12, thick / count)
      const reach = Math.abs(endY - y)
      const size = Math.max(5, thick * Math.sqrt((slots(child) + 1) / (slots(node) + 2)) * 0.8)
      const slim = child.kind === 'precision' ? 0.5 : 1
      const tone = lens === 'all' ? 'plain' : inLens(child, lens) ? 'focus' : 'faint'
      const branch = add(child.key, [
        [startX, y], [startX + (endX - startX) * 0.12, y + dir * reach * 0.55],
        [endX - (endX - startX) * 0.1, endY - dir * reach * 0.55], [endX, endY + dir * 14],
      ], size * slim, Math.max(4, size * 0.5) * slim, child.kind === 'opposing_proposition' ? 'scenario' : dir < 0 ? 'branch' : 'root', tone)

      if (child.kind === 'rebuttal') knots += knot(endX, endY - dir * 5)
      if (child.kind === 'boundary') ropes += rope(branch)
      if (dir < 0 && child.kind !== 'rebuttal' && child.kind !== 'opposing_proposition') {
        const foliage = tone === 'faint' ? faintLeaves : leaves
        const thinking = child.kind === 'independent_judgment'
        addLeavesAlong(foliage, branch, child.key, { from: depth ? 0.15 : 0.34, to: 0.96, step: 46 / Math.max(90, branch.length), scale: 0.85 })
        addSprig(foliage, card, child.key, child.children.length || thinking ? 0.5 : 1)
        if (thinking) {
          const made = buds(endX, card.y, child.key)
          budStems += made.stems
          budHeads += made.heads
        }
      }
      if (dir > 0) {
        const random = randomFrom(`${child.key}/rootlets`)
        for (let t = 0.25; t < 0.95; t += 0.17) {
          const [rx, ry] = branch.at(t)
          const side = random() > 0.5 ? 1 : -1
          rootlets += `M${round(rx)} ${round(ry)}q${side * 12} 4 ${round(side * (18 + random() * 16))} ${round(10 + random() * 14)}`
        }
        if (child.children.length === 0) {
          const end = round(card.y + card.height)
          rootlets += `M${round(endX - 20)} ${end}q-6 14-18 20M${round(endX)} ${end}q4 14-3 28M${round(endX + 22)} ${end}q4 12 16 17`
        }
      }
      if (child.children.length) grow(child, endX, dir < 0 ? card.y + 8 : card.y + card.height - 8, dir, size, depth + 1)
    })
  }

  const trunk = 46 + Math.min(26, current.children.length * 5)
  add('trunk', [[0, soil + 4], [0, soil - 70], [10, 90], [0, 6]], trunk * 1.5, trunk * 1.05)
  for (const [side, reach, size] of [[-1, 1.9, 22], [1, 2.1, 24], [-1, 1.15, 26], [1, 1.2, 26]] as const) {
    add(`foot${side * reach}`, [
      [side * trunk * 0.3, soil - 58], [side * trunk * 0.62, soil - 24], [side * trunk * 0.8, soil - 4], [side * trunk * reach, soil + 5],
    ], size, 3)
  }
  if (original) {
    const seed = spot(original.key)
    add('shoot', [[0, seed.y - 22], [9, seed.y - 40], [0, soil + 34], [0, soil + 2]], 8, trunk * 1.5)
    grow(original, 0, seed.y + seed.height + 16, 1, 34, 0)
  }
  if (current.children.length) grow(current, 0, 26, -1, trunk, 0)
  else addSprig(leaves, spot(current.key), 'crown', 1)

  const left = -width / 2
  return {
    width,
    height: bottom - top,
    origin: [-left, -top],
    places: Object.fromEntries([...spots].map(([key, p]) => [key, { ...p, x: p.x - left, y: p.y - top }])),
    // 假設的虛線枝先畫，底色才不會蓋住樹幹
    branches: [...branches.filter((branch) => branch.wood === 'scenario'), ...branches.filter((branch) => branch.wood !== 'scenario')],
    growing: [], leaves, faintLeaves, knots, ropes, rootlets, budStems, budHeads,
    soil: { y: soil, ...ground(left, width, soil) },
    seed: original ? seedShell(spot(original.key)) : null,
    turn: original && turn ? turnArrow(spot(TURN), spot(original.key), spot(current.key), lens !== 'all' && lens !== 'change') : null,
  }
}
