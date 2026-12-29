import { Info, Lock, Sparkles, TriangleAlert, type LucideIcon } from 'lucide-react'
import { Tooltip } from 'radix-ui'
import { useState, type ReactNode } from 'react'
import { cn } from 'cn'

const KINDS = {
  info: { icon: Info, tone: 'text-ink-soft', strokeWidth: undefined },
  warn: { icon: TriangleAlert, tone: 'text-ochra', strokeWidth: undefined },
  privacy: { icon: Lock, tone: 'text-ink-soft', strokeWidth: undefined },
  ai: { icon: Sparkles, tone: 'text-caeruleum', strokeWidth: 1.5 },
}

export type InfoHintProps = {
  /** info：一般說明；warn：需要留意的狀態（例如翻譯尚待完成）；privacy：誰看得到這些內容（鎖頭）；ai：內容由 AI 產生（星光）。 */
  kind?: keyof typeof KINDS
  /** 圖示按鈕的可及名稱，例如「說明」。 */
  label: string
  children: ReactNode
  className?: string
  /** 用狀態圖示當觸發鈕（例如診斷列右側的狀態）；給了就不套 kind 的顏色，顏色由 className 決定。 */
  icon?: LucideIcon
  /** 獨立的圖示鈕（例如頁首）：不用文字旁的負邊距，與其他 44×44 圖示鈕並排時間距才一致。 */
  standalone?: boolean
}

/**
 * 把補充說明收成一個圖示：滑過、聚焦或點一下時顯示內容。
 * 觸控範圍 44×44，用負邊距讓圖示在文字旁不撐開版面。
 */
export function InfoHint({ kind = 'info', label, children, className, icon, standalone }: InfoHintProps) {
  const [open, setOpen] = useState(false)
  const Icon = icon ?? KINDS[kind].icon
  return (
    <Tooltip.Provider delayDuration={150}>
      <Tooltip.Root open={open} onOpenChange={setOpen}>
        <Tooltip.Trigger asChild>
          <button
            type="button"
            aria-label={label}
            data-vedute-info-hint={kind}
            data-standalone={standalone || undefined}
            onClick={(event) => {
              // Radix 預設點擊就關閉；這裡改成打開，觸控裝置才看得到。點別處、失焦或按 Esc 會關閉。
              event.preventDefault()
              setOpen(true)
            }}
            className={cn('vedute-info-hint', !icon && KINDS[kind].tone, className)}
          >
            <Icon aria-hidden className="size-4" strokeWidth={icon ? undefined : KINDS[kind].strokeWidth} />
          </button>
        </Tooltip.Trigger>
        <Tooltip.Portal>
          <Tooltip.Content side="top" align="start" sideOffset={2} collisionPadding={8} className="vedute-info-hint-content">
            {children}
          </Tooltip.Content>
        </Tooltip.Portal>
      </Tooltip.Root>
    </Tooltip.Provider>
  )
}
