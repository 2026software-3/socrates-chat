import { useCallback, useEffect, useRef } from 'react'

export function useAbortOnUnmount() {
  const ref = useRef<AbortController>(undefined)
  useEffect(() => {
    ref.current = new AbortController()
    return () => ref.current?.abort()
  }, [])
  return useCallback(() => ref.current?.signal, [])
}
