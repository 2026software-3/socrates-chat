import type { RecommendationEdition } from '@/lib/types'

/** Use this edition's existing identity; never search by title or borrow another edition's cover. */
export function recommendationCoverUrl(edition: Pick<RecommendationEdition, 'isbn' | 'external_sources'>): string | undefined {
  const google = edition.external_sources.find((ref) => ref.source === 'Google Books' && /^[A-Za-z0-9_-]{1,128}$/.test(ref.source_id))
  if (google) {
    const query = new URLSearchParams({ id: google.source_id, printsec: 'frontcover', img: '1', zoom: '1', source: 'gbs_api' })
    return `https://books.google.com/books/content?${query}`
  }
  const openLibrary = edition.external_sources.find((ref) => ref.source === 'Open Library' && /^\/books\/OL\d+M$/.test(ref.source_id))
  if (openLibrary) {
    return `https://covers.openlibrary.org/b/olid/${openLibrary.source_id.slice('/books/'.length)}-M.jpg?default=false`
  }
  const isbn = edition.isbn?.replace(/[\s-]/g, '').toUpperCase()
  if (isbn && /^(?:97[89]\d{10}|\d{9}[\dX])$/.test(isbn)) {
    return `https://covers.openlibrary.org/b/isbn/${isbn}-M.jpg?default=false`
  }
  return undefined
}
