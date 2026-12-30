import { useCallback, useEffect, useRef, useState, type HTMLAttributes, type ReactNode } from 'react'
import { Portal } from 'radix-ui'
import { Popper } from 'radix-ui/internal'

const OPEN_DELAY = 400
/** 滑鼠從按鈕移到提示上的緩衝。 */
const CLOSE_DELAY = 120

type Handlers = Pick<
  HTMLAttributes<HTMLElement>,
  'onPointerMove' | 'onPointerLeave' | 'onPointerDown' | 'onKeyUp' | 'onBlur' | 'onClick'
>

/** 同時只顯示一個提示。 */
let closeCurrent: (() => void) | undefined

/**
 * 純圖示按鈕的名稱提示（DESIGN.md「純圖示按鈕要有名稱提示」）：把 `label` 顯示出來，回傳要接到按鈕上的事件與提示本身。
 *
 * 不用 radix 的 Tooltip：它會登記成最上層的 DismissableLayer，提示開著時 Esc 只關提示，對話框要再按一次。
 * 這裡只用同一套定位元件，Esc 關掉提示後照常往下傳。
 */
export function useIconTooltip(label: string | undefined, props: Handlers): { handlers: Handlers; tooltip: ReactNode } {
  const [anchor, setAnchor] = useState<HTMLElement | null>(null)
  const timer = useRef<number | undefined>(undefined)
  const pointerInside = useRef(false)
  const openedByKeyboard = useRef(false)

  const close = useCallback(function closeSelf() {
    window.clearTimeout(timer.current)
    openedByKeyboard.current = false
    if (closeCurrent === closeSelf) closeCurrent = undefined
    setAnchor(null)
  }, [])

  const open = (element: HTMLElement) => {
    window.clearTimeout(timer.current)
    if (closeCurrent !== close) closeCurrent?.()
    closeCurrent = close
    setAnchor(element)
  }

  const closeSoon = () => {
    window.clearTimeout(timer.current)
    if (!openedByKeyboard.current) timer.current = window.setTimeout(close, CLOSE_DELAY)
  }

  useEffect(() => close, [close])

  useEffect(() => {
    if (!anchor) return
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') close()
    }
    document.addEventListener('keydown', onKeyDown, true)
    return () => document.removeEventListener('keydown', onKeyDown, true)
  }, [anchor, close])

  if (!label) return { handlers: props, tooltip: null }

  const handlers: Handlers = {
    // 用 move 而不是 enter：對話框關閉或版面變動讓按鈕剛好落在游標下時，不會自己跳出來。
    onPointerMove: (event) => {
      props.onPointerMove?.(event)
      if (event.pointerType === 'touch' || pointerInside.current) return
      pointerInside.current = true
      window.clearTimeout(timer.current)
      const element = event.currentTarget
      if (!anchor && !hasOpenPopup(element)) timer.current = window.setTimeout(() => open(element), OPEN_DELAY)
    },
    onPointerLeave: (event) => {
      props.onPointerLeave?.(event)
      pointerInside.current = false
      closeSoon()
    },
    onPointerDown: (event) => {
      props.onPointerDown?.(event)
      close()
    },
    // Tab 放開時焦點已經在這顆按鈕上；程式還原的焦點（例如關閉對話框）不會有這個事件。
    onKeyUp: (event) => {
      props.onKeyUp?.(event)
      const element = event.currentTarget
      if (event.key !== 'Tab' || !element.matches(':focus-visible') || hasOpenPopup(element)) return
      open(element)
      openedByKeyboard.current = true
    },
    onBlur: (event) => {
      props.onBlur?.(event)
      close()
    },
    onClick: (event) => {
      props.onClick?.(event)
      close()
    },
  }

  const tooltip = anchor && (
    <Popper.Root>
      <Popper.Anchor virtualRef={{ current: anchor }} />
      <Portal.Root asChild>
        {/* 內容與按鈕的 aria-label 相同，對螢幕閱讀器隱藏，避免念兩次。 */}
        <Popper.Content
          side="top"
          collisionPadding={8}
          hideWhenDetached
          aria-hidden="true"
          data-vedute-icon-tooltip=""
          className="vedute-icon-tooltip"
          onPointerEnter={() => window.clearTimeout(timer.current)}
          onPointerLeave={closeSoon}
        >
          <span>{label}</span>
        </Popper.Content>
      </Portal.Root>
    </Popper.Root>
  )

  return { handlers, tooltip }
}

/** 按鈕自己的選單或小卡開著時，提示不要蓋上去。 */
function hasOpenPopup(element: HTMLElement) {
  return element.hasAttribute('aria-haspopup') && element.getAttribute('aria-expanded') === 'true'
}
