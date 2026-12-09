import { useState, type FormEvent, type ReactNode } from 'react'
import { useSearchParams } from 'react-router'
import { Check, KeyRound, Link2, LogIn, Mail, MailX, Pencil, RotateCcw, School, ShieldCheck, User, X, type LucideIcon } from 'lucide-react'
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
import { Field } from '@/components/vedute/field'
import { InfoHint } from '@/components/vedute/info-hint'
import { Toast, type ToastNotification } from '@/components/vedute/toast'
import { usePasswordChange } from '@/features/dashboard/use-password-change'
import { dictionaries, errorText, useI18n, useT, type MessageKey } from '@/i18n'
import { api } from '@/lib/api'
import type { EnrolledClassroom, Me } from '@/lib/types'

const DISPLAY_NAME_MAX = 30

/** 與後端一樣以 Unicode 字元計（emoji 算 1），去頭尾空白後再算。 */
const nameLength = (value: string) => Array.from(value.trim()).length

type ShowToast = (kind: ToastNotification['kind'], message: string) => void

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
      <ProfileCard me={auth.me} update={auth.update} showToast={showToast} />
      <SecuritySettings me={auth.me} update={auth.update} showToast={showToast} />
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

function Avatar({ name, className }: { name: string | null; className: string }) {
  return (
    <div
      aria-hidden="true"
      className={`flex shrink-0 items-center justify-center rounded-full border border-ink bg-paper-deep font-serif font-bold text-ink ${className}`}
    >
      {name ? [...name][0].toUpperCase() : '?'}
    </div>
  )
}

function ProfileCard({ me, update, showToast }: { me: Me; update: (me: Me) => void; showToast: ShowToast }) {
  const t = useT()
  const name = me.display_name?.trim() || null
  const roles = (['student', 'teacher', 'admin'] as const).filter((r) => me.roles[r]).map((r) => t(`role.${r}`)).join('、')

  return (
    <section
      aria-label={t('account.profileTitle')}
      className="flex gap-7 rounded-sm border border-ink-faint bg-paper p-4 md:p-7"
    >
      <div className="hidden w-30 shrink-0 flex-col items-center lg:flex">
        <Avatar name={name} className="size-24 text-4xl" />
      </div>
      <div className="min-w-0 flex-1 divide-y divide-ink-faint">
        <DisplayNameRow name={name} update={update} showToast={showToast} />
        <InfoRow icon={Mail} label={t('account.email')}>{me.email ?? '—'}</InfoRow>
        <InfoRow icon={ShieldCheck} label={t('account.roles')}>{roles}</InfoRow>
        <InfoRow icon={School} label={t('account.profile.classrooms')}><Classrooms classrooms={me.classrooms} /></InfoRow>
      </div>
    </section>
  )
}

function RowLabel({ icon: Icon, label, htmlFor }: { icon: LucideIcon; label: string; htmlFor?: string }) {
  const text = <span className="type-body w-20 shrink-0 text-ink-soft">{label}</span>
  return (
    <span className="flex min-h-11 shrink-0 items-center gap-3 text-ink-soft">
      <Icon className="size-5 shrink-0" strokeWidth={1.75} aria-hidden="true" />
      {htmlFor ? <label htmlFor={htmlFor}>{text}</label> : text}
    </span>
  )
}

function InfoRow({ icon, label, children }: { icon: LucideIcon; label: string; children: ReactNode }) {
  return (
    <div className="flex flex-col py-3 md:flex-row md:items-center md:gap-3 md:py-4">
      <RowLabel icon={icon} label={label} />
      <div className="type-control min-w-0 break-words pl-8 text-ink md:pl-0">{children}</div>
    </div>
  )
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

function DisplayNameRow({ name, update, showToast }: { name: string | null; update: (me: Me) => void; showToast: ShowToast }) {
  const t = useT()
  const [editing, setEditing] = useState(false)
  const [value, setValue] = useState('')
  const [touched, setTouched] = useState(false)
  const [saving, setSaving] = useState(false)
  const length = nameLength(value)
  const error = !touched
    ? undefined
    : length === 0
      ? t('account.profile.nameRequired')
      : length > DISPLAY_NAME_MAX
        ? t('profile.tooLong', { max: DISPLAY_NAME_MAX })
        : undefined

  function startEditing() {
    setValue(name ?? '')
    setTouched(false)
    setEditing(true)
  }

  async function save(e: FormEvent) {
    e.preventDefault()
    setTouched(true)
    if (length === 0 || length > DISPLAY_NAME_MAX || saving) return
    setSaving(true)
    try {
      const updated = await api.patch<Me>('/api/me', { display_name: value.trim() })
      update(updated)
      setEditing(false)
      showToast('success', t('account.profile.nameSaved', { name: updated.display_name ?? value.trim() }))
    } catch (err) {
      showToast('error', t('account.profile.saveFailed', { reason: errorText(t, err) }))
    } finally {
      setSaving(false)
    }
  }

  const mobileAvatar = <Avatar name={name} className="size-14 text-2xl lg:hidden" />

  if (!editing) {
    return (
      <div className="flex items-center gap-3 pb-4">
        {mobileAvatar}
        <span className="hidden lg:contents">
          <RowLabel icon={User} label={t('profile.name')} />
        </span>
        <p className="min-w-0 flex-1 break-words">
          <span className="sr-only lg:hidden">{t('profile.name')}：</span>
          {name ? (
            <span className="type-h2 text-ink">{name}</span>
          ) : (
            <span className="type-control text-ink-soft">{t('privacy.previewNoName')}</span>
          )}
        </p>
        <Button variant="icon" aria-label={t('account.profile.editName')} onClick={startEditing}>
          <Pencil aria-hidden="true" />
        </Button>
      </div>
    )
  }

  return (
    <form
      onSubmit={(e) => void save(e)}
      onKeyDown={(e) => {
        if (e.key === 'Escape') setEditing(false)
      }}
      className="flex items-start gap-3 pb-4"
    >
      {mobileAvatar}
      <span className="hidden lg:contents">
        <RowLabel icon={User} label={t('profile.name')} />
      </span>
      <div className="min-w-0 flex-1">
        <Field
          label={t('profile.name')}
          hideLabel
          autoFocus
          autoComplete="nickname"
          placeholder={t('account.profile.namePlaceholder')}
          value={value}
          error={error}
          onChange={(e) => {
            setValue(e.target.value)
            setTouched(true)
          }}
        />
      </div>
      <Button type="submit" aria-label={t('profile.save')} disabled={saving} className="size-11 shrink-0 px-0">
        <Check aria-hidden="true" />
      </Button>
      <Button variant="icon" aria-label={t('common.cancel')} onClick={() => setEditing(false)}>
        <X aria-hidden="true" />
      </Button>
    </form>
  )
}

function SecuritySettings({ me, update, showToast }: { me: Me; update: (me: Me) => void; showToast: ShowToast }) {
  const t = useT()
  const password = usePasswordChange(() => showToast('success', t('profile.password.saved')))

  return (
    <section aria-labelledby="security-title" className="space-y-4">
      <h2 id="security-title" className="type-h2 text-ink">{t('account.security.title')}</h2>
      <div className="divide-y divide-ink-faint rounded-sm border border-ink-faint bg-surface px-4 md:px-7">
        <div className="flex flex-wrap items-center justify-between gap-3 py-5">
          <div className="min-w-0 space-y-1">
            <SettingTitle icon={KeyRound}>{t('account.security.password')}</SettingTitle>
            {me.can_change_password ? null : <p className="type-body pl-8 text-ink-soft">{t('account.unavailable')}</p>}
          </div>
          {me.can_change_password ? (
            <Button variant="quiet" onClick={password.start}>{t('profile.password.title')}</Button>
          ) : null}
        </div>
        <GoogleLinkRow me={me} update={update} showToast={showToast} onChangePassword={me.can_change_password ? password.start : undefined} />
      </div>
      {me.can_change_password ? password.dialog : null}
    </section>
  )
}

/** 設定列的標題：圖示與文字同一行置中；下方說明用 pl-8（圖示 20＋間距 12）對齊文字開頭。 */
function SettingTitle({ icon: Icon, id, children }: { icon: LucideIcon; id?: string; children: ReactNode }) {
  return (
    <h3 id={id} className="type-control-strong flex min-h-11 items-center gap-3 text-ink">
      <Icon className="size-5 shrink-0 text-ink-soft" strokeWidth={1.75} aria-hidden="true" />
      <span className="flex min-w-0 items-center">{children}</span>
    </h3>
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
          {/* 整頁導向：授權由後端與 Google 完成，前端不處理任何 token */}
          <Button asChild variant={me.email ? 'quiet' : 'primary'}>
            <a href="/api/auth/google/link">{t(me.email ? 'profile.google.change' : 'profile.google.link')}</a>
          </Button>
          {me.email ? (
            <Button variant="ghost" onClick={() => setConfirming(true)}>{t('profile.google.unlink')}</Button>
          ) : null}
        </div>
      </div>
      {me.email ? (
        <UnlinkGoogleDialog
          open={confirming}
          onOpenChange={setConfirming}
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

/**
 * 取消連結前的確認視窗：說清楚取消後會怎樣，並提供「先更改密碼」這個下一步，
 * 避免學生忘了密碼又取消 Google 連結而登入不了。失敗時留在視窗內顯示原因。
 */
function UnlinkGoogleDialog({
  open,
  onOpenChange,
  email,
  onChangePassword,
  onUnlinked,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
  email: string
  onChangePassword?: () => void
  onUnlinked: () => void
}) {
  const t = useT()
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<unknown>(null)
  const consequences: { icon: LucideIcon; key: MessageKey }[] = [
    { icon: LogIn, key: 'account.security.unlink.signIn' },
    { icon: MailX, key: 'account.security.unlink.email' },
    { icon: KeyRound, key: 'account.security.unlink.forgot' },
    { icon: RotateCcw, key: 'account.security.unlink.relink' },
  ]

  function change(next: boolean) {
    if (busy) return
    if (!next) setError(null)
    onOpenChange(next)
  }

  async function unlink() {
    setBusy(true)
    setError(null)
    try {
      await api.delete('/api/me/google-link')
      onOpenChange(false)
      onUnlinked()
    } catch (err) {
      setError(err)
    } finally {
      setBusy(false)
    }
  }

  return (
    <AlertDialog open={open} onOpenChange={change}>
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
                change(false)
                onChangePassword()
              }}
            >
              {t('account.security.unlink.changePasswordFirst')}
            </Button>
          </div>
        ) : null}
        {error ? <Alert kind="error">{errorText(t, error)}</Alert> : null}
        <AlertDialogFooter>
          <Button variant="ghost" disabled={busy} onClick={() => change(false)}>{t('account.security.unlink.keep')}</Button>
          <Button
            variant="quiet"
            className="border-error text-error hover:bg-error hover:text-paper"
            disabled={busy}
            onClick={() => void unlink()}
          >
            {t('profile.google.unlinkConfirm')}
          </Button>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  )
}
