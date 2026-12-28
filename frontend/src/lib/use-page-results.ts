import { useCallback, useState } from 'react'
import type { ApiError } from './api'
import type { Page } from './types'

/** 管理分頁結果。重讀首頁成功才替換已載入的頁面，後續頁失敗時仍可顯示原列表。 */
export function usePageResults<T, P extends Page<T>>(path: string | null) {
  const [loaded, setLoaded] = useState<{ path: string | null; pages: P[] }>()
  const [failed, setFailed] = useState<{ path: string | null; error: ApiError | undefined }>()
  const [moreError, setMoreError] = useState<ApiError>()

  const receiveFirst = useCallback((first: P) => {
    setLoaded({ path, pages: [first] })
    setFailed(undefined)
  }, [path])

  const failFirst = useCallback((error: ApiError | undefined) => {
    setFailed({ path, error })
  }, [path])

  const append = useCallback((next: P) => {
    setLoaded((previous) => previous?.path === path ? { path, pages: [...previous.pages, next] } : previous)
  }, [path])

  const pages = loaded?.path === path ? loaded.pages : undefined
  const page = pages?.at(-1)
  return {
    items: pages?.flatMap((part) => part.items),
    page,
    cursor: page?.next_cursor ?? null,
    error: failed?.path === path ? failed.error : undefined,
    moreError,
    receiveFirst,
    failFirst,
    append,
    setMoreError,
  }
}
