import { useState, type FormEvent, type ReactNode } from 'react'
import { Check, KeyRound, Mail, Pencil, ShieldCheck, User, X, type LucideIcon } from 'lucide-react'
import { Button } from '@/components/vedute/button'
import { Field } from '@/components/vedute/field'
import type { ToastNotification } from '@/components/vedute/toast'
import { usePasswordChange } from '@/features/dashboard/use-password-change'
import { errorText, useT } from '@/i18n'
import { api } from '@/lib/api'
import type { Me, Roles } from '@/lib/types'

const DISPLAY_NAME_MAX = 30

/** 與後端一樣以 Unicode 字元計（emoji 算 1），去頭尾空白後再算。 */
const nameLength = (value: string) => Array.from(value.trim()).length

export type ShowToast = (kind: ToastNotification['kind'], message: string) => void

export function Avatar({ name, className }: { name: string | null; className: string }) {
  return (
    <div
      aria-hidden="true"
      className={`flex shrink-0 items-center justify-center rounded-full border border-ink bg-paper-deep font-serif font-bold text-ink ${className}`}
    >
      {[...(name ?? '')][0]?.toUpperCase() ?? '?'}
    </div>
  )
}

export function ProfileCard({
  me,
  update,
  showToast,
  label,
  roleOrder,
  extraRows,
}: {
  me: Me
  update: (me: Me) => void
  showToast: ShowToast
  label: string
  roleOrder: readonly (keyof Roles)[]
  extraRows?: ReactNode
}) {
  const t = useT()
  const name = me.display_name?.trim() || null
  const roles = roleOrder
    .filter((r) => me.roles[r])
    .map((r) => t(`role.${r}`))
    .join('、')

  return (
    <section
      aria-label={label}
      className="flex gap-7 rounded-sm border border-ink-faint bg-paper p-4 md:p-7"
    >
      <div className="hidden w-30 shrink-0 flex-col items-center lg:flex">
        <Avatar name={name} className="size-24 text-4xl" />
      </div>
      <div className="min-w-0 flex-1 divide-y divide-ink-faint">
        <DisplayNameRow name={name} update={update} showToast={showToast} />
        <InfoRow icon={Mail} label={t('account.email')}>
          {me.email ?? '—'}
        </InfoRow>
        <InfoRow icon={ShieldCheck} label={t('account.roles')}>
          {roles}
        </InfoRow>
        {extraRows}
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

export function InfoRow({ icon, label, children }: { icon: LucideIcon; label: string; children: ReactNode }) {
  return (
    <div className="flex flex-col py-3 md:flex-row md:items-center md:gap-3 md:py-4">
      <RowLabel icon={icon} label={label} />
      <div className="type-control min-w-0 break-words pl-8 text-ink md:pl-0">{children}</div>
    </div>
  )
}

function DisplayNameRow({
  name,
  update,
  showToast,
}: {
  name: string | null
  update: (me: Me) => void
  showToast: ShowToast
}) {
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

/** 設定列的標題：圖示與文字同一行置中；下方說明用 pl-8（圖示 20＋間距 12）對齊文字開頭。 */
export function SettingTitle({ icon: Icon, id, children }: { icon: LucideIcon; id?: string; children: ReactNode }) {
  return (
    <h3 id={id} className="type-control-strong flex min-h-11 items-center gap-3 text-ink">
      <Icon className="size-5 shrink-0 text-ink-soft" strokeWidth={1.75} aria-hidden="true" />
      <span className="flex min-w-0 items-center">{children}</span>
    </h3>
  )
}

export function SecuritySettings({
  canChangePassword,
  showToast,
  extraRows,
}: {
  canChangePassword: boolean
  showToast: ShowToast
  extraRows?: (onChangePassword?: () => void) => ReactNode
}) {
  const t = useT()
  const password = usePasswordChange(() => showToast('success', t('profile.password.saved')))

  return (
    <section aria-labelledby="security-title" className="space-y-4">
      <h2 id="security-title" className="type-h2 text-ink">
        {t('account.security.title')}
      </h2>
      <div className="divide-y divide-ink-faint rounded-sm border border-ink-faint bg-surface px-4 md:px-7">
        <div className="flex flex-wrap items-center justify-between gap-3 py-5">
          <div className="min-w-0 space-y-1">
            <SettingTitle icon={KeyRound}>{t('account.security.password')}</SettingTitle>
            {canChangePassword ? null : <p className="type-body pl-8 text-ink-soft">{t('account.unavailable')}</p>}
          </div>
          {canChangePassword ? (
            <Button variant="quiet" onClick={password.start}>
              {t('profile.password.title')}
            </Button>
          ) : null}
        </div>
        {extraRows?.(canChangePassword ? password.start : undefined)}
      </div>
      {canChangePassword ? password.dialog : null}
    </section>
  )
}
