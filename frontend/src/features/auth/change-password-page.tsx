import { useState, type FormEvent } from 'react'
import { Check } from 'lucide-react'
import { useAuth } from '@/auth/auth-context'
import { AuthFrame } from '@/components/auth-frame'
import { Alert } from '@/components/vedute/alert'
import { Button } from '@/components/vedute/button'
import { Field } from '@/components/vedute/field'
import { errorText, useT } from '@/i18n'
import { api } from '@/lib/api'

export function ChangePasswordPage() {
  const t = useT()
  const { refresh } = useAuth()
  const [current, setCurrent] = useState('')
  const [next, setNext] = useState('')
  const [confirm, setConfirm] = useState('')
  const [submitting, setSubmitting] = useState(false)
  const [error, setError] = useState<unknown>(null)
  const [mismatch, setMismatch] = useState(false)

  async function submit(e: FormEvent) {
    e.preventDefault()
    setError(null)
    setMismatch(next !== confirm)
    if (next !== confirm) return
    setSubmitting(true)
    try {
      await api.post('/api/auth/change-password', { current_password: current, new_password: next })
      await refresh()
    } catch (err) {
      setError(err)
      setSubmitting(false)
    }
  }

  return (
    <AuthFrame>
      <section aria-labelledby="pw-title" className="flex w-full max-w-105 flex-col gap-6 border border-ink bg-surface px-6 py-7">
        <div className="flex flex-col gap-2">
          <h1 id="pw-title" className="type-h2">{t('password.title')}</h1>
          <p className="type-body text-ink-soft">{t('password.intro')}</p>
        </div>
        <form onSubmit={(e) => void submit(e)} className="flex flex-col gap-5">
          {mismatch || error ? (
            <Alert kind="error" id="pw-error">{mismatch ? t('password.mismatch') : errorText(t, error)}</Alert>
          ) : null}
          <Field
            id="pw-current"
            label={t('password.current')}
            type="password"
            autoComplete="current-password"
            required
            value={current}
            onChange={(e) => setCurrent(e.target.value)}
          />
          <Field
            id="pw-new"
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
            id="pw-confirm"
            label={t('password.confirm')}
            type="password"
            autoComplete="new-password"
            required
            aria-invalid={mismatch ? true : undefined}
            aria-describedby={mismatch ? 'pw-error' : undefined}
            value={confirm}
            onChange={(e) => setConfirm(e.target.value)}
          />
          <Button type="submit" className="mt-2 w-full" disabled={submitting}>
            {t('password.submit')}
            <Check aria-hidden="true" />
          </Button>
        </form>
      </section>
    </AuthFrame>
  )
}
