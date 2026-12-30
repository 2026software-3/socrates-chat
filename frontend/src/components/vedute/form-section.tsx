import type { ReactNode } from 'react'

/** 長表單裡的一段：淡墨框，左上角是龐貝藍的小編號。`aside` 靠右（例如數量），`hint` 接在標題後面。 */
export function FormSection({ numeral, title, hint, aside, disabled, children }: {
  numeral?: number
  title: string
  hint?: ReactNode
  aside?: ReactNode
  disabled?: boolean
  children: ReactNode
}) {
  return (
    <fieldset className="min-w-0 border border-ink-faint p-4 md:p-5" disabled={disabled}>
      <legend className="sr-only">{title}</legend>
      <div className="mb-3 flex items-center gap-2">
        {numeral === undefined ? null : (
          <span aria-hidden="true" className="type-note grid size-7 shrink-0 place-items-center border border-caeruleum bg-caeruleum-wash text-caeruleum">
            {numeral}
          </span>
        )}
        {/* 名稱由 legend 提供，畫面上的標題不重複朗讀 */}
        <span aria-hidden="true" className="type-h3">{title}</span>
        {hint}
        {aside ? <span className="type-note ml-auto text-ink-soft">{aside}</span> : null}
      </div>
      <div className="grid min-w-0 gap-4">{children}</div>
    </fieldset>
  )
}
