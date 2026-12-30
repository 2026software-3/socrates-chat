import { useEffect, useEffectEvent, useRef, useState, type ReactNode } from 'react'
import { createPortal } from 'react-dom'
import { CircleAlert, CircleCheck, Info, X } from 'lucide-react'
import { Button } from './button'
import { useToastSlot } from './toast-context'

const DURATION_MS = 4000
const icons = {
  success: CircleCheck,
  info: Info,
  error: CircleAlert,
}
const iconColors = {
  success: 'text-aerugo',
  info: 'text-caeruleum',
  error: 'text-error',
}

export type ToastNotification = {
  id: string | number
  kind: keyof typeof icons
  message: string
  action?: { label: string; onClick: () => void }
}

type ToastProps = {
  notification: ToastNotification | null
  dismissLabel: string
  onDismiss: (id: ToastNotification['id']) => void
  /** 字卡放到別的節點；報讀區留在原處。只有共用的通知（`toaster.tsx`）會用。 */
  container?: HTMLElement
}

/** 就地顯示的通知，放在 `ToastSlot` 裡。頁面的操作結果用共用的 `useToast`。 */
export function Toast({ notification, dismissLabel, onDismiss, container }: ToastProps) {
  const [displayed, setDisplayed] = useState(notification)
  if (notification && (!displayed || displayed.id === notification.id) && notification !== displayed) {
    setDisplayed(notification)
  }

  const exit = displayed && displayed.id !== notification?.id
    ? (notification ? 'replace' : 'dismiss')
    : undefined
  const announced = exit ? null : displayed

  const result = announced && announced.kind !== 'error' ? announced.message : null
  const error = announced?.kind === 'error' ? announced.message : null
  const card = displayed && (
    <ToastCard key={displayed.id} notification={displayed} dismissLabel={dismissLabel} exit={exit}
      onExit={() => setDisplayed(notification)} onDismiss={() => onDismiss(displayed.id)} />
  )

  return (
    <>
      {/* aria-live 一直都在，內容換上時才念得到，視窗開著時 Radix 也不會隱藏；role 只在有訊息時加上，頁面不會多出空的 alert */}
      <span className="sr-only" aria-live="polite" role={result ? 'status' : undefined}>{result}</span>
      <span className="sr-only" aria-live="assertive" role={error ? 'alert' : undefined}>{error}</span>
      {container ? createPortal(card, container) : card}
    </>
  )
}

/** 輸入框或固定按鈕列上方的通知位置，放在有定位的容器裡；就地的 `Toast` 與共用的通知都疊在這裡，不互相蓋住。 */
export function ToastSlot({ children }: { children?: ReactNode }) {
  return <div ref={useToastSlot()} className="vedute-toast-slot">{children}</div>
}

function ToastCard({
  notification: { kind, message, action }, dismissLabel, exit, onExit, onDismiss,
}: {
  notification: ToastNotification
  dismissLabel: string
  exit?: 'replace' | 'dismiss'
  onExit: () => void
  onDismiss: () => void
}) {
  const [hovered, setHovered] = useState(false)
  const [focused, setFocused] = useState(false)
  const remaining = useRef(DURATION_MS)
  const dismiss = useEffectEvent(onDismiss)
  const Icon = icons[kind]
  const paused = hovered || focused
  const exiting = exit !== undefined

  const finishExit = useEffectEvent(onExit)

  useEffect(() => {
    if (exiting && window.matchMedia?.('(prefers-reduced-motion: reduce)').matches) finishExit()
  }, [exiting])

  useEffect(() => {
    if (kind === 'error' || paused || exiting) return

    const started = performance.now()
    const timer = window.setTimeout(dismiss, remaining.current)
    return () => {
      window.clearTimeout(timer)
      remaining.current = Math.max(0, remaining.current - (performance.now() - started))
    }
  }, [kind, paused, exiting])

  return (
    <div className="vedute-toast" data-exiting={exit} inert={exiting}
      onAnimationEnd={(event) => {
        if (exiting && event.target === event.currentTarget && event.animationName === 'vedute-toast-exit') onExit()
      }}
      onMouseEnter={() => setHovered(true)} onMouseLeave={() => setHovered(false)}
      onFocus={() => setFocused(true)}
      onBlur={(event) => {
        if (!event.currentTarget.contains(event.relatedTarget)) setFocused(false)
      }}>
      <Icon className={`size-5 shrink-0 ${iconColors[kind]}`} aria-hidden="true" />
      <p className="min-w-0 flex-1 wrap-break-word" aria-hidden="true">{message}</p>
      {action && (
        <Button variant="link" className="vedute-toast-action" onClick={action.onClick}>{action.label}</Button>
      )}
      <Button variant="icon" aria-label={dismissLabel} onClick={onDismiss}>
        <X className="size-4" aria-hidden="true" />
      </Button>
    </div>
  )
}
