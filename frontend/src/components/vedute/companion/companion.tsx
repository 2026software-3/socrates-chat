import { useEffect, useEffectEvent, useRef, useState, type KeyboardEvent, type PointerEvent } from 'react'
import { cn } from 'cn'
import { RotateCcw, RotateCw } from 'lucide-react'
import still from '@/assets/companion-default.webp'
import { Alert } from '@/components/vedute/alert'
import { Button } from '@/components/vedute/button'
import { Skeleton, SkeletonRegion } from '@/components/vedute/skeleton'
import { useT } from '@/i18n'
import './companion.css'
import { loadView } from './load-view'
import { isPart, slots, type Outfit } from './parts-index'
import type { View } from './view'

const TURN_MS = 1200
const HOP_MS = 1100
const standing = { frame: 0, lift: 0, lean: 0 }

/** A newer backend may offer parts this version cannot draw yet; leave those slots empty. */
function drawable(outfit: Outfit): Outfit {
  const known = { ...outfit }
  for (const slot of slots) {
    const id = outfit[slot]
    if (id !== null && !isPart(slot, id)) known[slot] = null
  }
  return known
}

/** The default look as a picture in the same frame as `Companion`, for pages that load the 3D figure only on demand. */
export function CompanionStill({ alt, className }: { alt: string; className?: string }) {
  return (
    <div data-slot="companion" className={cn('flex h-100 flex-col', className)}>
      <div className="vedute-companion"><img src={still} alt={alt} width={512} height={768} /></div>
    </div>
  )
}

/**
 * The 3D Socrates in front of the engraved forum. Set the height with `className` (`h-100` unless given); the page owns the outfit.
 * `turnOnChange` shows new parts from every side by turning once around and ending at the front;
 * any input stops it, and reduced motion faces the front at once.
 * `celebration` makes the figure hop twice on the spot each time the number changes; `undefined` and 0 do nothing.
 * Without WebGL 2 it shows a still picture and a note, so pages must also state in text what is worn.
 */
export function Companion({ outfit, turnOnChange = false, celebration = 0, className }: {
  outfit: Outfit
  turnOnChange?: boolean
  celebration?: number
  className?: string
}) {
  const t = useT()
  const canvasRef = useRef<HTMLCanvasElement>(null)
  const viewRef = useRef<View | null>(null)
  const drag = useRef<{ pointerId: number; x: number; angle: number } | null>(null)
  /** The extra angle of the turn; kept out of `angle` so assistive technology is not told about every frame. */
  const turn = useRef({ frame: 0, extra: 0 })
  const hop = useRef(standing)
  const [state, setState] = useState<'loading' | 'ready' | 'unavailable'>('loading')
  const [angle, setAngle] = useState(0)
  /** Redraws even when an input ends the turn at the angle it already had. */
  const [inputs, setInputs] = useState(0)

  const draw = useEffectEvent(() => {
    const canvas = canvasRef.current
    if (!canvas || !viewRef.current) return
    const scale = Math.min(window.devicePixelRatio, 2)
    const width = Math.round(canvas.clientWidth * scale)
    const height = Math.round(canvas.clientHeight * scale)
    // A page can hide the figure, for example in an inactive tab.
    if (width && height) {
      const { lift, lean } = hop.current
      viewRef.current.draw(width, height, angle + turn.current.extra, { lift, lean })
    }
  })
  const dress = useEffectEvent(() => viewRef.current?.equip(drawable(outfit)))

  useEffect(() => {
    const canvas = canvasRef.current!
    let active = true
    const observer = new ResizeObserver(() => draw())
    const onLost = (event: Event) => {
      // Without this the browser never restores the context.
      event.preventDefault()
      setState('unavailable')
    }
    const onRestored = () => setState('ready')

    async function start() {
      try {
        const { createView } = await loadView()
        if (!active) return
        viewRef.current = createView(canvas)
        canvas.addEventListener('webglcontextlost', onLost)
        canvas.addEventListener('webglcontextrestored', onRestored)
        dress()
        observer.observe(canvas)
        setState('ready')
      } catch (error) {
        console.warn('The 3D figure is unavailable', error)
        if (active) setState('unavailable')
      }
    }
    void start()

    return () => {
      active = false
      observer.disconnect()
      canvas.removeEventListener('webglcontextlost', onLost)
      canvas.removeEventListener('webglcontextrestored', onRestored)
      viewRef.current?.dispose()
      viewRef.current = null
    }
  }, [])

  const worn = slots.map((slot) => outfit[slot]).join()
  useEffect(() => { dress() }, [worn])
  useEffect(() => { draw() }, [worn, angle, inputs, state])

  function stopTurn() {
    cancelAnimationFrame(turn.current.frame)
    turn.current = { frame: 0, extra: 0 }
  }
  /** The angle on screen, between -180 and 180. */
  const shownAngle = useEffectEvent(() => {
    const degrees = (((angle + turn.current.extra) % 360) + 360) % 360
    return degrees > 180 ? degrees - 360 : degrees
  })
  useEffect(() => {
    if (!turnOnChange || state !== 'ready') return
    // Whatever way the figure faced, it ends at the front, after one full turn plus the way back.
    const from = shownAngle()
    const to = from > 0 ? -360 : 360
    setAngle(0)
    if (window.matchMedia?.('(prefers-reduced-motion: reduce)').matches) return
    let start: number | undefined
    const step = (now: number) => {
      start ??= now
      const progress = Math.min((now - start) / TURN_MS, 1)
      const eased = progress * progress * (3 - 2 * progress)
      turn.current = progress < 1 ? { frame: requestAnimationFrame(step), extra: from + (to - from) * eased } : { frame: 0, extra: 0 }
      draw()
    }
    turn.current = { frame: requestAnimationFrame(step), extra: from }
    // Keep `extra`: another change continues from the angle on screen.
    return () => cancelAnimationFrame(turn.current.frame)
  }, [turnOnChange, worn, state])

  function stopHop() {
    cancelAnimationFrame(hop.current.frame)
    hop.current = standing
  }
  useEffect(() => {
    if (!celebration || window.matchMedia?.('(prefers-reduced-motion: reduce)').matches) return
    let start: number | undefined
    const step = (now: number) => {
      start ??= now
      const progress = Math.min((now - start) / HOP_MS, 1)
      const settling = 1 - progress
      hop.current = progress < 1 ? {
        frame: requestAnimationFrame(step),
        lift: Math.abs(Math.sin(progress * 2 * Math.PI)) * 0.3 * settling,
        lean: Math.sin(progress * 4 * Math.PI) * 0.08 * settling,
      } : standing
      draw()
    }
    hop.current = { ...standing, frame: requestAnimationFrame(step) }
    return stopHop
  }, [celebration])

  function turnTo(degrees: number) {
    stopTurn()
    stopHop()
    setInputs((count) => count + 1)
    setAngle(((Math.round(degrees) % 360) + 360) % 360)
  }

  function onKeyDown(event: KeyboardEvent) {
    const next = { ArrowLeft: angle - 15, ArrowDown: angle - 15, ArrowRight: angle + 15, ArrowUp: angle + 15, Home: 0 }[event.key]
    if (next === undefined) return
    event.preventDefault()
    turnTo(next)
  }
  function onPointerDown(event: PointerEvent<HTMLCanvasElement>) {
    if (!event.isPrimary || event.button !== 0) return
    event.currentTarget.setPointerCapture(event.pointerId)
    // Take over from the angle on screen, so the figure does not jump.
    const shown = angle + turn.current.extra
    turnTo(shown)
    drag.current = { pointerId: event.pointerId, x: event.clientX, angle: shown }
  }
  function onPointerMove(event: PointerEvent<HTMLCanvasElement>) {
    if (drag.current?.pointerId !== event.pointerId) return
    turnTo(drag.current.angle + ((event.clientX - drag.current.x) * 360) / event.currentTarget.clientWidth)
  }

  return (
    <div data-slot="companion" className={cn('flex h-100 flex-col gap-3', className)}>
      <div className="vedute-companion">
        <canvas ref={canvasRef} hidden={state === 'unavailable'} tabIndex={state === 'ready' ? 0 : -1}
          role="slider" aria-label={t('companionFigure.label')} aria-hidden={state !== 'ready'}
          aria-valuemin={0} aria-valuemax={359} aria-valuenow={angle} aria-valuetext={t('companionFigure.angle', { degrees: angle })}
          onKeyDown={onKeyDown} onPointerDown={onPointerDown} onPointerMove={onPointerMove}
          onLostPointerCapture={(event) => { if (drag.current?.pointerId === event.pointerId) drag.current = null }} />
        {state === 'loading' && (
          <SkeletonRegion loadingLabel={t('common.loading')} className="vedute-companion-loading"><Skeleton className="size-full" /></SkeletonRegion>
        )}
        {state === 'unavailable' && <img src={still} alt={t('companionFigure.still')} width={512} height={768} />}
        {state === 'ready' && (
          <div className="vedute-companion-turn">
            <Button variant="icon" aria-label={t('companionFigure.turnLeft')} onClick={() => turnTo(angle - 45)}><RotateCcw aria-hidden="true" /></Button>
            <Button variant="icon" aria-label={t('companionFigure.turnRight')} onClick={() => turnTo(angle + 45)}><RotateCw aria-hidden="true" /></Button>
          </div>
        )}
      </div>
      {state === 'unavailable' && <Alert>{t('companionFigure.unavailable')}</Alert>}
    </div>
  )
}
