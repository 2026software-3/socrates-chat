import { useRef, useState, type FormEvent } from 'react'
import { Check } from 'lucide-react'
import { Dialog, DialogClose, DialogContent, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Alert } from '@/components/vedute/alert'
import { Button } from '@/components/vedute/button'
import { Field } from '@/components/vedute/field'
import { errorText, useT } from '@/i18n'
import { api } from '@/lib/api'

type Result = { kind: 'mismatch' } | { kind: 'error'; error: unknown } | null

/**
 * 視窗要放在任何 `<form>` 的外面。React 的事件會穿過 portal 往上冒泡，
 * 放在個人設定表單裡面，視窗內送出密碼會連帶觸發外層表單的送出。
 */
export function ChangePasswordDialog({ open, onOpenChange, onSaved }: { open: boolean; onOpenChange: (open: boolean) => void; onSaved: () => void }) {
  const t = useT()
  const opener = useRef<HTMLElement | null>(null)
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent
        aria-describedby={undefined}
        showCloseButton={false}
        onOpenAutoFocus={() => {
          opener.current = document.activeElement instanceof HTMLElement ? document.activeElement : null
        }}
        onCloseAutoFocus={(event) => {
          // 視窗由外部狀態開啟，Radix 沒有 trigger 可以還焦點
          event.preventDefault()
          opener.current?.focus()
        }}
        className="max-h-svh gap-5 overflow-y-auto border border-ink bg-surface p-5 text-ink ring-0 motion-reduce:data-open:animate-none motion-reduce:data-closed:animate-none sm:max-w-md md:p-7"
      >
        <DialogHeader>
          <DialogTitle className="type-h2! text-ink">{t('profile.password.title')}</DialogTitle>
        </DialogHeader>
        <PasswordForm
          onSaved={() => {
            onOpenChange(false)
            onSaved()
          }}
        />
      </DialogContent>
    </Dialog>
  )
}

function PasswordForm({ onSaved }: { onSaved: () => void }) {
  const t = useT()
  const [current, setCurrent] = useState('')
  const [next, setNext] = useState('')
  const [confirm, setConfirm] = useState('')
  const [busy, setBusy] = useState(false)
  const [result, setResult] = useState<Result>(null)

  async function submit(e: FormEvent) {
    e.preventDefault()
    setResult(null)
    if (next !== confirm) {
      setResult({ kind: 'mismatch' })
      return
    }
    setBusy(true)
    try {
      await api.post('/api/auth/change-password', { current_password: current, new_password: next })
      onSaved()
    } catch (error) {
      setResult({ kind: 'error', error })
    } finally {
      setBusy(false)
    }
  }

  const mismatch = result?.kind === 'mismatch'
  return (
    <form onSubmit={(e) => void submit(e)} className="flex flex-col gap-5">
      {result ? (
        <Alert kind="error" id="settings-pw-error">{mismatch ? t('password.mismatch') : errorText(t, result.error)}</Alert>
      ) : null}
      <Field
        id="settings-pw-current"
        label={t('password.current')}
        type="password"
        autoComplete="current-password"
        required
        value={current}
        onChange={(e) => setCurrent(e.target.value)}
      />
      <Field
        id="settings-pw-new"
        label={t('password.new')}
        description={t('password.hint')}
        type="password"
        autoComplete="new-password"
        required
        minLength={8}
        maxLength={128}
        value={next}
        onChange={(e) => setNext(e.target.value)}
      />
      <Field
        id="settings-pw-confirm"
        label={t('password.confirm')}
        type="password"
        autoComplete="new-password"
        required
        aria-invalid={mismatch ? true : undefined}
        aria-describedby={mismatch ? 'settings-pw-error' : undefined}
        value={confirm}
        onChange={(e) => setConfirm(e.target.value)}
      />
      <div className="mt-2 flex flex-col-reverse gap-2 md:flex-row md:justify-end md:gap-3">
        <DialogClose asChild>
          <Button variant="quiet">{t('common.cancel')}</Button>
        </DialogClose>
        <Button type="submit" disabled={busy}>
          {t('password.submit')}
          <Check aria-hidden="true" />
        </Button>
      </div>
    </form>
  )
}
