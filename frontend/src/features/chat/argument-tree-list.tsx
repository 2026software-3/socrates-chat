import { useState, type ReactNode } from 'react'
import { ChevronDown } from 'lucide-react'
import { cn } from 'cn'
import { Button } from '@/components/vedute/button'
import { countBelow, inLens, someBelow, type KeyedNode, type Lens, type ReadTree } from '@/features/chat/argument-tree'
import { CardFace, Quote, RelationText } from '@/features/chat/argument-tree-card'
import { cardClass, thoughtOf, turnThought, type Thought } from '@/features/chat/argument-tree-thought'
import { TURN } from '@/features/chat/olive-scene'
import { useT } from '@/i18n'
import type { Lang } from '@/i18n/define'

const RAILS: Record<NonNullable<KeyedNode['relation']>, string> = {
  support: 'border-solid', attack: 'border-dashed', qualify: 'border-double border-t-4', precision: 'border-dotted',
  reflect: 'border-dotted border-caeruleum', context_only: 'border-dashed border-chalk',
}
/** 超過這個數量時，第二層以下先收合。 */
const FOLD_OVER = 24
/** 縮排到這一層為止；再深就靠齊，改在卡片上寫出它回應的想法。 */
const MAX_INDENT = 5

type View = { lens: Lens; labelLang: Lang; reveal?: string; foldable: boolean; isOpen: (node: KeyedNode) => boolean; toggle: (node: KeyedNode) => void }

/** 邏輯樹的清單：由上往下讀完所有想法，點一個想法在下方看原句。`labelLang` 是摘要文字的語言，`reveal` 是一開始就打開的想法。 */
export function ArgumentTreeList({ tree, labelLang, lens, reveal }: { tree: ReadTree; labelLang: Lang; lens: Lens; reveal?: string }) {
  // 換一個「想看什麼」就重新決定哪些要收合，所以記錄時帶上它
  const [folds, setFolds] = useState<Record<string, boolean>>({})
  const { current, original, transition } = tree
  const isOpen = (node: KeyedNode) => folds[`${lens}/${node.key}`] 
    ?? (reveal?.startsWith(`${node.key}-`) || (lens !== 'all' && someBelow(node, (child) => inLens(child, lens))))
  const view: View = {
    lens, labelLang, isOpen, reveal,
    foldable: countBelow(current) + (original ? countBelow(original) : 0) > FOLD_OVER,
    toggle: (node) => setFolds((previous) => ({ ...previous, [`${lens}/${node.key}`]: !isOpen(node) })),
  }
  return (
    <>
      <Root node={current} view={view} />
      {transition ? (
        <div className="border-y border-ink-faint py-2">
          <Card thought={turnThought(transition)} open={reveal === TURN} labelLang={labelLang} match={lens === 'all' ? undefined : lens === 'change'} extra="border-transparent bg-transparent" />
        </div>
      ) : null}
      {original ? <Root node={original} view={view} /> : null}
    </>
  )
}

function Root({ node, view }: { node: KeyedNode; view: View }) {
  const t = useT()
  return (
    <section aria-label={t(thoughtOf(node).name)} className="min-w-0">
      <ul><Item node={node} depth={0} view={view} /></ul>
    </section>
  )
}

function Item({ node, parent, depth, last = true, view }: { node: KeyedNode; parent?: KeyedNode; depth: number; last?: boolean; view: View }) {
  const t = useT()
  const { lens, labelLang } = view
  const indented = depth > 0 && depth <= MAX_INDENT
  const folds = view.foldable && depth > 0 && node.children.length > 0
  const open = !folds || view.isOpen(node)
  return (
    <li className={cn('relative min-w-0', depth > 0 && 'pt-2.5', indented && 'pl-5')}>
      {indented && node.relation ? (
        <>
          <span aria-hidden="true" className={cn('absolute top-0 left-1.5 border-l border-ink-faint', last ? 'h-8' : 'h-full')} />
          <span aria-hidden="true" className={cn('absolute top-8 left-1.5 w-3.5 border-t-2 border-ink-soft', RAILS[node.relation])} />
        </>
      ) : null}
      <Card thought={thoughtOf(node)} open={view.reveal === node.key} labelLang={labelLang} match={lens === 'all' ? undefined : inLens(node, lens)}
        relation={<RelationText node={node} parent={parent} labelLang={labelLang} visible={!indented} />} />
      {folds ? (
        <Button variant="link" aria-expanded={open} className="mt-1" onClick={() => view.toggle(node)}>
          {t('chat.tree.more', { count: countBelow(node) })}<ChevronDown aria-hidden className={cn(open && 'rotate-180')} />
        </Button>
      ) : null}
      {node.children.length > 0 && open ? (
        <ul>
          {node.children.map((child, index) => (
            <Item key={child.key} node={child} parent={node} depth={depth + 1} last={index === node.children.length - 1} view={view} />
          ))}
        </ul>
      ) : null}
    </li>
  )
}

export function Card({ thought, open = false, labelLang, match, relation, extra }: {
  thought: Thought
  open?: boolean
  labelLang: Lang
  match?: boolean
  relation?: ReactNode
  extra?: string
}) {
  return (
    <details className="group" open={open}>
      <summary data-card={thought.key} data-match={match} className={cardClass(thought.look, match, cn('cursor-pointer list-none pr-10', extra))}>
        <CardFace thought={thought} labelLang={labelLang} match={match}>{relation}</CardFace>
        <ChevronDown aria-hidden="true" className="absolute top-3 right-3 size-4 group-open:rotate-180" strokeWidth={1.5} />
      </summary>
      <Quote thought={thought} />
    </details>
  )
}
