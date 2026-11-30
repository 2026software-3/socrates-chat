import { ArrowRight, Eye } from 'lucide-react'
import { Dialog } from 'radix-ui'
import { useRef, type ReactNode } from 'react'
import { Alert } from '@/components/vedute/alert'
import { Button } from '@/components/vedute/button'
import { errorText, useT } from '@/i18n'
import './dialogue-ended.css'

function EndDialog({ open, title, description, confirmation = false, pending = false, onDismiss, onRestore, children }: {
  open: boolean
  title: string
  description: string
  confirmation?: boolean
  pending?: boolean
  onDismiss: () => void
  onRestore: () => void
  children: ReactNode
}) {
  const heading = useRef<HTMLHeadingElement>(null)
  return (
    <Dialog.Root open={open} onOpenChange={(next) => { if (!next && !pending) onDismiss() }}>
      <Dialog.Portal>
        <Dialog.Overlay className="dialogue-end-scrim fixed inset-0 z-50" />
        <Dialog.Content role={confirmation ? 'alertdialog' : 'dialog'}
          className={`dialogue-end-modal ${confirmation ? 'dialogue-end-confirmation' : 'dialogue-end-completion'}`}
          onPointerDownOutside={(event) => event.preventDefault()}
          onEscapeKeyDown={(event) => { if (pending) event.preventDefault() }}
          onOpenAutoFocus={(event) => {
            event.preventDefault()
            heading.current?.focus({ preventScroll: true })
          }}
          onCloseAutoFocus={(event) => { event.preventDefault(); onRestore() }}>
          <Dialog.Title ref={heading} tabIndex={-1} className="type-h2 wrap-anywhere md:type-h1">{title}</Dialog.Title>
          <Dialog.Description className="type-body text-ink-soft">{description}</Dialog.Description>
          {children}
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  )
}

export function EndConfirmation({ open, pending, error, onDismiss, onRestore, onConfirm }: {
  open: boolean
  pending: boolean
  error: unknown
  onDismiss: () => void
  onRestore: () => void
  onConfirm: () => void
}) {
  const t = useT()
  return (
    <EndDialog open={open} confirmation pending={pending} onDismiss={onDismiss} onRestore={onRestore}
      title={t('chat.end.confirmTitle')} description={t('chat.end.confirmBody')}>
      {error !== undefined && <Alert kind="error">{errorText(t, error)}</Alert>}
      <div className="dialogue-end-actions">
        <Button variant="quiet" disabled={pending} onClick={onDismiss}>{t('chat.end.continue')}</Button>
        <Button variant="primary" disabled={pending} onClick={onConfirm}>{t(pending ? 'chat.end.ending' : 'chat.end.confirm')}</Button>
      </div>
    </EndDialog>
  )
}

export function DiscussionCompleted({ title, onReview, onSummary, onRestore }: {
  title: string
  onReview: () => void
  onSummary: () => void
  onRestore: () => void
}) {
  const t = useT()
  return (
    <EndDialog open title={t('chat.end.completed', { title })} description={t('chat.end.completedBody')}
      onDismiss={onReview} onRestore={onRestore}>
      <div className="dialogue-end-actions">
        <Button variant="quiet" onClick={onReview}><Eye aria-hidden />{t('chat.end.review')}</Button>
        <Button variant="primary" onClick={onSummary}>{t('chat.end.summary')}<ArrowRight aria-hidden /></Button>
      </div>
    </EndDialog>
  )
}
