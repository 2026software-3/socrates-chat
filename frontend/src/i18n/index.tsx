import { createContext, useCallback, useContext, useEffect, useMemo, useState, type ReactNode } from 'react'
import { companionFigureMessages } from '@/components/vedute/companion/messages'
import { entryMessages } from '@/components/vedute/entry/messages'
import { accountMessages } from '@/features/account/messages'
import { announcementsMessages } from '@/features/announcements/messages'
import { notificationMessages } from '@/features/notifications/messages'
import { authMessages } from '@/features/auth/messages'
import { chatMessages } from '@/features/chat/messages'
import { recommendationMessages } from '@/features/chat/recommendation-messages'
import { complaintMessages } from '@/features/complaints/messages'
import { voiceMessages } from '@/features/chat/voice/messages'
import { dashboardMessages } from '@/features/dashboard/messages'
import { studentMessages } from '@/features/student/messages'
import { companionMessages } from '@/features/student/companion.messages'
import { taskMessages } from '@/features/tasks/messages'
import { privacyMessages } from '@/features/privacy/messages'
import { purchaseMessages } from '@/features/purchase/messages'
import { common } from '@/i18n/common.messages'
import { onboardingMessages } from '@/i18n/onboarding.messages'
import { DEFAULT_LANG, LANGS, isLang, pickLang, type Lang } from '@/i18n/define'
import type { staffBundles } from '@/i18n/staff'
import { staffShellMessages } from '@/i18n/staff-shell.messages'
import { isApiError } from '@/lib/api'

const bundles = [
  common,
  staffShellMessages,
  authMessages,
  studentMessages,
  companionMessages,
  companionFigureMessages,
  entryMessages,
  taskMessages,
  privacyMessages,
  purchaseMessages,
  chatMessages,
  recommendationMessages,
  voiceMessages,
  dashboardMessages,
  accountMessages,
  announcementsMessages,
  notificationMessages,
  complaintMessages,
  onboardingMessages,
] as const

type KeysOf<B> = B extends { 'zh-TW': infer M } ? keyof M : never
export type MessageKey = KeysOf<(typeof bundles)[number] | (typeof staffBundles)[number]>

function merge(lang: Lang): Record<string, string> {
  return Object.assign({}, ...bundles.map((b) => b[lang]))
}

export const dictionaries: Record<Lang, Record<string, string>> = {
  'zh-TW': merge('zh-TW'),
  en: merge('en'),
  es: merge('es'),
}

/** 加入延後載入的字串；要在用到它們的元件渲染之前呼叫（見 `@/i18n/staff`）。 */
export function registerMessages(added: readonly Record<Lang, Record<string, string>>[]) {
  for (const lang of LANGS) Object.assign(dictionaries[lang], ...added.map((b) => b[lang]))
}

export type TFunction = (key: MessageKey, vars?: Record<string, string | number>) => string

export function translate(lang: Lang, key: MessageKey, vars?: Record<string, string | number>): string {
  const text = dictionaries[lang][key] ?? dictionaries[DEFAULT_LANG][key] ?? key
  return vars ? text.replace(/\{(\w+)\}/g, (m, name: string) => String(vars[name] ?? m)) : text
}

export function errorText(t: TFunction, err: unknown): string {
  if (!isApiError(err)) return t('error.unknown')
  const key = `error.${err.code}` as MessageKey
  return dictionaries['zh-TW'][key] ? t(key) : t('error.unknown')
}

const STORAGE_KEY = 'lang'

function initialLang(): Lang {
  try {
    const saved = localStorage.getItem(STORAGE_KEY)
    if (isLang(saved)) return saved
  } catch {
    // localStorage 不可用（隱私模式等）
  }
  return pickLang(typeof navigator === 'undefined' ? [] : navigator.languages ?? [navigator.language])
}

type I18nValue = { lang: Lang; setLang: (l: Lang) => void; t: TFunction }
const I18nContext = createContext<I18nValue | null>(null)

export function I18nProvider({ children, initial }: { children: ReactNode; initial?: Lang }) {
  const [lang, setLangState] = useState<Lang>(initial ?? initialLang())

  useEffect(() => {
    document.documentElement.lang = lang
  }, [lang])

  const setLang = useCallback((l: Lang) => {
    setLangState(l)
    try {
      localStorage.setItem(STORAGE_KEY, l)
    } catch {
    }
  }, [])

  const value = useMemo<I18nValue>(
    () => ({ lang, setLang, t: (key, vars) => translate(lang, key, vars) }),
    [lang, setLang],
  )
  return <I18nContext.Provider value={value}>{children}</I18nContext.Provider>
}

export function useI18n(): I18nValue {
  const ctx = useContext(I18nContext)
  if (!ctx) throw new Error('useI18n must be used inside <I18nProvider>')
  return ctx
}

export function useT(): TFunction {
  return useI18n().t
}
