import type { Lang } from '@/i18n/define'

const dateFormats = new Map<Lang, Intl.DateTimeFormat>()

/** 依目前語言格式化日期；無法解析時回傳空字串。每種語言只建立一次 Intl.DateTimeFormat。 */
export function formatDate(iso: string | null, lang: Lang): string {
  if (!iso) return ''
  const d = new Date(iso)
  if (Number.isNaN(d.getTime())) return ''
  let fmt = dateFormats.get(lang)
  if (!fmt) {
    fmt = new Intl.DateTimeFormat(lang, { dateStyle: 'medium' })
    dateFormats.set(lang, fmt)
  }
  return spaceCjk(fmt.format(d))
}

const CJK = '\\u3400-\\u9fff'
const digitThenCjk = new RegExp(`(\\d)([${CJK}])`, 'g')
const cjkThenDigit = new RegExp(`([${CJK}])(\\d)`, 'g')

/** 數字與中文之間加半形空格（中文文案排版指北），例如「2026年1月5日」→「2026 年 1 月 5 日」。 */
export function spaceCjk(text: string): string {
  return text.replace(digitThenCjk, '$1 $2').replace(cjkThenDigit, '$1 $2')
}

const shortFormats = new Map<Lang, Intl.DateTimeFormat>()
const relativeFormats = new Map<Lang, Intl.RelativeTimeFormat>()
const DAY_MS = 86_400_000

function startOfDay(time: number): number {
  const d = new Date(time)
  return new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime()
}

/** 列表用的短日期：同一年只寫月日（例如「11/30」），跨年才用完整日期。 */
export function formatShortDate(iso: string | null, lang: Lang, now = Date.now()): string {
  if (!iso) return ''
  const d = new Date(iso)
  if (Number.isNaN(d.getTime())) return ''
  if (d.getFullYear() !== new Date(now).getFullYear()) return formatDate(iso, lang)
  let fmt = shortFormats.get(lang)
  if (!fmt) {
    fmt = new Intl.DateTimeFormat(lang, { month: 'numeric', day: 'numeric' })
    shortFormats.set(lang, fmt)
  }
  return spaceCjk(fmt.format(d))
}

/** 距今幾天（以日曆日計）：今天為 0，明天為 1，昨天為 -1。 */
export function daysFromToday(iso: string, now = Date.now()): number {
  return Math.round((startOfDay(Date.parse(iso)) - startOfDay(now)) / DAY_MS)
}

/** 今天、昨天用相對說法，其他用短日期（DESIGN.md：我的對話只寫今天、昨天或日期）。 */
export function formatRelativeDay(iso: string | null, lang: Lang, now = Date.now()): string {
  if (!iso || Number.isNaN(Date.parse(iso))) return ''
  const days = daysFromToday(iso, now)
  if (days !== 0 && days !== -1) return formatShortDate(iso, lang, now)
  let fmt = relativeFormats.get(lang)
  if (!fmt) {
    fmt = new Intl.RelativeTimeFormat(lang, { numeric: 'auto' })
    relativeFormats.set(lang, fmt)
  }
  return spaceCjk(fmt.format(days, 'day'))
}
