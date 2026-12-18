import { useCallback, useEffect, useMemo, useState } from 'react'
import { isAbortError } from './api'
import { whileVisible } from './while-visible'

type Loader<T> = (key: string, signal: AbortSignal) => Promise<T>

type Result<T> = {
  request: { key: string; load: Loader<T> }
  data: T | undefined
  error: unknown
}

// Keep the last successful value during revalidation.
export function useServerResource<T>(key: string | null, load: Loader<T>) {
  const [result, setResult] = useState<Result<T>>()
  const [version, setVersion] = useState(0)
  const request = useMemo(() => key === null ? null : { key, load, version }, [key, load, version])

  useEffect(() => {
    if (request === null) return
    let settled = false

    return whileVisible(() => {
      const ctrl = new AbortController()
      const read = async () => {
        try {
          const data = await request.load(request.key, ctrl.signal)
          if (ctrl.signal.aborted) return
          settled = true
          setResult({ request, data, error: undefined })
        } catch (error) {
          if (ctrl.signal.aborted) return
          settled = true
          setResult((previous) => ({
            request,
            data: previous?.data,
            error: isAbortError(error) ? previous?.error : error,
          }))
        }
      }

      if (!settled) void read()
      return () => ctrl.abort()
    })
  }, [request])

  const reload = useCallback(() => {
    if (key !== null) setVersion((n) => n + 1)
  }, [key])
  const loading = request !== null && result?.request !== request
  return { data: result?.data, error: result?.error, loading, reload }
}
