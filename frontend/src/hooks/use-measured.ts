import { useLayoutEffect, useState, type RefObject } from 'react'

export type Measured = {
  /** 量的時候畫面正在顯示哪一份內容；和目前的不同，代表新內容還沒量好。 */
  content: string
  width: number
  height: number
  heights: Record<string, number>
}

function read(container: HTMLElement, content: string): Measured {
  const heights: Record<string, number> = {}
  for (const item of container.querySelectorAll<HTMLElement>('[data-measure]')) heights[item.dataset.measure!] = item.offsetHeight
  return { content, width: container.clientWidth, height: container.clientHeight, heights }
}

function same(a: Measured, b: Measured) {
  const keys = Object.keys(a.heights)
  return a.content === b.content && a.width === b.width && a.height === b.height && keys.length === Object.keys(b.heights).length
    && keys.every((key) => a.heights[key] === b.heights[key])
}

/**
 * 量容器的大小，以及其中每個 `data-measure="編號"` 元素的高度。
 * 每次畫面更新後、顯示前就量好；之後字型載入或視窗改變大小時再量一次。
 */
export function useMeasured(container: RefObject<HTMLElement | null>, content: string): Measured {
  const [measured, setMeasured] = useState<Measured>({ content, width: 0, height: 0, heights: {} })
  // 每次更新都重量：卡片內容、寬度或數量都會影響高度；量到一樣的結果就停止更新
  useLayoutEffect(() => {
    const element = container.current
    if (!element) return
    const update = () => setMeasured((previous) => {
      const next = read(element, content)
      return same(previous, next) ? previous : next
    })
    update()
    const observer = new ResizeObserver(update)
    observer.observe(element)
    for (const item of element.querySelectorAll('[data-measure]')) observer.observe(item)
    return () => observer.disconnect()
  })
  return measured
}
