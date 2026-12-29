import { useLayoutEffect, useRef, useState, type RefObject } from 'react'

/**
 * 邏輯樹可用的寬度；還沒量到時是 null。
 * 改變寬度可能把整棵樹換成鏡頭（或相反），卡片會重新建立，所以換完後把焦點放回同一個想法。
 */
export function useTreeWidth(container: RefObject<HTMLElement | null>, fallback: string): number | null {
  const [width, setWidth] = useState<number | null>(null)
  const focused = useRef<string | null>(null)
  useLayoutEffect(() => {
    const element = container.current
    if (!element) return
    const update = () => {
      const inside = document.activeElement?.closest<HTMLElement>('[data-tree] *')
      focused.current = inside && element.contains(inside) ? inside.closest<HTMLElement>('[data-card]')?.dataset.card ?? '' : null
      setWidth(element.clientWidth)
    }
    update()
    const observer = new ResizeObserver(update)
    observer.observe(element)
    return () => observer.disconnect()
  }, [container])
  useLayoutEffect(() => {
    const element = container.current
    if (!element || focused.current === null || document.activeElement !== document.body) return
    const find = (key: string) => element.querySelector<HTMLElement>(`[data-card="${key}"]`)
    const card = find(focused.current)
    ;(card && !card.closest('[data-tucked]') ? card : find(fallback))?.focus({ preventScroll: true })
    focused.current = null
  }, [container, width, fallback])
  return width
}
