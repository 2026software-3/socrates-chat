import { useImperativeHandle, useLayoutEffect, useRef, type HTMLAttributes, type Ref } from 'react'
import { fadeIn, MOTION, motionAllowed } from './motion'

/**
 * A list that is filtered or sorted in place: rows that stay slide to their new position, new rows fade in.
 * Rows must keep their `key`. Everything is in its final place at once; only the drawing catches up.
 */
export function SlidingList({ as: List = 'ul', ref, ...props }: HTMLAttributes<HTMLElement> & { as?: 'ul' | 'div'; ref?: Ref<HTMLElement> }) {
  const list = useRef<HTMLUListElement & HTMLDivElement>(null)
  useImperativeHandle(ref, () => list.current!, [])
  const tops = useRef<Map<Element, number>>(undefined)

  // Rows change height on their own (a wrapped title, an opened work), so the positions are kept up to date
  useLayoutEffect(() => {
    const element = list.current
    if (!element) return
    const observer = new ResizeObserver(() => { tops.current = measure(element) })
    observer.observe(element)
    return () => observer.disconnect()
  }, [])

  useLayoutEffect(() => {
    const element = list.current
    if (!element) return
    const before = tops.current
    const after = measure(element)
    tops.current = after
    if (!before || sameRows(before, after) || !motionAllowed()) return
    for (const [row, top] of after) {
      const old = before.get(row)
      if (old === undefined) {
        fadeIn(row)
        continue
      }
      const running = row.getAnimations().filter((animation) => animation.id === 'slide')
      const shift = running.length > 0 ? new DOMMatrix(getComputedStyle(row).transform).m42 : 0
      const distance = old + shift - top
      if (Math.abs(distance) < 1) continue
      for (const animation of running) animation.cancel()
      row.animate([{ transform: `translateY(${distance}px)` }, { transform: 'none' }], { ...MOTION, id: 'slide' })
    }
  })

  return <List {...props} ref={list} />
}

function measure(list: HTMLElement) {
  const start = list.offsetTop
  return new Map(Array.from(list.children, (row) => [row, (row as HTMLElement).offsetTop - start] as const))
}

function sameRows(a: Map<Element, number>, b: Map<Element, number>) {
  const rows = Array.from(b.keys())
  return a.size === b.size && Array.from(a.keys()).every((row, i) => row === rows[i])
}
