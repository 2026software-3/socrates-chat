import type { LucideIcon } from 'lucide-react'
import type { ReactNode } from 'react'
import { Popover as RadixPopover } from 'radix-ui'
import { Button } from './button'

/**
 * 純圖示鈕打開的小卡（例如語音設定）：44×44 觸發鈕，小卡直接沿用「更多」選單的紙條（`vedute-menu-content`），
 * 每列用 `vedute-menu-item` 的字級、圖示尺寸與高度。
 * 直接組 radix 的 Popover，不新增 shadcn 的 `components/ui/popover`。
 */
export function IconPopover({ label, icon: Icon, children, className, disabled }: {
  /** 觸發鈕的可及名稱，也是小卡的名稱。 */
  label: string
  icon: LucideIcon
  children: ReactNode
  className?: string
  disabled?: boolean
}) {
  return (
    <RadixPopover.Root>
      <RadixPopover.Trigger asChild disabled={disabled}>
        <Button variant="icon" aria-label={label} disabled={disabled} className={className}>
          <Icon aria-hidden="true" />
        </Button>
      </RadixPopover.Trigger>
      <RadixPopover.Portal>
        <RadixPopover.Content aria-label={label} align="end" side="top" sideOffset={4} collisionPadding={8}
          className="vedute-menu-content min-w-56">
          {children}
        </RadixPopover.Content>
      </RadixPopover.Portal>
    </RadixPopover.Root>
  )
}
