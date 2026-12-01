import type { ReactNode } from 'react'
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from '@/components/ui/alert-dialog'
import { Alert, AlertTitle } from '@/components/ui/alert'
import { Alert as VeduteAlert } from '@/components/vedute/alert'
import { Button } from '@/components/vedute/button'
import { AlertDialog as DialogPrimitive } from 'radix-ui'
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
  /** 說明下方的摘要區塊（設計稿的灰底事實列）。 */
  children?: ReactNode
  vedute?: boolean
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
  children,
  vedute = false,
  onCloseAutoFocus,
}: Props) {
  const t = useT()
  if (vedute) {
    return (
      <DialogPrimitive.Root open={open} onOpenChange={(next) => { if (!pending) onOpenChange(next) }}>
        <DialogPrimitive.Portal>
          <DialogPrimitive.Overlay className="fixed inset-0 z-50 bg-ink/40" />
          <DialogPrimitive.Content
            className="fixed inset-x-4 top-1/2 z-50 mx-auto flex max-h-svh max-w-sm -translate-y-1/2 flex-col gap-3 overflow-auto bg-paper-deep p-4 text-ink outline-none"
            onCloseAutoFocus={onCloseAutoFocus}
            onEscapeKeyDown={(event) => { if (pending) event.preventDefault() }}
          >
            <DialogPrimitive.Title className="type-h3">{title}</DialogPrimitive.Title>
            <DialogPrimitive.Description className="type-note text-ink-soft">{description}</DialogPrimitive.Description>
            {children}
            {error ? <VeduteAlert kind="error">{errorText(t, error)}</VeduteAlert> : null}
            <div className="flex flex-wrap gap-2">
              <DialogPrimitive.Cancel asChild>
                <Button variant="quiet" disabled={pending}>{t('common.cancel')}</Button>
              </DialogPrimitive.Cancel>
              <Button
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
  return (
    <AlertDialog open={open} onOpenChange={(o) => (pending ? undefined : onOpenChange(o))}>
      <AlertDialogContent>
        <AlertDialogHeader>
          <AlertDialogTitle>{title}</AlertDialogTitle>
          <AlertDialogDescription>{description}</AlertDialogDescription>
        </AlertDialogHeader>
        {children ? <div className="bg-paper flex flex-col gap-1 rounded-xl p-3 text-xs">{children}</div> : null}
        {error ? (
          <Alert variant="destructive" role="alert">
            <AlertTitle>{errorText(t, error)}</AlertTitle>
          </Alert>
        ) : null}
        <AlertDialogFooter>
          <AlertDialogCancel disabled={pending}>{t('common.cancel')}</AlertDialogCancel>
          <AlertDialogAction
            variant={destructive ? 'destructive' : 'default'}
            disabled={pending || confirmDisabled}
            onClick={(e) => {
              // 非同步確認：等請求完成才由呼叫端關閉對話框
              e.preventDefault()
              onConfirm()
            }}
          >
            {confirmLabel}
          </AlertDialogAction>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  )
}

/** ConfirmDialog 摘要區塊的一列：灰色標籤＋內容。 */
export function ConfirmFact({ label, children }: { label: string; children: ReactNode }) {
  return (
    <span>
      <span className="text-muted-foreground">{label}</span>
      {children}
    </span>
  )
}
