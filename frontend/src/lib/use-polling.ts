import { useEffect, useEffectEvent } from 'react'
import { isAbortError } from './api'
import { whileVisible } from './while-visible'

type PollOptions = {
  key?: string
  immediate?: boolean
  onError?: (error: unknown) => void
}

// Schedule the next request after the current one settles.
export function usePolling(
  poll: (signal: AbortSignal) => Promise<void>,
  delay: number | null,
  { key, immediate = false, onError }: PollOptions = {},
) {
  const run = useEffectEvent(poll)
  const report = useEffectEvent((error: unknown) => onError?.(error))

  useEffect(() => {
    if (delay === null) return
    return whileVisible(() => {
      const ctrl = new AbortController()
      let timer: ReturnType<typeof setTimeout>
      const tick = async () => {
        if (ctrl.signal.aborted) return
        try {
          await run(ctrl.signal)
        } catch (error) {
          if (!ctrl.signal.aborted && !isAbortError(error)) report(error)
        } finally {
          if (!ctrl.signal.aborted) timer = setTimeout(() => void tick(), delay)
        }
      }

      if (immediate) void tick()
      else timer = setTimeout(() => void tick(), delay)
      return () => {
        clearTimeout(timer)
        ctrl.abort()
      }
    })
  }, [delay, immediate, key])
}
