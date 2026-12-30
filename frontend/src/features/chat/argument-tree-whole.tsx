import { TeacherTreeContext } from '@/features/chat/tree-place'
import { useContext, useLayoutEffect, useMemo, useRef, type KeyboardEvent, type ReactNode } from 'react'
import { X } from 'lucide-react'
import { cn } from 'cn'
import { Button } from '@/components/vedute/button'
import { inLens, type KeyedNode, type Lens, type ReadTree } from '@/features/chat/argument-tree'
import { CardFace, RelationText } from '@/features/chat/argument-tree-card'
import { cardClass, thoughtOf, turnThought, type Thought } from '@/features/chat/argument-tree-thought'
import { pathTo, TURN, type PlannedCard } from '@/features/chat/olive-scene'
import { OliveTree } from '@/features/chat/olive-tree'
import { buildWhole } from '@/features/chat/olive-whole'
import { moveByArrow, type CameraPosition } from '@/features/chat/use-tree-camera'
import { RoundLink } from '@/features/chat/round-link'
import { useMeasured } from '@/hooks/use-measured'
import { useT } from '@/i18n'
import type { Lang } from '@/i18n/define'

/** 放得下時一次看整棵橄欖樹；點一個想法，原句固定在畫面下緣。 */
export function ArgumentTreeWhole({ tree, labelLang, lens, plan, width, position, onMove }: {
  tree: ReadTree
  labelLang: Lang
  lens: Lens
  plan: Map<string, PlannedCard>
  width: number
  position: CameraPosition
  onMove: (next: CameraPosition) => void
}) {
  const teacher = useContext(TeacherTreeContext)
  const t = useT()
  const view = useRef<HTMLDivElement>(null)
  const dock = useRef<HTMLElement>(null)
  const measured = useMeasured(view, 'whole')
  const scene = useMemo(() => buildWhole({ tree, plan, heights: measured.heights, width, lens }), [tree, plan, measured, width, lens])
  const selected = position.quote ? position.focus : null
  const thought = selected === null ? null : selected === TURN ? tree.transition && turnThought(tree.transition) : thoughtOf(pathTo(tree, selected).at(-1)!)

  useLayoutEffect(() => {
    if (window.matchMedia?.('(prefers-reduced-motion: reduce)').matches) return
    view.current?.querySelector('[data-olive]')?.animate?.(
      [{ clipPath: 'inset(65% 0 20%)' }, { clipPath: 'inset(0)' }], { duration: 1200, easing: 'cubic-bezier(.2,.7,.2,1)' })
  }, [])
  const card = (key: string) => view.current?.querySelector<HTMLElement>(`[data-card="${key}"]`)
  /** 原句不能蓋住卡片：被擋到時把頁面往上捲。 */
  const uncover = (element: HTMLElement | null | undefined) => {
    if (!element || !dock.current) return
    const covered = element.getBoundingClientRect().bottom + 12 - dock.current.getBoundingClientRect().top
    if (covered > 0) window.scrollBy(0, covered)
  }
  // 高度量好之後卡片才在最後的位置，量好前檢查會不準
  const ready = measured.heights[tree.current.key] !== undefined
  useLayoutEffect(() => {
    if (ready && selected !== null) uncover(card(selected))
  }, [ready, selected])

  // 打開時主張若在畫面下方，往下捲到剛好看得到；高度量好之後才知道位置，只捲一次
  const opened = useRef(false)
  useLayoutEffect(() => {
    if (!ready || opened.current) return
    opened.current = true
    if (selected !== null || window.scrollY > 0) return
    const below = card(tree.current.key)!.getBoundingClientRect().bottom + 24 - window.innerHeight
    if (below > 0) window.scrollBy(0, below)
  }, [ready, selected, tree])

  const close = () => {
    card(position.focus)?.focus({ preventScroll: true })
    onMove({ ...position, quote: false })
  }
  const byKeyboard = useRef(false)
  const choose = (key: string, keyboard: boolean) => {
    if (selected === key) return close()
    byKeyboard.current = keyboard
    onMove({ focus: key, quote: true })
  }
  const showDock = (element: HTMLElement | null) => {
    dock.current = element
    // 換成另一則原句時，舊的會先卸下，鍵盤標記要留給新的
    if (!element) return
    if (byKeyboard.current) element.focus({ preventScroll: true })
    byKeyboard.current = false
  }
  function onKeyDown(event: KeyboardEvent) {
    if (event.key === 'Escape' && selected !== null) {
      event.preventDefault()
      close()
    } else moveByArrow(event)
  }

  function renderCard(id: string, shown: Thought, match: boolean | undefined, relation?: ReactNode) {
    const place = scene.places[id]!
    return (
      <div data-measure={id} className="absolute" style={{ left: place.x, top: place.y, width: place.width }}>
        <button type="button" data-card={id} data-match={match} aria-expanded={selected === id}
          // 只有鍵盤移過來時先捲；滑鼠按下就捲，放開時會落在別處，點擊就不算了
          onFocus={(event) => { if (event.currentTarget.matches(':focus-visible')) uncover(event.currentTarget) }}
          // 用鍵盤按下時 detail 是 0，焦點移到原句；滑鼠點選則留在卡片上
          onClick={(event) => choose(id, event.detail === 0)}
          className={cardClass(shown.look, match, cn('min-h-11 cursor-pointer scroll-mt-24 scroll-mb-4', selected === id && 'outline-2 outline-chalk'))}>
          <CardFace thought={shown} labelLang={labelLang} match={match}>{relation}</CardFace>
        </button>
      </div>
    )
  }
  const renderNode = (node: KeyedNode, parent?: KeyedNode): ReactNode => (
    <li key={node.key}>
      {renderCard(node.key, thoughtOf(node), lens === 'all' ? undefined : inLens(node, lens), <RelationText node={node} parent={parent} labelLang={labelLang} />)}
      {node.children.length > 0 ? <ul>{node.children.map((child) => renderNode(child, node))}</ul> : null}
    </li>
  )

  return (
    <div data-tree="" data-testid="whole-tree" className="min-w-0" onKeyDown={onKeyDown}>
      <div ref={view} role="group" aria-label={t('chat.tree.whole')} className="relative" style={{ height: scene.height }}>
        <div data-olive="" className="absolute inset-0"><OliveTree scene={scene} /></div>
        <ul>
          {renderNode(tree.current)}
          {tree.transition ? <li>{renderCard(TURN, turnThought(tree.transition), lens === 'all' ? undefined : lens === 'change')}</li> : null}
          {tree.original ? renderNode(tree.original) : null}
        </ul>
      </div>
      {thought ? (
        <section key={selected} ref={showDock} tabIndex={-1} aria-label={t(thought.bySocrates ? 'chat.tree.asked' : teacher ? 'teacher.tree.said' : 'chat.tree.said', { count: thought.round })}
          className="sticky bottom-0 z-20 mt-4 max-h-[45vh] overflow-auto border border-ink bg-surface px-4 py-3 text-ink wrap-anywhere">
          <div className="flex items-start justify-between gap-3">
            <div className="min-w-0">
              <p lang={labelLang} className="type-body-strong">{thought.label}</p>
              <p className="type-note text-ink-soft">{t(thought.bySocrates ? 'chat.tree.asked' : teacher ? 'teacher.tree.said' : 'chat.tree.said', { count: thought.round })}</p>
            </div>
            <Button variant="icon" className="shrink-0" aria-label={t('chat.tree.close')} onClick={close}><X aria-hidden /></Button>
          </div>
          <blockquote className="type-body whitespace-pre-wrap">{thought.quote}</blockquote>
          <div className="-ml-4"><RoundLink thought={thought} /></div>
        </section>
      ) : null}
    </div>
  )
}
