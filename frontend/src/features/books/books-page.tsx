import { useState } from 'react'
import { useMe } from '@/auth/auth-context'
import { Page } from '@/components/page'
import { EmptyBlock, ErrorBlock, LoadingBlock } from './book-states'
import { BookOpen, Eye, Languages, Pencil, Plus, Search, ToggleLeft, Trash2 } from 'lucide-react'
import { SlidingList } from '@/components/vedute/sliding-list'
import { WorkRow } from '@/components/vedute/work-row'
import { EditionRow } from '@/components/vedute/edition-row'
import { Select } from '@/components/vedute/select'
import { StatusChip } from '@/components/vedute/status-chip'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/vedute/tabs'
import { Button } from '@/components/vedute/button'
import { BookDialog } from '@/components/vedute/book-dialog'
import { Field } from '@/components/vedute/field'
import { useToast } from '@/components/vedute/toast-context'
import { useI18n } from '@/i18n'
import { api } from '@/lib/api'
import { useFetch } from '@/lib/use-fetch'
import { WorkActions, EditionMenu } from './work-actions'
import { BookActionDialog } from './book-actions'
import { safeBookUrl } from './book-validation'
import { BookLanguageFilter } from './book-filters'
import { filterWorks, bookLanguage, languageLabel } from './book-filtering'
import { RelatedEditions } from './related-editions'
import { BookForm } from './book-form'
import type { Book, BookInput, BookWork } from './types'

export function BooksPage() {
  const { t, lang } = useI18n()
  const me = useMe()
  const toast = useToast()
  const books = useFetch<BookWork[]>('/api/book-works')
  const [related, setRelated] = useState<{ book: Book; workTitle: string }>()
  const [viewing, setViewing] = useState<Book>()
  const [action, setAction] = useState<{ book: Book; action: 'delete' | 'status' }>()
  const [query, setQuery] = useState('')
  const [language, setLanguage] = useState('all')
  const [status, setStatus] = useState('all')
  const [sort, setSort] = useState('newest')
  const [editing, setEditing] = useState<Book | 'new'>()
  const shown =
    books.data &&
    filterWorks(
      books.data.filter((book) => status === 'all' || book.is_active === (status === 'active')),
      query,
      language,
      sort,
    )
  async function save(value: BookInput) {
    if (editing === 'new') {
      const created = await api.post<Book>('/api/books', value)
      setRelated({ book: created, workTitle: created.title })
      toast.success(t('books.createdNotice', { title: created.title }))
    } else if (editing) await api.put<Book>(`/api/books/${encodeURIComponent(editing.id)}`, value)
    setEditing(undefined)
    books.reload()
  }
  const all = books.data ?? []
  const editions = all.flatMap((work) => work.editions)
  return (
    <Page title={t('books.nav')} hint={t('books.intro')}>
      <Tabs value={status} onValueChange={setStatus} className="gap-4">
        <div className="flex flex-col gap-3 md:flex-row md:items-center md:justify-between">
          <TabsList aria-label={t('books.nav')}>
            {(['all', 'active', 'inactive'] as const).map((key) => (
              <TabsTrigger key={key} value={key}>
                {t(
                  key === 'all'
                    ? 'books.totalCount'
                    : key === 'active'
                      ? 'books.activeCount'
                      : 'books.inactiveCount',
                  { count: all.filter((work) => key === 'all' || work.is_active === (key === 'active')).length },
                )}
              </TabsTrigger>
            ))}
          </TabsList>
          <Button onClick={() => setEditing('new')}>
            <Plus />
            {t('books.new')}
          </Button>
        </div>
        <div className="grid grid-cols-2 items-end gap-3 md:grid-cols-4">
          <div className="col-span-2">
            <Field
              label={t('books.search')}
              type="search"
              hideLabel
              placeholder={t('books.search')}
              value={query}
              onChange={(event) => setQuery(event.target.value)}
            />
          </div>
          <BookLanguageFilter books={editions} value={language} change={setLanguage} />
          <Select
            label={t('books.sort')}
            value={sort}
            onValueChange={setSort}
            options={(['newest', 'oldest', 'title'] as const).map((value) => ({
              value,
              label: t(value === 'title' ? 'books.byTitle' : `books.${value}`),
            }))}
          />
        </div>
        <TabsContent value={status} className="space-y-3">
          {books.loading && !books.data && <LoadingBlock catalog />}
          {books.error && <ErrorBlock error={books.error} onRetry={books.reload} />}
          {shown && (
            <p className="type-note text-ink-soft" role="status">
              {t('books.resultCount', { count: shown.length })} ·{' '}
              {t('books.libraryEditions', { count: editions.length })}
            </p>
          )}
          {shown?.length === 0 && <EmptyBlock>{t(all.length ? 'books.noMatch' : 'books.empty')}</EmptyBlock>}
          <SlidingList as="div" className="space-y-3">{shown?.map((work, index) => {
            const first = work.editions[0]
            const languages = [
              ...new Set(work.editions.map((book) => languageLabel(t, bookLanguage(book.language), lang))),
            ]
            const search = (book: Book) => setRelated({ book, workTitle: work.title })
            return (
              <WorkRow
                key={work.id}
                inactive={!work.is_active}
                coverTint={work.is_active ? work.id : undefined}
                defaultExpanded={index === 0}
                title={<h2 className="wrap-anywhere">{work.title}</h2>}
                status={
                  <StatusChip tone={work.is_active ? 'active' : 'inactive'}>
                    {t(work.is_active ? 'books.active' : 'books.inactive')}
                  </StatusChip>
                }
                meta={
                  <>
                    <span className="type-note flex items-center gap-1">
                      <BookOpen className="size-4" />
                      {first ? t('books.editionCount', { count: work.editions.length }) : t('books.noEditions')}
                    </span>
                    {first && (
                      <span className="type-note hidden items-center gap-1 wrap-anywhere md:flex">
                        <Languages className="size-4" />
                        {languages.join(' · ')}
                      </span>
                    )}
                  </>
                }
                actions={
                  <WorkActions
                    work={work}
                    works={all}
                    changed={books.reload}
                    search={first ? () => search(first) : undefined}
                  />
                }
                expandLabel={t('books.expand', { count: work.editions.length })}
                collapseLabel={t('books.collapse')}
              >
                {work.editions.map((book) => (
                  <EditionRow
                    key={book.id}
                    coverTint={work.is_active && book.is_active ? work.id : undefined}
                    language={languageLabel(t, bookLanguage(book.language), lang)}
                    title={<span className="wrap-anywhere">{book.title}</span>}
                    meta={
                      <>
                        <span className="type-note wrap-anywhere">
                          {book.authors || t('books.authorMissing')} ·{' '}
                          {book.publication_year || t('books.yearMissing')}
                        </span>
                        <span className="type-note hidden wrap-anywhere md:inline">
                          {book.external_sources.map((ref) => ref.source).join(' · ')}
                        </span>
                        <StatusChip tone={book.is_active ? 'active' : 'inactive'}>
                          {t(book.is_active ? 'books.active' : 'books.inactive')}
                        </StatusChip>
                      </>
                    }
                    actions={
                      <div className="flex">
                        <Button
                          variant="icon"
                          aria-label={t('books.view', { title: book.title })}
                          onClick={() => setViewing(book)}
                        >
                          <Eye />
                        </Button>
                        {(me.roles.admin || me.id === book.created_by) && (
                          <Button
                            className="hidden md:inline-flex"
                            variant="icon"
                            aria-label={t('books.edit', { title: book.title })}
                            onClick={() => setEditing(book)}
                          >
                            <Pencil />
                          </Button>
                        )}
                        <EditionMenu
                          book={book}
                          works={all}
                          changed={books.reload}
                          items={[
                            (me.roles.admin || me.id === book.created_by) && {
                              label: t('books.edit', { title: book.title }),
                              icon: Pencil,
                              onSelect: () => setEditing(book),
                            },
                            work.editions.length > 1 && {
                              label: t('books.relatedSearch'),
                              icon: Search,
                              onSelect: () => search(book),
                            },
                            me.roles.admin && {
                              label: t(book.is_active ? 'books.deactivate' : 'books.activate'),
                              icon: ToggleLeft,
                              onSelect: () => setAction({ book, action: 'status' }),
                            },
                            me.roles.admin && {
                              label: t('books.delete', { title: book.title }),
                              icon: Trash2,
                              destructive: true,
                              onSelect: () => setAction({ book, action: 'delete' }),
                            },
                          ]}
                        />
                      </div>
                    }
                  />
                ))}
              </WorkRow>
            )
          })}</SlidingList>
        </TabsContent>
      </Tabs>
      {related ? (
        <RelatedEditions
          key={related.book.id}
          {...related}
          close={() => setRelated(undefined)}
          changed={books.reload}
        />
      ) : null}
      {action ? (
        <BookActionDialog
          key={`${action.action}-${action.book.id}`}
          {...action}
          close={() => setAction(undefined)}
          changed={books.reload}
        />
      ) : null}
      {viewing ? (
        <BookDialog
          close={() => setViewing(undefined)}
          title={viewing.title}
          description={viewing.authors || t('books.authorMissing')}
        >
          <p>
            {languageLabel(t, bookLanguage(viewing.language), lang)} · {viewing.publication_year || t('books.yearMissing')}
          </p>
          {viewing.external_sources.map((source) => (
            <p key={`${source.source}-${source.source_id}`}>
              {t('books.source', { source: source.source })}: {source.source_id}
            </p>
          ))}
          {viewing.isbn ? <p>ISBN: {viewing.isbn}</p> : null}
          {viewing.description ? <p className="whitespace-pre-wrap break-words">{viewing.description}</p> : null}
          {viewing.recommendation_note ? (
            <p className="whitespace-pre-wrap break-words">{viewing.recommendation_note}</p>
          ) : null}
          {safeBookUrl(viewing.source_url) ? (
            <a
              href={safeBookUrl(viewing.source_url)}
              target="_blank"
              rel="noreferrer"
              className="inline-flex min-h-11 items-center underline"
            >
              {t('books.sourceLink')}
            </a>
          ) : null}
          <Button variant="quiet" onClick={() => setViewing(undefined)}>
            {t('books.close')}
          </Button>
        </BookDialog>
      ) : null}
      {editing && (
        <BookDialog
          title={t(editing === 'new' ? 'books.new' : 'books.editTitle')}
          description={t('books.formHint')}
          close={() => setEditing(undefined)}
        >
          <BookForm
            initial={editing === 'new' ? undefined : editing}
            save={save}
            cancel={() => setEditing(undefined)}
          />
        </BookDialog>
      )}
    </Page>
  )
}
