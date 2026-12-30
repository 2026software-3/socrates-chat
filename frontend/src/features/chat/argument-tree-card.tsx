import { TeacherTreeContext } from '@/features/chat/tree-place'
import { useContext, type ReactNode } from 'react'
import { cn } from 'cn'
import type { KeyedNode } from '@/features/chat/argument-tree'
import type { Thought } from '@/features/chat/argument-tree-thought'
import { TURN } from '@/features/chat/olive-scene'
import { RoundLink } from '@/features/chat/round-link'
import { useT } from '@/i18n'
import type { Lang } from '@/i18n/define'

export function CardFace({ thought, labelLang, match, children }: { thought: Thought; labelLang: Lang; match?: boolean; children?: ReactNode }) {
  const t = useT()
  const Icon = thought.icon
  return (
    <>
      <span className="type-note flex flex-wrap items-center gap-x-2">
        <Icon aria-hidden="true" className="size-4 shrink-0" strokeWidth={1.5} />
        <strong>{t(thought.name)}</strong>
        {thought.rebutted ? <span className="border border-current px-1.5">{t('chat.tree.rebutted')}</span> : null}
        <span>{t('chat.tree.round', { count: thought.round })}</span>
        {match ? <span className="sr-only">{t('chat.tree.match')}</span> : null}
      </span>
      {thought.key === TURN ? <span className="sr-only">{t('chat.tree.turnPath')}</span> : null}
      <span data-label="" lang={labelLang} className={cn('block', match === false ? 'type-body' : 'type-body-strong')}>{thought.label}</span>
      {children}
    </>
  )
}

/** 這個想法和上一層的關係；看得出連線時只給螢幕閱讀器。 */
export function RelationText({ node, parent, labelLang, visible = false }: { node: KeyedNode; parent?: KeyedNode; labelLang: Lang; visible?: boolean }) {
  const t = useT()
  if (!parent || !node.relation) return null
  return (
    <span className={cn('type-note', visible ? 'block text-ink-soft' : 'sr-only')}>
      {t(`chat.tree.relation.${node.relation}`)}<span lang={labelLang}>{t('chat.tree.parent', { label: parent.label })}</span>
    </span>
  )
}

/** 原句。`brief` 時先顯示兩行。 */
export function Quote({ thought, brief = false, children }: { thought: Thought; brief?: boolean; children?: ReactNode }) {
  const teacher = useContext(TeacherTreeContext)
  const t = useT()
  return (
    <div className="-mt-px flex flex-col gap-1 border border-ink-faint bg-surface px-3 py-2.5 text-ink wrap-anywhere">
      <p className="type-note text-ink-soft">{t(thought.bySocrates ? 'chat.tree.asked' : teacher ? 'teacher.tree.said' : 'chat.tree.said', { count: thought.round })}</p>
      <blockquote className={cn('type-body whitespace-pre-wrap', brief && 'line-clamp-2')}>{thought.quote}</blockquote>
      <div className="-ml-4 flex flex-wrap">{children}<RoundLink thought={thought} /></div>
    </div>
  )
}
