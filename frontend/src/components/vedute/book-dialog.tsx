import { useCallback, useRef, type ReactNode } from 'react'
import { Dialog } from 'radix-ui'
import { Toast, type ToastNotification } from './toast'

type ActionsToast = { notification: ToastNotification | null; dismissLabel: string; onDismiss: () => void }

/**
 * 視窗最下方的按鈕列：內容再長也固定看得到。要放在內容的最後。
 * 視窗開著時頁面上的通知按不到也報讀不到，所以視窗內的操作結果用 toast 顯示在按鈕列上方。
 */
export function BookDialogActions({ children, toast }: { children: ReactNode; toast?: ActionsToast }) {
  return (
    <div className="sticky -bottom-4 -mx-4 -mb-4 flex flex-wrap items-center justify-end gap-3 border-t border-ink-faint bg-surface px-4 py-3 md:-bottom-7 md:-mx-7 md:-mb-7 md:px-7">
      {toast ? (
        <div className="absolute inset-x-4 top-0 md:inset-x-7">
          <Toast placement="anchor" {...toast} />
        </div>
      ) : null}
      {children}
    </div>
  )
}

/**
 * 手機鍵盤只縮小 visual viewport，fixed 元素仍以整個版面定位，視窗底部會被鍵盤蓋住。
 * 鍵盤開著時把視窗限制在看得見的範圍內，並讓正在輸入的欄位留在畫面上。
 */
function keepAboveKeyboard(content: HTMLElement) {
  const viewport = window.visualViewport
  if (!viewport) return
  const fit = () => {
    // 雙指放大也會縮小 visual viewport，那不是鍵盤
    if (viewport.scale > 1.01) return
    const covered = document.documentElement.clientHeight - viewport.height > 1
    content.style.top = covered ? `${viewport.offsetTop + viewport.height / 2}px` : ''
    content.style.maxHeight = covered ? `${viewport.height}px` : ''
    const focused = document.activeElement
    if (covered && focused !== content && content.contains(focused)) focused?.scrollIntoView({ block: 'nearest' })
  }
  fit()
  viewport.addEventListener('resize', fit)
  viewport.addEventListener('scroll', fit)
  return () => {
    viewport.removeEventListener('resize', fit)
    viewport.removeEventListener('scroll', fit)
  }
}

export function BookDialog({
  title,
  description,
  close,
  children,
}: {
  title: string
  description?: string
  close: () => void
  children: ReactNode
}) {
  const opener = useRef<HTMLElement | null>(null)
  const contentRef = useCallback((content: HTMLElement | null) => (content ? keepAboveKeyboard(content) : undefined), [])
  return (
    <Dialog.Root
      open
      onOpenChange={(open) => {
        if (!open) close()
      }}
    >
      <Dialog.Portal>
        <Dialog.Overlay className="fixed inset-0 z-50 bg-ink/48" />
        <Dialog.Content
          ref={contentRef}
          {...(description ? {} : { 'aria-describedby': undefined })}
          // 上下留白，看得出後面還有頁面；手機鍵盤開著時空間不夠，改由 keepAboveKeyboard 限制
          // scroll-pb：留出固定按鈕列；多行欄位按 Tab 時瀏覽器只把游標那一行捲進來，要再留欄位剩下的高度
          className="fixed inset-x-3 top-1/2 z-50 mx-auto flex max-h-[calc(100svh---spacing(12))] max-w-3xl scroll-pb-24 has-[textarea]:scroll-pb-36 has-[textarea]:has-[.vedute-toast]:scroll-pb-60 -translate-y-1/2 flex-col gap-4 overflow-auto rounded-sm border border-ink bg-surface p-4 text-ink wrap-anywhere outline-none md:inset-x-6 md:max-h-[calc(100svh---spacing(24))] md:p-7"
          onOpenAutoFocus={() => {
            opener.current = document.activeElement instanceof HTMLElement ? document.activeElement : null
          }}
          onCloseAutoFocus={(event) => {
            if (opener.current?.isConnected) {
              event.preventDefault()
              opener.current.focus()
            }
          }}
        >
          <Dialog.Title className="type-h2">{title}</Dialog.Title>
          {description ? <Dialog.Description className="type-note text-ink-soft">{description}</Dialog.Description> : null}
          {children}
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  )
}
