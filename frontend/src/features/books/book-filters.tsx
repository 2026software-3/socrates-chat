import { Select } from '@/components/vedute/select'
import { useI18n } from '@/i18n'
import { bookLanguage, languageLabel } from './book-filtering'
import type { Book } from './types'

export function BookLanguageFilter({
  books,
  value,
  change,
}: {
  books: Book[]
  value: string
  change: (value: string) => void
}) {
  const { t, lang } = useI18n()
  const languages = [
    ...new Set([...books.map((book) => bookLanguage(book.language)), ...(value === 'all' ? [] : [value])]),
  ].sort()
  return (
    <Select
      label={t('books.filterLanguage')}
      value={value}
      onValueChange={change}
      options={[
        { value: 'all', label: t('books.allLanguages') },
        ...languages.map((code) => ({ value: code, label: languageLabel(t, code, lang) })),
      ]}
    />
  )
}
