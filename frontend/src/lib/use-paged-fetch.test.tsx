import { act, renderHook } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { api, ApiError } from './api'
import { usePagedFetch } from './use-fetch'
import type { Page } from './types'

type ListPage = Page<string> & { total: number }

function page(item: string, next: string | null = null, total = 1): ListPage {
  return { items: [item], next_cursor: next, total }
}

describe('usePagedFetch', () => {
  afterEach(() => { vi.restoreAllMocks() })

  it('appends in order, exposes the last page metadata and replaces the list after reload', async () => {
    const second = page('b', null, 2)
    const get = vi.spyOn(api, 'get')
      .mockResolvedValueOnce(page('a', 'a+/=', 2))
      .mockResolvedValueOnce(second)
      .mockResolvedValueOnce(page('fresh'))
    const { result } = renderHook(() => usePagedFetch<string, ListPage>('/items?q=x'))
    await act(async () => {})
    expect(result.current.hasMore).toBe(true)
    await act(async () => result.current.loadMore())
    expect(result.current).toMatchObject({ items: ['a', 'b'], page: second, hasMore: false })
    await act(async () => result.current.reload())
    expect(result.current.items).toEqual(['fresh'])
    expect(get.mock.calls.map(([url]) => url)).toEqual(['/items?q=x', '/items?q=x&cursor=a%2B%2F%3D', '/items?q=x'])
  })

  it('keeps existing pages on reload failure and clears the error on success', async () => {
    const error = new ApiError(500, 'internal', 'request')
    vi.spyOn(api, 'get')
      .mockResolvedValueOnce(page('old'))
      .mockRejectedValueOnce(error)
      .mockResolvedValueOnce(page('new'))
    const { result } = renderHook(() => usePagedFetch<string>('/items'))
    await act(async () => {})
    await act(async () => result.current.reload())
    expect(result.current).toMatchObject({ items: ['old'], error, moreError: undefined })
    await act(async () => result.current.reload())
    expect(result.current).toMatchObject({ items: ['new'], error: undefined })
  })

  it.each(['internal', 'invalid_cursor'])('retries a later page according to the %s response', async (code) => {
    const invalid = code === 'invalid_cursor'
    const error = new ApiError(invalid ? 400 : 500, code, 'request')
    const get = vi.spyOn(api, 'get')
      .mockResolvedValueOnce(page('first', 'next'))
      .mockRejectedValueOnce(error)
      .mockResolvedValueOnce(page('retry'))
    const { result } = renderHook(() => usePagedFetch<string>('/items'))
    await act(async () => {})
    await act(async () => result.current.loadMore())
    expect(result.current).toMatchObject({ items: ['first'], error: undefined, moreError: error })
    expect(get).toHaveBeenCalledTimes(2)
    await act(async () => result.current.loadMore())
    expect(get.mock.calls[2]?.[0]).toBe(invalid ? '/items' : '/items?cursor=next')
    expect(result.current.items).toEqual(invalid ? ['retry'] : ['first', 'retry'])
    expect(result.current.moreError).toBeUndefined()
  })
})
