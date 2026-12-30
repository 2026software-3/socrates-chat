import { useLayoutEffect, useRef, type RefObject } from 'react'
import { MOTION, motionAllowed } from '../motion'

type Move = { x: number; y: number; animation?: Animation }

/**
 * Slides the mark of the current page (`data-nav-mark`, a direct child of its item) over from the item
 * that was current before. The menu itself changes at once; choosing again quickly continues from where the mark is.
 */
export function useNavMark(menu: RefObject<HTMLElement | null>) {
  const last = useRef<{ item: Element; move: Move }>(undefined)

  useLayoutEffect(() => {
    const mark = menu.current?.querySelector('[data-nav-mark]')
    const item = mark?.parentElement
    const previous = last.current
    if (!mark || !item) {
      last.current = undefined
      return
    }
    if (item === previous?.item) return
    const move: Move = { x: 0, y: 0 }
    last.current = { item, move }
    if (!previous?.item.isConnected || !motionAllowed()) return

    const from = previous.item.getBoundingClientRect()
    const to = item.getBoundingClientRect()
    const progress = previous.move.animation?.effect?.getComputedTiming().progress
    const left = progress === null || progress === undefined ? 0 : 1 - progress
    // Items may differ in width; the marks sit at the same place from the centre
    move.x = from.left + from.width / 2 - to.left - to.width / 2 + previous.move.x * left
    move.y = from.top - to.top + previous.move.y * left
    if (Math.abs(move.x) < 1 && Math.abs(move.y) < 1) return
    move.animation = mark.animate([{ transform: `translate(${move.x}px, ${move.y}px)` }, { transform: 'none' }], MOTION)
  })
}
