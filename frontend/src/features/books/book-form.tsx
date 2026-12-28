import { Select } from '@/components/vedute/select'
import { useRef, useState, type FormEvent } from 'react'
import { Alert } from '@/components/vedute/alert'
import { Button } from '@/components/vedute/button'
import { Field } from '@/components/vedute/field'
import { Textarea } from '@/components/vedute/textarea'
import { errorText, useT } from '@/i18n'
import { bookLanguage, normalizeBookLanguage } from './book-filtering'
import { BookSearch } from './book-search'
import { textLimits, safeBookUrl, validIsbn, validBookLanguage, validPublicationYear } from './book-validation'
import type { BookCandidate, BookInput } from './types'

const emptyBook: BookInput = {
  external_sources: [],
  title: '',
  authors: null,
  language: null,
  publication_year: null,
  isbn: null,
  source_url: null,
  description: null,
  recommendation_note: null,
}
const bookFields = [
  'title',
  'authors',
  'language',
  'publication_year',
  'isbn',
  'source_url',
  'description',
  'recommendation_note',
] as const

export function BookForm({
  initial = emptyBook,
  save,
  cancel,
}: {
  initial?: BookInput
  save: (value: BookInput) => Promise<void>
  cancel: () => void
}) {
  const t = useT()
  const [finding, setFinding] = useState(initial === emptyBook)
  const imported = useRef<Partial<BookInput>>({})
  const [value, setValue] = useState<BookInput>(
    () =>
      ({
        ...Object.fromEntries(
          bookFields.map((field) => [
            field,
            field === 'language' ? normalizeBookLanguage(initial[field]) : initial[field],
          ]),
        ),
        external_sources: initial.external_sources ?? [],
      }) as BookInput,
  )
  const [pending, setPending] = useState(false)
  const [validation, setValidation] = useState<Partial<Record<(typeof bookFields)[number], string>>>({})
  const [notice, setNotice] = useState<'skipped' | 'conflict' | false>(false)
  const [error, setError] = useState<unknown>()
  function choose(candidate: BookCandidate, fillOnly: boolean) {
    candidate = { ...candidate, language: normalizeBookLanguage(candidate.language) }
    const normalized = (text: string | null | undefined) => (text ?? '').trim().toLowerCase().replace(/\s+/g, ' ')
    const authors = (text: string | null) =>
      normalized(text)
        .split(';')
        .map((part) => part.trim())
        .sort()
        .join(';')
    const isbn = (text: string | null) => normalized(text).replace(/[\s-]/g, '')
    if (
      fillOnly &&
      ((value.isbn?.trim() && isbn(value.isbn) !== isbn(candidate.isbn)) ||
        (value.authors?.trim() &&
          candidate.authors?.trim() &&
          authors(value.authors) !== authors(candidate.authors)) ||
        (['language', 'publication_year'] as const).some(
          (field) =>
            value[field]?.trim() &&
            candidate[field]?.trim() &&
            normalized(value[field]) !== normalized(candidate[field]),
        ))
    ) {
      setNotice('conflict')
      return
    }

    let skipped = false
    let applied = false
    const next = { ...value }
    const nextImported: Partial<BookInput> = fillOnly ? { ...imported.current } : {}
    for (const field of bookFields) {
      if (field === 'recommendation_note' || (fillOnly && value[field]?.trim())) continue
      const proposed = candidate[field]?.trim()
      if (!proposed) {
        if (!fillOnly) {
          if (field === 'title') next.title = ''
          else next[field] = null
        }
        continue
      }
      const limit = textLimits[field]
      if (
        (limit && [...proposed].length > limit) ||
        (field === 'source_url' && !safeBookUrl(proposed)) ||
        (field === 'isbn' && !validIsbn(proposed)) ||
        (field === 'language' && !validBookLanguage(proposed)) ||
        (field === 'publication_year' && !validPublicationYear(proposed))
      ) {
        skipped = true
        if (!fillOnly && value[field] === imported.current[field]) {
          if (field === 'title') next.title = ''
          else next[field] = null
        }
        continue
      }
      applied = true
      next[field] = proposed
      nextImported[field] = proposed
    }
    const source = { source: candidate.source, source_id: candidate.source_id }
    if (!fillOnly) next.external_sources = [source]
    else if (
      applied &&
      !value.external_sources.some((ref) => ref.source === source.source && ref.source_id === source.source_id)
    )
      next.external_sources = [...value.external_sources, source]
    imported.current = nextImported
    setFinding(false)
    setValue(next)
    setValidation({})
    setNotice(skipped ? 'skipped' : false)
  }
  async function submit(event: FormEvent) {
    event.preventDefault()
    if (finding || pending || !value.title.trim()) return
    const issues: Partial<Record<(typeof bookFields)[number], string>> = {}
    for (const field of bookFields) {
      const limit = textLimits[field]
      if (limit && [...(value[field]?.trim() ?? '')].length > limit)
        issues[field] = t('books.fieldTooLong', { field: t(`books.${field}`), max: limit })
    }
    if (value.source_url?.trim() && !safeBookUrl(value.source_url.trim()))
      issues.source_url = t('books.invalidUrl')
    if (value.isbn?.trim() && !validIsbn(value.isbn)) issues.isbn = t('books.invalidIsbn')
    if (!validBookLanguage(value.language ?? '')) issues.language = t('error.invalid_book_language')
    if (!validPublicationYear(value.publication_year ?? ''))
      issues.publication_year = t('error.invalid_book_publication_year')
    setValidation(issues)
    if (Object.keys(issues).length) return
    setPending(true)
    setError(undefined)
    try {
      const body = {
        ...Object.fromEntries(bookFields.map((field) => [field, value[field]?.trim() || null])),
        external_sources: value.external_sources,
      } as BookInput
      await save(body)
    } catch (err) {
      setError(err)
    } finally {
      setPending(false)
    }
  }
  return (
    <form onSubmit={submit} className="space-y-4" noValidate>
      {initial === emptyBook && (
        <h3 className="type-h3 text-chalk-deep">
          {finding ? 'I' : 'II'} · {t(finding ? 'books.find' : 'books.confirm')}
        </h3>
      )}
      <BookSearch title={value.title} disabled={pending} choose={choose} />
      {finding ? (
        <div className="flex flex-wrap justify-end gap-2">
          <Button variant="ghost" onClick={cancel}>
            {t('common.cancel')}
          </Button>
          <Button variant="quiet" onClick={() => setFinding(false)}>
            {t('books.manual')}
          </Button>
        </div>
      ) : (
        <>
          {notice && (
            <p className="type-note" role="status">
              {t(notice === 'conflict' ? 'books.fillConflict' : 'books.fillSkipped')}
            </p>
          )}
          <div className="grid items-end gap-4 md:grid-cols-2">
            {bookFields.map((field) => {
              const shared = { label: t(`books.${field}`), disabled: pending, error: validation[field] }
              const code = bookLanguage(value.language)
              const known = ['zh', 'en', 'es', 'other'].includes(code)
              return (
                <div
                  key={field}
                  className={
                    field === 'authors' || field === 'isbn' || field === 'language' || field === 'publication_year'
                      ? 'min-w-0'
                      : 'min-w-0 md:col-span-2'
                  }
                >
                  {field === 'publication_year' && (
                    <h3 className="type-body-strong mb-2">{t('books.publication')}</h3>
                  )}
                  {field === 'description' && <h3 className="type-body-strong mb-2">{t('books.forStudents')}</h3>}
                  {field === 'language' ? (
                    <Select
                      {...shared}
                      value={!value.language ? 'missing' : known ? code : 'other'}
                      onValueChange={(language) =>
                        setValue({ ...value, language: language === 'missing' ? null : language })
                      }
                      options={[
                        { value: 'missing', label: t('books.languageMissing') },
                        ...(['zh', 'en', 'es', 'other'] as const).map((key) => ({
                          value: key,
                          label:
                            t(`books.language.${key}`) +
                            (key === 'other' && value.language && !known ? ` (${value.language})` : ''),
                        })),
                      ]}
                    />
                  ) : field === 'description' || field === 'recommendation_note' ? (
                    <Textarea
                      {...shared}
                      value={value[field] ?? ''}
                      onChange={(event) => setValue({ ...value, [field]: event.target.value })}
                    />
                  ) : (
                    <Field
                      {...shared}
                      required={field === 'title'}
                      value={value[field] ?? ''}
                      onChange={(event) => setValue({ ...value, [field]: event.target.value })}
                    />
                  )}
                </div>
              )
            })}
          </div>
          {Object.keys(validation).length ? (
            <Alert kind="error">{Object.values(validation).join(' ')}</Alert>
          ) : null}
          {error ? <Alert kind="error">{errorText(t, error)}</Alert> : null}
          <div className="flex flex-wrap justify-end gap-2">
            <Button type="submit" disabled={pending || !value.title.trim()}>
              {t(pending ? 'books.saving' : 'books.save')}
            </Button>
            <Button type="button" variant="quiet" disabled={pending} onClick={cancel}>
              {t('common.cancel')}
            </Button>
          </div>
        </>
      )}
    </form>
  )
}
