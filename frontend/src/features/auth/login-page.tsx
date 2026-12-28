import { useEffect, useRef, useState, type FormEvent } from 'react'
import { Navigate, useNavigate, useSearchParams } from 'react-router'
import { hasAnyRole, useAuth } from '@/auth/auth-context'
import { LangSwitcher } from '@/components/lang-switcher'
import { Alert } from '@/components/vedute/alert'
import { Button } from '@/components/vedute/button'
import { Entry, EntryHeading, type EntryHandle } from '@/components/vedute/entry/entry'
import { Field } from '@/components/vedute/field'
import { dictionaries, errorText, useT, type MessageKey } from '@/i18n'
import { AnnouncementBanners } from '@/features/announcements/announcement-banner'
import { useAnnouncements } from '@/features/announcements/use-announcements'
import { api } from '@/lib/api'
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
  const entryRef = useRef<EntryHandle>(null)
  const signedIn = auth.status === 'authed' ? auth.me : null

  // 剛在這裡登入：入口多留一格，把地圖交給內頁。要先改密碼或尚未開通的人進不了內頁，直接換頁
  useEffect(() => {
    if (!signedIn || !submitting) return
    if (!signedIn.must_change_password && hasAnyRole(signedIn.roles)) entryRef.current?.depart()
    void navigate('/', { replace: true })
  }, [signedIn, submitting, navigate])

  async function submit(e: FormEvent) {
    e.preventDefault()
    setSubmitting(true)
    setFormError(null)
    try {
      await api.post('/api/auth/login', { account: account.trim(), password })
      await auth.refresh()
    } catch (err) {
      setFormError(err)
      setSubmitting(false)
    }
  }

  if (signedIn && !submitting) return <Navigate to="/" replace />

  return (
    <Entry
      ref={entryRef}
      start={params.has('error') || params.has('login') || hasLoggedInBefore() ? 'login' : 'story'}
      busy={submitting}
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
          <Field
            id="login-password"
            label={t('login.password')}
            type="password"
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
        <p className="entry-hint">{t('login.noSignup')}</p>
        <DemoAccounts
          onPick={(a, p) => {
            setAccount(a)
            setPassword(p)
            setFormError(null)
          }}
        />
      </form>
    </Entry>
  )
}
