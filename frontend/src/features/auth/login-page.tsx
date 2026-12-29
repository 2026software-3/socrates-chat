import { useState, type FormEvent } from 'react'
import { Link, Navigate, useNavigate, useSearchParams } from 'react-router'
import { hasAnyRole, useAuth } from '@/auth/auth-context'
import { LangSwitcher } from '@/components/lang-switcher'
import { Alert } from '@/components/vedute/alert'
import { Button } from '@/components/vedute/button'
import { Entry, EntryHeading } from '@/components/vedute/entry/entry'
import { Field } from '@/components/vedute/field'
import { PasswordField } from '@/components/vedute/password-field'
import { dictionaries, errorText, useT, type MessageKey } from '@/i18n'
import { AnnouncementBanners } from '@/features/announcements/announcement-banner'
import { useAnnouncements } from '@/features/announcements/use-announcements'
import { ANSWER_LIMIT_MS, api, ApiError, isApiError } from '@/lib/api'
import { hasLoggedInBefore } from '@/lib/returning'
import { DemoAccounts } from './demo-accounts'

function loginErrorKey(code: string | null): MessageKey | null {
  if (!code) return null
  const key = `login.error.${code}` as MessageKey
  return dictionaries['zh-TW'][key] ? key : 'login.error.login_failed'
}

export function LoginPage() {
  const t = useT()
  const auth = useAuth()
  const [params] = useSearchParams()
  const errorKey = loginErrorKey(params.get('error'))
  const announcements = useAnnouncements()
  const [account, setAccount] = useState('')
  const [password, setPassword] = useState('')
  const [submitting, setSubmitting] = useState(false)
  const [formError, setFormError] = useState<unknown>(null)

  const navigate = useNavigate()
  const signedIn = auth.status === 'authed' ? auth.me : null

  async function submit(e: FormEvent) {
    e.preventDefault()
    setSubmitting(true)
    setFormError(null)
    try {
      await api.post('/api/auth/login', { account: account.trim(), password })
      const limit = AbortSignal.timeout(ANSWER_LIMIT_MS)
      const failure = await auth.refresh(limit)
      if (!failure) return // 接著由轉場或換頁離開這裡
      if (isApiError(failure) && (failure.code === 'maintenance' || failure.code === 'account_disabled')) return void navigate('/', { replace: true })
      throw limit.aborted ? new ApiError(0, 'network', '') : failure
    } catch (err) {
      setFormError(err)
      setSubmitting(false)
    }
  }

  // 剛在這裡登入、可以進內頁的人才有轉場；要先改密碼或尚未開通的人直接換頁
  const entersShell = submitting && signedIn && !signedIn.must_change_password && hasAnyRole(signedIn.roles)
  if (signedIn && !entersShell) return <Navigate to="/" replace />

  return (
    <Entry
      start={params.has('error') || params.has('login') || hasLoggedInBefore() ? 'login' : 'story'}
      busy={submitting}
      leaving={!!entersShell}
      onLeave={() => void navigate('/', { replace: true })}
      actions={<LangSwitcher />}
    >
      <form onSubmit={(e) => void submit(e)} className="entry-form">
        {announcements ? <AnnouncementBanners items={announcements.announcements} /> : null}
        <EntryHeading>{t('login.title')}</EntryHeading>
        {errorKey ? <Alert kind="error">{t(errorKey)}</Alert>
          : announcements?.maintenance ? <Alert>{t('login.maintenanceNotice')}</Alert>
          : null}
        {formError ? <Alert kind="error" id="login-form-error">{errorText(t, formError)}</Alert> : null}
        <div className="entry-field">
          <Field
            id="login-account"
            label={t('login.account')}
            type="text"
            autoComplete="username"
            autoCapitalize="off"
            spellCheck={false}
            required
            value={account}
            onChange={(e) => setAccount(e.target.value)}
          />
        </div>
        <div className="entry-field">
          <PasswordField
            id="login-password"
            label={t('login.password')}
            revealLabel={t('login.showPassword')}
            concealLabel={t('login.hidePassword')}
            autoComplete="current-password"
            required
            aria-invalid={formError ? true : undefined}
            aria-describedby={formError ? 'login-form-error' : undefined}
            value={password}
            onChange={(e) => setPassword(e.target.value)}
          />
        </div>
        <p className="entry-hint">{t('login.forgot')}</p>
        <Button type="submit" disabled={submitting}>{t('login.submit')}</Button>
        <p className="entry-or" aria-hidden="true">{t('login.or')}</p>
        <Button variant="quiet" onClick={() => window.location.assign('/api/auth/google/login')}>{t('login.google')}</Button>
        <DemoAccounts
          onPick={(a, p) => {
            setAccount(a)
            setPassword(p)
            setFormError(null)
          }}
        />
        <p className="entry-privacy">
          <Button variant="link" asChild>
            <Link to="/privacy" state={{ from: '/login?login' }}>{t('shell.colophon.privacy')}</Link>
          </Button>
        </p>
      </form>
    </Entry>
  )
}
