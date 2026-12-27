import type { ReactNode } from 'react'
import { Alert } from '@/components/vedute/alert'
import { Button } from '@/components/vedute/button'
import { EditionRowSkeleton } from '@/components/vedute/edition-row'
import { SkeletonRegion } from '@/components/vedute/skeleton'
import { WorkRowSkeleton } from '@/components/vedute/work-row'
import { errorText, useT } from '@/i18n'

export function LoadingBlock({ catalog = false }: { catalog?: boolean }) {
  const t = useT()
  const Row = catalog ? WorkRowSkeleton : EditionRowSkeleton
  return (
    <SkeletonRegion loadingLabel={t('common.loading')} className="space-y-3">
      <Row />
      <Row />
    </SkeletonRegion>
  )
}

export function ErrorBlock({ error, onRetry }: { error: unknown; onRetry?: () => void }) {
  const t = useT()
  return (
    <Alert kind="error">
      {errorText(t, error)}
      {onRetry && (
        <Button variant="link" onClick={onRetry}>
          {t('common.retry')}
        </Button>
      )}
    </Alert>
  )
}

export function EmptyBlock({ children }: { children: ReactNode }) {
  return (
    <p role="status" className="type-body border border-dashed border-ink-faint p-5 text-center text-ink-soft">
      {children}
    </p>
  )
}
