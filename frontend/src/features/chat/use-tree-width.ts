import { useLayoutEffect, useRef, useState, type RefObject } from 'react'

/**
 * 邏輯樹可用的寬度；還沒量到時是 null。
 * 改變寬度可能把整棵樹換成鏡頭（或相反），卡片會重新建立，所以換完後把焦點放回同一個想法。
 * `returning` 是從對話返回：一開始就把焦點放回 `fallback`，並捲到看得見。
 */
export function useTreeWidth(container: RefObject<HTMLElement | null>, fallback: string, returning: boolean): number | null {
  const [width, setWidth] = useState<number | null>(null)
  const focused = useRef<string | null>(null)
  const arriving = useRef(returning)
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
    if (!element || width === null) return
    const find = (key: string) => element.querySelector<HTMLElement>(`[data-card="${key}"]`)
    if (arriving.current) {
      arriving.current = false
      const card = find(fallback)
      card?.focus({ preventScroll: true })
      // 鏡頭會自己移到想法上；清單與整棵樹等位置量好後再捲
      if (!card?.closest('[data-testid="tree-view"]')) requestAnimationFrame(() => card?.scrollIntoView?.({ block: 'center' }))
      return
    }
    if (focused.current === null || document.activeElement !== document.body) return
    const card = find(focused.current)
    ;(card && !card.closest('[data-tucked]') ? card : find(fallback))?.focus({ preventScroll: true })
    focused.current = null
  }, [container, width, fallback])
  return width
}
