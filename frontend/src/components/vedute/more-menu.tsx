import type { LucideIcon } from 'lucide-react'
import { Ellipsis } from 'lucide-react'
import { DropdownMenu } from 'radix-ui'
import { cn } from 'cn'
import { Button } from './button'

export type MoreMenuItem = {
  label: string
  icon: LucideIcon
  onSelect: () => void
  disabled?: boolean
  /** 刪除等破壞性動作：錯誤色字。 */
  destructive?: boolean
}

/**
 * 清單列與卡片右側的「更多」（DESIGN.md：44×44 純圖示按鈕 ellipsis）。
 * 選單比照 Vedute 下拉選單：紙底、1px 墨框、內側淡墨版痕線，不加投影；指到的項目用深紙底＋左側 3px 紅粉筆線。
 * 直接組 radix 的 DropdownMenu，不改 shadcn 的 `components/ui/dropdown-menu`。
 */
export function MoreMenu({ label, items, disabled, className }: {
  /** 觸發鈕的可及名稱，例如「合成 A 班的更多操作」。 */
  label: string
  items: readonly (MoreMenuItem | false | null | undefined)[]
  disabled?: boolean
  className?: string
}) {
  const visible = items.filter((item): item is MoreMenuItem => Boolean(item))
  if (visible.length === 0) return null
  return (
    <DropdownMenu.Root modal={false}>
      <DropdownMenu.Trigger asChild disabled={disabled}>
        <Button variant="icon" aria-label={label} disabled={disabled} className={className}>
          <Ellipsis aria-hidden="true" />
        </Button>
      </DropdownMenu.Trigger>
      <DropdownMenu.Portal>
        <DropdownMenu.Content align="end" sideOffset={4} collisionPadding={8} className="vedute-menu-content">
          {visible.map(({ label: itemLabel, icon: Icon, onSelect, disabled: itemDisabled, destructive }) => (
            <DropdownMenu.Item
              key={itemLabel}
              disabled={itemDisabled}
              onSelect={onSelect}
              className={cn('vedute-menu-item', destructive && 'text-error')}
            >
              <Icon className="size-4 shrink-0" aria-hidden="true" />
              <span className="min-w-0 wrap-anywhere">{itemLabel}</span>
            </DropdownMenu.Item>
          ))}
        </DropdownMenu.Content>
      </DropdownMenu.Portal>
    </DropdownMenu.Root>
  )
}
