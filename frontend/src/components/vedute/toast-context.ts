import { createContext, useContext, useEffect, useEffectEvent, useId, useRef, type RefObject } from 'react'
import type { ToastNotification } from './toast'

export type ToastId = ToastNotification['id']

export type ToastOptions = {
  /** 同一個 id 再叫一次會更新原本那則，也用它撤回。 */
  id?: ToastId
  action?: ToastNotification['action']
  /** 不是使用者剛按出來的結果（例如 AI 工作完成）：等目前的通知結束才顯示，被插隊會再回來。 */
  background?: boolean
}

type Show = (message: string, options?: ToastOptions) => ToastId

export type ToastApi = {
  success: Show
  info: Show
  error: Show
  /** 用 id 撤回，或用條件撤回一批。 */
  dismiss: (id: ToastId | ((id: ToastId) => boolean)) => void
}

export const ToastContext = createContext<ToastApi | null>(null)

/** 全站共用的操作結果通知，換頁後仍在；怎麼選見 DESIGN.md「Toast」。 */
export function useToast(): ToastApi {
  const toast = useContext(ToastContext)
  if (!toast) throw new Error('useToast must be used inside <ToastProvider>')
  return toast
}

/**
 * 通知由頁面狀態算出來時用（例如要等重新讀取才知道結果）：換成新的 id 就顯示，變成 null 就撤回。
 * 離開頁面後通知仍在；帶動作的例外，因為動作要靠這一頁才做得到。
 */
export function useToastFor(notification: ToastNotification | null) {
  const toast = useToast()
  const prefix = useId()
  const id = notification ? `${prefix}${notification.id}` : null
  const shown = useRef<string>(null)
  const sync = useEffectEvent(() => {
    if (shown.current !== null && id === null) toast.dismiss(shown.current)
    if (notification && id !== null) toast[notification.kind](notification.message, { id, action: notification.action })
    shown.current = id
  })
  const leave = useEffectEvent(() => {
    if (id !== null && notification?.action) toast.dismiss(id)
  })
  useEffect(() => sync(), [id])
  useEffect(() => () => leave(), [])
}

type RegisterSlot = (slot: HTMLElement) => () => void

export const ToastSlotContext = createContext<RegisterSlot | null>(null)

export function useToastSlot(): RefObject<HTMLDivElement | null> {
  const register = useContext(ToastSlotContext)
  const slot = useRef<HTMLDivElement>(null)
  useEffect(() => (slot.current ? register?.(slot.current) : undefined), [register])
  return slot
}
