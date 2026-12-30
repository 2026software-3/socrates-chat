import { createContext } from 'react'
import { LENSES, type KeyedNode, type Lens, type ReadTree } from '@/features/chat/argument-tree'
import { TURN } from '@/features/chat/olive-scene'

/** 去看對話前停在哪個想法、用什麼看法。放在瀏覽器的歷史紀錄裡，所以只記編號，不記原句或摘要。 */
export type TreePlace = { card: string; lens: Lens; list: boolean }

/** 從歷史紀錄讀回位置；沒有、格式不對或這棵樹沒有那個想法時是 null。 */
export function readPlace(state: unknown, tree: ReadTree): TreePlace | null {
  const { card, lens, list } = ((state as { treePlace?: Partial<TreePlace> } | null)?.treePlace ?? {})
  const has = (node: KeyedNode): boolean => node.key === card || node.children.some(has)
  const known = card === TURN ? tree.transition !== null : has(tree.current) || (tree.original !== null && has(tree.original))
  return card && known && lens && LENSES.includes(lens) ? { card, lens, list: list === true } : null
}

export const TeacherTreeContext = createContext(false)

/** 從某個想法離開時要記住的位置，由邏輯樹提供給原句旁的連結。 */
export const TreePlaceContext = createContext<(card: string) => TreePlace>((card) => ({ card, lens: 'all', list: false }))
