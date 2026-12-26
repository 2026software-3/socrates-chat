import { useEffect, useState } from 'react'
import { Link, useMatch, useNavigate, useParams, useSearchParams } from 'react-router'
import { ArrowLeft, BookOpen, Calendar, CalendarClock, CircleCheck, Clock, ExternalLink, Eye, Lock, Play, User } from 'lucide-react'
import { EmptyBlock, Page } from '@/components/page'
import { Alert } from '@/components/vedute/alert'
import { BookCover, BookCoverSkeleton } from '@/components/vedute/book-cover'
import { Button } from '@/components/vedute/button'
import { InfoHint } from '@/components/vedute/info-hint'
import { Meta } from '@/components/vedute/meta'
import { Skeleton, SkeletonRegion } from '@/components/vedute/skeleton'
import { safeBookUrl } from '@/features/books/book-validation'
import { recommendationCoverUrl } from '@/features/chat/recommendation-cover'
import { formatDate } from '@/lib/format'
import { errorText, useI18n, useT } from '@/i18n'
import type { Available, StudentActivity, StudentBook } from '@/lib/types'
import { useFetch } from '@/lib/use-fetch'
import { studentActivityStatus, type StudentActivityStatus } from './activity-availability'
import { useTopicStart } from './use-topic-start'

const MAX_TIMEOUT_MS = 2_147_483_647

const STATUS_CHIP_CLASS = {
  active: 'border-aerugo bg-aerugo-wash text-aerugo',
  draft: 'border-ochra bg-ochra-wash text-ochra',
  inactive: 'border-ink-faint bg-transparent text-ink-soft',
} as const

function activityStatusInfo(activity: StudentActivity, status: StudentActivityStatus) {
  if (activity.completed) {
    return { tone: 'inactive' as const, labelKey: 'student.available.completed' as const, icon: CircleCheck, ended: true }
  }
  if (status === 'ended') {
    return { tone: 'inactive' as const, labelKey: 'student.detail.statusClosed' as const, icon: CircleCheck, ended: true }
  }
  if (status === 'upcoming') {
    return { tone: 'draft' as const, labelKey: 'student.activities.upcoming' as const, icon: Lock, ended: false }
  }
  return { tone: 'active' as const, labelKey: 'student.detail.statusOpen' as const, icon: Clock, ended: false }
}

/**
 * 教室活動・活動詳細與題目詳情頁（S-04.8、F-41.17.1 R02）：
 * - 從教室活動進來時帶 `?activity=<id>`：頁首為活動名稱，內容區不使用底色大卡，
 *   依序呈現「教室活動 › 活動詳細」路徑、狀態標籤＋「討論題目」、題目大字（22/18）、圖示資訊、細線、
 *   活動說明／引導問題／教師推薦書籍與動作列。
 * - 從個人練習題庫進來時（`/practice/:topicId`，不帶 `activity`）：顯示題目標題、引導問題與開始練習按鈕。
 */
export function TopicDetailPage() {
  const t = useT()
  const { lang } = useI18n()
  const navigate = useNavigate()
  const { topicId = '' } = useParams()
  const [search] = useSearchParams()
  const fromPractice = useMatch('/practice/:topicId') !== null
  const activityId = fromPractice ? null : search.get('activity')
  const query = search.get('q')
  const { data, error, loading, reload } = useFetch<Available>(`/api/catalog?language=${lang}`)
  const topic = data?.topics.find((x) => x.id === topicId)
  const activity = activityId ? data?.activities.find((a) => a.id === activityId) : undefined
  const booksPath =
    activity && topic
      ? `/api/catalog/activities/${encodeURIComponent(activity.id)}/topics/${encodeURIComponent(topic.id)}/books`
      : null
  const books = useFetch<StudentBook[]>(booksPath)
  const [now, setNow] = useState(Date.now)
  const { startingId, error: startError, start } = useTopicStart(() => setNow(Date.now()))
  const starting = startingId !== undefined
  const progress = activity?.topics.find((p) => p.topic_id === topicId)
  const activityStatus = activity ? studentActivityStatus(activity, now) : undefined
  const transitionAt = activityStatus === 'upcoming' ? activity?.opens_at : activityStatus === 'open' ? activity?.closes_at : null

  useEffect(() => {
    if (!transitionAt) return
    const boundary = Date.parse(transitionAt)
    if (!Number.isFinite(boundary)) return
    const refreshClock = () => setNow(Date.now())
    // 以實際排程時的時間計算，涵蓋 Catalog 已載入但頁面時間尚未更新的情況。
    const remaining = boundary - Math.max(now, Date.now())
    const timer = window.setTimeout(refreshClock, Math.min(Math.max(0, remaining), MAX_TIMEOUT_MS))
    window.addEventListener('focus', refreshClock)
    document.addEventListener('visibilitychange', refreshClock)
    return () => {
      window.clearTimeout(timer)
      window.removeEventListener('focus', refreshClock)
      document.removeEventListener('visibilitychange', refreshClock)
    }
  }, [transitionAt, now])

  function startDiscussion() {
    if (activity) {
      // 背景分頁的計時器可能延後，送出前再確認一次活動仍在開放時間內
      const currentTime = Date.now()
      if (studentActivityStatus(activity, currentTime) !== 'open') {
        setNow(currentTime)
        return
      }
    }
    void start(topicId, activityId)
  }

  const sectionTitle = t(activityId ? 'student.available.activities' : 'student.available.topics')
  const back = activity
    ? { to: `/classrooms/${encodeURIComponent(activity.classroom_id)}/activities`, label: t('student.detail.backToActivities') }
    : fromPractice
      ? { to: query ? `/practice?${new URLSearchParams({ q: query })}` : '/practice', label: t('student.practice.back') }
      : { to: '/', label: t('student.detail.back') }

  if (!data && loading) {
    return (
      <Page title={sectionTitle}>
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
      <Page title={sectionTitle}>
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
        title={sectionTitle}
        crumbs={[{ label: fromPractice ? sectionTitle : back.label, to: back.to }]}
      >
        <div className="max-w-3xl space-y-4">
          <Link to={back.to} className="type-body inline-flex min-h-11 items-center gap-1.5 text-ink-soft underline hover:text-chalk">
            <ArrowLeft className="size-4" aria-hidden="true" />
            {back.label}
          </Link>
          <EmptyBlock>{t('student.detail.notFound')}</EmptyBlock>
        </div>
      </Page>
    )
  }

  const questions = topic.guiding_questions ?? []
  const existing = progress?.conversation_id
    ? {
        conversation_id: progress.conversation_id,
        ended: progress.conversation_status === 'ended',
      }
    : undefined
  const statusInfo = activity && activityStatus ? activityStatusInfo(activity, activityStatus) : null
  const StatusIcon = statusInfo?.icon
  const isActivityClosed = statusInfo?.ended ?? false
  const isLocked = activityId !== null && (!progress || activityStatus === 'upcoming' || activityStatus === 'hidden')
  const publisherName = activity?.publisher_name?.trim()
  const publisherLabel = publisherName ? t('student.detail.publisher', { name: publisherName }) : null
  const showBooksSection = Boolean(activity) && (books.loading || Boolean(books.error) || (books.data?.length ?? 0) > 0)

  return (
    <Page
      title={activity ? activity.title : topic.title}
      crumbs={
        activity
          ? [{ label: t('student.available.activities'), to: back.to }, { label: t('student.detail.breadcrumb') }]
          : [{ label: fromPractice ? sectionTitle : back.label, to: back.to }]
      }
    >
      <div className="flex max-w-3xl flex-col gap-6">
        {/* R02 內容區頂部路徑：「教室活動 › 活動詳細」 */}
        {activity && (
          <nav aria-label={t('student.detail.breadcrumb')} className="type-note flex flex-wrap items-center gap-1.5 text-ink-soft">
            <Link to={back.to} className="inline-flex min-h-11 items-center text-ink-soft underline-offset-4 hover:text-chalk hover:underline">
              {t('student.available.activities')}
            </Link>
            <span aria-hidden="true">›</span>
            <span aria-current="page" className="text-ink">{t('student.detail.breadcrumb')}</span>
          </nav>
        )}

        {/* R02 狀態標籤＋「討論題目」→ 題目大字（桌機 22，手機 18） */}
        <div className="space-y-2">
          {(statusInfo || activity) && (
            <div className="flex flex-wrap items-center gap-2.5">
              {statusInfo && StatusIcon && (
                <span className={`vedute-status-chip inline-flex items-center gap-1.5 border ${STATUS_CHIP_CLASS[statusInfo.tone]}`}>
                  <StatusIcon className="size-3.5 shrink-0" strokeWidth={1.75} aria-hidden="true" />
                  {t(statusInfo.labelKey)}
                </span>
              )}
              <span className="type-note text-ink-soft">{t('student.detail.discussionTopic')}</span>
              {(topic.title_pending || activity?.title_pending) && (
                <InfoHint kind="warn" label={t('common.hint.warn')}>{t('admin.dimensions.translationPending')}</InfoHint>
              )}
            </div>
          )}

          {!activity && topic.title_pending && (
            <div>
              <InfoHint kind="warn" label={t('common.hint.warn')}>{t('admin.dimensions.translationPending')}</InfoHint>
            </div>
          )}

          {activity && (
            <h2 className="type-h3 md:type-h2 wrap-anywhere text-ink">{topic.title}</h2>
          )}
        </div>

        {/* R02 圖示資訊列（發布、截止，若有發布人亦顯示）＋細線 */}
        {activity && (
          <div className="type-note flex flex-wrap items-center gap-x-5 gap-y-2 border-b border-ink-faint pb-4 text-ink-soft">
            <span>{activity.classroom_name}</span>
            {publisherLabel && (
              <Meta icon={User} variant="bibliographic" value={publisherLabel} />
            )}
            {activity.opens_at && (
              <Meta icon={Calendar} variant="bibliographic" value={t('student.detail.opensAt', { date: formatDate(activity.opens_at, lang) })} />
            )}
            {activity.closes_at && (
              <Meta icon={CalendarClock} variant="bibliographic" value={t('student.detail.closesAt', { date: formatDate(activity.closes_at, lang) })} />
            )}
          </div>
        )}

        {/* 教師填寫的活動說明（DESIGN.md：不用底色大卡，直接在內容區排） */}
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

        {/* 截止前先保留空的通知區，停在頁面上跨過截止時間時螢幕閱讀器才會報讀 */}
        {progress && !existing && (
          <Alert className={isActivityClosed ? 'border-ink-faint bg-paper p-3' : 'sr-only'}>
            {isActivityClosed && (
              <span className="flex items-center gap-2">
                <Lock className="size-4 shrink-0" strokeWidth={1.5} aria-hidden="true" />
                {t('student.activities.deadlinePassed')}
              </span>
            )}
          </Alert>
        )}

        {/* 動作列：桌機「返回活動列表」（Quiet）＋主要動作靠右；手機主要動作在上、滿寬 */}
        <div className="flex flex-col-reverse gap-3 border-t border-ink-faint pt-4 md:flex-row md:items-center md:justify-end">
          <Button variant="quiet" className="w-full md:w-auto" asChild>
            <Link to={back.to}>
              <ArrowLeft aria-hidden="true" />
              {back.label}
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
          ) : isLocked ? (
            <Button variant="quiet" className="w-full md:w-auto" disabled>
              <Lock aria-hidden="true" />
              {t(activityStatus === 'upcoming' ? 'student.activities.upcoming' : 'student.classrooms.unavailable')}
            </Button>
          ) : !isActivityClosed ? (
            <Button className="w-full md:w-auto" onClick={startDiscussion} disabled={starting}>
              {t(starting ? 'student.available.starting' : fromPractice ? 'student.available.startPractice' : 'student.available.start')}
              <Play aria-hidden="true" />
            </Button>
          ) : null}
        </div>
      </div>
    </Page>
  )
}
