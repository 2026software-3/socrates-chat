import { useEffect, useRef, useState, type ComponentProps, type ReactElement } from 'react'
import { cn } from 'cn'
import { Button as ShadcnButton } from '@/components/ui/button'
import { useIconTooltip } from './icon-tooltip'

type ButtonProps = Omit<ComponentProps<typeof ShadcnButton>, 'asChild' | 'children' | 'disabled' | 'size' | 'type' | 'variant' | 'aria-label' | 'title'> & (
  /** 純圖示：`aria-label` 同時是滑鼠停留與鍵盤聚焦時顯示的提示，不要再加 `title`。 */
  | { variant: 'icon'; 'aria-label': string; title?: never }
  | { variant?: 'primary' | 'quiet' | 'ghost' | 'link' | 'destructive'; 'aria-label'?: string; title?: string }
) & (
  | { asChild: true; children: ReactElement; disabled?: never; type?: never }
  | { asChild?: false; children?: ComponentProps<'button'>['children']; disabled?: boolean; type?: ComponentProps<'button'>['type'] }
)

export function Button({ variant = 'primary', asChild, className, type = 'button', onClick, ...props }: ButtonProps) {
  const [pressed, setPressed] = useState(false)
  const releaseTimer = useRef<number | undefined>(undefined)

  useEffect(() => () => window.clearTimeout(releaseTimer.current), [])

  const handleClick: ComponentProps<'button'>['onClick'] = (event) => {
    const isPageControl = event.currentTarget.classList.contains('vedute-page')
    if (isPageControl ? Boolean(onClick) : variant === 'quiet' || variant === 'ghost') {
      window.clearTimeout(releaseTimer.current)
      setPressed(true)
      releaseTimer.current = window.setTimeout(() => setPressed(false), 150)
    }
    onClick?.(event)
  }

  const { handlers, tooltip } = useIconTooltip(variant === 'icon' ? props['aria-label'] : undefined, { ...props, onClick: handleClick })

  return (
    <>
      <ShadcnButton
        {...props}
        {...handlers}
        asChild={asChild}
        type={asChild ? undefined : type}
        variant="ghost"
        data-vedute-variant={variant}
        data-pressed={pressed ? '' : undefined}
        className={cn('vedute-button', className)}
      />
      {tooltip}
    </>
  )
}
