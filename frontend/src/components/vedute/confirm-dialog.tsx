import { useEffect, useRef, type ReactNode } from 'react'
import { AlertDialog as DialogPrimitive } from 'radix-ui'
import { Alert } from '@/components/vedute/alert'
import { Button } from '@/components/vedute/button'
import { errorText, useT } from '@/i18n'

type Props = {
  open: boolean
  onOpenChange: (open: boolean) => void
  title: string
  description: ReactNode
  confirmLabel: string
  /** 僅停用確認按鈕，仍可取消。 */
  confirmDisabled?: boolean
  /** 進行中：按鈕停用，避免重複送出，且不可關閉。 */
  pending?: boolean
  /** 上一次確認失敗的錯誤（顯示翻譯後的訊息）。 */
  error?: unknown
  onConfirm: () => void
  destructive?: boolean
  /** 只是告知、沒有可取消的操作時隱藏「取消」，只留確認鈕（例如點數不足）。 */
  acknowledgeOnly?: boolean
  /** 說明下方的摘要區塊（設計稿的灰底事實列）。 */
  children?: ReactNode
  onCloseAutoFocus?: (event: Event) => void
}

/** 需要確認的操作共用的對話框（刪除對話、結束討論）。 */
export function ConfirmDialog({
  open,
  onOpenChange,
  title,
  description,
  confirmLabel,
  pending = false,
  confirmDisabled = false,
  error,
  onConfirm,
  destructive = false,
  acknowledgeOnly = false,
  children,
  onCloseAutoFocus,
}: Props) {
  const t = useT()
  const opener = useRef<HTMLElement | null>(null)
  const confirmButton = useRef<HTMLButtonElement>(null)

  // 沒有「取消」時，Radix 預設要聚焦的鈕不存在；打開時或中途改成只告知時，焦點放到確認鈕。
  useEffect(() => {
    if (open && acknowledgeOnly) confirmButton.current?.focus()
  }, [open, acknowledgeOnly])

  return (
    <DialogPrimitive.Root open={open} onOpenChange={(next) => { if (!pending) onOpenChange(next) }}>
      <DialogPrimitive.Portal>
        <DialogPrimitive.Overlay className="fixed inset-0 z-50 bg-ink/48" />
        <DialogPrimitive.Content
          className="fixed inset-x-6 top-1/2 z-50 mx-auto flex max-h-svh max-w-md -translate-y-1/2 flex-col gap-4 overflow-auto rounded-sm border border-ink bg-surface p-5 text-ink outline-none md:p-7"
          onOpenAutoFocus={(event) => {
            opener.current = document.activeElement instanceof HTMLElement ? document.activeElement : null
            if (acknowledgeOnly) {
              event.preventDefault()
              confirmButton.current?.focus()
            }
          }}
          onCloseAutoFocus={(event) => {
            onCloseAutoFocus?.(event)
            if (!event.defaultPrevented && opener.current?.isConnected) {
              event.preventDefault()
              opener.current.focus()
            }
          }}
          onEscapeKeyDown={(event) => { if (pending) event.preventDefault() }}
        >
          <DialogPrimitive.Title className="type-h2 wrap-anywhere">{title}</DialogPrimitive.Title>
          <DialogPrimitive.Description className="type-body text-ink-soft">{description}</DialogPrimitive.Description>
          {children ? <div className="type-note flex flex-col gap-1 bg-paper p-3">{children}</div> : null}
          {error ? <Alert kind="error">{errorText(t, error)}</Alert> : null}
          <div className="mt-2 flex flex-col-reverse gap-2 md:flex-row md:justify-end md:gap-3">
            {acknowledgeOnly ? null : (
              <DialogPrimitive.Cancel asChild>
                <Button variant="quiet" disabled={pending}>{t('common.cancel')}</Button>
              </DialogPrimitive.Cancel>
            )}
            <Button
              ref={confirmButton}
              variant={destructive ? 'destructive' : 'primary'}
              disabled={pending || confirmDisabled}
              onClick={onConfirm}
            >
              {confirmLabel}
            </Button>
          </div>
        </DialogPrimitive.Content>
      </DialogPrimitive.Portal>
    </DialogPrimitive.Root>
  )
}

/** ConfirmDialog 摘要區塊的一列：淡墨標籤與內容。 */
export function ConfirmFact({ label, children }: { label: string; children: ReactNode }) {
  return (
    <span>
      <span className="text-ink-soft">{label}</span>
      {children}
    </span>
  )
}
