import { useCallback, useEffect, useRef, useState } from 'react'
import { api, isAbortError, isApiError, isInvalidCursor, type ApiError } from '@/lib/api'
import type { Page } from '@/lib/types'

export type FetchState<T> = {
  data: T | undefined
  error: ApiError | undefined
  loading: boolean
  reload: () => void
}

function useAsyncFetch<T>(
  path: string | null,
  load: (path: string, signal: AbortSignal) => Promise<T>,
): FetchState<T> {
  const [data, setData] = useState<T>()
  const [error, setError] = useState<ApiError>()
  const [loading, setLoading] = useState(path !== null)
  const [tick, setTick] = useState(0)

  useEffect(() => {
    if (path === null) return
    const ctrl = new AbortController()
    setLoading(true)
    load(path, ctrl.signal)
      .then((d) => {
        setData(d)
        setError(undefined)
      })
      .catch((e: unknown) => {
        if (isAbortError(e)) return
        setError(isApiError(e) ? e : undefined)
      })
      .finally(() => {
        if (!ctrl.signal.aborted) setLoading(false)
      })
    return () => ctrl.abort()
  }, [path, tick, load])

  const reload = useCallback(() => {
    if (path !== null) setLoading(true)
    setTick((n) => n + 1)
  }, [path])
  return { data, error, loading, reload }
}

export function useFetch<T>(path: string | null): FetchState<T> {
  return useAsyncFetch<T>(path, api.get)
}

export function useTextFetch(path: string | null): FetchState<string> {
  return useAsyncFetch<string>(path, api.getText)
}

export type PagedState<T, P extends Page<T>> = {
  items: T[] | undefined
  page: P | undefined
  error: ApiError | undefined
  moreError: ApiError | undefined
  loading: boolean
  loadingMore: boolean
  hasMore: boolean
  loadMore: () => void
  reload: () => void
}

export function usePagedFetch<T, P extends Page<T> = Page<T>>(path: string | null): PagedState<T, P> {
  const [loaded, setLoaded] = useState<{ path: string | null; pages: P[] }>()
  const [error, setError] = useState<ApiError>()
  const [moreError, setMoreError] = useState<ApiError>()
  const [loading, setLoading] = useState(path !== null)
  const [loadingMore, setLoadingMore] = useState(false)
  const [tick, setTick] = useState(0)
  const ctrl = useRef<AbortController>(undefined)

  useEffect(() => {
    if (path === null) return
    const c = new AbortController()
    ctrl.current = c
    setLoading(true)
    setLoadingMore(false)
    setMoreError(undefined)
    api
      .get<P>(path, c.signal)
      .then((first) => {
        setLoaded({ path, pages: [first] })
        setError(undefined)
      })
      .catch((e: unknown) => {
        if (isAbortError(e)) return
        setError(isApiError(e) ? e : undefined)
      })
      .finally(() => {
        if (!c.signal.aborted) setLoading(false)
      })
    return () => c.abort()
  }, [path, tick])

  const pages = loaded?.path === path ? loaded.pages : undefined
  const last = pages?.[pages.length - 1]
  const cursor = last?.next_cursor ?? null

  const reload = useCallback(() => setTick((n) => n + 1), [])

  const loadMore = useCallback(() => {
    const c = ctrl.current
    if (path === null || !c || c.signal.aborted || cursor === null || loadingMore) return
    if (isInvalidCursor(moreError)) {
      reload()
      return
    }
    setLoadingMore(true)
    setMoreError(undefined)
    const sep = path.includes('?') ? '&' : '?'
    api
      .get<P>(`${path}${sep}cursor=${encodeURIComponent(cursor)}`, c.signal)
      .then((next) =>
        setLoaded((previous) =>
          previous?.path === path ? { path, pages: [...previous.pages, next] } : previous,
        ),
      )
      .catch((e: unknown) => {
        if (isAbortError(e)) return
        setMoreError(isApiError(e) ? e : undefined)
      })
      .finally(() => {
        if (!c.signal.aborted) setLoadingMore(false)
      })
  }, [path, cursor, loadingMore, moreError, reload])

  return {
    items: pages?.flatMap((p) => p.items),
    page: last,
    error,
    moreError,
    loading,
    loadingMore,
    hasMore: cursor !== null,
    loadMore,
    reload,
  }
}
