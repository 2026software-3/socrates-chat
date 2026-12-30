import { languageLabel, bookLanguage } from './book-filtering'
import { EditionRow } from '@/components/vedute/edition-row'
import { LoadingBlock, EmptyBlock } from './book-states'
import { useEffect, useId, useRef, useState } from 'react'
import { Alert } from '@/components/vedute/alert'
import { Button } from '@/components/vedute/button'
import { Field } from '@/components/vedute/field'
import { useI18n } from '@/i18n'
import { api, isAbortError } from '@/lib/api'
import { safeBookUrl } from './book-validation'
import type { BookCandidate } from './types'

export function BookSearch({
  title,
  disabled,
  choose,
}: {
  title: string
  disabled: boolean
  choose: (book: BookCandidate, fillOnly: boolean) => void
}) {
  const { t, lang } = useI18n()
  const id = useId()
  const [query, setQuery] = useState('')
  const [results, setResults] = useState<BookCandidate[]>()
  const [failed, setFailed] = useState(false)
  const [pending, setPending] = useState(false)
  const [fillOnly, setFillOnly] = useState(false)
  const latest = useRef({ title, query, choose, disabled })
  useEffect(() => {
    latest.current = { title, query, choose, disabled }
  }, [title, query, choose, disabled])
  const [searched, setSearched] = useState('')
  const controller = useRef<AbortController | null>(null)
  useEffect(() => () => controller.current?.abort(), [])
  async function search(fill: boolean) {
    const text = (fill ? title : query).trim()
    if (!text || pending || disabled) return
    controller.current?.abort()
    const ctrl = new AbortController()
    controller.current = ctrl
    setPending(true)
    setFailed(false)
    setResults(undefined)
    setFillOnly(fill)
    setSearched(text)
    try {
      const found = await api.get<BookCandidate[]>(`/api/books/search?q=${encodeURIComponent(text)}`, ctrl.signal)
      if (
        ctrl.signal.aborted ||
        latest.current.disabled ||
        (fill ? latest.current.title : latest.current.query).trim() !== text
      )
        return
      const [first] = found
      if (fill && first && found.length === 1) latest.current.choose(first, true)
      else setResults(found)
    } catch (err) {
      if (!isAbortError(err)) setFailed(true)
    } finally {
      if (!ctrl.signal.aborted) setPending(false)
    }
  }
  const visible = searched === (fillOnly ? title : query).trim() ? results : undefined
  return (
    <section className="space-y-3 border-b border-ink-faint pb-4">
      <Field
        label={t('books.externalQuery')}
        id={id}
        value={query}
        disabled={disabled || pending}
        onChange={(event) => setQuery(event.target.value)}
        onKeyDown={(event) => {
          if (event.key === 'Enter') {
            event.preventDefault()
            void search(false)
          }
        }}
      />
      <div className="flex flex-wrap gap-2">
        <Button
          type="button"
          variant="quiet"
          disabled={disabled || pending || !query.trim()}
          onClick={() => void search(false)}
        >
          {t(pending ? 'books.searching' : 'books.externalSearch')}
        </Button>
        {title.trim() && (
          <Button type="button" variant="quiet" disabled={disabled || pending} onClick={() => void search(true)}>
            {t('books.supplement')}
          </Button>
        )}
      </div>
      {pending ? <LoadingBlock /> : null}
      {failed ? <Alert kind="error">{t('books.externalFailure')}</Alert> : null}
      {visible?.length === 0 ? <EmptyBlock>{t('books.externalEmpty')}</EmptyBlock> : null}
      {visible?.length ? (
        <ul className="max-h-64 space-y-2 overflow-y-auto">
          {visible.map((book) => (
            <li key={`${book.source}-${book.source_id}`}>
              <EditionRow
                coverTint={book.source_id}
                title={book.title}
                meta={
                  <div className="type-note text-ink-soft">
                    <p className="type-note text-ink-soft">
                      {book.authors || t('books.authorMissing')} · {languageLabel(t, bookLanguage(book.language), lang)}{' '}
                      · {book.publication_year || t('books.yearMissing')}
                    </p>
                    {book.isbn ? <p className="type-note">ISBN: {book.isbn}</p> : null}
                    <p className="type-note">
                      {t('books.source', {
                        source:
                          book.source === 'google_books' || book.source === 'google'
                            ? 'Google Books'
                            : book.source === 'open_library' || book.source === 'openlibrary'
                              ? 'Open Library'
                              : book.source,
                      })}
                    </p>
                  </div>
                }
              />{' '}
              <div className="flex flex-wrap items-center justify-end gap-3">
                <Button
                  type="button"
                  variant="quiet"
                  disabled={disabled}
                  onClick={() => {
                    choose(book, fillOnly)
                    setResults(undefined)
                  }}
                >
                  {t('books.select')}
                </Button>
                {safeBookUrl(book.source_url) ? (
                  <a
                    className="inline-flex min-h-11 items-center underline"
                    href={safeBookUrl(book.source_url)}
                    target="_blank"
                    rel="noreferrer"
                  >
                    {t('books.sourceLink')}
                  </a>
                ) : null}
              </div>
            </li>
          ))}
        </ul>
      ) : null}
    </section>
  )
}
