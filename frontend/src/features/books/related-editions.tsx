import { EditionRow } from '@/components/vedute/edition-row'
import { useState } from 'react'
import { EmptyBlock, ErrorBlock, LoadingBlock } from './book-states'
import { Button } from '@/components/vedute/button'
import { BookDialog, BookDialogActions } from '@/components/vedute/book-dialog'
import { useI18n } from '@/i18n'
import { api } from '@/lib/api'
import { useFetch } from '@/lib/use-fetch'
import { bookLanguage, languageLabel, normalizeBookLanguage } from './book-filtering'
import { validBookLanguage, validPublicationYear, safeBookUrl } from './book-validation'
import type { Book, BookCandidate, BookInput, BookWork } from './types'

type RelatedEdition = { work_id: string; work_title: string; book: BookCandidate }
export function RelatedEditions({
  book,
  workTitle,
  created = false,
  close,
  changed,
}: {
  book: Book
  workTitle: string
  /** 剛新增完這本書：先說明已經存好，再列出可一併加入的版本。 */
  created?: boolean
  close: () => void
  changed: (work: BookWork) => void
}) {
  const { t, lang } = useI18n()
  const results = useFetch<RelatedEdition[]>(`/api/books/${encodeURIComponent(book.id)}/editions`)
  const [selected, setSelected] = useState<string[]>([])
  const [pending, setPending] = useState(false)
  const [error, setError] = useState<unknown>()
  async function save() {
    if (pending || results.loading || results.error) return
    const books: BookInput[] = (results.data ?? [])
      .filter(({ book: candidate }) => selected.includes(candidate.source_id))
      .map(({ book: candidate }) => {
        const { source, source_id, ...fields } = candidate
        const language = normalizeBookLanguage(fields.language)
        return {
          ...fields,
          language: validBookLanguage(language ?? '') ? language : null,
          publication_year: validPublicationYear(fields.publication_year ?? '') ? fields.publication_year : null,
          external_sources: [{ source, source_id }],
          recommendation_note: null,
        }
      })
    if (!books.length) return
    setPending(true)
    setError(undefined)
    try {
      const work = await api.post<BookWork>(`/api/book-works/${encodeURIComponent(book.work_id)}/editions`, {
        confirm_title: workTitle,
        books,
      })
      changed(work)
      close()
    } catch (err) {
      setError(err)
    } finally {
      setPending(false)
    }
  }
  return (
    <BookDialog
      close={() => !pending && close()}
      title={t('books.relatedTitle', { title: workTitle })}
      description={t('books.relatedHint')}
    >
      {created && (
        <p role="status" className="type-body-strong text-aerugo">
          {t('books.createdNotice', { title: workTitle })}
        </p>
      )}
      {results.loading ? (
        <LoadingBlock />
      ) : results.error ? (
        <ErrorBlock
          error={results.error}
          onRetry={() => {
            setSelected([])
            results.reload()
          }}
        />
      ) : (
        <>
          {!results.data?.length ? <EmptyBlock>{t('books.relatedEmpty')}</EmptyBlock> : null}
          <ul className="space-y-3">
            {results.data?.map(({ work_id, work_title, book: candidate }) => (
              <li key={candidate.source_id}>
                <EditionRow
                  coverTint={book.work_id}
                  tone={selected.includes(candidate.source_id) ? 'pending' : 'default'}
                  title={
                    <label className="flex min-h-11 cursor-pointer items-center gap-2">
                      <input
                        type="checkbox"
                        className="size-5 shrink-0 accent-ink"
                        disabled={pending}
                        checked={selected.includes(candidate.source_id)}
                        onChange={(event) =>
                          setSelected(
                            event.target.checked
                              ? [...selected, candidate.source_id]
                              : selected.filter((id) => id !== candidate.source_id),
                          )
                        }
                      />
                      {candidate.title}
                    </label>
                  }
                  meta={
                    <div className="type-note text-ink-soft">
                      {!validBookLanguage(normalizeBookLanguage(candidate.language) ?? '') ||
                      !validPublicationYear(candidate.publication_year ?? '') ? (
                        <p>{t('books.fillSkipped')}</p>
                      ) : null}
                      <p>
                        {candidate.authors || t('books.authorMissing')} ·{' '}
                        {languageLabel(t, bookLanguage(candidate.language), lang)} ·{' '}
                        {candidate.publication_year || t('books.yearMissing')}
                      </p>
                      <p>
                        {work_title} · Open Library {work_id}
                      </p>
                      {candidate.isbn && <p>ISBN: {candidate.isbn}</p>}
                      {safeBookUrl(candidate.source_url) && (
                        <a
                          className="inline-flex min-h-11 items-center underline"
                          href={safeBookUrl(candidate.source_url)}
                          target="_blank"
                          rel="noreferrer"
                        >
                          {t('books.sourceLink')}
                        </a>
                      )}
                    </div>
                  }
                />
              </li>
            ))}
          </ul>
        </>
      )}
      {error ? <ErrorBlock error={error} /> : null}
      <BookDialogActions>
        <Button variant="quiet" disabled={pending} onClick={close}>
          {t('books.close')}
        </Button>
        {results.data?.length ? (
          <Button
            disabled={pending || results.loading || !!results.error || !selected.length}
            onClick={() => void save()}
          >
            {t(pending ? 'books.saving' : 'books.relatedImport')}
          </Button>
        ) : null}
      </BookDialogActions>
    </BookDialog>
  )
}
