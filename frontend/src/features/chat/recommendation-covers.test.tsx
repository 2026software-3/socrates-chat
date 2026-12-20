import { fireEvent, screen } from '@testing-library/react'
import { describe, expect, it } from 'vitest'
import { RecommendationBook } from '@/features/chat/recommendations-panel'
import { makeMe, mockMe, renderApp } from '@/test/render'
import { recommendationReady } from '@/test/recommendations-data'
import type { RecommendationEdition } from '@/lib/types'

function renderEdition(overrides: Partial<RecommendationEdition> = {}) {
  mockMe(makeMe({ student: true }))
  const book = recommendationReady.recommendations[0]!
  return renderApp(<RecommendationBook book={{ ...book, editions: [{ ...book.editions[0]!, ...overrides }] }} />)
}

describe('推薦書本封面', () => {
  it('沿用已查核的 Google 版本載入封面，延遲載入且不傳送對話網址', () => {
    renderEdition()
    const image = screen.getByRole('img', { name: '合成書目：選擇與責任' })
    const url = new URL(image.getAttribute('src')!)
    expect(url.origin).toBe('https://books.google.com')
    expect(url.pathname).toBe('/books/content')
    expect(url.searchParams.get('id')).toBe('synthetic-volume')
    expect(url.searchParams.get('img')).toBe('1')
    expect(image).toHaveAttribute('loading', 'lazy')
    expect(image).toHaveAttribute('referrerpolicy', 'no-referrer')
    fireEvent.error(image)
    expect(screen.queryByRole('img')).not.toBeInTheDocument()
    expect(screen.getByText('合成書目：選擇與責任')).toBeInTheDocument()
    expect(screen.getByRole('link')).toBeInTheDocument()
  })

  it.each([
    [{ source: 'Open Library', source_id: '/books/OL123456M' }, '9780306406157', '/b/olid/OL123456M-M.jpg'],
    [null, '978-0-306-40615-7', '/b/isbn/9780306406157-M.jpg'],
  ] as const)('沿用同版本的 Open Library ID 或 ISBN；不按書名重新搜尋', (ref, isbn, path) => {
    renderEdition({ external_sources: ref ? [ref] : [], isbn })
    const image = screen.getByRole('img')
    const url = new URL(image.getAttribute('src')!)
    expect(url.origin).toBe('https://covers.openlibrary.org')
    expect(url.pathname).toBe(path)
    expect(url.searchParams.get('default')).toBe('false')
  })

  it.each([
    { external_sources: [], isbn: null },
    { external_sources: [{ source: 'Google Books', source_id: '../../other?id=wrong' }], isbn: null },
    { external_sources: [{ source: 'Open Library', source_id: '/works/OL123W' }], isbn: null },
    { external_sources: [], isbn: 'not-an-isbn' },
  ])('缺少可用版本識別資料時保留圖示，不把任意網址當圖片', (edition) => {
    const { container } = renderEdition({ ...edition, source_url: 'https://untrusted.example.test/cover.jpg' })
    expect(screen.queryByRole('img')).not.toBeInTheDocument()
    expect(container.querySelector('[data-vedute-book-cover]')).toHaveAttribute('data-placeholder', 'true')
    expect(screen.getByText('合成書目：選擇與責任')).toBeInTheDocument()
  })

  it('同作品不同版本各自顯示封面，其中一張失敗不影響其他版本', () => {
    mockMe(makeMe({ student: true }))
    const book = recommendationReady.recommendations[0]!
    renderApp(<RecommendationBook book={{ ...book, editions: [
      { ...book.editions[0]!, title: '合成中文版', external_sources: [{ source: 'Google Books', source_id: 'synthetic-zh' }] },
      { ...book.editions[0]!, title: 'Synthetic English edition', external_sources: [{ source: 'Google Books', source_id: 'synthetic-en' }] },
    ] }} />)
    const chinese = screen.getByRole('img', { name: '合成中文版' })
    const english = screen.getByRole('img', { name: 'Synthetic English edition' })
    expect(new URL(chinese.getAttribute('src')!).searchParams.get('id')).toBe('synthetic-zh')
    expect(new URL(english.getAttribute('src')!).searchParams.get('id')).toBe('synthetic-en')
    fireEvent.error(chinese)
    expect(screen.queryByRole('img', { name: '合成中文版' })).not.toBeInTheDocument()
    expect(english).toBeInTheDocument()
  })

  it('來源以 1×1 空白圖片表示缺圖時，仍退回書本圖示', () => {
    const { container } = renderEdition()
    const image = screen.getByRole('img')
    Object.defineProperties(image, { naturalWidth: { value: 1 }, naturalHeight: { value: 1 } })
    fireEvent.load(image)
    expect(screen.queryByRole('img')).not.toBeInTheDocument()
    expect(container.querySelector('[data-vedute-book-cover]')).toHaveAttribute('data-placeholder', 'true')
  })
})
