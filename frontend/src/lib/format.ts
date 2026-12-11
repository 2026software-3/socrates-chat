import type { Lang } from '@/i18n/define'

const dateFormats = new Map<Lang, Intl.DateTimeFormat>()

export function formatDate(iso: string | null, lang: Lang): string {
  if (!iso) return ''
  const d = new Date(iso)
  if (Number.isNaN(d.getTime())) return ''
  let fmt = dateFormats.get(lang)
  if (!fmt) {
    fmt = new Intl.DateTimeFormat(lang, { dateStyle: 'medium' })
    dateFormats.set(lang, fmt)
  }
  return fmt.format(d)
}
