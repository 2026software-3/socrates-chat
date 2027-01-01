import { LocalScoringLayout } from './local-scoring-panel'
import { Link, useParams } from 'react-router'
import { Alert } from '@/components/vedute/alert'
import { Button } from '@/components/vedute/button'
import { Skeleton, SkeletonRegion } from '@/components/vedute/skeleton'
import { ConversationView, type SummaryTiming } from '@/features/chat/conversation-view'
import { errorText, useI18n, useT } from '@/i18n'
import { isApiError } from '@/lib/api'
import type { ConversationDetail } from '@/lib/types'
import { useFetch } from '@/lib/use-fetch'

export function ConversationPage(timing: SummaryTiming) {
  const { id = '' } = useParams()
  const t = useT()
  const { lang } = useI18n()
  // 同一場對話切語言時保留目前的對話串，避免重新掛載中斷串流。
  const { data, error, loading, reload } = useFetch<ConversationDetail>(`/api/conversations/${id}?language=${lang}`, { dataKey: id })

  if (data && data.id === id) return <LocalScoringLayout key={data.id} conversationId={data.id}><ConversationView detail={data} {...timing} /></LocalScoringLayout>
  if (loading) {
    return (
      <SkeletonRegion loadingLabel={t('common.loading')} className="mx-3 flex min-h-0 flex-1 flex-col gap-3 py-3 md:mx-5 lg:mx-9 lg:py-7">
        <Skeleton className="h-6 w-1/3" />
        <div className="flex min-h-40 flex-1 flex-col gap-3 border border-paper-deep bg-surface p-3.5 lg:border-ink-faint lg:p-6">
          <Skeleton className="h-6 w-3/5" />
          <Skeleton className="ml-auto h-6 w-2/5" />
          <Skeleton className="h-6 w-3/5" />
        </div>
        <Skeleton className="h-11 w-full" />
      </SkeletonRegion>
    )
  }
  if (error?.status === 404) {
    return (
      <Alert kind="error" className="mx-3 my-3 md:mx-5 lg:mx-9">
        <p className="type-body">{t('chat.page.notFound')}</p>
        <Button asChild variant="link">
          <Link to="/conversations">{t('chat.page.back')}</Link>
        </Button>
      </Alert>
    )
  }
  return (
    <Alert kind="error" className="mx-3 my-3 md:mx-5 lg:mx-9">
      <p className="type-body">{errorText(t, error)}</p>
      {isApiError(error) && error.requestId ? (
        <p className="type-note">{t('common.requestId', { id: error.requestId })}</p>
      ) : null}
      <Button variant="quiet" onClick={reload}>{t('common.retry')}</Button>
    </Alert>
  )
}
