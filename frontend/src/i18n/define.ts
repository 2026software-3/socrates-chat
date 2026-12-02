export const LANGS = ['zh-TW', 'en', 'es'] as const
export type Lang = (typeof LANGS)[number]
export function isLang(s: unknown): s is Lang {
  return (LANGS as readonly unknown[]).includes(s)
}
export const DEFAULT_LANG: Lang = 'zh-TW'

export const LANG_LABELS: Record<Lang, string> = {
  'zh-TW': '繁體中文',
  en: 'English',
  es: 'Español',
}

export function defineMessages<const K extends string>(m: { [L in Lang]: Record<K, string> }) {
  return m
}

export function pickLang(preferred: readonly string[]): Lang {
  for (const p of preferred) {
    const lower = p.toLowerCase()
    if (lower.startsWith('zh')) return 'zh-TW'
    if (lower.startsWith('en')) return 'en'
    if (lower.startsWith('es')) return 'es'
  }
  return DEFAULT_LANG
}
