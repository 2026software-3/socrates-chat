import { useState } from 'react'
import { Plus, RotateCcw, UserMinus, X } from 'lucide-react'
import { EditionRow } from '@/components/vedute/edition-row'
import { Select } from '@/components/vedute/select'
import { StatusChip } from '@/components/vedute/status-chip'
import { Button } from '@/components/vedute/button'
import { BookDialog } from '@/components/vedute/book-dialog'
import { Alert } from '@/components/vedute/alert'
import { EmptyBlock, ErrorBlock, LoadingBlock } from './book-states'
import { Field } from '@/components/vedute/field'
import { errorText, useT } from '@/i18n'
import { api } from '@/lib/api'
import { useFetch } from '@/lib/use-fetch'
import type { Activity, Topic } from '@/lib/types'
import { BookLanguageFilter } from './book-filters'
import { filterWorks } from './book-filtering'
import { RelatedEditions } from './related-editions'
import { BookForm } from './book-form'
import type { Book, BookInput, BookWork } from './types'

export function BookListEditor({ path, readOnly = false }: { path: string; readOnly?: boolean }) {
  const t = useT()
  const list = useFetch<BookWork[]>(path)
  const library = useFetch<BookWork[]>(readOnly ? null : '/api/book-works')
  const [language, setLanguage] = useState('all')
  const [savedList, setSavedList] = useState<BookWork[]>()
  const [selected, setSelected] = useState<BookWork[]>()
  const [query, setQuery] = useState('')
  const [pending, setPending] = useState(false)
  const [error, setError] = useState<unknown>()
  const [notice, setNotice] = useState(false)
  const [related, setRelated] = useState<Book>()
  const [creating, setCreating] = useState(false)
  const chosen = selected ?? list.data ?? []
  const baseline = savedList ?? list.data ?? []
  const savedIds = new Set(baseline.map((work) => work.id))
  const selectedIds = new Set(chosen.map((work) => work.id))
  const additions = chosen.filter((work) => !savedIds.has(work.id))
  const retained = baseline.filter((work) => selectedIds.has(work.id))
  const removed = baseline.length - retained.length
  const available =
    library.data &&
    filterWorks(
      library.data.filter(
        (work) =>
          work.is_active &&
          work.editions.some((edition) => edition.is_active) &&
          !selectedIds.has(work.id) &&
          !savedIds.has(work.id),
      ),
      query,
      language,
    )
  async function save() {
    if (readOnly || pending || !list.data) return
    setPending(true)
    setError(undefined)
    setNotice(false)
    try {
      const saved = await api.put<BookWork[]>(path, {
        work_ids: [...retained, ...additions].map((work) => work.id),
      })
      setSelected(saved)
      setSavedList(saved)
      setNotice(true)
    } catch (err) {
      setError(err)
    } finally {
      setPending(false)
    }
  }
  async function create(value: BookInput) {
    const created = await api.post<Book>('/api/books', value)
    const work: BookWork = {
      id: created.work_id,
      title: created.title,
      is_active: true,
      created_at: created.created_at,
      updated_at: created.updated_at,
      editions: [created],
    }
    setRelated(created)
    setSelected([...chosen, work])
    setNotice(false)
    setCreating(false)
    library.reload()
  }
  if (list.loading && !list.data) return <LoadingBlock />
  if (!list.data) return list.error ? <ErrorBlock error={list.error} onRetry={list.reload} /> : null
  function change(work: BookWork, include: boolean) {
    setNotice(false)
    setError(undefined)
    setSelected(include ? [...chosen, work] : chosen.filter((item) => item.id !== work.id))
  }
  function row(work: BookWork, available = false) {
    const included = selectedIds.has(work.id)
    const saved = savedIds.has(work.id)
    const changed = included !== saved
    const Icon = available ? Plus : !included ? RotateCcw : saved ? UserMinus : X
    const author = work.editions.find((edition) => edition.authors)?.authors
    return (
      <EditionRow
        key={work.id}
        title={work.title}
        tone={changed ? 'pending' : 'default'}
        meta={
          <>
            {changed && <StatusChip tone="draft">{t(included ? 'books.adding' : 'books.removing')}</StatusChip>}
            {!work.is_active && <StatusChip tone="inactive">{t('books.inactive')}</StatusChip>}
            <span className="type-note text-ink-soft">
              {author && `${author} · `}
              {t('books.editionCount', { count: work.editions.length })}
            </span>
            {!work.editions.length ? (
              <span className="type-note">{t('books.noEditions')}</span>
            ) : !work.editions.some((edition) => edition.is_active) ? (
              <span className="type-note">{t('books.noActiveEditions')}</span>
            ) : null}
          </>
        }
        actions={
          !readOnly && (
            <Button
              variant="icon"
              disabled={pending}
              aria-label={t(available ? 'books.add' : included ? 'books.remove' : 'books.undo', {
                title: work.title,
              })}
              onClick={() => change(work, !included)}
            >
              <Icon />
            </Button>
          )
        }
      />
    )
  }
  return (
    <div className="space-y-4">
      {related && (
        <RelatedEditions
          book={related}
          workTitle={related.title}
          close={() => setRelated(undefined)}
          changed={(work) => {
            setSelected(chosen.map((item) => (item.id === work.id ? work : item)))
            library.reload()
          }}
        />
      )}
      {readOnly ? (
        <p role="status">{t('books.readonly')}</p>
      ) : (
        <p className="type-note text-ink-soft">{t('books.listChanges')}</p>
      )}
      <section className="space-y-2">
        <h3 className="type-h3">{t('books.selectedCount', { count: chosen.length })}</h3>
        {!readOnly && (
          <p role="status" className="type-note text-ochra">
            {t('books.pendingChanges', { added: additions.length, removed })}
          </p>
        )}
        {!chosen.length && !removed && <EmptyBlock>{t('books.listEmpty')}</EmptyBlock>}
        {baseline.map((work) => row(work))}
        {additions.map((work) => row(work))}
      </section>
      {!readOnly && (
        <>
          <p className="type-note text-ink-soft">{t('books.removalHint')}</p>
          <section className="space-y-3 border-t border-ink-faint pt-4">
            <h3 className="type-h3">{t('books.pick')}</h3>
            <div className="grid items-end gap-3 md:grid-cols-2">
              <Field
                label={t('books.search')}
                type="search"
                value={query}
                onChange={(event) => setQuery(event.target.value)}
              />
              <BookLanguageFilter
                books={library.data?.flatMap((work) => work.editions) ?? []}
                value={language}
                change={setLanguage}
              />
            </div>
            {available && <p className="type-note">{t('books.resultCount', { count: available.length })}</p>}
            {library.loading && !library.data && <LoadingBlock />}
            {library.error && <ErrorBlock error={library.error} onRetry={library.reload} />}
            {available?.length === 0 && <EmptyBlock>{t('books.noMatch')}</EmptyBlock>}
            <div className="max-h-72 overflow-auto">{available?.map((work) => row(work, true))}</div>
            <Button variant="quiet" disabled={pending} onClick={() => setCreating(true)}>
              <Plus />
              {t('books.new')}
            </Button>
            {creating && (
              <BookDialog
                title={t('books.new')}
                description={t('books.formHint')}
                close={() => setCreating(false)}
              >
                <BookForm save={create} cancel={() => setCreating(false)} />
              </BookDialog>
            )}
          </section>
          {error && <Alert kind="error">{errorText(t, error)}</Alert>}
          {notice && <p role="status">{t('books.saved')}</p>}
          <Button disabled={pending || creating} onClick={() => void save()}>
            {t(pending ? 'books.saving' : 'books.listSave')}
          </Button>
        </>
      )}
    </div>
  )
}

export function TopicBooksDialog({ topic, close }: { topic: Topic; close: () => void }) {
  const t = useT()
  return (
    <BookDialog
      close={close}
      title={t('books.listFor', { title: topic.title })}
      description={t('books.topicHint')}
    >
      <BookListEditor key={topic.id} path={`/api/topics/${encodeURIComponent(topic.id)}/books`} />
      <Button variant="quiet" onClick={close}>
        {t('books.close')}
      </Button>
    </BookDialog>
  )
}

export function ActivityBooksButton({
  activity,
  classroomArchived,
}: {
  activity: Activity
  classroomArchived: boolean
}) {
  const t = useT()
  const [open, setOpen] = useState(false)
  return (
    <>
      <Button variant="quiet" onClick={() => setOpen(true)}>
        {t('books.activityList')}
      </Button>
      {open ? (
        <ActivityBooksDialog
          activity={activity}
          readOnly={activity.is_archived || classroomArchived}
          close={() => setOpen(false)}
        />
      ) : null}
    </>
  )
}

function ActivityBooksDialog({
  activity,
  readOnly,
  close,
}: {
  activity: Activity
  readOnly: boolean
  close: () => void
}) {
  const t = useT()
  const topics = useFetch<Topic[]>('/api/topics')
  const [selectedTopic, setSelectedTopic] = useState(activity.topic_ids[0] ?? '')
  const current = activity.topic_ids.includes(selectedTopic) ? selectedTopic : activity.topic_ids[0]
  return (
    <BookDialog
      close={close}
      title={t('books.listFor', { title: activity.title })}
      description={t('books.activityHint')}
    >
      {topics.loading && !topics.data ? <LoadingBlock /> : null}
      {topics.error ? <ErrorBlock error={topics.error} onRetry={topics.reload} /> : null}
      {topics.data ? (
        <>
          <Select
            label={t('books.activityList')}
            value={current}
            onValueChange={setSelectedTopic}
            options={activity.topic_ids.map((id) => ({
              value: id,
              label: topics.data?.find((topic) => topic.id === id)?.title ?? id,
            }))}
          />
          {current ? (
            <BookListEditor
              key={current}
              path={`/api/activities/${encodeURIComponent(activity.id)}/topics/${encodeURIComponent(current)}/books`}
              readOnly={readOnly}
            />
          ) : null}
        </>
      ) : null}
      <Button variant="quiet" onClick={close}>
        {t('books.close')}
      </Button>
    </BookDialog>
  )
}
