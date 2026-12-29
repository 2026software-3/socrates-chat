import type { KeyedNode, ReadTree } from '@/features/chat/argument-tree'
import {
  addLeavesAlong, addSprig, buds, emptyFoliage, ground, knot, limb, rope, round, seedShell, turnArrow,
  type Foliage, type Limb, type Point, type Rect, type TurnArrow,
} from '@/features/chat/olive-drawing'

/** 「想法轉變」那張卡的編號；其他卡片用節點的 `key`。 */
export const TURN = 'turn'

export type PlannedCard = { width: number; visible: boolean }
export type Branch = Pick<Limb, 'outline' | 'grain'> & {
  key: string
  wood: 'branch' | 'root' | 'scenario'
  /** `faint` 是先收起來或不符合「想看什麼」的；`focus` 是通往目前想法或符合的那一枝。 */
  tone: 'plain' | 'faint' | 'focus'
}
/** 一棵畫好的樹：卡片位置與枝葉的路徑。整棵樹與鏡頭共用。 */
export type Drawing = {
  width: number
  height: number
  /** 畫圖的原點在畫布上的位置。 */
  origin: Point
  places: Record<string, Rect>
  branches: Branch[]
  /** 這一步新長出來的枝。 */
  growing: Branch[]
  leaves: Foliage
  faintLeaves: Foliage
  knots: string
  ropes: string
  rootlets: string
  budStems: string
  budHeads: string
  soil: { y: number; line: string; grass: string }
  seed: string | null
  /** 立場沒有改變時是 null。 */
  turn: TurnArrow | null
}
/** 鏡頭的一步。原點是目前主張的下緣中央。 */
export type Scene = Drawing & {
  /** 這份位置是為哪個想法算的。 */
  focus: string
  /** 鏡頭要停的捲動位置。 */
  target: { x: number; y: number }
  /** 這一步新長出來的方向：往上是枝，往下是根。 */
  direction: 'up' | 'down'
}

/** 從根走到目前的想法；「想法轉變」不在任何一棵樹裡，回傳空的。 */
export function pathTo(tree: ReadTree, focus: string): KeyedNode[] {
  const root = [tree.current, tree.original].find((node) => node && (focus === node.key || focus.startsWith(`${node.key}-`)))
  if (!root) return []
  const path = [root]
  while (path.at(-1)!.key !== focus) {
    const next = path.at(-1)!.children.find((child) => focus === child.key || focus.startsWith(`${child.key}-`))
    if (!next) return []
    path.push(next)
  }
  return path
}

function grid(width: number) {
  const columns = width >= 880 ? 4 : 2
  const gutter = width < 600 ? 13 : 22
  const gap = 14
  const margin = width < 600 ? 20 : 60
  return { columns, gutter, gap, card: Math.min(columns > 2 ? 212 : 250, (width - margin - gutter * 2 - (columns - 2) * gap) / columns) }
}

/**
 * 決定這一步要放哪些卡片、各多寬。只放回去的路、目前想法的下一層與兩個主張；
 * 路上每一層的兄弟也量尺寸但不顯示，展開前後位置才不會跳。
 */
export function planCards(tree: ReadTree, focus: string, width: number): Map<string, PlannedCard> {
  const plan = new Map<string, PlannedCard>()
  const path = pathTo(tree, focus)
  const onPath = new Set(path.map((node) => node.key))
  const big = Math.max(0, Math.min(width - 24, 400))
  const middle = Math.min(big, 250)
  const { card } = grid(width)
  const add = (node: KeyedNode, visible: boolean, siblings: number) => {
    plan.set(node.key, { width: node.key === focus ? big : node.root || onPath.has(node.key) || siblings === 1 ? middle : Math.max(0, card), visible })
    if (!onPath.has(node.key)) return
    const next = node.children.find((child) => onPath.has(child.key))
    for (const child of node.children) add(child, !next || child === next, node.children.length)
  }
  add(tree.current, true, 1)
  if (tree.transition) plan.set(TURN, { width: focus === TURN ? middle : Math.max(0, Math.min(210, width / 2 - 34)), visible: true })
  if (tree.original) add(tree.original, true, 1)
  return plan
}

/** 算出每張卡的位置、枝幹與鏡頭要停的地方。`heights` 是實際量到的卡片高度。 */
export function buildScene({ tree, focus, plan, heights, view }: {
  tree: ReadTree
  focus: string
  plan: Map<string, PlannedCard>
  heights: Record<string, number>
  view: { width: number; height: number }
}): Scene {
  const { current, original } = tree
  const path = pathTo(tree, focus)
  const onPath = new Set(path.map((node) => node.key))
  const { columns, gutter, gap, card } = grid(view.width)
  const level = view.height < 460 ? 54 : 72
  const spots = new Map<string, Rect>()
  const spot = (key: string) => spots.get(key)!
  const centre = (key: string) => spot(key).x + spot(key).width / 2
  // 靠近樹幹的一側是 near，遠離的一側是 far；dir -1 往上長，1 往下長
  const near = (key: string, dir: number) => (dir < 0 ? spot(key).y + spot(key).height : spot(key).y)
  const far = (key: string, dir: number) => (dir < 0 ? spot(key).y : spot(key).y + spot(key).height)
  const put = (key: string, x: number, edge: number, dir: number) => {
    const width = plan.get(key)!.width
    const height = heights[key] ?? 0
    spots.set(key, { x: x - width / 2, y: dir < 0 ? edge - height : edge, width, height })
  }

  const columnOffset = (column: number) => columns === 2
    ? (column ? 1 : -1) * (card / 2 + gutter)
    : [-(card * 1.5 + gutter + gap), -(card / 2 + gutter), card / 2 + gutter, card * 1.5 + gutter + gap][column]!
  const stagger = (column: number) => (columns === 2 ? column * 26 : [30, 0, 14, 40][column]!)
  const firstColumn = (count: number) => (columns === 2 || count === 4 ? 0 : 1)

  const spread = (node: KeyedNode, dir: number) => {
    if (!onPath.has(node.key) || node.children.length === 0) return
    let edge = far(node.key, dir)
    if (node.children.length === 1) put(node.children[0]!.key, centre(node.key), edge + dir * level, dir)
    else {
      for (let i = 0; i < node.children.length; i += columns) {
        const row = node.children.slice(i, i + columns)
        let reach = edge
        row.forEach((child, j) => {
          const column = firstColumn(row.length) + j
          put(child.key, centre(node.key) + columnOffset(column), edge + dir * (level + stagger(column)), dir)
          reach = dir < 0 ? Math.min(reach, far(child.key, dir)) : Math.max(reach, far(child.key, dir))
        })
        edge = reach
      }
    }
    const next = node.children.find((child) => onPath.has(child.key))
    if (next) spread(next, dir)
  }

  put(current.key, 0, 0, -1)
  spread(current, -1)
  let soil = 120
  if (plan.has(TURN)) {
    const height = heights[TURN] ?? 0
    soil = Math.max(150, height + 74)
    spots.set(TURN, { x: 46, y: 26, width: plan.get(TURN)!.width, height })
  }
  if (original) {
    put(original.key, 0, soil + 84, 1)
    spread(original, 1)
  }

  // 四周留空，鏡頭才能把任何一張卡放到中間
  const all = [...spots.values()]
  const margin = Math.max(90, view.height * 0.3)
  const left = Math.min(...all.map((p) => p.x)) - view.width / 2
  const right = Math.max(...all.map((p) => p.x + p.width)) + view.width / 2
  const top = Math.min(...all.map((p) => p.y)) - margin
  const bottom = Math.max(soil + 70, ...all.map((p) => p.y + p.height)) + margin

  // ---- 枝幹 ----
  const branches: Branch[] = []
  const growing: Branch[] = []
  const leaves = emptyFoliage()
  const faintLeaves = emptyFoliage()
  let knots = ''
  let ropes = ''
  let rootlets = ''
  let budStems = ''
  let budHeads = ''
  const add = (to: Branch[], key: string, points: Parameters<typeof limb>[0], from: number, end: number, wood: Branch['wood'] = 'branch', tone: Branch['tone'] = 'plain') => {
    const made = limb(points, from, end, key)
    to.push({ key, outline: made.outline, grain: made.grain, wood, tone })
    return made
  }

  const grow = (node: KeyedNode, dir: number) => {
    if (!onPath.has(node.key) || node.children.length === 0) return
    const x = centre(node.key)
    const start = far(node.key, dir)
    const next = node.children.find((child) => onPath.has(child.key))
    const layer = node.key === focus ? growing : branches
    const wood = dir > 0 ? 'root' : 'branch'
    const thick = node.root ? 44 : 20
    const only = node.children.length === 1

    if (!only) {
      const last = near(node.children.at(-1)!.key, dir)
      const before = near(node.children.at(-2)!.key, dir)
      const end = dir < 0
        ? Math.min(last, node.children.length % columns === 1 ? last : before) + 44
        : Math.max(last, before) - 44
      add(layer, `stem/${node.key}`, [[x, start - dir * 8], [x + 5, start + (end - start) * 0.35], [x - 5, start + (end - start) * 0.7], [x, end]], thick, 5, wood)
    }
    for (const child of node.children) {
      const cx = centre(child.key)
      const edge = near(child.key, dir)
      const hidden = Boolean(next) && child !== next
      const focused = child.key === focus
      const bare = child.kind === 'rebuttal' || child.kind === 'opposing_proposition'
      const slim = child.kind === 'precision' ? 0.55 : 1
      const branch = add(layer, child.key, only
        ? [[x, start - dir * 8], [x + 6, start + dir * level * 0.33], [x - 6, start + dir * level * 0.66], [cx, edge + dir * 12]]
        : [[x, edge - dir * 50], [x + (cx - x) * 0.3, edge - dir * 34], [cx, edge - dir * 40], [cx, edge + dir * 12]],
      (only ? thick : 13) * slim, 7 * slim, child.kind === 'opposing_proposition' ? 'scenario' : wood, hidden ? 'faint' : focused ? 'focus' : 'plain')

      if (!hidden && child.kind === 'rebuttal') knots += knot(cx, edge - dir * 7)
      if (!hidden && child.kind === 'boundary') ropes += rope(branch)
      if (dir < 0) {
        if (!bare) addLeavesAlong(hidden ? faintLeaves : leaves, branch, child.key)
        if (hidden) {
          if (!bare) addSprig(faintLeaves, { x: cx - 34, y: edge, width: 68, height: 1 }, child.key, 1)
        } else if (focused ? child.children.length === 0 : !onPath.has(child.key)) {
          if (child.kind === 'independent_judgment') {
            const made = buds(cx, spot(child.key).y, child.key)
            budStems += made.stems
            budHeads += made.heads
          } else if (!bare) addSprig(leaves, spot(child.key), child.key, 0.7)
        }
      } else if (!hidden && !onPath.has(child.key)) {
        const y = round(far(child.key, dir))
        rootlets += `M${round(cx - 18)} ${y}q-6 12-16 18M${round(cx)} ${y}q4 12-3 24M${round(cx + 20)} ${y}q4 10 14 15`
      }
      // 還有下一層：枝頭先冒出幾根小枝
      if (!hidden && !onPath.has(child.key)) {
        const tips = Math.min(3, child.children.length)
        const tipEdge = far(child.key, dir)
        for (let i = 0; i < tips; i++) {
          const off = i - (tips - 1) / 2
          const tx = cx + off * 34
          add(layer, `${child.key}/tip${i}`, [[tx, tipEdge - dir * 5], [tx, tipEdge + dir * 10], [tx + off * 6, tipEdge + dir * 20], [tx + off * 12, tipEdge + dir * 32]], 8, 3, wood)
        }
      }
    }
    if (next) grow(next, dir)
  }
  grow(current, -1)
  if (original) grow(original, 1)

  add(branches, 'trunk', [[0, soil + 4], [0, soil * 0.55], [6, 40], [0, -8]], 74, 46)
  for (const [side, reach, width] of [[-1, 92, 20], [1, 98, 22], [-1, 58, 22], [1, 62, 22]] as const) {
    add(branches, `foot${side * reach}`, [[side * 14, soil - 48], [side * 30, soil - 20], [side * 40, soil - 3], [side * reach, soil + 5]], width, 3)
  }
  if (current.children.length === 0 || !onPath.has(current.key)) addSprig(leaves, spot(current.key), 'crown', 1)
  if (original) {
    const shell = spot(original.key)
    const tip = shell.y - 30
    add(branches, 'shoot', [[0, tip + 6], [5, tip - 12], [0, soil + 26], [0, soil + 2]], 9, 74)
  }

  // ---- 鏡頭 ----
  const here = spot(focus)
  const children = path.at(-1)?.children ?? []
  const direction = path[0]?.root === 'original' ? 'down' : 'up'
  const seen = [here, ...children.map((child) => spot(child.key))]
  const seenTop = Math.min(...seen.map((p) => p.y)) - 34
  const seenBottom = Math.max(...seen.map((p) => p.y + p.height)) + 34
  let y = seenBottom - seenTop <= view.height ? (seenTop + seenBottom - view.height) / 2
    : direction === 'up' ? seenBottom - view.height : seenTop
  if (children.length > 0) {
    // 一定露出一截下一層，不然看不出還會長
    y = direction === 'up' ? Math.min(y, here.y - level - 44) : Math.max(y, here.y + here.height + level + 44 - view.height)
  } else if (here.height > view.height - 40) {
    y = here.y - 16
  }
  const clamp = (value: number, max: number) => Math.min(Math.max(0, value), Math.max(0, max))

  return {
    focus,
    width: right - left,
    height: bottom - top,
    origin: [-left, -top],
    places: Object.fromEntries([...spots].map(([key, p]) => [key, { ...p, x: p.x - left, y: p.y - top }])),
    target: {
      x: clamp(here.x + here.width / 2 - view.width / 2 - left, right - left - view.width),
      y: clamp(y - top, bottom - top - view.height),
    },
    direction, branches, growing, leaves, faintLeaves, knots, ropes, rootlets, budStems, budHeads,
    soil: { y: soil, ...ground(left, right - left, soil) },
    seed: original ? seedShell(spot(original.key)) : null,
    turn: original && spots.has(TURN) ? turnArrow(spot(TURN), spot(original.key), spot(current.key)) : null,
  }
}
