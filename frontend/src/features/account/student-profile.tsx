import { useState, type FormEvent } from 'react'
import { useSearchParams } from 'react-router'
import { IdCard, KeyRound, Link2, LogIn, MailX, RotateCcw, School, type LucideIcon } from 'lucide-react'
import { useAuth } from '@/auth/auth-context'
import {
  AlertDialog,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from '@/components/ui/alert-dialog'
import { Alert } from '@/components/vedute/alert'
import { Button } from '@/components/vedute/button'
import { ConfirmDialog } from '@/components/vedute/confirm-dialog'
import { Field } from '@/components/vedute/field'
import { InfoHint } from '@/components/vedute/info-hint'
import { Toast, type ToastNotification } from '@/components/vedute/toast'
import { InfoRow, ProfileCard, SecuritySettings, SettingTitle, type ShowToast } from '@/features/account/profile-sections'
import { dictionaries, errorText, useI18n, useT, type MessageKey } from '@/i18n'
import { api } from '@/lib/api'
import type { EnrolledClassroom, Me } from '@/lib/types'

/**
 * 學生個人檔案的第一個頁籤（Figma R04）：上方是個人資料名片（顯示名稱就地編輯），
 * 下方「安全設定」放更改密碼與 Google 帳號連結（Figma 名片沒有這兩項，2026-12-04 需求方決定放這裡）。
 */
export function StudentProfile() {
  const t = useT()
  const auth = useAuth()
  const [params] = useSearchParams()
  const [toast, setToast] = useState<ToastNotification | null>(() => googleResultToast(params, t))
  if (auth.status !== 'authed') return null

  const showToast: ShowToast = (kind, message) => setToast({ id: Date.now(), kind, message })

  return (
    <div className="max-w-5xl space-y-6">
      <ProfileCard
        me={auth.me}
        update={auth.update}
        showToast={showToast}
        label={t('account.profileTitle')}
        roleOrder={['student', 'teacher', 'admin']}
        extraRows={
          <>
            {auth.me.student_number ? (
              <InfoRow icon={IdCard} label={t('account.profile.studentNumber')}>
                {auth.me.student_number}
              </InfoRow>
            ) : null}
            <InfoRow icon={School} label={t('account.profile.classrooms')}>
              <Classrooms classrooms={auth.me.classrooms} />
            </InfoRow>
          </>
        }
      />
      <SecuritySettings
        canChangePassword={auth.me.can_change_password}
        showToast={showToast}
        extraRows={(onChangePassword) => (
          <GoogleLinkRow
            me={auth.me}
            update={auth.update}
            showToast={showToast}
            onChangePassword={onChangePassword}
          />
        )}
      />
      <Toast notification={toast} dismissLabel={t('account.profile.dismiss')} onDismiss={() => setToast(null)} />
    </div>
  )
}

/**
 * 教師與管理者的帳號頁（#867）：沿用學生個人檔案的 Vedute 名片與安全設定，
 * 不含統計資料／隱私設定頁籤、所屬教室列與 Google 帳號連結。
 */
export function StaffProfile() {
  const t = useT()
  const auth = useAuth()
  const [toast, setToast] = useState<ToastNotification | null>(null)
  if (auth.status !== 'authed') return null

  const showToast: ShowToast = (kind, message) => setToast({ id: Date.now(), kind, message })

  return (
    <div className="max-w-5xl space-y-6">
      <ProfileCard
        me={auth.me}
        update={auth.update}
        showToast={showToast}
        label={t('account.title')}
        roleOrder={['admin', 'teacher']}
      />
      <SecuritySettings canChangePassword={auth.me.can_change_password} showToast={showToast} />
      <Toast notification={toast} dismissLabel={t('account.profile.dismiss')} onDismiss={() => setToast(null)} />
    </div>
  )
}

function googleResultToast(params: URLSearchParams, t: ReturnType<typeof useT>): ToastNotification | null {
  if (params.get('link') === 'ok') return { id: 'google-link', kind: 'success', message: t('profile.google.linked') }
  const code = params.get('link_error')
  if (!code) return null
  const key = `profile.google.error.${code}` as MessageKey
  return { id: 'google-link', kind: 'error', message: t(dictionaries['zh-TW'][key] ? key : 'profile.google.error.link_failed') }
}

/** 所屬教室直接來自 `/api/me`（含尚無活動與已封存教室，排除已移出名單或已刪除教室）。 */
function Classrooms({ classrooms }: { classrooms: EnrolledClassroom[] }) {
  const t = useT()
  const { lang } = useI18n()
  if (classrooms.length === 0) {
    return <span className="text-ink-soft">{t('account.profile.noClassrooms')}</span>
  }
  const sorted = [...classrooms].sort((a, b) => a.name.localeCompare(b.name, lang))
  return (
    <span>
      {sorted.map((room, i) => (
        <span key={room.id}>
          {i > 0 ? '、' : null}
          {room.name}
          {room.is_archived ? (
            <span className="ml-1 text-ink-soft">（{t('archiveView.archived')}）</span>
          ) : null}
        </span>
      ))}
    </span>
  )
}

function GoogleLinkRow({
  me,
  update,
  showToast,
  onChangePassword,
}: {
  me: Me
  update: (me: Me) => void
  showToast: ShowToast
  onChangePassword?: () => void
}) {
  const t = useT()
  const [confirming, setConfirming] = useState(false)
  const [linking, setLinking] = useState(false)

  return (
    <section aria-labelledby="google-link-title" className="py-5">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="min-w-0 space-y-1">
          <SettingTitle icon={Link2} id="google-link-title">
            {t('profile.google.title')}
            <InfoHint label={t('common.hint.info')}>{t('profile.google.hint')}</InfoHint>
          </SettingTitle>
          <p className="type-body break-words pl-8 text-ink-soft">
            {me.email ? <>{t('profile.google.current')} <strong className="text-ink">{me.email}</strong></> : t('profile.google.none')}
          </p>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <Button variant={me.email ? 'quiet' : 'primary'} onClick={() => setLinking(true)}>
            {t(me.email ? 'profile.google.change' : 'profile.google.link')}
          </Button>
          {me.email ? (
            <Button variant="ghost" onClick={() => setConfirming(true)}>{t('profile.google.unlink')}</Button>
          ) : null}
        </div>
      </div>
      {linking ? <LinkGoogleDialog onClose={() => setLinking(false)} /> : null}
      {me.email && confirming ? (
        <UnlinkGoogleDialog
          onClose={() => setConfirming(false)}
          email={me.email}
          onChangePassword={onChangePassword}
          onUnlinked={() => {
            update({ ...me, email: null })
            showToast('success', t('account.security.unlinked'))
          }}
        />
      ) : null}
    </section>
  )
}

/** 登入方式改變前，先確認操作的人知道這個帳號的密碼。 */
function LinkGoogleDialog({ onClose }: { onClose: () => void }) {
  const t = useT()
  const [password, setPassword] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<unknown>(null)

  async function start() {
    if (busy || password === '') return
    setBusy(true)
    setError(null)
    try {
      const { authorize_url } = await api.post<{ authorize_url: string }>('/api/auth/google/link', { current_password: password })
      // 整頁導向：授權由後端與 Google 完成，前端不處理任何 token
      window.location.assign(authorize_url)
    } catch (err) {
      setError(err)
      setBusy(false)
    }
  }

  return (
    <ConfirmDialog
      open
      onOpenChange={onClose}
      title={t('account.security.link.title')}
      description={t('account.security.link.desc')}
      confirmLabel={t('account.security.link.continue')}
      confirmDisabled={password === ''}
      pending={busy}
      error={error}
      onConfirm={() => void start()}
    >
      <CurrentPasswordForm value={password} onChange={setPassword} onSubmit={() => void start()} />
    </ConfirmDialog>
  )
}

function CurrentPasswordForm({ value, onChange, onSubmit }: { value: string; onChange: (value: string) => void; onSubmit: () => void }) {
  const t = useT()
  function submit(event: FormEvent) {
    // React 的事件會穿過 portal 往上冒泡
    event.preventDefault()
    event.stopPropagation()
    onSubmit()
  }
  return (
    <form onSubmit={submit}>
      <Field
        label={t('password.current')}
        type="password"
        autoComplete="current-password"
        required
        value={value}
        onChange={(event) => onChange(event.target.value)}
      />
    </form>
  )
}

/**
 * 取消連結前的確認視窗：說清楚取消後會怎樣，並提供「先更改密碼」這個下一步，
 * 避免學生忘了密碼又取消 Google 連結而登入不了。失敗時留在視窗內顯示原因。
 */
function UnlinkGoogleDialog({
  onClose,
  email,
  onChangePassword,
  onUnlinked,
}: {
  onClose: () => void
  email: string
  onChangePassword?: () => void
  onUnlinked: () => void
}) {
  const t = useT()
  const [password, setPassword] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<unknown>(null)
  const consequences: { icon: LucideIcon; key: MessageKey }[] = [
    { icon: LogIn, key: 'account.security.unlink.signIn' },
    { icon: MailX, key: 'account.security.unlink.email' },
    { icon: KeyRound, key: 'account.security.unlink.forgot' },
    { icon: RotateCcw, key: 'account.security.unlink.relink' },
  ]

  function close() {
    if (!busy) onClose()
  }

  async function unlink() {
    if (busy || password === '') return
    setBusy(true)
    setError(null)
    try {
      await api.delete('/api/me/google-link', { current_password: password })
      onClose()
      onUnlinked()
    } catch (err) {
      setError(err)
      setBusy(false)
    }
  }

  return (
    <AlertDialog open onOpenChange={close}>
      <AlertDialogContent className="sm:max-w-lg!">
        <AlertDialogHeader>
          <AlertDialogTitle>
            <span className="type-h3 text-ink">{t('account.security.unlink.title')}</span>
          </AlertDialogTitle>
          <AlertDialogDescription>
            <span className="type-body text-ink-soft">
              {t('account.security.unlink.current')} <strong className="break-all text-ink">{email}</strong>
            </span>
          </AlertDialogDescription>
        </AlertDialogHeader>
        <ul className="space-y-3">
          {consequences.map(({ icon: Icon, key }) => (
            <li key={key} className="type-body flex items-start gap-3 text-ink">
              <Icon className="mt-1 size-5 shrink-0 text-ink-soft" strokeWidth={1.75} aria-hidden="true" />
              {t(key)}
            </li>
          ))}
        </ul>
        {onChangePassword ? (
          <div className="flex flex-wrap items-center justify-between gap-3 rounded-sm border border-ink-faint bg-paper p-4">
            <p className="type-body text-ink">{t('account.security.unlink.checkPassword')}</p>
            <Button
              variant="quiet"
              disabled={busy}
              onClick={() => {
                close()
                onChangePassword()
              }}
            >
              {t('account.security.unlink.changePasswordFirst')}
            </Button>
          </div>
        ) : null}
        <CurrentPasswordForm value={password} onChange={setPassword} onSubmit={() => void unlink()} />
        {error ? <Alert kind="error">{errorText(t, error)}</Alert> : null}
        <AlertDialogFooter>
          <Button variant="ghost" disabled={busy} onClick={close}>{t('account.security.unlink.keep')}</Button>
          <Button
            variant="quiet"
            className="border-error text-error hover:bg-error hover:text-paper"
            disabled={busy || password === ''}
            onClick={() => void unlink()}
          >
            {t('profile.google.unlinkConfirm')}
          </Button>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  )
}
