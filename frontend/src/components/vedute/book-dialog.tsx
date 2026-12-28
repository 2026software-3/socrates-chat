import { useRef, type ReactNode } from 'react'
import { Dialog } from 'radix-ui'

/** 視窗最下方的按鈕列：內容再長也固定看得到。要放在內容的最後。 */
export function BookDialogActions({ children }: { children: ReactNode }) {
  return (
    <div className="sticky -bottom-4 -mx-4 -mb-4 flex flex-wrap items-center justify-end gap-3 border-t border-ink-faint bg-surface px-4 py-3 md:-bottom-7 md:-mx-7 md:-mb-7 md:px-7">
      {children}
    </div>
  )
}

export function BookDialog({
  title,
  description,
  close,
  children,
}: {
  title: string
  description: string
  close: () => void
  children: ReactNode
}) {
  const opener = useRef<HTMLElement | null>(null)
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
          className="fixed inset-x-3 top-1/2 z-50 mx-auto flex max-h-svh max-w-3xl -translate-y-1/2 flex-col gap-4 overflow-auto rounded-sm border border-ink bg-surface p-4 text-ink wrap-anywhere outline-none md:inset-x-6 md:p-7"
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
          <Dialog.Description className="type-note text-ink-soft">{description}</Dialog.Description>
          {children}
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  )
}
