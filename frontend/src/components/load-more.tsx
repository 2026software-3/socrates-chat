import { ErrorBlock } from '@/components/page'
import { Button } from '@/components/ui/button'
import { useT } from '@/i18n'
import type { ApiError } from '@/lib/api'

export function LoadMore({
  hasMore,
  loading,
  error,
  onLoadMore,
}: {
  hasMore: boolean
  loading: boolean
  error?: ApiError
  onLoadMore: () => void
}) {
  const t = useT()
  if (error) return <ErrorBlock error={error} onRetry={onLoadMore} />
  if (!hasMore) return null
  return (
    <div>
      <Button type="button" variant="outline" disabled={loading} onClick={onLoadMore}>
        {loading ? t('common.loadingMore') : t('common.loadMore')}
      </Button>
    </div>
  )
}
