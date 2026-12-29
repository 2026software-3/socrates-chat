import { BookOpen, Lock, MessageSquare, Play } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import { Link, useNavigationType, useSearchParams } from 'react-router'
import { PageHeader } from '@/components/page'
import { Alert } from '@/components/vedute/alert'
import { Button } from '@/components/vedute/button'
import { DirectoryRow, DirectoryRowSkeleton } from '@/components/vedute/directory-row'
import { Field } from '@/components/vedute/field'
import { InfoHint } from '@/components/vedute/info-hint'
import { Meta } from '@/components/vedute/meta'
import { SkeletonRegion } from '@/components/vedute/skeleton'
import { SlidingList } from '@/components/vedute/sliding-list'
import { Stamp } from '@/components/vedute/stamp'
import { errorText, useI18n, useT } from '@/i18n'
import type { Available } from '@/lib/types'
import { useFetch } from '@/lib/use-fetch'
import { useTopicStart } from './use-topic-start'

export function PracticePage() {
  const t = useT()
  const { lang } = useI18n()
  const [search, setSearch] = useSearchParams()
  const urlQuery = search.get('q') ?? ''
  const navigationType = useNavigationType()
  const [previousUrlQuery, setPreviousUrlQuery] = useState(urlQuery)
  const [query, setQuery] = useState(urlQuery)
  const [composition, setComposition] = useState<string>()
  const composing = useRef(false)

  if (previousUrlQuery !== urlQuery) {
    setPreviousUrlQuery(urlQuery)
    // Our own replace navigations can lag behind the input. Restore external history entries only.
    if (navigationType !== 'REPLACE') setQuery(urlQuery)
  }

  function commitSearch(value: string) {
    setComposition(undefined)
    if (value === query) return
    setQuery(value)
    setSearch((params) => {
      const next = new URLSearchParams(params)
      if (value) next.set('q', value)
      else next.delete('q')
      return next
    }, { replace: true })
  }

  const needle = query.trim().toLowerCase()
  const { data, error, loading, reload } = useFetch<Available>(`/api/catalog?language=${lang}`)
  const { startingId, error: startError, start } = useTopicStart(reload)
  const errorRef = useRef<HTMLDivElement>(null)
  useEffect(() => {
    if (startError) errorRef.current?.scrollIntoView?.({ block: 'nearest' })
  }, [startError])

  const privacy = t('student.practice.privacy')
  const topics = (data?.topics ?? [])
    .map((topic, index) => ({ topic, numeral: index + 1 }))
    .filter(({ topic }) => [topic.title, topic.description].some((text) => text.toLowerCase().includes(needle)))
  const suffix = query ? `?${new URLSearchParams({ q: query })}` : ''

  return (
    <div className="flex max-w-225 flex-col gap-3">
      <PageHeader title={t('student.available.topics')} description={privacy} />
      <div className="md:hidden"><Meta icon={Lock} variant="bibliographic" value={privacy} /></div>
      <div className="max-w-sm">
        <Field
          type="search"
          className="min-h-11"
          hideLabel
          label={t('student.available.searchLabel')}
          placeholder={t('student.available.searchPlaceholder')}
          value={composition ?? query}
          onCompositionStart={(event) => {
            composing.current = true
            setComposition(event.currentTarget.value)
          }}
          onCompositionEnd={(event) => {
            composing.current = false
            commitSearch(event.currentTarget.value)
          }}
          onChange={(event) => {
            const value = event.currentTarget.value
            if (composing.current || (event.nativeEvent as InputEvent).isComposing) {
              setComposition(value)
            } else {
              commitSearch(value)
            }
          }}
        />
      </div>
      {startError ? <div ref={errorRef}><Alert kind="error">{errorText(t, startError)}</Alert></div> : null}
      {error ? (
        <Alert kind="error">
          <p>{errorText(t, error)}</p>
          {error.requestId && <p className="type-note">{t('common.requestId', { id: error.requestId })}</p>}
          <Button variant="quiet" onClick={reload}>{t('common.retry')}</Button>
        </Alert>
      ) : null}
      {loading && !data ? (
        <SkeletonRegion loadingLabel={t('common.loading')} className="flex flex-col gap-3">
          {Array.from({ length: 3 }, (_, index) => <DirectoryRowSkeleton key={index} variant="topic" />)}
        </SkeletonRegion>
      ) : null}
      {data && topics.length === 0 ? (
        <p role="status" className="type-body border border-ink-faint p-6 text-ink">
          {t(data.topics.length ? 'student.available.noMatch' : 'student.available.noTopics')}
        </p>
      ) : null}
      {topics.length ? (
        <SlidingList role="list" aria-label={t('student.available.topics')} className="flex flex-col gap-3">
          {topics.map(({ topic, numeral }) => {
            const { book_count: bookCount, practice_count: practiceCount } = topic
            return (
              <li key={topic.id} data-guide={error || startError || startingId ? undefined : 'topic'}>
                <DirectoryRow
                  variant="topic"
                  stamp={<Stamp prefix="ΖΗΤ." numeral={numeral} tone="caeruleum" />}
                  title={
                    <h2 className="wrap-anywhere">
                      <Link to={`/practice/${encodeURIComponent(topic.id)}${suffix}`} className="vedute-title-link">
                        {topic.title}
                      </Link>
                      {topic.title_pending && <> <InfoHint kind="warn" label={t('common.hint.warn')}>{t('admin.dimensions.translationPending')}</InfoHint></>}
                    </h2>
                  }
                  meta={bookCount > 0 || practiceCount > 0 ? (
                    <>
                      {bookCount > 0 && (
                        <Meta icon={BookOpen} variant="bibliographic" value={t(
                          bookCount === 1 ? 'student.practice.bookCountOne' : 'student.practice.bookCount',
                          { count: bookCount },
                        )} />
                      )}
                      {practiceCount > 0 && (
                        <Meta icon={MessageSquare} variant="bibliographic" value={t(
                          practiceCount === 1 ? 'student.practice.practiceCountOne' : 'student.practice.practiceCount',
                          { count: practiceCount },
                        )} />
                      )}
                    </>
                  ) : undefined}
                  actions={
                    <Button
                      aria-label={startingId === topic.id ? undefined : t('student.available.startPracticeNamed', { title: topic.title })}
                      disabled={startingId !== undefined}
                      onClick={() => void start(topic.id)}
                    >
                      {t(startingId === topic.id ? 'student.available.starting' : 'student.available.startPractice')}
                      <Play aria-hidden />
                    </Button>
                  }
                />
              </li>
            )
          })}
        </SlidingList>
      ) : null}
    </div>
  )
}
