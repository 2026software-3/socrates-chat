import { useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent, type ReactNode } from 'react'
import { ArrowDown, ArrowLeft, ArrowRight, ArrowUp } from 'lucide-react'
import { cn } from 'cn'
import { Button } from '@/components/vedute/button'
import { inLens, type KeyedNode, type Lens, type ReadTree } from '@/features/chat/argument-tree'
import { CardFace, Quote, RelationText } from '@/features/chat/argument-tree-card'
import { cardClass, thoughtOf, turnThought, type Thought } from '@/features/chat/argument-tree-thought'
import { OliveTree } from '@/features/chat/olive-tree'
import { buildScene, pathTo, planCards, TURN, type Scene } from '@/features/chat/olive-scene'
import { dragToPan, nearestCard, useTreeCamera, type CameraPosition } from '@/features/chat/use-tree-camera'
import { useMeasured } from '@/hooks/use-measured'
import { useT } from '@/i18n'
import type { Lang } from '@/i18n/define'

/** 畫面矮於這個高度時，原句先顯示兩行，留位置給下一層。 */
const SHORT_VIEW = 560
const ARROWS: Partial<Record<string, readonly [number, number]>> = { ArrowUp: [0, -1], ArrowDown: [0, 1], ArrowLeft: [-1, 0], ArrowRight: [1, 0] }

const matchesBelow = (node: KeyedNode, lens: Lens): number =>
  node.children.reduce((sum, child) => sum + Number(inLens(child, lens)) + matchesBelow(child, lens), 0)

/** 橄欖樹鏡頭：一次只長出目前想法的下一層。鏡頭就是一般的捲動容器，觸控、滾輪與鍵盤都照常能用。 */
export function ArgumentTreeCamera({ tree, labelLang, lens, stops, position, onMove }: {
  tree: ReadTree
  labelLang: Lang
  lens: Lens
  /** 符合「想看什麼」的想法，可以一個一個看。 */
  stops: string[]
  position: CameraPosition
  onMove: (next: CameraPosition) => void
}) {
  const t = useT()
  const { focus, quote } = position
  const view = useRef<HTMLDivElement>(null)
  const measured = useMeasured(view, focus)
  const [fullQuote, setFullQuote] = useState<string | null>(null)
  const [moved, setMoved] = useState(false)
  const focusAfterMoveRef = useRef(false)

  const path = useMemo(() => pathTo(tree, focus), [tree, focus])
  const plan = useMemo(() => planCards(tree, focus, measured.width), [tree, focus, measured.width])
  // 新的一層先放上看不見的卡片，量好高度才算一次位置與枝幹；手機上重畫整棵樹會讓畫面頓一下
  const scene = useMemo(() => {
    const drawn = measured.content
    return buildScene({ tree, focus: drawn, plan: planCards(tree, drawn, measured.width), heights: measured.heights, view: measured })
  }, [tree, measured])
  useTreeCamera(view, scene, position, measured, focusAfterMoveRef)

  const node = path.at(-1)
  const parent = path.at(-2)
  const root = path[0]
  const go = (key: string, showQuote = true, takeFocus = true) => {
    focusAfterMoveRef.current = takeFocus
    setMoved(true)
    onMove({ focus: key, quote: showQuote })
  }
  // 回到主張時不必再看一次原句
  const goBack = (target: KeyedNode) => go(target.key, !target.root)
  const choose = (key: string) => go(key, key === focus ? !quote : true)

  const Toward = root?.root === 'original' ? ArrowUp : ArrowDown
  const back = parent ? { icon: Toward, target: parent, label: backLabel(parent) }
    : root?.root === 'current' ? (tree.original ? { icon: ArrowDown, target: tree.original, label: t('chat.tree.seeOriginal') } : null)
    : { icon: ArrowUp, target: tree.current, label: backLabel(tree.current) }
  function backLabel(target: KeyedNode) {
    const name = t(thoughtOf(target).name)
    return t('chat.tree.backTo', { name: target.root ? name : `${name}・${t('chat.tree.round', { count: target.source_round })}` })
  }

  function onKeyDown(event: KeyboardEvent) {
    if (event.key === 'Escape') {
      if (parent) goBack(parent)
      else if (quote) go(focus, false)
      else return
      event.preventDefault()
      return
    }
    const step = ARROWS[event.key]
    const from = (event.target as HTMLElement).closest<HTMLElement>('[data-card]')
    if (!step || !from) return
    event.preventDefault()
    const next = nearestCard(from, step)
    next?.focus({ preventScroll: true })
    next?.scrollIntoView({ block: 'nearest', inline: 'nearest' })
  }

  const at = stops.indexOf(focus)
  const shared = { focus, quote, lens, labelLang, scene, plan, choose }
  const quotePanel = (thought: Thought, grows: boolean) => (
    <FocusQuote key={focus} thought={thought} brief={grows && measured.height < SHORT_VIEW && fullQuote !== focus} onFull={() => {
      focusAfterMoveRef.current = true
      setFullQuote(focus)
    }} />
  )

  function renderNode(current: KeyedNode, above?: KeyedNode) {
    const open = path.includes(current)
    const beside = open && current !== node ? current.children.length - 1 : 0
    const more = current === node ? null
      : open ? (beside > 0 ? t('chat.tree.others', { count: beside }) : null)
      : current.children.length > 0 ? t('chat.tree.grow', { count: current.children.length }) : null
    const inside = more && lens !== 'all' ? matchesBelow(current, lens) : 0
    const Grow = current.key.startsWith('original') ? ArrowDown : ArrowUp
    return (
      // 旁邊先收起來的想法只留位置：看不到，也不會被讀出來或停到
      <li key={current.key} {...(plan.get(current.key)?.visible ? {} : { 'data-tucked': '', style: { visibility: 'hidden' as const } })}>
        <CameraCard {...shared} id={current.key} thought={thoughtOf(current)} match={lens === 'all' ? undefined : inLens(current, lens)}
          panel={quotePanel(thoughtOf(current), current.children.length > 0)}>
          <RelationText node={current} parent={above} labelLang={labelLang} />
          {more ? (
            <span className="type-note flex flex-wrap items-center gap-x-1 font-bold">
              {open ? null : <Grow aria-hidden="true" className="size-3.5" />}{more}
              {inside > 0 ? <span>{t('chat.tree.inside', { count: inside })}</span> : null}
            </span>
          ) : null}
        </CameraCard>
        {open && current.children.length > 0 ? <ul>{current.children.map((child) => renderNode(child, current))}</ul> : null}
      </li>
    )
  }

  return (
    <div className="-mx-4 flex flex-col border-y border-ink md:mx-0" onKeyDown={onKeyDown}>
      <div ref={view} role="group" aria-label={t('chat.tree.camera')} data-testid="tree-view" onPointerDown={dragToPan}
        className="relative h-[calc(100svh-19rem)] md:h-[calc(100svh-21rem)] min-h-90 cursor-grab overflow-auto overscroll-x-contain [scrollbar-width:none] active:cursor-grabbing">
        <div className="relative" style={{ width: scene.width, height: scene.height }}>
          <OliveTree scene={scene} />
          <ul>
            {renderNode(tree.current)}
            {tree.transition ? (
              <li><CameraCard {...shared} id={TURN} thought={turnThought(tree.transition)} match={lens === 'all' ? undefined : lens === 'change'}
                panel={quotePanel(turnThought(tree.transition), false)} /></li>
            ) : null}
            {tree.original ? renderNode(tree.original) : null}
          </ul>
        </div>
      </div>
      <div className="flex min-h-14 items-center justify-between gap-2 border-t border-ink-faint px-4 py-1.5 md:px-0">
        {back ? (
          <Button variant="link" className="min-w-0 shrink" onClick={() => goBack(back.target)}>
            <back.icon aria-hidden /><span className="truncate">{back.label}</span>
          </Button>
        ) : <span />}
        {stops.length > 0 ? (
          <div role="group" aria-label={t('chat.tree.tour')} className="flex shrink-0 items-center">
            <Button variant="icon" aria-label={t('chat.tree.previous')} onClick={() => go(stops[(at < 1 ? stops.length : at) - 1]!, true, false)}><ArrowLeft aria-hidden /></Button>
            <span className="type-note tabular-nums">{at < 0 ? '–' : at + 1}／{stops.length}</span>
            <Button variant="icon" aria-label={t('chat.tree.next')} onClick={() => go(stops[(at + 1) % stops.length]!, true, false)}><ArrowRight aria-hidden /></Button>
          </div>
        ) : null}
      </div>
      <p role="status" className="sr-only">
        {!moved ? null : node && node.children.length > 0 ? t('chat.tree.grew', { count: node.children.length }) : t('chat.tree.leaf')}
      </p>
    </div>
  )
}

function CameraCard({ id, thought, match, panel, focus, quote, labelLang, scene, plan, choose, children }: {
  id: string
  thought: Thought
  match?: boolean
  panel: ReactNode
  focus: string
  quote: boolean
  labelLang: Lang
  scene: Scene
  plan: ReturnType<typeof planCards>
  choose: (key: string) => void
  children?: ReactNode
}) {
  const place = scene.places[id]
  const card = plan.get(id)
  if (!card) return null
  const open = id === focus && quote
  return (
    <div data-measure={id} className={cn('absolute', id === focus && 'z-10')}
      style={{ left: place?.x ?? 0, top: place?.y ?? 0, width: card.width, ...(place ? {} : { visibility: 'hidden' }) }}>
      <button type="button" data-card={id} data-match={match} aria-expanded={open} onClick={() => choose(id)}
        className={cardClass(thought.look, match, cn('min-h-11 cursor-pointer', id === focus && 'outline-2 outline-chalk'))}>
        <CardFace thought={thought} labelLang={labelLang} match={match}>{children}</CardFace>
      </button>
      {open ? panel : null}
    </div>
  )
}

function FocusQuote({ thought, brief, onFull }: { thought: Thought; brief: boolean; onFull: () => void }) {
  const t = useT()
  const panel = useRef<HTMLDivElement>(null)
  const [clipped, setClipped] = useState(false)
  useLayoutEffect(() => {
    const text = panel.current?.querySelector('blockquote')
    if (text && brief) setClipped(text.scrollHeight > text.clientHeight + 2)
  }, [brief])
  return (
    <div ref={panel}>
      <Quote thought={thought} brief={brief}>
        {brief && clipped ? <Button variant="link" className="self-start" onClick={onFull}>{t('chat.tree.full')}</Button> : null}
      </Quote>
    </div>
  )
}
