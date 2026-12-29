import { useEffect, useLayoutEffect, useRef, useState, type MouseEvent, type ReactNode } from 'react'
import { BookOpen, MessageSquare, RotateCcw } from 'lucide-react'
import { cn } from 'cn'
import { Button } from '@/components/vedute/button'
import { DirectoryRow, DirectoryRowSkeleton } from '@/components/vedute/directory-row'
import { Meta } from '@/components/vedute/meta'
import { SkeletonRegion } from '@/components/vedute/skeleton'
import { StackBar } from '@/components/vedute/stack-bar'
import { Stamp } from '@/components/vedute/stamp'
import { StatusChip } from '@/components/vedute/status-chip'
import { Switch } from '@/components/vedute/switch'
import type { Period } from '@/features/admin/diagnostics-model'
import { RequestChart } from '@/features/admin/request-chart'
import { RadarResult } from '@/features/chat/radar-chart'
import { ClaimGroups } from '@/features/dashboard/claim-groups'
import { registerMessages } from '@/i18n'
import { staffBundles } from '@/i18n/staff'
import { useMediaQuery } from '@/hooks/use-media-query'
import { distributionAt, participationAt, radarAt, requestsAt, topics } from './data'
import { MotionScope } from './motion-scope'
import './motion.css'

type Choice = { id: string; label: string; reason?: string; recommended?: boolean }

const NOW: Choice = { id: 'now', label: '現在' }
const noop = () => {}

registerMessages(staffBundles)

export function MotionStudy() {
  const system = useMediaQuery('(prefers-reduced-motion: reduce)', false)
  const [chosen, setChosen] = useState(false)
  const reduced = system || chosen
  return (
    <main lang="zh-Hant" data-study-reduced={reduced ? '' : undefined} className="mx-auto grid max-w-7xl grid-cols-[minmax(0,1fr)] gap-10 px-4 pt-6 pb-24 md:px-6">
      <header className="sticky top-0 z-10 -mx-4 flex flex-wrap items-center justify-between gap-x-6 border-b border-ink bg-surface px-4 py-2 md:-mx-6 md:px-6">
        <h1 className="type-h1">內頁動畫比較</h1>
        <Switch label="減少動態" checked={reduced} disabled={system} onCheckedChange={setChosen} />
      </header>

      <Group title="1　圖表第一次出現">
        <Replayed name="1-1　雷達圖" reduced={reduced} choices={[
          NOW,
          { id: 'draw', label: 'A　描出輪廓', recommended: true, reason: '和換頁時描出建築的紅粉筆同一種筆法。' },
          { id: 'centre', label: 'B　由中心展開', reason: '動作較簡單，和其他網站的圖表相近。' },
        ]}>
          {(id) => <MotionScope active={id !== 'now'} data-enter={id} className="study-chart"><RadarResult radar={radarAt(0)} /></MotionScope>}
        </Replayed>
        <Replayed name="1-2　比例條" reduced={reduced} choices={[
          NOW,
          { id: 'bar', label: 'A　由左往右', recommended: true, reason: '順著閱讀方向，數字一開始就看得到。' },
        ]}>
          {(id) => <MotionScope active={id !== 'now'} data-enter={id}><StackBar ariaLabel="參與情況" segments={participationAt(0)} /></MotionScope>}
        </Replayed>
        <Replayed name="1-3　論點分布" reduced={reduced} choices={[
          NOW,
          { id: 'bar', label: 'A　由左往右', recommended: true, reason: '只動長條，理由文字直接顯示。' },
        ]}>
          {(id) => <MotionScope active={id !== 'now'} data-enter={id}><Claims step={0} /></MotionScope>}
        </Replayed>
        <Replayed name="1-4　管理者圖表" reduced={reduced} choices={[
          NOW,
          { id: 'rise', label: 'A　由底線升起', recommended: true, reason: '整張圖一起動，0.45 秒就能開始看。' },
          { id: 'sweep', label: 'B　由左往右刻出', reason: '順著時間出現，但最新的資料最晚看到。' },
        ]}>
          {(id) => <MotionScope active={id !== 'now'} data-enter={id}><RequestChart points={requestsAt('24h', 0)} bucket="hour" /></MotionScope>}
        </Replayed>
      </Group>

      <Group title="2　圖表數值更新">
        <Updated name="2-1　雷達圖" action="多一輪資料" reduced={reduced}>
          {(id, step) => <MotionScope active={id !== 'now'} className="study-chart"><RadarResult radar={radarAt(step)} /></MotionScope>}
        </Updated>
        <Updated name="2-2　論點分布" action="重新分組" reduced={reduced}>
          {(id, step) => <MotionScope active={id !== 'now'}><Claims step={step} /></MotionScope>}
        </Updated>
        <Requests reduced={reduced} />
      </Group>

      <Group title="3　骨架換成內容">
        <Loading reduced={reduced} />
      </Group>

      <Group title="4　展開與篩選">
        <Expanding reduced={reduced} />
        <Filtering reduced={reduced} />
      </Group>
    </main>
  )
}

function Group({ title, children }: { title: string; children: ReactNode }) {
  return <section className="grid grid-cols-[minmax(0,1fr)] gap-8"><h2 className="type-h2">{title}</h2>{children}</section>
}

/** Side by side from tablet up; a phone shows one at a time. */
function Compare({ name, choices, reduced, controls, children }: {
  name: string
  choices: Choice[]
  reduced: boolean
  controls: ReactNode
  children: (id: string) => ReactNode
}) {
  const wide = useMediaQuery('(min-width: 768px)')
  const recommended = choices.find((choice) => choice.recommended)!.id
  const [picked, setPicked] = useState<string>()
  const view = picked ?? (wide ? 'all' : recommended)
  const shown = view === 'all' ? choices : choices.filter((choice) => choice.id === view)
  return (
    <section aria-label={name} className="grid grid-cols-[minmax(0,1fr)] gap-3 border-t border-ink-faint pt-4">
      <div className="flex flex-wrap items-center justify-between gap-x-6 gap-y-2">
        <h3 className="type-h3">{name}</h3>
        <div className="flex flex-wrap gap-2">{controls}</div>
      </div>
      <div role="group" aria-label={`${name}：顯示哪一種`} className="flex flex-wrap gap-x-1">
        {[{ id: 'all', label: '並排' }, ...choices].map(({ id, label }) => (
          <Button key={id} variant="ghost" aria-pressed={view === id} className={cn('px-3', view === id && 'type-control-strong text-chalk underline underline-offset-8')} onClick={() => setPicked(id)}>{label}</Button>
        ))}
      </div>
      <div className={cn('grid grid-cols-[minmax(0,1fr)] items-start gap-4', shown.length === 2 && 'md:grid-cols-2', shown.length === 3 && 'md:grid-cols-2 xl:grid-cols-3')}>
        {shown.map(({ id, label, recommended: best, reason }) => (
          <div key={id} data-study-panel={id} className="grid min-w-0 grid-cols-[minmax(0,1fr)] gap-4 border border-ink-faint bg-surface p-4">
            <div className="flex min-h-7 items-center gap-3">
              <p className="type-body-strong">{label}</p>
              {best ? <StatusChip tone="active">建議</StatusChip> : null}
            </div>
            {children(reduced ? 'now' : id)}
            {reason ? <p className="type-note border-t border-ink-faint pt-3 text-ink-soft">{reason}</p> : null}
          </div>
        ))}
      </div>
    </section>
  )
}

function Replayed({ name, choices, reduced, children }: {
  name: string
  choices: Choice[]
  reduced: boolean
  children: (id: string) => ReactNode
}) {
  const [run, setRun] = useState(0)
  return (
    <Compare name={name} choices={choices} reduced={reduced}
      controls={<Button variant="quiet" onClick={() => setRun((n) => n + 1)}><RotateCcw aria-hidden="true" />重播</Button>}>
      {(id) => <div key={`${run}-${id}`}>{children(id)}</div>}
    </Compare>
  )
}

const MOVE: Choice = { id: 'move', label: 'A　從舊值移到新值', recommended: true, reason: '看得出哪裡變多、哪裡變少；連續按也會從目前的位置接下去。' }

function Updated({ name, action, reduced, children }: {
  name: string
  action: string
  reduced: boolean
  children: (id: string, step: number) => ReactNode
}) {
  const [step, setStep] = useState(0)
  return (
    <Compare name={name} choices={[NOW, MOVE]} reduced={reduced}
      controls={<Button variant="quiet" onClick={() => setStep((n) => n + 1)}>{action}</Button>}>
      {(id) => children(id, step)}
    </Compare>
  )
}

function Claims({ step }: { step: number }) {
  return <ClaimGroups topic={distributionAt(step)} activityId="study" activityTitle="電車難題" canRegroup={false} onChanged={noop} />
}

const PERIODS: { id: Period; label: string }[] = [{ id: '24h', label: '24 小時' }, { id: '7d', label: '7 天' }, { id: '30d', label: '30 天' }]

function Requests({ reduced }: { reduced: boolean }) {
  const [{ period, step }, setView] = useState<{ period: Period; step: number }>({ period: '24h', step: 0 })
  const choices: Choice[] = [
    NOW,
    { id: 'rise', label: 'A　換範圍時重新升起', recommended: true, reason: '不同範圍的長條是不同的時間，所以重新出現；自動更新時只移動高度。' },
    { id: 'fade', label: 'B　換範圍時淡入', reason: '較安靜；自動更新時同樣只移動高度。' },
  ]
  return (
    <Compare name="2-3　管理者圖表" choices={choices} reduced={reduced} controls={<>
      {PERIODS.map(({ id, label }) => (
        <Button key={id} variant={id === period ? 'primary' : 'quiet'} aria-pressed={id === period} onClick={() => setView({ period: id, step: 0 })}>{label}</Button>
      ))}
      <Button variant="quiet" onClick={() => setView((view) => ({ ...view, step: view.step + 1 }))}>自動更新一次</Button>
    </>}>
      {(id) => (
        <MotionScope active={id !== 'now'} data-enter={id}>
          <RequestChart points={requestsAt(period, step)} bucket={period === '24h' ? 'hour' : 'day'} />
        </MotionScope>
      )}
    </Compare>
  )
}

/** A skeleton seen for less than this was hardly noticed, so the content does not fade. */
const NOTICED = 200

function Loading({ reduced }: { reduced: boolean }) {
  const [load, setLoad] = useState({ run: 0, wait: 0, done: true })
  useEffect(() => {
    if (load.done) return
    const timer = window.setTimeout(() => setLoad((current) => ({ ...current, done: true })), load.wait)
    return () => window.clearTimeout(timer)
  }, [load])
  const start = (wait: number) => setLoad(({ run }) => ({ run: run + 1, wait, done: false }))
  const fade = load.wait >= NOTICED
  return (
    <Compare name="3-1　題目列表" reduced={reduced} choices={[
      NOW,
      { id: 'fade', label: 'A　內容淡入', recommended: true, reason: '0.15 秒；很快就載入時直接顯示。' },
      { id: 'cross', label: 'B　骨架與內容交疊', reason: '同樣 0.15 秒，中間不會變空白，但新舊形狀會短暫重疊。' },
    ]} controls={<>
      <Button variant="quiet" onClick={() => start(900)}>載入（1 秒）</Button>
      <Button variant="quiet" onClick={() => start(100)}>載入（很快）</Button>
    </>}>
      {(id) => load.done ? (
        <div key={load.run} className="relative">
          <TopicList rows={topics.slice(0, 3)} className={id !== 'now' && fade ? 'study-appear' : undefined} />
          {id === 'cross' && fade ? <div aria-hidden="true" className="study-leave flex flex-col gap-3"><Rows /></div> : null}
        </div>
      ) : <SkeletonRegion loadingLabel="載入中" className="flex flex-col gap-3"><Rows /></SkeletonRegion>}
    </Compare>
  )
}

const Rows = () => Array.from({ length: 3 }, (_, index) => <DirectoryRowSkeleton key={index} variant="topic" />)

type Topic = (typeof topics)[number]

function TopicList({ rows, className, rowClass, listRef }: { rows: Topic[]; className?: string; rowClass?: string; listRef?: React.Ref<HTMLUListElement> }) {
  return (
    <ul ref={listRef} role="list" aria-label="練習題目" className={cn('flex flex-col gap-3', className)}>
      {rows.map(({ id, numeral, title, books, practices }) => (
        <li key={id} data-row={id} className={rowClass}>
          <DirectoryRow variant="topic" stamp={<Stamp prefix="ΖΗΤ." numeral={numeral} tone="caeruleum" />}
            title={<h4 className="wrap-anywhere">{title}</h4>}
            meta={<>
              <Meta icon={BookOpen} variant="bibliographic" value={`${books} 本書`} />
              {practices > 0 && <Meta icon={MessageSquare} variant="bibliographic" value={`練習過 ${practices} 次`} />}
            </>}
            actions={<Button variant="quiet">開始練習</Button>} />
        </li>
      ))}
    </ul>
  )
}

function Expanding({ reduced }: { reduced: boolean }) {
  return (
    <Compare name="4-1　展開說明" reduced={reduced} controls={null} choices={[
      NOW,
      { id: 'height', label: 'A　慢慢展開', recommended: true, reason: '和書目「展開版本」相同的 0.32 秒，看得出內容從哪裡來。' },
      { id: 'text', label: 'B　只有文字淡入', reason: '下面的內容仍會一次跳開。' },
    ]}>
      {(id) => <Details mode={id} />}
    </Compare>
  )
}

/** The real explanations under the radar chart. */
function Details({ mode }: { mode: string }) {
  const running = useRef(new WeakMap<HTMLElement, { animation: Animation; opening: boolean }>())

  function toggle(event: MouseEvent<HTMLDivElement>) {
    const summary = event.target instanceof Element ? event.target.closest('summary') : null
    const details = summary?.parentElement
    if (!summary || !(details instanceof HTMLDetailsElement) || mode === 'now') return
    if (mode === 'text') {
      if (!details.open) summary.nextElementSibling?.animate([{ opacity: 0 }, { opacity: 1 }], 150)
      return
    }
    event.preventDefault()
    const previous = running.current.get(details)
    const opening = previous ? !previous.opening : !details.open
    const from = details.offsetHeight
    previous?.animation.cancel()
    details.open = opening
    const to = details.offsetHeight
    details.open = true
    details.style.overflow = 'clip'
    const animation = details.animate([{ height: `${from}px` }, { height: `${to}px` }], { duration: 320, easing: 'cubic-bezier(.2, .7, .2, 1)' })
    running.current.set(details, { animation, opening })
    animation.onfinish = () => {
      details.open = opening
      details.style.overflow = ''
      running.current.delete(details)
    }
  }

  // The click comes from the button-like <summary>, by mouse or keyboard; the wrapper only listens
  return <div onClickCapture={toggle} className="[&_svg[role=img]]:hidden"><RadarResult radar={radarAt(0)} /></div>
}

const FILTERS = [undefined, '倫理', '形上', '知識']

function Filtering({ reduced }: { reduced: boolean }) {
  const [tag, setTag] = useState<string>()
  const rows = topics.filter((topic) => tag === undefined || topic.tags.includes(tag))
  return (
    <Compare name="4-2　篩選列表" reduced={reduced} choices={[
      NOW,
      { id: 'fade', label: 'A　新出現的淡入', recommended: true, reason: '0.15 秒；打字搜尋時，留下的列不會一直移動。' },
      { id: 'slide', label: 'B　留下的滑到新位置', reason: '看得出順序怎麼變，但連續打字時畫面一直在動。' },
    ]} controls={FILTERS.map((value) => (
      <Button key={value ?? 'all'} variant={value === tag ? 'primary' : 'quiet'} aria-pressed={value === tag} onClick={() => setTag(value)}>{value ?? '全部'}</Button>
    ))}>
      {(id) => <Filtered key={id} mode={id} rows={rows} />}
    </Compare>
  )
}

function Filtered({ mode, rows }: { mode: string; rows: Topic[] }) {
  const list = useRef<HTMLUListElement>(null)
  const tops = useRef<Map<string, number>>(undefined)
  const ids = rows.map((row) => row.id).join()
  useLayoutEffect(() => {
    const before = tops.current
    const items = Array.from(list.current!.children) as HTMLElement[]
    tops.current = new Map(items.map((item) => [item.dataset.row!, item.offsetTop]))
    if (!before || mode === 'now') return
    for (const item of items) {
      const top = before.get(item.dataset.row!)
      if (top === undefined) item.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 150, easing: 'ease-out' })
      else if (mode === 'slide' && top !== item.offsetTop) {
        const shown = item.getAnimations().length ? new DOMMatrix(getComputedStyle(item).transform).m42 : 0
        for (const animation of item.getAnimations()) animation.cancel()
        item.animate([{ transform: `translateY(${top + shown - item.offsetTop}px)` }, { transform: 'none' }], { duration: 320, easing: 'cubic-bezier(.2, .7, .2, 1)' })
      }
    }
  }, [ids, mode])
  return <TopicList rows={rows} listRef={list} />
}
