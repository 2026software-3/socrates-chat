import { useCallback, useMemo, useRef, useState } from 'react'
import { api, isApiError, type ApiError } from '@/lib/api'
import { usePollJob } from '@/lib/ai-jobs'
import { wakeAiJobs } from '@/lib/ai-jobs-events'
import type { PollSpec } from '@/lib/poll-store'
import type { RadarView } from '@/lib/types'

const RADAR_POLL_MS = 2000
const RADAR_MAX_POLL_MS = 90_000

export type RadarState =
  | { kind: 'loading'; initial: boolean }
  | { kind: 'loaded'; radar: RadarView }
  | { kind: 'timeout' }
  | { kind: 'error'; error: ApiError | undefined }

type Options = { pollMs?: number; maxPollMs?: number }

export function useRadar(conversationId: string, { pollMs = RADAR_POLL_MS, maxPollMs = RADAR_MAX_POLL_MS }: Options = {}) {
  const [starting, setStarting] = useState(false)
  const [startError, setStartError] = useState<unknown>()
  // 按鈕停用要等下一次渲染才生效；用 ref 擋掉同一輪事件裡的重複送出
  const busy = useRef(false)
  const loadedOnce = useRef(false)

  const spec = useMemo<PollSpec<RadarView>>(
    () => ({
      fetch: (signal) => api.get<RadarView>(`/api/conversations/${conversationId}/radar`, signal),
      next: (r) => (!r.exploration && r.status === 'pending' && !r.retryable ? 'poll-limited' : 'done'),
      intervalMs: pollMs,
      maxMs: maxPollMs,
    }),
    [conversationId, pollMs, maxPollMs],
  )
  const { state: poll, restart } = usePollJob(`radar:${conversationId}`, spec)
  if (poll.data) loadedOnce.current = true

  const state: RadarState = poll.error !== undefined
    ? { kind: 'error', error: isApiError(poll.error) ? poll.error : undefined }
    : poll.timedOut ? { kind: 'timeout' }
    : poll.data ? { kind: 'loaded', radar: poll.data }
    : { kind: 'loading', initial: !loadedOnce.current }

  const check = useCallback(() => {
    setStartError(undefined)
    restart({})
  }, [restart])

  const start = useCallback(async () => {
    if (busy.current) return
    busy.current = true
    setStarting(true)
    setStartError(undefined)
    try {
      const radar = await api.post<RadarView>(`/api/conversations/${conversationId}/radar/retry`)
      restart({ data: radar })
      wakeAiJobs()
    } catch (e) {
      setStartError(e)
      if (isApiError(e) && e.status === 409) restart({})
    } finally {
      busy.current = false
      setStarting(false)
    }
  }, [conversationId, restart])

  return { state, check, start, starting, startError }
}
