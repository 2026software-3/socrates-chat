import { useLayoutEffect, useRef, type HTMLAttributes } from 'react'
import { fadeIn, MOTION, motionAllowed } from './motion'

/**
 * A list that is filtered or sorted in place: rows that stay slide to their new position, new rows fade in.
 * Rows must keep their `key`. Everything is in its final place at once; only the drawing catches up.
 */
export function SlidingList({ as: List = 'ul', ...props }: HTMLAttributes<HTMLElement> & { as?: 'ul' | 'div' }) {
  const list = useRef<HTMLUListElement & HTMLDivElement>(null)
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

    // All reading comes before the first change, so a long list is laid out only once
    const start = element.getBoundingClientRect().top - element.scrollTop
    const screen = window.innerHeight
    const visible = (top: number) => start + top > -screen / 2 && start + top < screen * 1.5
    const moves: { row: Element; distance?: number; running: Animation[] }[] = []
    for (const [row, top] of after) {
      const old = before.get(row)
      if (old === undefined) {
        if (visible(top)) moves.push({ row, running: [] })
        continue
      }
      const running = row.getAnimations().filter((animation) => animation.id === 'slide')
      const shift = running.length > 0 ? new DOMMatrix(getComputedStyle(row).transform).m42 : 0
      const distance = old + shift - top
      if (running.length === 0 && (Math.abs(distance) < 1 || (!visible(top) && !visible(old)))) continue
      // A row from far away starts just off the screen instead of racing across it
      moves.push({ row, distance: Math.max(-screen, Math.min(screen, distance)), running })
    }
    for (const { row, distance, running } of moves) {
      for (const animation of running) animation.cancel()
      if (distance === undefined) fadeIn(row)
      else row.animate([{ transform: `translateY(${distance}px)` }, { transform: 'none' }], { ...MOTION, id: 'slide' })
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
