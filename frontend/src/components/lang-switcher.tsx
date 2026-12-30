import { useState } from 'react'
import { rememberLoginPick, useAuth } from '@/auth/auth-context'
import { useToast } from '@/components/vedute/toast-context'
import { LANGS, LANG_LABELS, type Lang } from '@/i18n/define'
import { errorText, useI18n } from '@/i18n'
import { api } from '@/lib/api'
import type { Me } from '@/lib/types'

export function LangSwitcher() {
  const { lang, setLang, t } = useI18n()
  const auth = useAuth()
  const toast = useToast()
  const [saving, setSaving] = useState(false)

  async function change(next: Lang) {
    const previous = lang
    setLang(next)
    if (auth.status !== 'authed' || auth.switched) {
      rememberLoginPick(next)
      return
    }
    setSaving(true)
    try {
      const me = await api.patch<Me>('/api/me', { language: next })
      auth.update(me)
    } catch (error) {
      setLang(previous)
      toast.error(errorText(t, error))
    } finally {
      setSaving(false)
    }
  }
  return (
    <label className="flex items-center gap-2">
      <span className="type-note text-ink-soft max-md:sr-only">{t('nav.language')}</span>
      <select
        className="type-note min-h-11 cursor-pointer border-0 border-b border-ink-faint bg-transparent px-1 text-ink focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-chalk"
        value={lang}
        disabled={saving}
        onChange={(e) => void change(e.target.value as Lang)}
      >
        {LANGS.map((l) => (
          <option key={l} value={l}>
            {LANG_LABELS[l]}
          </option>
        ))}
      </select>
    </label>
  )
}
