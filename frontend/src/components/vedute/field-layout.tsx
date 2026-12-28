import { useId, type ReactNode } from 'react'
import { Label } from '@/components/ui/label'
import { overLimit } from '@/lib/limits'
import { LengthNote } from './length-note'

export type FieldLabels = {
  label: ReactNode
  /** 標籤只給輔助技術讀；畫面上靠 placeholder 說明（例如搜尋欄）。 */
  hideLabel?: boolean
  description?: string
  error?: string
  /** 字數上限：接近時顯示字數，超過時顯示錯誤但不截斷；送出前由表單用 `overLimit` 擋下。 */
  limit?: number
  /** 已存的值；沒改動時不算超過（舊資料）。 */
  savedValue?: string
}

type ControlAttributes = {
  id: string
  'aria-describedby'?: string
  'aria-invalid'?: boolean
}

export function FieldLayout({
  id, label, hideLabel = false, description, error, limit, savedValue, value, describedBy, children,
}: FieldLabels & {
  id?: string
  value?: unknown
  describedBy?: string
  children: (attributes: ControlAttributes) => ReactNode
}) {
  const fieldId = useId()
  const controlId = id ?? fieldId
  const descriptionId = description ? `${fieldId}-description` : undefined
  const errorId = error ? `${fieldId}-error` : undefined
  const text = typeof value === 'string' ? value : ''
  const tooLong = limit !== undefined && overLimit(text, limit, savedValue)
  const lengthId = tooLong ? `${fieldId}-length` : undefined
  const descriptionIds = [describedBy, descriptionId, errorId, lengthId].filter(Boolean).join(' ')

  return (
    <div className="grid min-w-0 gap-1">
      <Label htmlFor={controlId} className={hideLabel ? 'sr-only' : 'vedute-label type-note text-ink-soft'}>{label}</Label>
      {children({
        id: controlId,
        'aria-describedby': descriptionIds || undefined,
        'aria-invalid': error || tooLong ? true : undefined,
      })}
      {description && <p id={descriptionId} className="type-note text-ink-soft">{description}</p>}
      {error && <p id={errorId} className="type-note text-error">{error}</p>}
      {limit !== undefined && !error && <LengthNote id={lengthId} value={text} limit={limit} saved={savedValue} />}
    </div>
  )
}
