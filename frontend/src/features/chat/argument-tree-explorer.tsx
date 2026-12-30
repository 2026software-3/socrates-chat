import { useContext, useCallback, useMemo, useRef, useState } from 'react'
import { useLocation } from 'react-router'
import { ListTree, TreeDeciduous } from 'lucide-react'
import { Alert } from '@/components/vedute/alert'
import { Button } from '@/components/vedute/button'
import { Select } from '@/components/vedute/select'
import { inLens, LENSES, readTree, type ArgumentTree, type KeyedNode, type Lens, type ReadTree } from '@/features/chat/argument-tree'
import { ArgumentTreeCamera } from '@/features/chat/argument-tree-camera'
import { ArgumentTreeList, Card } from '@/features/chat/argument-tree-list'
import { thoughtOf } from '@/features/chat/argument-tree-thought'
import { ArgumentTreeWhole } from '@/features/chat/argument-tree-whole'
import { readPlace, TeacherTreeContext, TreePlaceContext } from '@/features/chat/tree-place'
import { TURN } from '@/features/chat/olive-scene'
import { planWhole } from '@/features/chat/olive-whole'
import type { CameraPosition } from '@/features/chat/use-tree-camera'
import { useTreeWidth } from '@/features/chat/use-tree-width'
import { useMediaQuery } from '@/hooks/use-media-query'
import { useT } from '@/i18n'
import type { Lang } from '@/i18n/define'

/** 符合「想看什麼」的想法，依畫面由上往下的順序。 */
function stopsFor(tree: ReadTree, lens: Lens): string[] {
  if (lens === 'all') return []
  const walk = (node: KeyedNode): string[] => [...(inLens(node, lens) ? [node.key] : []), ...node.children.flatMap(walk)]
  return [...walk(tree.current), ...(tree.transition && lens === 'change' ? [TURN] : []), ...(tree.original ? walk(tree.original) : [])]
}

/** 邏輯樹：放得下就顯示整棵橄欖樹，放不下用鏡頭；任何時候都能改看清單。`labelLang` 是摘要文字的語言。 */
export function ArgumentTreeExplorer({ tree: source, labelLang }: { tree: ArgumentTree; labelLang: Lang }) {
  const teacher = useContext(TeacherTreeContext)
  const t = useT()
  const tree = useMemo(() => readTree(source), [source])
  const { state } = useLocation()
  // 從對話返回時，停在原本的想法與看法；只看進頁當下的紀錄
  const [place] = useState(() => readPlace(state, tree))
  const [lens, setLens] = useState<Lens>(place?.lens ?? 'all')
  const [asList, setAsList] = useState(place?.list ?? false)
  const start: CameraPosition = { focus: tree.current.key, quote: false }
  const [position, setPosition] = useState<CameraPosition>(place ? { focus: place.card, quote: true } : start)
  const stops = useMemo(() => stopsFor(tree, lens), [tree, lens])
  const container = useRef<HTMLDivElement>(null)
  const width = useTreeWidth(container, position.focus, place !== null)
  const placeOf = useCallback((card: string) => ({ card, lens, list: asList }), [lens, asList])
  const plan = useMemo(() => width === null ? null : planWhole(tree, width), [tree, width])
  const phone = useMediaQuery('(max-width: 767px)', false)

  if (!tree.original && tree.current.children.length === 0) {
    return (
      <div ref={container} className="flex max-w-190 flex-col gap-4">
        <section aria-label={t('chat.tree.current')}><Card thought={thoughtOf(tree.current)} open={place !== null} labelLang={labelLang} /></section>
        <Alert><p className="type-body">{t(teacher ? 'teacher.tree.single' : 'chat.tree.single')}</p></Alert>
      </div>
    )
  }

  const choose = (next: Lens) => {
    setLens(next)
    // 整棵樹都看得到，只標出符合的想法
    if (plan) return
    const first = stopsFor(tree, next)[0]
    if (next === 'all') setPosition(start)
    else if (first) setPosition({ focus: first, quote: true })
  }
  const nothing = lens !== 'all' && stops.length === 0
  return (
    <TreePlaceContext value={placeOf}>
    <div ref={container} className="flex min-w-0 flex-col gap-4">
      <div className="flex flex-col gap-2">
        <div className="flex items-center justify-between gap-3">
          {phone ? (
            <div className="min-w-0 flex-1">
              <Select label={t('chat.tree.lens')} hideLabel value={lens} onValueChange={(value) => choose(value as Lens)}
                options={LENSES.map((value) => ({ value, label: t(`chat.tree.lens.${value}`) }))} />
            </div>
          ) : (
            <div role="group" aria-label={t('chat.tree.lens')} className="flex flex-wrap gap-2">
              {LENSES.map((value) => (
                <Button key={value} variant={lens === value ? 'primary' : 'quiet'} aria-pressed={lens === value} onClick={() => choose(value)}>
                  {t(`chat.tree.lens.${value}`)}
                </Button>
              ))}
            </div>
          )}
          <Button variant="link" className="shrink-0" onClick={() => setAsList(!asList)}>
            {asList ? <TreeDeciduous aria-hidden /> : <ListTree aria-hidden />}{t(asList ? 'chat.tree.asTree' : 'chat.tree.asList')}
          </Button>
        </div>
        {asList || plan || nothing ? (
          <p role="status" className="type-note text-ink-soft empty:hidden">
            {nothing ? t('chat.tree.foundNone') : lens === 'all' ? null : t('chat.tree.found', { count: stops.length })}
          </p>
        ) : null}
      </div>
      {asList ? <div className="flex max-w-190 flex-col gap-4"><ArgumentTreeList tree={tree} labelLang={labelLang} lens={lens} reveal={place?.list ? place.card : undefined} /></div>
        : plan && width !== null ? <ArgumentTreeWhole tree={tree} labelLang={labelLang} lens={nothing ? 'all' : lens} plan={plan} width={width} position={position} onMove={setPosition} />
        : width === null ? null
        : <ArgumentTreeCamera tree={tree} labelLang={labelLang} lens={nothing ? 'all' : lens} stops={stops} position={position} onMove={setPosition} />}
    </div>
    </TreePlaceContext>
  )
}
