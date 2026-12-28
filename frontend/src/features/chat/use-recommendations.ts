import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { api, isApiError } from '@/lib/api'
import { usePollJob } from '@/lib/ai-jobs'
import { wakeAiJobs } from '@/lib/ai-jobs-events'
import type { PollSpec } from '@/lib/poll-store'
import type { RecommendationView } from '@/lib/types'

export type RecommendationTiming = { pollMs?: number; maxPollMs?: number }

export function useRecommendations(conversationId: string, { pollMs = 2000, maxPollMs = 90_000 }: RecommendationTiming = {}) {
  const busy = useRef(false)
  const [retrying, setRetrying] = useState(false)
  const [retryError, setRetryError] = useState<unknown>()
  const spec = useMemo<PollSpec<RecommendationView>>(() => ({
    fetch: (signal) => api.get<RecommendationView>(`/api/conversations/${conversationId}/recommendations`, signal),
    next: (data) => data.status === 'pending' || data.status === 'waiting_for_summary' ? 'poll-limited' : 'done',
    intervalMs: pollMs,
    maxMs: maxPollMs,
  }), [conversationId, pollMs, maxPollMs])
  const { state, restart } = usePollJob(`recommendations:${conversationId}`, spec)
  const coolingDown = useRetryCooldown(state.data?.retry_at)
  const check = useCallback(() => {
    setRetryError(undefined)
    restart({})
  }, [restart])
  const request = useCallback(async () => {
    const data = state.data
    if (busy.current || !data) return
    const initial = data.status === 'not_started'
    if (!initial && (coolingDown || !data.can_retry || (data.status !== 'failed' && data.status !== 'interrupted'))) return
    busy.current = true
    setRetrying(true)
    setRetryError(undefined)
    try {
      const path = `/api/conversations/${conversationId}/recommendations`
      const next = await api.post<RecommendationView>(initial ? path : `${path}/retry`)
      restart({ data: next.status === 'pending' ? { ...next, teacher_reference_list: data.teacher_reference_list } : next })
      wakeAiJobs()
    } catch (error) {
      setRetryError(error)
      // Another tab may already have started a job, or extended its cooldown.
      if (isApiError(error) && (error.status === 409 || error.status === 429)) restart({})
    } finally {
      busy.current = false
      setRetrying(false)
    }
  }, [conversationId, state.data, coolingDown, restart])
  return { state, check, request, retrying, retryError, coolingDown }
}

function useRetryCooldown(retryAt: string | null | undefined) {
  const [now, setNow] = useState(() => Date.now())
  const deadline = retryAt ? Date.parse(retryAt) : 0
  useEffect(() => {
    if (!deadline || !Number.isFinite(deadline)) return
    const timer = setTimeout(() => setNow(Date.now()), Math.max(0, deadline - Date.now()))
    return () => clearTimeout(timer)
  }, [deadline])
  return deadline > now
}
