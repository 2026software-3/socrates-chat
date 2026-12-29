import { useId, useMemo } from 'react'
import { BookOpen, Calendar, CircleAlert, FileText, Languages, User } from 'lucide-react'
import { useAuth } from '@/auth/auth-context'
import { Alert } from '@/components/vedute/alert'
import { BookCover, BookCoverSkeleton } from '@/components/vedute/book-cover'
import { Button } from '@/components/vedute/button'
import { Meta } from '@/components/vedute/meta'
import { Skeleton, SkeletonRegion } from '@/components/vedute/skeleton'
import { StatusChip } from '@/components/vedute/status-chip'
import { InfoHint } from '@/components/vedute/info-hint'
import { useRecommendations, type RecommendationTiming } from '@/features/chat/use-recommendations'
import { recommendationCoverUrl } from '@/features/chat/recommendation-cover'
import { useOnDeviceTranslation, type OnDeviceTranslations } from '@/lib/use-on-device-translation'
import { errorText, useI18n } from '@/i18n'
import { isApiError } from '@/lib/api'
import type { BookRecommendation, RecommendationReference } from '@/lib/types'

type Props = { conversationId: string; sourceLanguage?: string; translations?: OnDeviceTranslations } & RecommendationTiming
const bookGrid = 'grid grid-cols-1 gap-4 @2xl:grid-cols-2'

export function RecommendationsPanel(props: Props) {
  const auth = useAuth()
  if (auth.status !== 'authed' || !auth.me.roles.student || auth.me.roles.teacher || auth.me.is_admin) return null
  return <StudentRecommendations key={props.conversationId} {...props} />
}

// S-06.3：理由和思考題也要保留版本書名。先匹配長書名，避免只保護共同的前綴。
function prepareTranslation(books: BookRecommendation[]) {
  const titles = new Set(books.flatMap(book => book.editions.map(edition => edition.title)).filter(Boolean))
  const alternatives = [...titles].sort((a, b) => b.length - a.length).map(title => {
    // 拉丁書名只匹配完整單字，例如 It 不應切開 Italy。中文書名可緊鄰其他漢字。
    const start = /^[\p{Script=Latin}\d]/u.test(title) ? '(?<![\\p{Script=Latin}\\d])' : ''
    const end = /[\p{Script=Latin}\d]$/u.test(title) ? '(?![\\p{Script=Latin}\\d])' : ''
    return start + title.replace(/[.*+?^$()|[\]\\{}]/g, '\\$&') + end
  })
  const pattern = new RegExp('(' + ['\\[(?:EMAIL|PHONE|NATIONAL_ID|STUDENT_ID)\\]', ...alternatives].join('|') + ')', 'u')
  const texts: string[] = []
  const fields = books.flatMap(({ reason, question }) => [reason, question]).map(field => {
    const parts = field.split(pattern)
    return parts.map((part, index) => {
      if (index % 2 === 1 || !/\p{L}/u.test(part)) return part
      return texts.push(part) - 1
    })
  })
  return {
    texts,
    restore: (translated: string[]) => fields.map(parts =>
      parts.map(part => typeof part === 'number' ? translated[part] : part).join('')),
  }
}

function StudentRecommendations({ conversationId, sourceLanguage, translations, ...timing }: Props) {
  const { t, lang } = useI18n()
  const titleId = useId()
  const referenceId = useId()
  const { state, check, request, retrying, retryError, coolingDown } = useRecommendations(conversationId, timing)
  const error = state.error ?? (isApiError(retryError) && [401, 403, 404].includes(retryError.status) ? retryError : undefined)
  const data = error ? undefined : state.data
  const failed = data?.status === 'failed' || data?.status === 'interrupted'
  const showBooks = !state.timedOut && data?.status === 'ready' && data.recommendations.length > 0
  const books = showBooks ? data.recommendations : undefined
  const prepared = useMemo(() => books && prepareTranslation(books), [books])
  const translated = useOnDeviceTranslation(sourceLanguage, lang, prepared?.texts, translations)
  const texts = translated && prepared?.restore(translated)
  return (
    <section aria-labelledby={titleId} className="@container min-w-0 space-y-6">
      <div className="flex items-center gap-2">
        <h2 id={titleId} className="type-body-strong text-ink">
          {t('chat.recommendations.title')}
        </h2>
        {showBooks && <InfoHint label={t('common.hint.about', { topic: t('chat.recommendations.title') })}>{t('chat.recommendations.purpose')}</InfoHint>}
      </div>
      <div aria-live="polite" className="space-y-4">
        {error !== undefined ? (
          <Alert kind="error" className="space-y-2">
            <p className="type-body-strong flex items-center gap-2">
              <CircleAlert aria-hidden className="size-4 shrink-0" />
              {t('chat.recommendations.readFailed')}
            </p>
            <p>{errorText(t, error)}</p>
            {isApiError(error) && error.requestId ? <p>{t('common.requestId', { id: error.requestId })}</p> : null}
            <Button onClick={check}>{t('chat.recommendations.check')}</Button>
          </Alert>
        ) : state.timedOut ? (
          <Alert>
            <p>{t('chat.recommendations.slow')}</p>
            <Button variant="quiet" onClick={check}>{t('chat.recommendations.check')}</Button>
          </Alert>
        ) : data?.status === 'not_started' ? (
          <div className="space-y-3">
            <p className="type-body">{t('chat.recommendations.intro')}</p>
            <Button disabled={retrying} onClick={() => void request()}>{t('chat.recommendations.generate')}</Button>
            {retryError ? <Alert kind="error">{errorText(t, retryError)}</Alert> : null}
          </div>
        ) : data?.status === 'unavailable' ? (
          <p className="type-note text-ink-soft">{t('chat.recommendations.unavailable')}</p>
        ) : !data || data.status === 'pending' || data.status === 'waiting_for_summary' ? (
          <SkeletonRegion loadingLabel={t('chat.recommendations.pending')} className={bookGrid}>
            {[0, 1].map((card) => (
              <div key={card} className="min-w-0 space-y-3 border border-ink-faint bg-surface p-4">
                <div className="flex items-start gap-3.5">
                  <BookCoverSkeleton size="md" />
                  <div className="min-w-0 flex-1 space-y-2">
                    <Skeleton className="h-5 w-4/5" />
                    <Skeleton className="h-4 w-3/5" />
                  </div>
                </div>
                <Skeleton className="h-4 w-3/5" />
              </div>
            ))}
          </SkeletonRegion>
        ) : (
          <>
            {data.error_code === 'book_source_unavailable' && !failed ? <Alert><p>{t('chat.recommendations.sourceUnavailable')}</p></Alert> : null}
            {data.status === 'no_results' && (
              <div role="status" className="space-y-2 border border-ink-faint bg-surface p-4">
                <p className="type-body-strong flex items-center gap-2 text-ink">
                  <BookOpen aria-hidden className="size-4 shrink-0" />
                  {t('chat.recommendations.empty')}
                </p>
                <p className="type-note text-ink-soft">{t('chat.recommendations.emptyNote')}</p>
              </div>
            )}
            {failed ? (
              <Alert kind="error" className="space-y-2">
                <p>{t(data.status === 'interrupted' ? 'chat.recommendations.interrupted' : data.error_code === 'book_source_unavailable' ? 'chat.recommendations.sourceUnavailable' : 'chat.recommendations.failed')}</p>
                {retryError ? <><p>{errorText(t, retryError)}</p>{isApiError(retryError) && retryError.requestId ? <p>{t('common.requestId', { id: retryError.requestId })}</p> : null}</> : null}
                {data.can_retry ? <Button variant="quiet" disabled={retrying || coolingDown} onClick={() => void request()}>{t(retrying ? 'chat.recommendations.retrying' : 'chat.recommendations.retry')}</Button> : null}
                {data.can_retry && coolingDown && !(isApiError(retryError) && retryError.code === 'recommendation_retry_cooldown') ? <p className="type-note">{t('chat.recommendations.cooldown')}</p> : null}
              </Alert>
            ) : null}
            {showBooks && (
              <>
                <ul role="list" aria-labelledby={titleId} className={bookGrid}>
                  {data.recommendations.map((book, index) => (
                    <li key={book.work_id ?? index} className="flex min-w-0 flex-col">
                      <RecommendationBook book={texts ? { ...book, reason: texts[2 * index]!, question: texts[2 * index + 1]! } : book} />
                    </li>
                  ))}
                </ul>
              </>
            )}
          </>
        )}
        {data?.status === 'pending' && !state.timedOut ? <p className="type-note text-ink-soft">{t('chat.recommendations.background')}</p> : null}
        {data?.teacher_reference_list.length ? (
          <section aria-labelledby={referenceId} className="space-y-3 border-t border-ink-faint pt-4">
            <div className="flex items-center gap-2">
              <h3 id={referenceId} className="type-h3">{t('chat.recommendations.references')}</h3>
              <InfoHint label={t('common.hint.about', { topic: t('chat.recommendations.references') })}>{t('chat.recommendations.referenceNote')}</InfoHint>
            </div>
            <div className={bookGrid}>
              {data.teacher_reference_list.map((book, index) => <RecommendationBook key={book.work_id ?? index} book={book} />)}
            </div>
          </section>
        ) : null}
      </div>
    </section>
  )
}

function safeSourceUrl(value: string | null): string | undefined {
  if (!value) return undefined
  try {
    const url = new URL(value)
    return (url.protocol === 'https:' || url.protocol === 'http:') && url.hostname && !url.username && !url.password ? value : undefined
  } catch { return undefined }
}

/** Catalogs store language codes; show an unrecognized value as it is. */
function languageName(lang: string, code: string | null) {
  try {
    return code && new Intl.DisplayNames([lang], { type: 'language' }).of(code)
  } catch {
    return code
  }
}

export function RecommendationBook({ book }: { book: RecommendationReference | BookRecommendation }) {
  const { t, lang } = useI18n()
  return (
    <article className="min-w-0 flex-1 space-y-3 border border-ink bg-surface p-4 wrap-anywhere">
      {book.editions.map((edition, index) => {
        const Title = index === 0 ? 'h3' : 'h4'
        const url = safeSourceUrl(edition.source_url)
        return (
          <div key={edition.book_id ?? `${edition.isbn ?? edition.title}:${index}`} className="space-y-2">
            <div className="flex items-start gap-3.5">
              <BookCover size="md" src={recommendationCoverUrl(edition)} alt={edition.title} />
              <div className="min-w-0 space-y-1">
                <Title className="type-body-strong wrap-break-word text-ink">{edition.title}</Title>
                <div className="flex flex-wrap gap-x-3 gap-y-1">
                  <Meta icon={User} variant="bibliographic" value={edition.authors || t('chat.recommendations.authorMissing')} />
                  <Meta icon={Calendar} variant="bibliographic" value={edition.publication_year || t('chat.recommendations.yearMissing')} />
                  <Meta icon={Languages} variant="bibliographic" value={languageName(lang, edition.language) || t('chat.recommendations.languageMissing')} />
                </div>
                {edition.isbn ? <p className="type-note wrap-break-word text-ink-soft">ISBN: {edition.isbn}</p> : null}
              </div>
            </div>
            {url ? <Button variant="link" className="h-auto max-w-full -ml-4 justify-start whitespace-normal text-left wrap-anywhere focus-visible:outline-solid" asChild><a href={url} target="_blank" rel="noopener noreferrer">{t('chat.recommendations.sourceLink', { title: edition.title })}</a></Button> : null}
          </div>
        )
      })}
      <div className="flex flex-wrap items-center gap-x-3 gap-y-2">
        <Meta icon={FileText} variant="bibliographic" value={t(`chat.recommendations.source.${book.source}`)} />
        {'teacher_recommended' in book && book.teacher_recommended ? <StatusChip tone="draft">{t('chat.recommendations.teacherRecommended')}</StatusChip> : null}
      </div>
      {'reason' in book ? (
        <dl className="space-y-3 border-l-3 border-caeruleum pl-3">
          <div>
            <dt>
              <span className="sr-only">{t('chat.recommendations.reason')}</span>
              <span aria-hidden="true" className="type-stamp-label-sm text-caeruleum">SOCRATES</span>
            </dt>
            <dd className="type-note whitespace-pre-wrap wrap-break-word">{book.reason}</dd>
          </div>
          <div><dt className="type-body-strong">{t('chat.recommendations.question')}</dt><dd className="type-body whitespace-pre-wrap wrap-break-word">{book.question}</dd></div>
        </dl>
      ) : null}
    </article>
  )
}
