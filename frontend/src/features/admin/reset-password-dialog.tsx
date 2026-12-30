import { useRef, useState } from 'react'
import { Alert, AlertTitle } from '@/components/ui/alert'
import {
  AlertDialog,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from '@/components/ui/alert-dialog'
import { Button } from '@/components/vedute/button'
import { Field } from '@/components/vedute/field'
import { useCopyToClipboard } from '@/hooks/use-copy-to-clipboard'
import { errorText, useT } from '@/i18n'
import { api } from '@/lib/api'

export type ResetTarget =
  /** `linkedStudent`：有學號、已連結 Google 帳號的學生，可以一併取消連結。 */
  | { kind: 'email'; email: string; linkedStudent?: boolean }
  | { kind: 'student'; studentNumber: string; name: string | null; classroom: string }

function labelOf(target: ResetTarget): string {
  if (target.kind === 'email') return target.email
  return target.name ? `${target.name}（${target.studentNumber}）` : target.studentNumber
}

export function ResetPasswordDialog({ target, onClose }: { target: ResetTarget | undefined; onClose: () => void }) {
  const t = useT()
  const [unlinkGoogle, setUnlinkGoogle] = useState(false)
  const [resetting, setResetting] = useState(false)
  const [error, setError] = useState<unknown>()
  const [issued, setIssued] = useState<{ label: string; password: string }>()

  const requestInFlight = useRef(false)
  const resultOpened = useRef(false)
  const opener = useRef<HTMLElement | null>(null)

  function restoreFocus(event: Event) {
    if (opener.current?.isConnected) {
      event.preventDefault()
      opener.current.focus()
    }
  }

  async function onReset() {
    if (!target || requestInFlight.current) return
    requestInFlight.current = true
    setResetting(true)
    setError(undefined)
    try {
      const body = target.kind === 'email' ? { email: target.email, ...(unlinkGoogle ? { unlink_google: true } : {}) } : { student_number: target.studentNumber }
      const res = await api.post<{ email: string | null; temporary_password: string }>(
        '/api/admin/users/reset-password',
        body,
      )
      const label = target.kind === 'email' ? (res.email ?? target.email) : labelOf(target)
      resultOpened.current = true
      setIssued({ label, password: res.temporary_password })
    } catch (err) {
      setError(err)
    } finally {
      requestInFlight.current = false
      setResetting(false)
    }
  }

  function close() {
    setIssued(undefined)
    setError(undefined)
    setUnlinkGoogle(false)
    onClose()
  }

  return (
    <>
      <AlertDialog open={target !== undefined && !issued} onOpenChange={(o) => !o && !resetting && close()}>
        <AlertDialogContent
          onOpenAutoFocus={() => {
            resultOpened.current = false
            opener.current = document.activeElement instanceof HTMLElement ? document.activeElement : null
          }}
          onCloseAutoFocus={(event) => {
            if (resultOpened.current) event.preventDefault()
            else restoreFocus(event)
          }}
        >
          <AlertDialogHeader>
            <AlertDialogTitle>{t('admin.reset.resetTitle')}</AlertDialogTitle>
            <AlertDialogDescription>
              {target?.kind === 'student'
                ? t('admin.reset.studentDesc', { who: labelOf(target), classroom: target.classroom })
                : t('admin.reset.resetDesc', { email: target ? labelOf(target) : '' })}
            </AlertDialogDescription>
          </AlertDialogHeader>
          {target?.kind === 'email' && target.linkedStudent ? (
            <label className="type-body flex min-h-11 cursor-pointer items-start gap-2 text-ink">
              <input
                type="checkbox"
                className="mt-1 size-5 shrink-0 accent-ink"
                disabled={resetting}
                checked={unlinkGoogle}
                onChange={(event) => setUnlinkGoogle(event.target.checked)}
              />
              {t('admin.reset.unlinkGoogle')}
            </label>
          ) : null}
          {error ? (
            <Alert variant="destructive" role="alert">
              <AlertTitle>{errorText(t, error)}</AlertTitle>
            </Alert>
          ) : null}
          <AlertDialogFooter>
            <AlertDialogCancel className="min-h-11 min-w-11" disabled={resetting}>{t('common.cancel')}</AlertDialogCancel>
            <Button disabled={resetting} onClick={onReset}>
              {resetting ? t('admin.reset.resetting') : t('admin.reset.resetConfirm')}
            </Button>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>

      <TemporaryPasswordDialog
        issued={issued}
        title={t('admin.reset.tempTitle')}
        description={(who) => t('admin.reset.tempDesc', { who })}
        onClose={close}
        onCloseAutoFocus={restoreFocus}
      />
    </>
  )
}

export function TemporaryPasswordDialog({
  issued,
  title,
  description,
  onClose,
  onCloseAutoFocus,
}: {
  issued: { label: string; password: string } | undefined
  title: string
  description: (who: string) => string
  onClose: () => void
  onCloseAutoFocus?: (event: Event) => void
}) {
  const t = useT()
  const { isCopied, copyToClipboard } = useCopyToClipboard()
  const closeButton = useRef<HTMLButtonElement>(null)
  return (
    <AlertDialog open={issued !== undefined}>
      <AlertDialogContent
        onOpenAutoFocus={(event) => {
          event.preventDefault()
          closeButton.current?.focus()
        }}
        onCloseAutoFocus={onCloseAutoFocus}
      >
        <AlertDialogHeader>
          <AlertDialogTitle>{title}</AlertDialogTitle>
          <AlertDialogDescription>{description(issued?.label ?? '')}</AlertDialogDescription>
        </AlertDialogHeader>
        <div className="flex min-w-0 items-end gap-2">
          <div className="min-w-0 flex-1">
            <Field
              label={t('admin.reset.tempLabel')}
              readOnly
              className="font-mono"
              value={issued?.password ?? ''}
              onFocus={(event) => event.target.select()}
            />
          </div>
          <Button type="button" variant="quiet" onClick={() => copyToClipboard(issued?.password ?? '')}>
            {isCopied ? t('admin.reset.copied') : t('admin.reset.copy')}
          </Button>
        </div>
        <AlertDialogFooter>
          <Button ref={closeButton} onClick={onClose}>{t('admin.reset.tempClose')}</Button>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  )
}
