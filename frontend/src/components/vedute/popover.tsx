import type { LucideIcon } from 'lucide-react'
import type { ReactNode } from 'react'
import { Popover as RadixPopover } from 'radix-ui'
import { cn } from 'cn'
import { Button } from './button'

/**
 * 純圖示鈕打開的小卡（例如語音設定）：44×44 觸發鈕，小卡比照 Vedute 下拉選單的紙底、1px 墨框，不加投影。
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
          className={cn('vedute-menu-content', 'flex w-64 max-w-full flex-col px-4 py-2')}>
          {children}
        </RadixPopover.Content>
      </RadixPopover.Portal>
    </RadixPopover.Root>
  )
}
