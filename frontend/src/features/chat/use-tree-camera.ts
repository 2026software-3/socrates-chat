import { useLayoutEffect, useRef, type KeyboardEvent, type PointerEvent, type RefObject } from 'react'
import type { Scene } from '@/features/chat/olive-scene'
import { flyTo } from '@/lib/fly-to'

export type CameraPosition = {
  /** 目前想法的 `key`，或 `TURN`。 */
  focus: string
  /** 是否展開原句。 */
  quote: boolean
}

const ARROWS: Partial<Record<string, readonly [number, number]>> = { ArrowUp: [0, -1], ArrowDown: [0, 1], ArrowLeft: [-1, 0], ArrowRight: [1, 0] }

/** 焦點在卡片上時，方向鍵移到那個方向最近的卡片。 */
export function moveByArrow(event: KeyboardEvent) {
  const step = ARROWS[event.key]
  const from = (event.target as HTMLElement).closest<HTMLElement>('[data-card]')
  if (!step || !from) return
  event.preventDefault()
  const next = nearestCard(from, step)
  next?.focus({ preventScroll: true })
  next?.scrollIntoView({ block: 'nearest', inline: 'nearest' })
}

/** 往某個方向找最近的卡片。 */
function nearestCard(from: HTMLElement, [dx, dy]: readonly [number, number]) {
  const middle = (element: HTMLElement) => {
    const box = element.getBoundingClientRect()
    return [box.x + box.width / 2, box.y + box.height / 2] as const
  }
  const [x, y] = middle(from)
  let best: HTMLElement | undefined
  let bestScore = Infinity
  for (const card of from.closest('[data-tree]')!.querySelectorAll<HTMLElement>('[data-card]')) {
    if (card === from || card.closest('[data-tucked]')) continue
    const [cx, cy] = middle(card)
    const ahead = (cx - x) * dx + (cy - y) * dy
    const aside = Math.abs((cx - x) * dy) + Math.abs((cy - y) * dx)
    if (ahead >= 8 && ahead + aside * 2 < bestScore) {
      best = card
      bestScore = ahead + aside * 2
    }
  }
  return best
}

/** 滑鼠在空白處按住可以拖動；觸控由瀏覽器自己捲動。 */
export function dragToPan(event: PointerEvent<HTMLDivElement>) {
  if (event.pointerType !== 'mouse' || event.button !== 0 || (event.target as HTMLElement).closest('[data-measure]')) return
  const view = event.currentTarget
  view.setPointerCapture(event.pointerId)
  const move = (next: globalThis.PointerEvent) => view.scrollBy(-next.movementX, -next.movementY)
  view.addEventListener('pointermove', move)
  view.addEventListener('lostpointercapture', () => view.removeEventListener('pointermove', move), { once: true })
}

type Shot = { focus: string; quote: boolean; width: number; height: number; origin: Scene['origin'] }

/** 位置改變時，先讓畫面接在原來的地方，再把鏡頭移過去。 */
export function useTreeCamera(
  viewRef: RefObject<HTMLDivElement | null>,
  scene: Scene,
  { focus, quote }: CameraPosition,
  { width, height }: { width: number; height: number },
  focusAfterMoveRef: RefObject<boolean>,
) {
  const last = useRef<Shot | null>(null)
  const stop = useRef<() => void>(() => {})
  useLayoutEffect(() => {
    const view = viewRef.current
    // 新的一層還在量，等位置算好再移動
    if (scene.focus !== focus) return
    if (!view || width === 0) {
      if (view && focusAfterMoveRef.current) focusCard(view, focus)
      focusAfterMoveRef.current = false
      return
    }
    const before = last.current
    const moved = before !== null && (before.focus !== focus || before.quote !== quote)
    const resized = before !== null && (before.width !== width || before.height !== height)
    // 主張的位置固定在原點，畫布往左、往上長大多少，捲動位置就補多少
    if (before) view.scrollTo(view.scrollLeft + scene.origin[0] - before.origin[0], view.scrollTop + scene.origin[1] - before.origin[1])
    stop.current()
    if (!before || resized) view.scrollTo(scene.target.x, scene.target.y)
    else stop.current = flyTo(view, scene.target.x, scene.target.y)
    if (moved && before.focus !== focus) sprout(view, focus, scene.direction)
    if (focusAfterMoveRef.current) focusCard(view, focus)
    focusAfterMoveRef.current = false
    last.current = { focus, quote, width, height, origin: scene.origin }
  }, [viewRef, scene, focus, quote, width, height, focusAfterMoveRef])
  useLayoutEffect(() => () => stop.current(), [])
}

function focusCard(view: HTMLElement, key: string) {
  view.querySelector<HTMLElement>(`[data-card="${key}"]`)?.focus({ preventScroll: true })
}

/** 新的一層長出來：枝從目前的想法往外伸，卡片跟著浮現。 */
function sprout(view: HTMLElement, focus: string, direction: Scene['direction']) {
  if (window.matchMedia?.('(prefers-reduced-motion: reduce)').matches) return
  const easing = 'cubic-bezier(.2,.7,.2,1)'
  view.querySelector('[data-growing]')?.animate?.(
    [{ clipPath: direction === 'up' ? 'inset(100% 0 0 0)' : 'inset(0 0 100% 0)' }, { clipPath: 'inset(0)' }], { duration: 800, easing })
  const children = [...view.querySelectorAll<HTMLElement>('[data-measure]')]
    .filter((card) => card.dataset.measure!.startsWith(`${focus}-`) && !card.closest('[data-tucked]'))
  children.forEach((card, index) => card.animate?.(
    [{ opacity: 0, transform: 'translateY(14px)' }, { opacity: 1, transform: 'none' }],
    { duration: 420, delay: Math.min(index, 8) * 60 + 180, easing, fill: 'backwards' }))
}
