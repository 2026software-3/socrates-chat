import { useState } from 'react'
import { Link, useNavigate, useParams, useSearchParams } from 'react-router'
import { ArrowLeft, BookOpen, Calendar, CalendarClock, ExternalLink, Eye, Play, User } from 'lucide-react'
import { EmptyBlock, Page } from '@/components/page'
import { Alert } from '@/components/vedute/alert'
import { BookCover, BookCoverSkeleton } from '@/components/vedute/book-cover'
import { Button } from '@/components/vedute/button'
import { InfoHint } from '@/components/vedute/info-hint'
import { Meta } from '@/components/vedute/meta'
import { Skeleton, SkeletonRegion } from '@/components/vedute/skeleton'
import { StatusChip } from '@/components/vedute/status-chip'
import { safeBookUrl } from '@/features/books/book-validation'
import { recommendationCoverUrl } from '@/features/chat/recommendation-cover'
import { formatDate } from '@/lib/format'
import { errorText, useI18n, useT } from '@/i18n'
import { api } from '@/lib/api'
import type { Available, Conversation, StudentActivity, StudentBook } from '@/lib/types'
import { useFetch } from '@/lib/use-fetch'

function activityStatusInfo(activity: StudentActivity) {
  if (activity.completed) {
    return { tone: 'inactive' as const, labelKey: 'student.available.completed' as const, ended: true }
  }
  if (activity.status === 'closed') {
    return { tone: 'inactive' as const, labelKey: 'student.detail.statusClosed' as const, ended: true }
  }
  if (activity.status === 'draft') {
    return { tone: 'draft' as const, labelKey: 'student.detail.statusDraft' as const, ended: false }
  }
  return { tone: 'active' as const, labelKey: 'student.detail.statusOpen' as const, ended: false }
}

/**
 * 教室活動・活動詳細與題目詳情頁（S-04.8、F-41.17 R02）：
 * - 從教室活動進來時帶 `?activity=<id>`：依 DESIGN.md「教室活動・活動詳細」在白色內容區排版。
 * - 從個人練習題庫進來時（不帶 `activity`）：顯示題目標題、引導問題與開始討論按鈕。
 */
export function TopicDetailPage() {
  const t = useT()
  const { lang } = useI18n()
  const navigate = useNavigate()
  const { topicId = '' } = useParams()
  const [search] = useSearchParams()
  const activityId = search.get('activity')
  const { data, error, loading, reload } = useFetch<Available>(`/api/catalog?language=${lang}`)
  const topic = data?.topics.find((x) => x.id === topicId)
  const activity = activityId ? data?.activities.find((a) => a.id === activityId) : undefined
  const booksPath =
    activity && topic
      ? `/api/catalog/activities/${encodeURIComponent(activity.id)}/topics/${encodeURIComponent(topic.id)}/books`
      : null
  const books = useFetch<StudentBook[]>(booksPath)
  const [starting, setStarting] = useState(false)
  const [startError, setStartError] = useState<unknown>()

  async function start() {
    if (starting) return
    setStarting(true)
    setStartError(undefined)
    try {
      const created = await api.post<Conversation>(
        '/api/conversations',
        activityId ? { activity_id: activityId, topic_id: topicId } : { topic_id: topicId },
      )
      navigate(`/conversations/${created.id}`)
    } catch (e) {
      setStartError(e)
      setStarting(false)
    }
  }

  if (!data && loading) {
    return (
      <Page title={t('student.available.title')}>
        <SkeletonRegion loadingLabel={t('student.detail.loading')} className="max-w-3xl space-y-5">
          <Skeleton className="h-5 w-48" />
          <Skeleton className="h-24 w-full" />
          <Skeleton className="h-32 w-full" />
        </SkeletonRegion>
      </Page>
    )
  }

  if (!data) {
    return (
      <Page title={t('student.available.title')}>
        <Alert kind="error" className="flex flex-wrap items-center justify-between gap-3">
          <span>{errorText(t, error)}</span>
          <Button variant="quiet" onClick={reload}>
            {t('common.retry')}
          </Button>
        </Alert>
      </Page>
    )
  }

  if (!topic) {
    return (
      <Page
        title={t('student.available.title')}
        crumbs={[{ label: t('student.detail.back'), to: '/' }]}
      >
        <div className="max-w-3xl space-y-4">
          <Link to="/" className="type-body inline-flex min-h-11 items-center gap-1.5 text-ink-soft underline hover:text-chalk">
            <ArrowLeft className="size-4" aria-hidden="true" />
            {t('student.detail.back')}
          </Link>
          <EmptyBlock>{t('student.detail.notFound')}</EmptyBlock>
        </div>
      </Page>
    )
  }

  const questions = topic.guiding_questions ?? []
  const progress = activity?.topics.find((p) => p.topic_id === topicId)
  const existing = progress?.conversation_id
    ? {
        conversation_id: progress.conversation_id,
        ended: progress.conversation_status === 'ended',
      }
    : undefined
  const statusInfo = activity ? activityStatusInfo(activity) : null
  const isActivityClosed = statusInfo?.ended ?? false
  const publisherName = activity?.publisher_name?.trim()
  const publisherLabel = publisherName ? t('student.detail.publisher', { name: publisherName }) : null
  const showBooksSection = Boolean(activity) && (books.loading || Boolean(books.error) || (books.data?.length ?? 0) > 0)

  return (
    <Page
      title={topic.title}
      description={activity ? activity.title : undefined}
      crumbs={[
        { label: activity ? activity.classroom_name : t('student.detail.back'), to: '/' },
        ...(activity ? [{ label: activity.title }] : []),
      ]}
      actions={statusInfo ? <StatusChip tone={statusInfo.tone}>{t(statusInfo.labelKey)}</StatusChip> : undefined}
    >
      <div className="flex max-w-3xl flex-col gap-6">
        {/* 翻譯中狀態提示（題目或活動標題待翻譯） */}
        {(topic.title_pending || activity?.title_pending) && (
          <div>
            <InfoHint kind="warn" label={t('common.hint.warn')}>{t('admin.dimensions.translationPending')}</InfoHint>
          </div>
        )}

        {/* R02 活動 Meta 資訊列：教室名稱、發布人、發布時間、截止時間 */}
        {activity && (
          <div className="type-note flex flex-wrap items-center gap-x-5 gap-y-2 border-b border-ink-faint pb-4 text-ink-soft">
            <span>{activity.classroom_name}</span>
            {publisherLabel && (
              <span className="inline-flex items-center gap-1.5">
                <User className="size-3.5 shrink-0" strokeWidth={1.5} aria-hidden="true" />
                {publisherLabel}
              </span>
            )}
            {activity.opens_at && (
              <span className="inline-flex items-center gap-1.5">
                <Calendar className="size-3.5 shrink-0" strokeWidth={1.5} aria-hidden="true" />
                {t('student.detail.opensAt', { date: formatDate(activity.opens_at, lang) })}
              </span>
            )}
            {activity.closes_at && (
              <span className="inline-flex items-center gap-1.5">
                <CalendarClock className="size-3.5 shrink-0" strokeWidth={1.5} aria-hidden="true" />
                {t('student.detail.closesAt', { date: formatDate(activity.closes_at, lang) })}
              </span>
            )}
          </div>
        )}

        {/* 教師填寫的活動說明（DESIGN.md：不用底色大卡，直接在白色內容區排） */}
        {activity?.description && (
          <section aria-labelledby="activity-description-heading" className="space-y-2">
            <div className="flex flex-wrap items-baseline gap-2">
              <h2 id="activity-description-heading" className="type-h3 text-ink">
                {t('student.detail.activityDescription')}
              </h2>
              {activity.description_pending && <InfoHint kind="warn" label={t('common.hint.warn')}>{t('admin.dimensions.translationPending')}</InfoHint>}
            </div>
            <p className="type-body break-words whitespace-pre-line text-ink">{activity.description}</p>
          </section>
        )}

        {/* 本題引導問題 */}
        {questions.length > 0 && (
          <section
            aria-labelledby="topic-guiding-heading"
            className="space-y-3 border-t border-ink-faint pt-5"
          >
            <h2 id="topic-guiding-heading" className="type-h3 text-ink">
              {t('student.detail.guiding')}
            </h2>
            <ol className="type-body flex list-decimal flex-col gap-2.5 pl-5 text-ink">
              {questions.map((q, i) => (
                <li key={i} className="break-words whitespace-pre-line">
                  {q}
                  {topic.pending_questions?.includes(i) && <> <InfoHint kind="warn" label={t('common.hint.warn')}>{t('admin.dimensions.translationPending')}</InfoHint></>}
                </li>
              ))}
            </ol>
          </section>
        )}

        {/* 教師推薦書籍（僅教室活動且有推薦書目時顯示） */}
        {showBooksSection && (
          <section
            aria-labelledby="topic-books-heading"
            className="space-y-3 border-t border-ink-faint pt-5"
          >
            <h2 id="topic-books-heading" className="type-h3 flex items-center gap-2 text-ink">
              <BookOpen className="size-4.5 shrink-0 text-ink-soft" strokeWidth={1.5} aria-hidden="true" />
              {t('student.detail.books')}
            </h2>

            {books.loading && !books.data ? (
              <SkeletonRegion loadingLabel={t('student.detail.booksLoading')} className="flex items-center gap-3.5">
                <BookCoverSkeleton size="sm" />
                <div className="min-w-0 flex-1 space-y-2">
                  <Skeleton className="h-5 w-1/2" />
                  <Skeleton className="h-4 w-4/5" />
                </div>
              </SkeletonRegion>
            ) : books.error && !books.data ? (
              <Alert kind="error" className="flex flex-wrap items-center justify-between gap-3">
                <span>{errorText(t, books.error)}</span>
                <Button variant="quiet" onClick={books.reload}>
                  {t('common.retry')}
                </Button>
              </Alert>
            ) : (
              <ul className="space-y-5">
                {(books.data ?? []).map((book) => {
                  const href = safeBookUrl(book.source_url)
                  return (
                    // 書封與「書名＋作者」這一組垂直置中，其餘說明從下一列開始並對齊書名
                    <li key={book.id} className="grid grid-cols-[auto_minmax(0,1fr)] items-center gap-x-3.5 gap-y-2 wrap-break-word">
                      <BookCover size="sm" src={recommendationCoverUrl({ isbn: book.isbn, external_sources: [] })} />
                      <div className="space-y-0.5">
                        <h3 className="type-body-strong text-ink">{book.title}</h3>
                        {(book.authors || book.isbn) && (
                          <div className="flex flex-wrap gap-x-4">
                            {book.authors && <Meta icon={User} variant="bibliographic" value={book.authors} />}
                            {book.isbn && (
                              <span className="type-note text-ink-soft">{t('student.detail.bookIsbn', { isbn: book.isbn })}</span>
                            )}
                          </div>
                        )}
                      </div>
                      {(book.description || book.recommendation_note || href) && (
                        <div className="col-start-2 space-y-1">
                          {book.description && (
                            <p className="type-note whitespace-pre-line text-ink-soft">{book.description}</p>
                          )}
                          {book.recommendation_note && (
                            <p className="type-note whitespace-pre-line text-ink">
                              {t('student.detail.bookNote', { note: book.recommendation_note })}
                            </p>
                          )}
                          {href && (
                            <Button variant="link" className="-ml-4" asChild>
                              <a href={href} target="_blank" rel="noreferrer">
                                {t('student.detail.bookSource')}
                                <ExternalLink aria-hidden="true" />
                              </a>
                            </Button>
                          )}
                        </div>
                      )}
                    </li>
                  )
                })}
              </ul>
            )}
          </section>
        )}

        {startError ? <Alert kind="error">{errorText(t, startError)}</Alert> : null}

        {/* 動作列：桌機「返回活動列表」（Quiet）在左、主要動作靠右；手機主要動作在上、滿寬 */}
        <div className="flex flex-col-reverse gap-3 border-t border-ink-faint pt-4 md:flex-row md:items-center md:justify-end">
          <Button variant="quiet" className="w-full md:w-auto" asChild>
            <Link to="/">
              <ArrowLeft aria-hidden="true" />
              {activity ? t('student.detail.backToActivities') : t('student.detail.back')}
            </Link>
          </Button>

          {existing ? (
            <Button
              variant={existing.ended || isActivityClosed ? 'quiet' : 'primary'}
              className="w-full md:w-auto"
              onClick={() => navigate(`/conversations/${existing.conversation_id}`)}
              aria-label={t(
                existing.ended || isActivityClosed
                  ? 'student.available.viewSummaryNamed'
                  : 'student.available.continueNamed',
                { title: topic.title },
              )}
            >
              <Eye aria-hidden="true" />
              {t(
                isActivityClosed
                  ? 'student.detail.viewMyConversation'
                  : existing.ended
                    ? 'chat.list.viewSummary'
                    : 'student.available.continue',
              )}
            </Button>
          ) : !isActivityClosed ? (
            <Button className="w-full md:w-auto" onClick={() => void start()} disabled={starting}>
              {starting ? t('student.available.starting') : t('student.available.start')}
              <Play aria-hidden="true" />
            </Button>
          ) : null}
        </div>
      </div>
    </Page>
  )
}
