import { useEffectEvent, useId, useLayoutEffect, useRef } from 'react'
import { ArrowLeft, ArrowRight } from 'lucide-react'
import { cn } from 'cn'
import { Button } from '@/components/vedute/button'
import { useT } from '@/i18n'
import { GAP, around, cardWidth, clip, place, type Box, type Spot } from './placement'
import { focusRegion, focusTarget, guideAction, guideStops, guideTargets } from './targets'
import './guide.css'

export type SpotlightGuideProps = {
  /** 目標的 `data-guide` 名稱；紅粉筆框圍住全部同名目標。 */
  target: string
  /** 一起亮出來、但沒有框的地方。 */
  also?: string
  step: number
  total: number
  title: string
  body: string
  onBack?: () => void
  onNext?: () => void
  /** 沒有 `onSkip` 就是最後一步：按「完成」、Esc 或直接操作目標都算完成。 */
  onSkip?: () => void
  onDone?: () => void
}

/** 黏在上下緣的殼層會蓋住目標，亮起來的範圍與捲動都要讓開。 */
function viewRoom() {
  const edge = (side: 'top' | 'bottom') => [...document.querySelectorAll(`[data-guide-shell="${side}"]`)]
    .map((element) => element.getBoundingClientRect()).filter((rect) => rect.height > 0)
  return {
    left: 0,
    right: document.documentElement.clientWidth,
    top: Math.max(0, ...edge('top').map((rect) => rect.bottom)),
    bottom: Math.min(window.innerHeight, ...edge('bottom').map((rect) => rect.top)),
  }
}

/** 捲動容器裡的目標只亮出看得見的部分。 */
function clipToScroller(element: HTMLElement, box: Box): Box {
  const scroller = element.closest('[role="log"]')?.getBoundingClientRect()
  return scroller ? clip(box, scroller) : box
}

const path = ({ x, y, w, h }: Box) => (w > 0 && h > 0 ? `M${x} ${y}h${w}v${h}h${-w}z` : '')

/**
 * 首次使用指引的一步（DESIGN.md「首次使用指引」）：墨色遮罩在目標處開洞，洞裡的按鈕可以直接操作。
 * 掛上時出現、卸下時還原殼層；目標不見時由使用它的人立刻卸下。
 */
export function SpotlightGuide({ target, also, step, total, title, body, onBack, onNext, onSkip, onDone }: SpotlightGuideProps) {
  const t = useT()
  const titleId = useId()
  const bodyId = useId()
  const scrim = useRef<HTMLDivElement>(null)
  const rim = useRef<SVGRectElement>(null)
  const card = useRef<HTMLElement>(null)

  /** 把遮罩的洞、框與字卡對齊目標現在的位置。 */
  function align(): Spot | undefined {
    const targets = guideTargets(target)
    if (!card.current || !scrim.current || !rim.current || targets.length === 0) return undefined
    const view = viewRoom()
    const width = cardWidth(view.right)
    card.current.style.width = `${width}px`
    const whole = around(targets.map((element) => element.getBoundingClientRect()))
    const action = guideAction(targets)?.getBoundingClientRect()
    const spot = place(whole, { w: width, h: card.current.offsetHeight }, view, action && action.left + action.width / 2)
    const main = clip(whole, spot)
    const others = also ? guideTargets(also).map((element) => (
      clip(clipToScroller(element, around([element.getBoundingClientRect()])), spot)
    )) : []
    scrim.current.style.clipPath = `path(evenodd, "M0 0H${window.innerWidth}V${window.innerHeight}H0z${[main, ...others].map(path).join('')}")`
    const { x, y, w, h } = main
    for (const [name, value] of Object.entries({ x, y, width: w, height: h })) rim.current.setAttribute(name, String(value))
    card.current.style.translate = `${Math.round(spot.x)}px ${Math.round(spot.y)}px`
    return spot
  }

  /** 先捲到看得見：整組放不下時，至少讓第一個目標（連同它的主要按鈕）露出來。 */
  function reveal() {
    const spot = align()
    if (!spot) return
    const targets = guideTargets(target)
    const room = spot.bottom - spot.top
    let box = around(targets.map((element) => element.getBoundingClientRect()))
    if (box.h > room) box = around([targets[0]!.getBoundingClientRect()])
    if (box.y >= spot.top && box.y + box.h <= spot.bottom) return
    let by = box.y - spot.top - 8
    const action = guideAction(targets)?.getBoundingClientRect()
    if (box.h > room && action && action.bottom - by > spot.bottom - 8) by = action.bottom - spot.bottom + 16
    document.documentElement.scrollTop += by
    align()
  }

  /** 焦點走到被字卡或殼層擋住的目標時，把它捲出來。 */
  function revealStop(stop: HTMLElement) {
    if (card.current?.contains(stop)) return
    const spot = align()
    if (!spot) return
    const rect = stop.getBoundingClientRect()
    if (rect.top >= spot.top && rect.bottom <= spot.bottom) return
    document.documentElement.scrollTop += rect.bottom - spot.bottom + GAP
    align()
  }

  function finish() {
    focusTarget(guideTargets(target))
    onDone?.()
  }

  function skip() {
    focusTarget(guideTargets(target))
    onSkip?.()
  }

  const onReveal = useEffectEvent(reveal)
  const onFrame = useEffectEvent(align)
  const onKeyDown = useEffectEvent((event: KeyboardEvent) => {
    if (event.isComposing || !card.current) return
    if (event.key === 'Escape') {
      event.preventDefault()
      if (onSkip) skip()
      else finish()
      return
    }
    if (event.key !== 'Tab') return
    event.preventDefault()
    const stops = guideStops([card.current, ...guideTargets(target)])
    const at = stops.indexOf(document.activeElement as HTMLElement)
    const next = at < 0 ? (event.shiftKey ? stops.length - 1 : 0) : (at + (event.shiftKey ? -1 : 1) + stops.length) % stops.length
    const stop = stops[next]
    if (!stop) return
    stop.focus({ preventScroll: true })
    revealStop(stop)
  })
  /** 最後一步直接打字或按輸入列也算完成；焦點留在使用者按的地方。 */
  const onUse = useEffectEvent((event: Event) => {
    if (onDone && event.target instanceof Node && guideTargets(target).some((element) => element.contains(event.target as Node))) onDone()
  })

  useLayoutEffect(() => {
    const element = card.current
    if (!element) return
    const shell = [...document.querySelectorAll<HTMLElement>('[data-guide-shell]')].filter((part) => !part.inert)
    for (const part of shell) part.inert = true
    onReveal()
    element.focus({ preventScroll: true })

    let frame = requestAnimationFrame(function follow() {
      onFrame()
      frame = requestAnimationFrame(follow)
    })
    // 字型載入或轉向會改變字卡高度，要重新讓出目標
    const resize = new ResizeObserver(() => onReveal())
    resize.observe(element)
    const keydown = (event: KeyboardEvent) => onKeyDown(event)
    const use = (event: Event) => onUse(event)
    document.addEventListener('keydown', keydown)
    document.addEventListener('click', use)
    document.addEventListener('input', use)
    return () => {
      cancelAnimationFrame(frame)
      resize.disconnect()
      document.removeEventListener('keydown', keydown)
      document.removeEventListener('click', use)
      document.removeEventListener('input', use)
      for (const part of shell) part.inert = false
      if (element.contains(document.activeElement)) focusRegion(document.querySelector<HTMLElement>('main'))
    }
  }, [])

  return (
    <>
      {/* 點暗處沒有作用，焦點也留在原地 */}
      <div ref={scrim} aria-hidden="true" className="vedute-guide-scrim fixed inset-0 z-50 bg-ink/48" onMouseDown={(event) => event.preventDefault()} />
      <svg aria-hidden="true" className="pointer-events-none fixed inset-0 z-50 size-full">
        <rect ref={rim} pathLength={1} className="vedute-guide-rim" />
      </svg>
      <section ref={card} role="dialog" aria-labelledby={titleId} aria-describedby={bodyId} tabIndex={-1} className="vedute-guide-card">
        <div className="mb-2 flex items-center justify-between text-ink-soft">
          <span className="type-note">{t('onboarding.progress', { step, total })}</span>
          <span aria-hidden="true" className="flex items-center gap-1">
            {Array.from({ length: total }, (_, index) => (
              <span key={index} className={cn('w-6', index < step ? 'h-0.75 bg-ink' : 'h-px bg-ink-soft')} />
            ))}
          </span>
        </div>
        <h2 id={titleId} className="type-h3 text-balance">{title}</h2>
        <p id={bodyId} className="type-body mt-1 text-pretty">{body}</p>
        <div className="vedute-guide-actions">
          {onSkip ? <Button variant="ghost" onClick={skip}>{t('onboarding.skip')}</Button> : null}
          <span className="flex-1" />
          {onBack ? <Button variant="quiet" onClick={onBack}><ArrowLeft aria-hidden />{t('onboarding.back')}</Button> : null}
          {onNext ? <Button onClick={onNext}>{t('onboarding.next')}<ArrowRight aria-hidden /></Button> : null}
          {onDone ? <Button onClick={finish}>{t('onboarding.done')}</Button> : null}
        </div>
      </section>
    </>
  )
}
