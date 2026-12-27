import { Alert } from '@/components/vedute/alert'
import { Button } from '@/components/vedute/button'
import { errorText, useI18n } from '@/i18n'
import type { ApiError } from '@/lib/api'

export function LoadError({ error, loading, onRetry }: { error: ApiError; loading: boolean; onRetry: () => void }) {
  const { t } = useI18n()
  return (
    <Alert kind="error">
      <span>{errorText(t, error)}</span>
      {error.requestId && <span>{t('common.requestId', { id: error.requestId })}</span>}
      <Button variant="link" onClick={onRetry} disabled={loading}>{t('common.retry')}</Button>
    </Alert>
  )
}
