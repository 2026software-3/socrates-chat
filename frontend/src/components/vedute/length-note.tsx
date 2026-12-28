import { useT } from '@/i18n'
import { charCount, overLimit } from '@/lib/limits'

/** 用到上限的幾成才顯示字數；平常不佔位置。 */
const SHOW_FROM = 0.8

/** 欄位下方的字數提示：接近上限才出現，超過時改成錯誤說明。不截斷輸入，送出由表單擋下。 */
export function LengthNote({ id, value, limit, saved }: { id?: string; value: string; limit: number; saved?: string }) {
  const t = useT()
  const count = charCount(value)
  if (overLimit(value, limit, saved)) {
    return <p id={id} role="status" className="type-note text-error">{t('common.tooLong', { count, max: limit })}</p>
  }
  if (count < limit * SHOW_FROM) return null
  return <p id={id} className="type-note text-right text-ink-soft">{t('common.length', { count, max: limit })}</p>
}
