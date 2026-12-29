import { ArrowLeftRight, ArrowUp, CircleHelp, Flag, Lightbulb, MessageSquarePlus, Scan, Sparkle, type LucideIcon } from 'lucide-react'
import { cn } from 'cn'
import { rebuttedLater, type KeyedNode, type ReadTree } from '@/features/chat/argument-tree'
import { TURN } from '@/features/chat/olive-scene'
import type { MessageKey } from '@/i18n'

const ICONS: Record<KeyedNode['kind'], LucideIcon> = {
  claim: Flag, premise: Lightbulb, rebuttal: ArrowLeftRight, boundary: Scan, precision: MessageSquarePlus,
  independent_judgment: CircleHelp, opposing_proposition: Sparkle,
}
const LOOKS: Partial<Record<KeyedNode['kind'], string>> = {
  independent_judgment: 'border-caeruleum bg-caeruleum-wash',
  opposing_proposition: 'border-dashed border-chalk bg-surface',
}

/** 一張卡要顯示的內容；清單與鏡頭共用。 */
export type Thought = {
  key: string
  icon: LucideIcon
  name: MessageKey
  label: string
  round: number
  quote: string
  bySocrates: boolean
  rebutted: boolean
  look?: string
}

export function thoughtOf(node: KeyedNode): Thought {
  const rebutted = rebuttedLater(node)
  return {
    key: node.key,
    icon: ICONS[node.kind],
    name: node.root ? `chat.tree.${node.root}` : `chat.tree.kind.${node.kind}`,
    label: node.label,
    round: node.source_round,
    quote: node.evidence,
    bySocrates: node.origin === 'assistant_question_scenario',
    rebutted,
    look: node.root === 'current' ? 'border-ink bg-ink text-paper'
      : node.root === 'original' ? 'border-ink-soft bg-paper-lit'
      : LOOKS[node.kind] ?? (rebutted ? 'border-dashed border-ink-soft bg-paper-lit' : undefined),
  }
}

export function turnThought(transition: NonNullable<ReadTree['transition']>): Thought {
  return {
    key: TURN, icon: ArrowUp, name: 'chat.tree.turn', label: transition.label, round: transition.source_round, quote: transition.evidence,
    bySocrates: false, rebutted: false,
  }
}

/** 卡片外框。`match` 沒有選「想看什麼」時是 undefined。 */
export function cardClass(look: string | undefined, match: boolean | undefined, extra?: string) {
  return cn(
    'relative block w-full rounded-sm border border-ink bg-surface px-3 py-2 text-start wrap-anywhere hover:border-chalk',
    look, extra, match === false && 'border-ink-faint bg-surface text-placeholder',
  )
}
