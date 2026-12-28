const USER_MOVES = ['pointerdown', 'wheel', 'touchstart'] as const
/** 會換焦點或捲動畫面的按鍵。 */
const MOVING_KEYS = new Set(['ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight', 'Tab', 'PageUp', 'PageDown', 'Home', 'End', ' '])

/** 把捲動容器平順地移到指定位置。使用者一動手就停；系統設定減少動態時直接到位。回傳停止函式。 */
export function flyTo(view: HTMLElement, x: number, y: number): () => void {
  const fromX = view.scrollLeft
  const fromY = view.scrollTop
  const distance = Math.hypot(x - fromX, y - fromY)
  if (distance < 2 || window.matchMedia?.('(prefers-reduced-motion: reduce)').matches) {
    view.scrollTo(x, y)
    return () => {}
  }
  const duration = Math.min(900, 420 + distance * 0.5)
  const start = performance.now()
  let frame = 0
  const stop = () => {
    cancelAnimationFrame(frame)
    for (const type of USER_MOVES) view.removeEventListener(type, stop)
    document.removeEventListener('keydown', onKey)
  }
  const onKey = (event: KeyboardEvent) => { if (MOVING_KEYS.has(event.key)) stop() }
  const step = (now: number) => {
    const t = Math.min(1, (now - start) / duration)
    const eased = t < 0.5 ? 4 * t ** 3 : 1 - (2 - 2 * t) ** 3 / 2
    view.scrollTo(fromX + (x - fromX) * eased, fromY + (y - fromY) * eased)
    if (t < 1) frame = requestAnimationFrame(step)
    else stop()
  }
  for (const type of USER_MOVES) view.addEventListener(type, stop, { passive: true })
  // 焦點可能在畫面外的按鈕上，所以聽整份文件
  document.addEventListener('keydown', onKey)
  frame = requestAnimationFrame(step)
  return stop
}
