import { useCallback, useLayoutEffect, useRef, useState } from 'react'

/** Radix 把視窗直接放在 body 底下；選單與說明多包一層，不會選到。 */
const DIALOG = 'body > :is([role="dialog"], [role="alertdialog"])[data-state="open"]'

function createHost() {
  const host = document.createElement('div')
  host.className = 'vedute-toaster'
  host.setAttribute('data-radix-aria-hidden-exclude', '') // 視窗打開的瞬間通知還在外面，不要被一起隱藏
  // 視窗用 document 上的 pointerdown 判斷「點到外面就關閉」；通知在視窗裡時，按它不算外面
  host.addEventListener('pointerdown', (event) => {
    if (host.parentElement !== document.body) event.stopPropagation()
  })
  return host
}

/** 照平常的位置放，會不會蓋到視窗。 */
function coversDialog(host: HTMLElement, dialog: HTMLElement) {
  const { bottom, right, width } = getComputedStyle(host)
  const box = dialog.getBoundingClientRect()
  const top = window.innerHeight - parseFloat(bottom) - host.offsetHeight
  const left = window.innerWidth - parseFloat(right) - parseFloat(width)
  return box.bottom > top && box.right > left
}

/**
 * 共用通知的容器，一直是同一個節點，搬家時計時與內容都留著：
 * - 有 `ToastSlot`（輸入框、固定按鈕列上方）而且看得到：放進去。
 * - 開著視窗：移進視窗，焦點、點擊與報讀都在視窗內；用 popover 浮在最上層，不受視窗裁切。會蓋到視窗時改排在視窗內容最後。
 * - 其他：畫面右下，手機在底部分頁列上方。
 */
export function useToastHost(notification: { id: string | number } | null) {
  const [host] = useState(createHost)
  const slots = useRef(new Map<HTMLElement, boolean>())
  const mounted = useRef(false)

  const place = useCallback(() => {
    if (!mounted.current) return
    const dialog = [...document.querySelectorAll<HTMLElement>(DIALOG)].at(-1)
    const slot = [...slots.current].findLast(([element, visible]) => (dialog ? dialog.contains(element) : visible))?.[0]
    const parent = slot ?? dialog ?? document.body
    if (host.parentElement !== parent) {
      // 重新接上 DOM 會重播進場動畫；已經在畫面上的那則不用再滑入一次
      host.toggleAttribute('data-moved', host.childElementCount > 0)
      host.removeAttribute('popover')
      parent.append(host)
    }
    host.dataset.place = slot ? 'slot' : 'viewport'
    if (!dialog || slot) return host.removeAttribute('popover')
    if (coversDialog(host, dialog)) {
      host.removeAttribute('popover')
      host.dataset.place = 'dialog'
    } else if (!host.hasAttribute('popover')) {
      host.setAttribute('popover', 'manual')
      host.showPopover?.()
    }
  }, [host])

  useLayoutEffect(() => {
    mounted.current = true
    const resized = new ResizeObserver(place)
    const observer = new MutationObserver(() => {
      resized.disconnect()
      for (const dialog of document.querySelectorAll(DIALOG)) resized.observe(dialog)
      place()
    })
    observer.observe(document.body, { childList: true })
    window.addEventListener('resize', place)
    return () => {
      mounted.current = false
      observer.disconnect()
      resized.disconnect()
      window.removeEventListener('resize', place)
      host.remove()
    }
  }, [host, place])

  useLayoutEffect(place, [place, notification])
  useLayoutEffect(() => host.removeAttribute('data-moved'), [host, notification?.id])

  const registerSlot = useCallback((slot: HTMLElement) => {
    slots.current.set(slot, true)
    place()
    // 隨內容捲走的位置（例如已結束對話的頁尾）看不到時，通知留在畫面右下
    const seen = new IntersectionObserver((entries) => {
      slots.current.set(slot, entries.at(-1)?.isIntersecting ?? true)
      place()
    })
    seen.observe(slot)
    return () => {
      seen.disconnect()
      slots.current.delete(slot)
      place()
    }
  }, [place])

  return { host, registerSlot }
}
