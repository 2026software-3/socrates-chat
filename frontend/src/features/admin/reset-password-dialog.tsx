import { useState } from 'react'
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
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { useCopyToClipboard } from '@/hooks/use-copy-to-clipboard'
import { errorText, useT } from '@/i18n'
import { api } from '@/lib/api'

export type ResetTarget =
  | { kind: 'email'; email: string }
  | { kind: 'student'; studentNumber: string; name: string | null; classroom: string }

function labelOf(target: ResetTarget): string {
  if (target.kind === 'email') return target.email
  return target.name ? `${target.name}（${target.studentNumber}）` : target.studentNumber
}

export function ResetPasswordDialog({ target, onClose }: { target: ResetTarget | undefined; onClose: () => void }) {
  const t = useT()
  const [resetting, setResetting] = useState(false)
  const [error, setError] = useState<unknown>()
  const [issued, setIssued] = useState<{ label: string; password: string }>()

  async function onReset() {
    if (!target || resetting) return
    setResetting(true)
    setError(undefined)
    try {
      const body = target.kind === 'email' ? { email: target.email } : { student_number: target.studentNumber }
      const res = await api.post<{ email: string | null; temporary_password: string }>(
        '/api/admin/users/reset-password',
        body,
      )
      const label = target.kind === 'email' ? (res.email ?? target.email) : labelOf(target)
      setIssued({ label, password: res.temporary_password })
    } catch (err) {
      setError(err)
    } finally {
      setResetting(false)
    }
  }

  function close() {
    setIssued(undefined)
    setError(undefined)
    onClose()
  }

  return (
    <>
      <AlertDialog open={target !== undefined && !issued} onOpenChange={(o) => !o && !resetting && close()}>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>{t('admin.reset.resetTitle')}</AlertDialogTitle>
            <AlertDialogDescription>
              {target?.kind === 'student'
                ? t('admin.reset.studentDesc', { who: labelOf(target), classroom: target.classroom })
                : t('admin.reset.resetDesc', { email: target ? labelOf(target) : '' })}
            </AlertDialogDescription>
          </AlertDialogHeader>
          {error ? (
            <Alert variant="destructive" role="alert">
              <AlertTitle>{errorText(t, error)}</AlertTitle>
            </Alert>
          ) : null}
          <AlertDialogFooter>
            <AlertDialogCancel disabled={resetting}>{t('common.cancel')}</AlertDialogCancel>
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
      />
    </>
  )
}

export function TemporaryPasswordDialog({
  issued,
  title,
  description,
  onClose,
}: {
  issued: { label: string; password: string } | undefined
  title: string
  description: (who: string) => string
  onClose: () => void
}) {
  const t = useT()
  const { isCopied, copyToClipboard } = useCopyToClipboard()
  return (
    <AlertDialog open={issued !== undefined}>
      <AlertDialogContent>
        <AlertDialogHeader>
          <AlertDialogTitle>{title}</AlertDialogTitle>
          <AlertDialogDescription>{description(issued?.label ?? '')}</AlertDialogDescription>
        </AlertDialogHeader>
        <div className="space-y-1.5">
          <Label htmlFor="temp-password">{t('admin.reset.tempLabel')}</Label>
          <div className="flex gap-2">
            <Input
              id="temp-password"
              readOnly
              className="font-mono"
              value={issued?.password ?? ''}
              onFocus={(e) => e.target.select()}
            />
            <Button type="button" variant="outline" onClick={() => copyToClipboard(issued?.password ?? '')}>
              {isCopied ? t('admin.reset.copied') : t('admin.reset.copy')}
            </Button>
          </div>
        </div>
        <AlertDialogFooter>
          <Button onClick={onClose}>{t('admin.reset.tempClose')}</Button>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  )
}
