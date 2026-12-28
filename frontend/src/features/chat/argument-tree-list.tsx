import { useState, type ReactNode } from 'react'
import { ArrowLeftRight, ArrowUp, ChevronDown, CircleHelp, Flag, Lightbulb, MessageSquarePlus, Scan, Sparkle, type LucideIcon } from 'lucide-react'
import { cn } from 'cn'
import { Alert } from '@/components/vedute/alert'
import { Button } from '@/components/vedute/button'
import { countBelow, inLens, LENSES, readTree, rebuttedLater, someBelow, type ArgumentTree, type KeyedNode, type Lens } from '@/features/chat/argument-tree'
import { useT } from '@/i18n'
import type { Lang } from '@/i18n/define'

const ICONS: Record<KeyedNode['kind'], LucideIcon> = {
  claim: Flag, premise: Lightbulb, rebuttal: ArrowLeftRight, boundary: Scan, precision: MessageSquarePlus,
  independent_judgment: CircleHelp, opposing_proposition: Sparkle,
}
const RAILS: Record<NonNullable<KeyedNode['relation']>, string> = {
  support: 'border-solid', attack: 'border-dashed', qualify: 'border-double border-t-4', precision: 'border-dotted',
  reflect: 'border-dotted border-caeruleum', context_only: 'border-dashed border-chalk',
}
const CARDS: Partial<Record<KeyedNode['kind'], string>> = {
  independent_judgment: 'border-caeruleum bg-caeruleum-wash',
  opposing_proposition: 'border-dashed border-chalk bg-surface',
}
/** 超過這個數量時，第二層以下先收合。 */
const FOLD_OVER = 24
/** 縮排到這一層為止；再深就靠齊，改在卡片上寫出它回應的想法。 */
const MAX_INDENT = 5

type View = { lens: Lens; labelLang: Lang; foldable: boolean; folds: Record<string, boolean>; toggle: (key: string, open: boolean) => void }

/** 邏輯樹的清單：由上往下讀完所有想法，點一個想法在下方看原句。`labelLang` 是摘要文字的語言。 */
export function ArgumentTreeList({ tree, labelLang }: { tree: ArgumentTree; labelLang: Lang }) {
  const t = useT()
  const [lens, setLens] = useState<Lens>('all')
  const [folds, setFolds] = useState<Record<string, boolean>>({})
  const { current, original, transition } = readTree(tree)

  if (!original && current.children.length === 0) {
    return (
      <>
        <Root name={t('chat.tree.current')} node={current} view={{ lens: 'all', labelLang, foldable: false, folds, toggle: () => {} }} />
        <Alert><p className="type-body">{t('chat.tree.single')}</p></Alert>
      </>
    )
  }

  const matches = (node: KeyedNode): number => Number(inLens(node, lens)) + node.children.reduce((sum, child) => sum + matches(child), 0)
  const found = matches(current) + (original ? matches(original) : 0) + Number(Boolean(transition) && lens === 'change')
  const view: View = {
    lens, labelLang, folds,
    foldable: countBelow(current) + (original ? countBelow(original) : 0) > FOLD_OVER,
    toggle: (key, open) => setFolds((previous) => ({ ...previous, [key]: open })),
  }
  return (
    <>
      <div className="flex flex-col gap-2">
        <div role="group" aria-label={t('chat.tree.lens')} className="grid grid-cols-2 gap-2 md:flex md:flex-wrap">
          {LENSES.map((value) => (
            <Button key={value} variant={lens === value ? 'primary' : 'quiet'} aria-pressed={lens === value}
              className="h-auto min-h-11 whitespace-normal" onClick={() => { setLens(value); setFolds({}) }}>
              {t(`chat.tree.lens.${value}`)}
            </Button>
          ))}
        </div>
        <p role="status" className="type-note text-ink-soft empty:hidden">
          {lens === 'all' ? null : found > 0 ? t('chat.tree.found', { count: found }) : t('chat.tree.foundNone')}
        </p>
      </div>
      <Root name={t('chat.tree.current')} node={current} view={view} />
      {transition ? (
        <div className="border-y border-ink-faint py-2">
          <Card icon={ArrowUp} name={t('chat.tree.turn')} label={transition.label} labelLang={labelLang} round={transition.source_round}
            quote={transition.evidence} match={lens === 'all' ? undefined : lens === 'change'} className="border-transparent bg-transparent" />
        </div>
      ) : null}
      {original ? <Root name={t('chat.tree.original')} node={original} view={view} /> : null}
    </>
  )
}

function Root({ name, node, view }: { name: string; node: KeyedNode; view: View }) {
  return (
    <section aria-label={name} className="min-w-0">
      <ul><Thought name={name} node={node} depth={0} view={view} /></ul>
    </section>
  )
}

function Thought({ name, node, parent, depth, last = true, view }: {
  name?: string
  node: KeyedNode
  parent?: KeyedNode
  depth: number
  last?: boolean
  view: View
}) {
  const t = useT()
  const { lens, labelLang } = view
  const indented = depth > 0 && depth <= MAX_INDENT
  const folds = view.foldable && depth > 0 && node.children.length > 0
  const open = !folds || (view.folds[node.key] ?? (lens !== 'all' && someBelow(node, (child) => inLens(child, lens))))
  return (
    <li className={cn('relative min-w-0', depth > 0 && 'pt-2.5', indented && 'pl-5')}>
      {indented && node.relation ? (
        <>
          <span aria-hidden="true" className={cn('absolute top-0 left-1.5 border-l border-ink-faint', last ? 'h-8' : 'h-full')} />
          <span aria-hidden="true" className={cn('absolute top-8 left-1.5 w-3.5 border-t-2 border-ink-soft', RAILS[node.relation])} />
        </>
      ) : null}
      <Card
        icon={ICONS[node.kind]}
        name={name ?? t(`chat.tree.kind.${node.kind}`)}
        note={rebuttedLater(node) ? t('chat.tree.rebutted') : undefined}
        label={node.label}
        labelLang={labelLang}
        round={node.source_round}
        relation={parent && node.relation ? (
          <span className={cn('type-note', indented ? 'sr-only' : 'block text-ink-soft')}>
            {t(`chat.tree.relation.${node.relation}`)}<span lang={labelLang}>{t('chat.tree.parent', { label: parent.label })}</span>
          </span>
        ) : undefined}
        quote={node.evidence}
        bySocrates={node.origin === 'assistant_question_scenario'}
        match={lens === 'all' ? undefined : inLens(node, lens)}
        className={depth > 0 ? CARDS[node.kind] ?? (rebuttedLater(node) ? 'border-dashed border-ink-soft bg-paper-lit' : undefined)
          : node.root === 'original' ? 'border-ink-soft bg-paper-lit' : 'border-ink bg-ink text-paper'}
      />
      {folds ? (
        <Button variant="link" aria-expanded={open} className="mt-1" onClick={() => view.toggle(node.key, !open)}>
          {t('chat.tree.more', { count: countBelow(node) })}<ChevronDown aria-hidden className={cn(open && 'rotate-180')} />
        </Button>
      ) : null}
      {node.children.length > 0 && open ? (
        <ul>
          {node.children.map((child, index) => (
            <Thought key={child.key} node={child} parent={node} depth={depth + 1} last={index === node.children.length - 1} view={view} />
          ))}
        </ul>
      ) : null}
    </li>
  )
}

function Card({ icon: Icon, name, note, label, labelLang, round, relation, quote, bySocrates = false, match, className }: {
  icon: LucideIcon
  name: string
  note?: string
  label: string
  labelLang: Lang
  round: number
  relation?: ReactNode
  quote: string
  bySocrates?: boolean
  /** 沒有選「想看什麼」時是 undefined。 */
  match?: boolean
  className?: string
}) {
  const t = useT()
  return (
    <details className="group">
      <summary data-match={match} className={cn(
        'relative block cursor-pointer list-none rounded-sm border border-ink bg-surface py-2 pr-10 pl-3 wrap-anywhere hover:border-chalk',
        className,
        match === false && 'border-ink-faint bg-surface text-placeholder',
      )}>
        <span className="type-note flex flex-wrap items-center gap-x-2">
          <Icon aria-hidden="true" className="size-4 shrink-0" strokeWidth={1.5} />
          <strong>{name}</strong>
          {note ? <span className="border border-current px-1.5">{note}</span> : null}
          <span>{t('chat.tree.round', { count: round })}</span>
          {match ? <span className="sr-only">{t('chat.tree.match')}</span> : null}
        </span>
        <span data-label="" lang={labelLang} className={cn('block', match === false ? 'type-body' : 'type-body-strong')}>{label}</span>
        {relation}
        <ChevronDown aria-hidden="true" className="absolute top-3 right-3 size-4 group-open:rotate-180" strokeWidth={1.5} />
      </summary>
      <div className="flex flex-col -mt-px gap-1 border border-ink-faint bg-surface px-3 py-2.5 text-ink wrap-anywhere">
        <p className="type-note text-ink-soft">{t(bySocrates ? 'chat.tree.asked' : 'chat.tree.said', { count: round })}</p>
        <blockquote className="type-body whitespace-pre-wrap">{quote}</blockquote>
      </div>
    </details>
  )
}
