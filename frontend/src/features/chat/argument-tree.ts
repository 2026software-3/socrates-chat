import type { Lang } from '@/i18n/define'
import type { Message } from '@/lib/types'

type NodeKind = 'claim' | 'premise' | 'boundary' | 'rebuttal' | 'precision' | 'independent_judgment' | 'opposing_proposition'
type Relation = 'support' | 'attack' | 'qualify' | 'precision' | 'reflect' | 'context_only'

/** API 的 `tree` 在 OpenAPI 沒有細部型別，形狀依 backend/src/summary/main_argument_tree.rs 的 DisplayTree。 */
export type ArgumentNode = {
  /** 由模型產生，後端只保證開頭是 `TREE-`；可能有引號或空格，不要放進選擇器或網址，改用 `key`。 */
  id: string
  kind: NodeKind
  label: string
  /** 分析回合，不是 `turn_count`；對應的訊息見 `roundsOf`。 */
  source_round: number
  /** 學生原句，屬敏感內容。電子郵件、電話等已遮蔽，可能和對話文字不同。 */
  evidence: string
  parent: string | null
  relation: Relation | null
  origin: 'user' | 'assistant_question_scenario'
  children: ArgumentNode[]
}
type Transition = { from_root: string; to_root: string; source_round: number; evidence: string; label: string }
export type ArgumentTree = {
  topic_id: string
  title: string
  node_count: number
  review_status: string
  root: ArgumentNode
  /** 較舊的已保存結果沒有以下兩欄，而且不會重算。 */
  original_root?: ArgumentNode
  transitions?: Transition[]
}
export type ArgumentTreeView = {
  status: 'missing' | 'pending' | 'ready' | 'failed'
  tree: ArgumentTree | null
  prompt_version: string | null
  completed_at: string | null
}

export type KeyedNode = Omit<ArgumentNode, 'children'> & { key: string; children: KeyedNode[] }

function withKeys(node: ArgumentNode, key: string): KeyedNode {
  return { ...node, key, children: node.children.map((child, index) => withKeys(child, `${key}-${index}`)) }
}

/** 整理成畫面用的樹：每個節點有自己的編號；立場沒有改變或舊資料時，`original` 與 `transition` 是 null。 */
export function readTree(tree: ArgumentTree) {
  return {
    current: withKeys(tree.root, 'current'),
    original: tree.original_root ? withKeys(tree.original_root, 'original') : null,
    transition: tree.transitions?.[0] ?? null,
  }
}

/**
 * 把對話分成分析回合，第 N 回合是 `roundsOf(messages)[N - 1]`。
 * 規則同後端 `parse_transcript`：學生發言前的 AI 訊息算進同一回合；中間沒有 AI 訊息的連續學生發言也算同一回合。
 */
export function roundsOf(messages: Message[]): Message[][] {
  const rounds: Message[][] = []
  let questions: Message[] = []
  let current: Message[] | null = null
  for (const message of messages) {
    if (message.role === 'ai') {
      questions.push(message)
      current = null
    } else if (current) {
      current.push(message)
    } else {
      current = [...questions, message]
      rounds.push(current)
      questions = []
    }
  }
  return rounds
}

/** 摘要用產生當時的介面語言，記在 `prompt_version` 結尾；沒有結尾的舊版本只有中文提示詞。 */
export function treeLanguage(promptVersion: string | null): Lang {
  const suffix = promptVersion?.split('/').at(-1)
  return suffix === 'en' || suffix === 'es' ? suffix : 'zh-TW'
}
