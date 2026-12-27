import type { ComponentProps } from 'react'
import { cn } from 'cn'
import {
  Tabs as ShadcnTabs,
  TabsContent as ShadcnTabsContent,
  TabsList as ShadcnTabsList,
  TabsTrigger as ShadcnTabsTrigger,
} from '@/components/ui/tabs'

export function Tabs(props: Omit<ComponentProps<typeof ShadcnTabs>, 'orientation' | 'asChild'>) {
  return <ShadcnTabs {...props} />
}

export function TabsList({ className, ...props }: Omit<ComponentProps<typeof ShadcnTabsList>, 'variant' | 'asChild'>) {
  return <ShadcnTabsList {...props} variant="line" className={cn('vedute-tabs-list', className)} />
}

/** A row too narrow for its tabs scrolls; the chosen tab comes fully into view. Arrow keys already do this by moving focus. */
export function TabsTrigger({ className, onClick, ...props }: Omit<ComponentProps<typeof ShadcnTabsTrigger>, 'asChild'>) {
  return (
    <ShadcnTabsTrigger {...props} className={cn('vedute-tab', className)}
      onClick={(event) => {
        event.currentTarget.scrollIntoView({ block: 'nearest', inline: 'nearest' })
        onClick?.(event)
      }} />
  )
}

export function TabsContent({ className, ...props }: Omit<ComponentProps<typeof ShadcnTabsContent>, 'asChild'>) {
  return <ShadcnTabsContent {...props} className={cn('vedute-tab-content', className)} />
}
