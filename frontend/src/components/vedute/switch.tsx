import { useId, type ComponentProps } from 'react'
import { cn } from 'cn'
import { Lock, type LucideIcon } from 'lucide-react'
import { Label } from '@/components/ui/label'
import { Switch as ShadcnSwitch } from '@/components/ui/switch'

type SwitchProps = Omit<ComponentProps<typeof ShadcnSwitch>, 'size' | 'children' | 'asChild'> & {
  label: string
  locked?: boolean
  /** 選單／小卡裡的設定列：比照 `vedute-menu-item`，左到右依序是圖示、文字、開關。 */
  icon?: LucideIcon
}

export function Switch({ id, label, locked, checked, defaultChecked, disabled, className, icon: Icon, ...props }: SwitchProps) {
  const generatedId = useId()
  const controlId = id ?? generatedId
  return (
    <div className={cn('flex min-h-11 items-center gap-2', Icon && 'vedute-menu-item flex-row-reverse', className)} data-static={Icon ? '' : undefined} data-switch-row={Icon ? '' : undefined}>
      <span className="relative inline-flex shrink-0 items-center">
        <ShadcnSwitch
          {...props}
          key={locked ? 'locked' : 'switch'}
          id={controlId}
          className="vedute-switch"
          data-locked={locked || undefined}
          checked={locked ? false : checked}
          defaultChecked={locked ? undefined : defaultChecked}
          disabled={locked || disabled}
        />
        {locked && <Lock className="pointer-events-none absolute left-2 size-4 text-ink" aria-hidden="true" />}
      </span>
      {Icon
        // 選單列：沿用列本身（vedute-menu-item）的字級；shadcn Label 自帶 text-sm 會把字縮小
        ? <label htmlFor={controlId} className="min-w-0 flex-1 cursor-pointer">{label}</label>
        : <Label htmlFor={controlId} className="vedute-label type-switch-label text-ink">{label}</Label>}
      {Icon && <Icon className="size-4 shrink-0" aria-hidden="true" />}
    </div>
  )
}
