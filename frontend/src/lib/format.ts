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
