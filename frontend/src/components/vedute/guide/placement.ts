export type Box = { x: number; y: number; w: number; h: number }
/** 目標可以露出來的範圍（扣掉字卡與黏住的殼層）。 */
type Room = { left: number; right: number; top: number; bottom: number }
export type Spot = Room & { side: 'right' | 'below' | 'above' | 'left' | 'dock' | 'edge'; x: number; y: number }

const PAD = 6
export const GAP = 14
const EDGE = 16
const CARD_WIDTH = 360
const PHONE = 768
/** 手機橫放：上下都放不下字卡。 */
const SHORT = 560

export function around(rects: { left: number; top: number; right: number; bottom: number }[]): Box {
  const x = Math.min(...rects.map((r) => r.left)) - PAD
  const y = Math.min(...rects.map((r) => r.top)) - PAD
  return {
    x, y,
    w: Math.max(...rects.map((r) => r.right)) + PAD - x,
    h: Math.max(...rects.map((r) => r.bottom)) + PAD - y,
  }
}

export function clip(box: Box, room: Room): Box {
  const x = Math.max(room.left, box.x)
  const y = Math.max(room.top, box.y)
  return {
    x, y,
    w: Math.max(0, Math.min(room.right, box.x + box.w) - x),
    h: Math.max(0, Math.min(room.bottom, box.y + box.h) - y),
  }
}

export const cardWidth = (viewport: number) => (viewport < PHONE ? viewport - EDGE * 2 : CARD_WIDTH)

/**
 * 手機字卡貼底，目標在下半部時改放目標上方；平板以上依序試目標的右、下、上、左，
 * 都放不下就停在角落。手機橫放時字卡靠邊，讓開主要按鈕那一側。
 */
export function place(target: Box, card: { w: number; h: number }, view: Room, actionCenter?: number): Spot {
  const phone = view.right < PHONE
  const room = { ...view, left: 2, right: view.right - 2 }
  if (!phone) {
    const x = Math.min(Math.max(EDGE, target.x), view.right - card.w - EDGE)
    const y = Math.min(Math.max(view.top + EDGE, target.y), view.bottom - card.h - EDGE)
    const right = target.x + target.w + GAP
    const below = target.y + target.h + GAP
    const above = target.y - GAP - card.h
    const left = target.x - GAP - card.w
    if (right + card.w <= view.right - EDGE) return { ...room, side: 'right', x: right, y }
    if (below + card.h <= view.bottom - EDGE) return { ...room, side: 'below', x, y: below }
    if (above >= view.top + EDGE) return { ...room, side: 'above', x, y: above }
    if (left >= EDGE) return { ...room, side: 'left', x: left, y }
    if (view.bottom < SHORT) {
      const onLeft = actionCenter !== undefined && actionCenter > view.right / 2
      const edge = onLeft ? EDGE : view.right - card.w - EDGE
      return {
        ...room, ...(onLeft ? { left: edge + card.w + GAP } : { right: edge - GAP }),
        side: 'edge', x: edge, y: Math.max(EDGE, view.bottom - card.h - EDGE),
      }
    }
  }
  const x = phone ? EDGE : view.right - card.w - EDGE
  if (target.y > view.bottom / 2) return { ...room, side: 'dock', x, y: Math.max(EDGE, target.y - GAP - card.h) }
  const y = view.bottom - card.h - EDGE
  return { ...room, side: 'dock', x, y, bottom: y - GAP }
}
