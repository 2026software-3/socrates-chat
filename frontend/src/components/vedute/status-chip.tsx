import type { LucideIcon } from 'lucide-react'
import { cn } from 'cn'
import { Badge } from '@/components/ui/badge'

const tones = {
  active: 'border-aerugo bg-aerugo-wash text-aerugo',
  draft: 'border-ochra bg-ochra-wash text-ochra',
  inactive: 'border-ink-faint bg-transparent text-ink-soft',
}

export function StatusChip({
  tone,
  icon: Icon,
  children,
}: {
  tone: keyof typeof tones
  icon?: LucideIcon
  children: string
}) {
  return (
    <Badge variant="outline" className={cn('vedute-status-chip', Icon && 'inline-flex items-center gap-1.5', tones[tone])}>
      {Icon && <Icon className="size-3.5 shrink-0" strokeWidth={1.75} aria-hidden="true" />}
      {children}
    </Badge>
  )
}
