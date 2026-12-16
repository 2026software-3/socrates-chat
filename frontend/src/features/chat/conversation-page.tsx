import { Link, useParams } from 'react-router'
import { ErrorBlock, LoadingBlock } from '@/components/page'
import { Button } from '@/components/ui/button'
import { ConversationView, type SummaryTiming } from '@/features/chat/conversation-view'
import { useI18n, useT } from '@/i18n'
import type { ConversationDetail } from '@/lib/types'
import { useFetch } from '@/lib/use-fetch'

export function ConversationPage(timing: SummaryTiming) {
  const { id = '' } = useParams()
  return <ConversationLoader key={id} id={id} {...timing} />
}

function ConversationLoader({ id, ...timing }: SummaryTiming & { id: string }) {
  const t = useT()
  const { lang } = useI18n()
  const { data, error, loading, reload } = useFetch<ConversationDetail>(`/api/conversations/${id}?language=${lang}`)

  if (data) return <ConversationView detail={data} {...timing} />
  if (loading) return <LoadingBlock />
  if (error?.status === 404) {
    return (
      <div role="alert" className="space-y-3 rounded-md border border-dashed p-6 text-center">
        <p>{t('chat.page.notFound')}</p>
        <Button asChild variant="outline">
          <Link to="/conversations">{t('chat.page.back')}</Link>
        </Button>
      </div>
    )
  }
  return <ErrorBlock error={error} onRetry={reload} />
}
