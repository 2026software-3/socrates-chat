import { useRef, type ReactNode } from 'react'
import { Link, useParams } from 'react-router'
import { Alert } from '@/components/vedute/alert'
import { Button } from '@/components/vedute/button'
import { Skeleton, SkeletonRegion } from '@/components/vedute/skeleton'
import { TeacherTreeContext } from '@/features/chat/tree-place'
import { treeLanguage, type ArgumentTreeView } from '@/features/chat/argument-tree'
import { ArgumentTreeExplorer } from '@/features/chat/argument-tree-explorer'
import { useArgumentTree } from '@/features/chat/use-argument-tree'
import { errorText, useI18n, useT } from '@/i18n'
import { isApiError } from '@/lib/api'
import type { ConversationDetail } from '@/lib/types'
import { useFetch } from '@/lib/use-fetch'

export function TeacherArgumentTreePage() {
  const { conversationId = '' } = useParams()
  return <SavedTree key={conversationId} conversationId={conversationId} />
}

function SavedTree({ conversationId }: { conversationId: string }) {
  const t = useT()
  const { data, loading, error, reload } = useFetch<ArgumentTreeView>(
    `/api/summaries/${encodeURIComponent(conversationId)}/argument-tree`,
  )
  if (loading) return <SkeletonRegion loadingLabel={t('common.loading')}><TreeSkeleton /></SkeletonRegion>
  if (error || !data) return <ErrorNotice error={error} onRetry={reload} />
  if (data.status !== 'ready' || !data.tree) {
    const title = data.status === 'pending' ? t('teacher.tree.pending')
      : data.status === 'failed' ? t('teacher.tree.failed') : t('teacher.tree.missing')
    return (
      <Notice title={title}>
        {data.status === 'pending' && <Button variant="quiet" onClick={reload}>{t('chat.treePage.check')}</Button>}
      </Notice>
    )
  }
  return (
    <div className="flex min-w-0 flex-col gap-4 wrap-anywhere">
      <h1 className="type-h2 text-ink">{data.tree.title}</h1>
      <p className="type-note text-ink-soft">{t('teacher.tree.about')}</p>
      <TeacherTreeContext value={true}>
        <ArgumentTreeExplorer tree={data.tree} labelLang={treeLanguage(data.prompt_version)} />
      </TeacherTreeContext>
    </div>
  )
}

/** 學生自己已結束對話的邏輯樹。 */
export function ArgumentTreePage() {
  const { id = '' } = useParams()
  const t = useT()
  const { lang } = useI18n()
  const { data, error, loading, reload } = useFetch<ConversationDetail>(`/api/conversations/${id}?language=${lang}`)

  // 路由參數換了但元件沒卸載時，useFetch 仍留著舊資料；id 不符就當作還沒載入
  const detail = data?.id === id ? data : undefined
  if (!detail && loading) {
    return (
      <SkeletonRegion loadingLabel={t('common.loading')} className="flex flex-col gap-4">
        <Skeleton className="h-8 w-3/5" />
        <TreeSkeleton />
      </SkeletonRegion>
    )
  }
  if (!detail && error?.status === 404) {
    return (
      <Alert kind="error">
        <p className="type-body">{t('chat.page.notFound')}</p>
        <Button asChild variant="link"><Link to="/conversations">{t('chat.page.back')}</Link></Button>
      </Alert>
    )
  }
  if (!detail) return <ErrorNotice error={error} onRetry={reload} />

  return (
    <div className="flex min-w-0 flex-col gap-4 wrap-anywhere">
      <header className="flex flex-col gap-1">
        <h1 className="type-h2 text-ink">{detail.title}</h1>
        <p className="type-note text-ink-soft">{t('chat.treePage.about')}</p>
      </header>
      <TreeContent key={detail.id} detail={detail} />
    </div>
  )
}

function TreeContent({ detail }: { detail: ConversationDetail }) {
  const region = useRef<HTMLDivElement>(null)
  // 按下後按鈕會消失，先把焦點移到內容區，鍵盤才不會回到頁首
  const keepFocus = (action: () => void) => () => {
    region.current?.focus()
    action()
  }
  return (
    <div ref={region} tabIndex={-1} className="flex min-w-0 flex-col gap-4 outline-none">
      <TreeState detail={detail} keepFocus={keepFocus} />
    </div>
  )
}

function TreeState({ detail, keepFocus }: { detail: ConversationDetail; keepFocus: (action: () => void) => () => void }) {
  const t = useT()
  const ended = detail.status === 'ended'
  const spoke = detail.messages.some((message) => message.role === 'student')
  const { state, check, retry } = useArgumentTree(detail.id, ended && spoke)
  const review = (
    <Button asChild variant="quiet"><Link to={`/conversations/${detail.id}`}>{t('chat.treePage.review')}</Link></Button>
  )

  const archived = <Notice title={t('chat.treePage.archivedTitle')} body={t('chat.treePage.archivedBody')}>{review}</Notice>

  if (!ended) return <Notice title={t('error.conversation_not_ended')}>{review}</Notice>
  if (!spoke) {
    return (
      <Notice title={t('chat.treePage.emptyTitle')} body={t('chat.treePage.emptyBody')}>
        <Button asChild variant="quiet"><Link to="/conversations">{t('chat.page.back')}</Link></Button>
      </Notice>
    )
  }
  switch (state.kind) {
    case 'loading':
      return <SkeletonRegion loadingLabel={t('common.loading')}><TreeSkeleton /></SkeletonRegion>
    case 'pending':
      return (
        <>
          <Notice title={t('chat.treePage.pendingTitle')} body={t('chat.treePage.pendingBody')} />
          <div aria-busy="true"><TreeSkeleton /></div>
        </>
      )
    case 'slow':
      return (
        <Notice title={t('chat.treePage.slowTitle')} body={t('chat.treePage.slowBody')}>
          <Button variant="quiet" onClick={keepFocus(check)}>{t('chat.treePage.check')}</Button>
        </Notice>
      )
    case 'failed':
      if (detail.classroom_archived) return archived
      return (
        <Notice kind="error" title={t('chat.treePage.failedTitle')} body={t('chat.treePage.failedBody')}>
          <Button variant="quiet" onClick={keepFocus(retry)}>{t('common.retry')}</Button>
        </Notice>
      )
    case 'error': {
      const code = isApiError(state.error) ? state.error.code : undefined
      if (code === 'ai_usage_exceeded') return <Notice title={t('chat.treePage.quotaTitle')} body={t('chat.treePage.quotaBody')}>{review}</Notice>
      if (code === 'classroom_archived') return archived
      // 訊息內容不會再變，重試也不會成功
      if (code === 'argument_tree_input_invalid') return <Notice title={errorText(t, state.error)}>{review}</Notice>
      return <ErrorNotice error={state.error} onRetry={keepFocus(check)} />
    }
    case 'ready':
      return <ArgumentTreeExplorer tree={state.tree} labelLang={treeLanguage(state.promptVersion)} />
  }
}

function Notice({ kind, title, body, children }: { kind?: 'error'; title: string; body?: string; children?: ReactNode }) {
  return (
    <Alert kind={kind} className="max-w-190">
      <p className="type-body">{title}</p>
      {body ? <p className="type-note">{body}</p> : null}
      {children ? <div className="mt-3">{children}</div> : null}
    </Alert>
  )
}

function ErrorNotice({ error, onRetry }: { error: unknown; onRetry: () => void }) {
  const t = useT()
  return (
    <Notice kind="error" title={errorText(t, error)} body={isApiError(error) && error.requestId ? t('common.requestId', { id: error.requestId }) : undefined}>
      <Button variant="quiet" onClick={onRetry}>{t('common.retry')}</Button>
    </Notice>
  )
}

function TreeSkeleton() {
  return (
    <div className="flex flex-col gap-3">
      <Skeleton className="h-16 w-full" />
      <Skeleton className="ml-6 h-16 w-4/5" />
      <Skeleton className="ml-6 h-16 w-4/5" />
      <Skeleton className="ml-12 h-16 w-3/5" />
    </div>
  )
}
