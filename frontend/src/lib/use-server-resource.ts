import { useCallback, useEffect, useMemo, useState } from 'react'
import { isAbortError } from './api'

type Loader<T> = (key: string, signal: AbortSignal) => Promise<T>

export type ResourceOptions = {
  /** 只有同一份資料的不同請求（例如同場對話換語言）才共用此值。預設依完整請求區分。 */
  dataKey?: string
}

type Resource = { key: string; dataKey: string }

type Result<T> = {
  request: Resource
  data: T | undefined
  error: unknown
}

// 重新整理失敗時保留同一份資料。錯誤只屬於原本的請求。
function visibleResult<T>(result: Result<T> | undefined, request: Resource | null) {
  if (!request || result?.request.dataKey !== request.dataKey) return { data: undefined, error: undefined }
  return { data: result.data, error: result.request.key === request.key ? result.error : undefined }
}

export function useServerResource<T>(key: string | null, load: Loader<T>, { dataKey }: ResourceOptions = {}) {
  const [result, setResult] = useState<Result<T>>()
  const [version, setVersion] = useState(0)
  const request = useMemo(
    () => key === null ? null : { key, dataKey: dataKey ?? key, load, version },
    [key, dataKey, load, version],
  )

  useEffect(() => {
    if (request === null) return
    const ctrl = new AbortController()
    const read = async () => {
      try {
        const data = await request.load(request.key, ctrl.signal)
        if (ctrl.signal.aborted) return
        setResult({ request, data, error: undefined })
      } catch (error) {
        if (ctrl.signal.aborted) return
        setResult((previous) => {
          const retained = visibleResult(previous, request)
          return { request, data: retained.data, error: isAbortError(error) ? retained.error : error }
        })
      }
    }

    void read()
    return () => ctrl.abort()
  }, [request])

  const reload = useCallback(() => {
    if (key !== null) setVersion((n) => n + 1)
  }, [key])
  const loading = request !== null && result?.request !== request
  return { ...visibleResult(result, request), loading, reload }
}
