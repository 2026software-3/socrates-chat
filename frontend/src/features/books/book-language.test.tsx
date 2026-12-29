import { screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { makeMe, mockMe, renderApp } from '@/test/render'
import { server } from '@/test/server'
import { BookForm } from './book-form'
import { BookLanguageFilter } from './book-filters'
import { bookLanguage, languageLabel } from './book-filtering'
import type { Book, BookInput } from './types'

const initial: BookInput = { title: '合成書名', authors: null, language: null, publication_year: null, isbn: null, source_url: null, description: null, recommendation_note: null, external_sources: [] }

describe('book language selection', () => {
  beforeEach(() => mockMe(makeMe({ teacher: true })))
  it.each([['中文', 'zh'], ['英文', 'en'], ['西班牙文', 'es'], ['其他', 'other']])('saves %s as a stable value', async (name, code) => {
    const save = vi.fn().mockResolvedValue(undefined)
    renderApp(<BookForm initial={initial} save={save} cancel={() => {}} />)
    await userEvent.click(screen.getByRole('combobox', { name: '語言（選填）' }))
    await userEvent.click(await screen.findByRole('option', { name: name }))
    await userEvent.click(screen.getByRole('button', { name: '儲存書目' }))
    await waitFor(() => expect(save).toHaveBeenCalledWith(expect.objectContaining({ language: code })))
  })
  it.each(['zh-TW', 'zh-CN', 'fr'])('preserves specific imported language %s', async (language) => {
    const save = vi.fn().mockResolvedValue(undefined)
    server.use(http.get('/api/books/search', () => HttpResponse.json([{ source: 'Google Books', source_id: 'synthetic', ...initial, language }])))
    renderApp(<BookForm initial={initial} save={save} cancel={() => {}} />)
    await userEvent.click(screen.getByRole('button', { name: '依書名搜尋補資料' }))
    await waitFor(() => expect(screen.getByRole('combobox', { name: '語言（選填）' })).toHaveTextContent(language.startsWith('zh') ? '中文' : '其他'))
    await userEvent.click(screen.getByRole('button', { name: '儲存書目' }))
    await waitFor(() => expect(save).toHaveBeenCalledWith(expect.objectContaining({ language })))
  })
  it('allows an existing language to be cleared', async () => {
    const save = vi.fn().mockResolvedValue(undefined)
    renderApp(<BookForm initial={{ ...initial, language: 'en' }} save={save} cancel={() => {}} />)
    await userEvent.click(screen.getByRole('combobox', { name: '語言（選填）' }))
    await userEvent.click(await screen.findByRole('option', { name: '語言未提供' }))
    await userEvent.click(screen.getByRole('button', { name: '儲存書目' }))
    await waitFor(() => expect(save).toHaveBeenCalledWith(expect.objectContaining({ language: null })))
  })
  it.each([['中文', 'zh'], ['英文', 'en'], ['西文', 'es'], ['English', 'en'], ['西班牙文', 'es']])('recognizes legacy language label %s when filtering', (value, expected) => {
    expect(bookLanguage(value)).toBe(expected)
  })
  it.each([['jpn', 'ja'], ['fre', 'fr'], ['fra', 'fr'], ['ger', 'de'], ['deu', 'de'], ['kor', 'ko']])('maps three-letter ISO 639-2 code %s to %s', (value, expected) => {
    expect(bookLanguage(value)).toBe(expected)
  })
  it('formats non-core language codes in the active UI language and merges jpn with ja in the filter', async () => {
    const t = (key: string) => ({ 'books.languageMissing': '語言未提供', 'books.language.other': '其他' }[key] ?? key)
    expect(languageLabel(t, 'other', 'zh-TW')).toBe('其他')
    expect(languageLabel(t, 'missing', 'zh-TW')).toBe('語言未提供')
    expect(languageLabel(t, 'zzz', 'zh-TW')).toBe('zzz')
    const expectedJaZh = new Intl.DisplayNames(['zh-TW'], { type: 'language' }).of('ja')
    const expectedJaEn = new Intl.DisplayNames(['en'], { type: 'language' }).of('ja')
    const expectedJaEs = new Intl.DisplayNames(['es'], { type: 'language' }).of('ja')
    expect(languageLabel(t, 'jpn', 'zh-TW')).toBe(expectedJaZh)
    expect(languageLabel(t, 'jpn', 'en')).toBe(expectedJaEn)
    expect(languageLabel(t, 'jpn', 'es')).toBe(expectedJaEs)

    const sample = (id: string, language: string): Book => ({
      ...initial, id, work_id: id, language, created_by: 't1', is_active: true, created_at: '', updated_at: '',
    })
    renderApp(<BookLanguageFilter books={[sample('1', 'jpn'), sample('2', 'ja'), sample('3', 'other')]} value="all" change={() => {}} />, { lang: 'zh-TW' })
    await userEvent.click(screen.getByRole('combobox', { name: '書目語言' }))
    expect(await screen.findAllByRole('option', { name: expectedJaZh })).toHaveLength(1)
    expect(screen.getByRole('option', { name: '其他' })).toBeInTheDocument()
  })
})
