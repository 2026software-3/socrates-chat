import { useId, type ComponentProps } from 'react'
import { cn } from 'cn'
import { Lock, type LucideIcon } from 'lucide-react'
import { Label } from '@/components/ui/label'
import { Switch as ShadcnSwitch } from '@/components/ui/switch'

type SwitchProps = Omit<ComponentProps<typeof ShadcnSwitch>, 'size' | 'children' | 'asChild'> & {
  label: string
  locked?: boolean
  /** 設定列用：左到右依序是圖示、文字、開關（開關靠右）。 */
  icon?: LucideIcon
}

export function Switch({ id, label, locked, checked, defaultChecked, disabled, className, icon: Icon, ...props }: SwitchProps) {
  const generatedId = useId()
  const controlId = id ?? generatedId
  return (
    <div className={cn('flex min-h-11 items-center gap-2', Icon && 'flex-row-reverse gap-3', className)}>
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
      <Label htmlFor={controlId} className={cn('vedute-label type-switch-label text-ink', Icon && 'flex-1')}>{label}</Label>
      {Icon && <Icon className="size-4 shrink-0 text-ink-soft" aria-hidden="true" />}
    </div>
  )
}
