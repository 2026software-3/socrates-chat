/**
 * 頁面用 `data-guide="<名稱>"` 標出指引可以指的地方；載入中或讀取失敗時不要標，指引就不會出現。
 * 殼層用 `data-guide-shell` 標出指引期間不能操作的部分，黏在畫面上下緣的另外寫 `top`、`bottom`。
 */
export const guideTargets = (name: string) => [...document.querySelectorAll<HTMLElement>(`[data-guide="${name}"]`)]

const FOCUSABLE = 'a[href], button:not([disabled]), input:not([disabled]), textarea:not([disabled])'
const ACTION = '.vedute-button[data-vedute-variant="primary"]:not([disabled]), textarea:not([disabled])'

const visible = (element: HTMLElement) => element.checkVisibility?.() !== false

/** 目標裡的主要按鈕或輸入框；目標本身就是按鈕時回傳自己。 */
export function guideAction(targets: HTMLElement[]): HTMLElement | undefined {
  const first = targets[0]
  if (!first) return undefined
  return first.matches(ACTION) ? first : first.querySelector<HTMLElement>(ACTION) ?? undefined
}

export function guideStops(roots: HTMLElement[]): HTMLElement[] {
  return roots
    .flatMap((root) => [...(root.matches(FOCUSABLE) ? [root] : []), ...root.querySelectorAll<HTMLElement>(FOCUSABLE)])
    .filter(visible)
}

/** 沒有按鈕可以接手焦點時，暫時讓一個區域可以聚焦，焦點才不會掉回頁首。 */
export function focusRegion(element: HTMLElement | null | undefined) {
  if (!element) return
  element.tabIndex = -1
  element.dataset.guideRest = ''
  element.addEventListener('blur', () => {
    element.removeAttribute('tabindex')
    delete element.dataset.guideRest
  }, { once: true })
  element.focus({ preventScroll: true })
}

export function focusTarget(targets: HTMLElement[]) {
  const action = guideAction(targets) ?? guideStops(targets.slice(0, 1))[0]
  if (action) action.focus({ preventScroll: true })
  else focusRegion(targets[0])
}
