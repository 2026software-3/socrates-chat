import { useEffect, useRef, type RefObject } from 'react'

/** 用原生的 modal dialog 蓋住整頁：底下的頁面留著但不能操作，離開時焦點回到原處。 */
export function useCoveringDialog(focusFirst: RefObject<HTMLElement | null>): RefObject<HTMLDialogElement | null> {
  const dialogRef = useRef<HTMLDialogElement>(null)

  useEffect(() => {
    const dialog = dialogRef.current
    if (!dialog) return
    const before = document.activeElement
    const { overflow } = document.documentElement.style
    document.documentElement.style.overflow = 'hidden'
    dialog.showModal()
    focusFirst.current?.focus()

    // 底下頁面開著的視窗會把這裡的 Esc 和點擊當成「關閉視窗」，沒送出的輸入就不見了
    const ignoreEscape = (event: KeyboardEvent) => {
      if (event.key !== 'Escape') return
      event.preventDefault()
      event.stopImmediatePropagation()
    }
    const keepInside = (event: Event) => event.stopPropagation()
    window.addEventListener('keydown', ignoreEscape, true)
    dialog.addEventListener('pointerdown', keepInside)
    return () => {
      window.removeEventListener('keydown', ignoreEscape, true)
      dialog.removeEventListener('pointerdown', keepInside)
      dialog.close()
      document.documentElement.style.overflow = overflow
      if (before instanceof HTMLElement) before.focus()
    }
  }, [focusFirst])

  return dialogRef
}
