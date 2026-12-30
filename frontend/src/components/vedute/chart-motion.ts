import { useEffect, useLayoutEffect, useRef, type RefObject } from 'react'
import { MOTION, motionAllowed } from './motion'

const NUMBER = /-?\d+(?:\.\d+)?/g
const ATTRIBUTES = ['points', 'd', 'cx', 'cy'] as const

type Mark = { shown: string; target: string; stop?: () => void }

const outline = (text: string) => text.replace(NUMBER, '#')
const numbers = (text: string) => (text.match(NUMBER) ?? []).map(Number)

/** Draws one attribute from what is on screen to its new value. */
function moveMark(element: Element, name: string, mark: Mark) {
  const from = numbers(mark.shown)
  const until = numbers(mark.target)
  // An animation without keyframes only keeps the time, on the same curve as the CSS motion
  const clock = element.animate([], MOTION)
  let frame = 0
  const show = (value: string) => {
    mark.shown = value
    element.setAttribute(name, value)
  }
  mark.stop = () => {
    cancelAnimationFrame(frame)
    clock.cancel()
    mark.stop = undefined
  }
  const draw = () => {
    const progress = clock.effect?.getComputedTiming().progress
    if (progress === null || progress === undefined) {
      mark.stop?.()
      show(mark.target)
      return
    }
    let i = 0
    show(mark.target.replace(NUMBER, () => {
      const value = from[i]! + (until[i]! - from[i]!) * progress
      i += 1
      return value.toFixed(1)
    }))
    frame = requestAnimationFrame(draw)
  }
  draw()
}

/**
 * When the data changes, `data-chart-mark` shapes move to their new values from wherever they are now,
 * so quick updates never jump back. A new `layout` (the chart's width) is followed at once.
 */
export function useChartMotion(root: RefObject<Element | null>, layout: string | number = '') {
  const marks = useRef(new Map<Element, Map<string, Mark>>())
  const drawnLayout = useRef(layout)

  // After every render: only attributes React has just rewritten are new
  useLayoutEffect(() => {
    const previous = marks.current
    const move = drawnLayout.current === layout && motionAllowed()
    drawnLayout.current = layout
    marks.current = new Map()
    for (const element of root.current?.querySelectorAll('[data-chart-mark]') ?? []) {
      const attributes = previous.get(element) ?? new Map<string, Mark>()
      marks.current.set(element, attributes)
      for (const name of ATTRIBUTES) {
        const value = element.getAttribute(name)
        if (value === null) continue
        const mark = attributes.get(name)
        if (!mark) {
          attributes.set(name, { shown: value, target: value })
          continue
        }
        if (value === mark.shown) continue
        mark.stop?.()
        mark.target = value
        if (move && outline(mark.shown) === outline(value)) moveMark(element, name, mark)
        else mark.shown = value
      }
    }
    for (const [element, attributes] of previous) {
      if (!marks.current.has(element)) for (const mark of attributes.values()) mark.stop?.()
    }
  })

  useEffect(() => () => {
    for (const attributes of marks.current.values()) {
      for (const [, mark] of attributes) mark.stop?.()
    }
    marks.current = new Map()
  }, [])
}

type Share = { from: number; to: number; animation?: Animation }

const shareNow = ({ from, to, animation }: Share) => {
  const progress = animation?.effect?.getComputedTiming().progress
  return progress === null || progress === undefined ? to : from + (to - from) * progress
}

/**
 * Where each part of a proportion bar starts. The share of a part that is gone begins in its neighbour,
 * so the other boundaries stay where they were.
 */
export function startingShares(before: ReadonlyMap<string, number>, parts: readonly string[]): number[] {
  const from = parts.map((part) => before.get(part) ?? 0)
  let neighbour = 0
  for (const [part, share] of before) {
    const index = parts.indexOf(part)
    if (index >= 0) neighbour = index
    else if (from.length > 0) from[neighbour]! += share
  }
  return from
}

/** Slides the boundaries of a proportion bar. Parts are matched by colour: regrouping gives them new names. */
export function useBarMotion(bar: RefObject<HTMLElement | null>) {
  const shares = useRef(new Map<string, Share>())

  useLayoutEffect(() => {
    const elements = Array.from(bar.current?.children ?? []) as HTMLElement[]
    const seen = new Map<string, number>()
    const parts = elements.map((element) => {
      const tone = element.dataset.tone ?? ''
      const count = seen.get(tone) ?? 0
      seen.set(tone, count + 1)
      return `${tone}-${count}`
    })
    const targets = elements.map((element) => Number(element.style.flexGrow))
    const previous = shares.current
    if (parts.length === previous.size && parts.every((part, i) => previous.get(part)?.to === targets[i])) return

    const from = startingShares(new Map(Array.from(previous, ([part, share]) => [part, shareNow(share)])), parts)
    for (const share of previous.values()) share.animation?.cancel()
    const move = previous.size > 0 && motionAllowed()
    shares.current = new Map(parts.map((part, i) => {
      const share: Share = { from: from[i]!, to: targets[i]! }
      if (move && Math.abs(share.from - share.to) > 0.01) {
        share.animation = elements[i]!.animate([{ flexGrow: share.from }, { flexGrow: share.to }], MOTION)
      }
      return [part, share]
    }))
  })
}
