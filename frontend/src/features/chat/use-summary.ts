import { useCallback, useMemo, useState } from 'react'
import { useAccountLanguage } from '@/auth/auth-context'
import { api, isApiError, type ApiError } from '@/lib/api'
import { usePollJob } from '@/lib/ai-jobs'
import { wakeAiJobs } from '@/lib/ai-jobs-events'
import type { PollSpec } from '@/lib/poll-store'
import type { SummaryView } from '@/lib/types'

const SUMMARY_POLL_MS = 2000
const SUMMARY_MAX_POLL_MS = 90_000

type SummaryState =
  | { kind: 'pending' }
  | { kind: 'ready'; summary: SummaryView }
  | { kind: 'failed' }
  | { kind: 'timeout' }
  | { kind: 'error'; error: ApiError | undefined }

type Options = { pollMs?: number; maxPollMs?: number }

export function useSummary(conversationId: string, { pollMs = SUMMARY_POLL_MS, maxPollMs = SUMMARY_MAX_POLL_MS }: Options = {}) {
  const accountLanguage = useAccountLanguage()
  const [retrying, setRetrying] = useState(false)
  const [retryError, setRetryError] = useState<unknown>()

  const spec = useMemo<PollSpec<SummaryView>>(
    () => ({
      fetch: (signal) => api.get<SummaryView>(`/api/conversations/${conversationId}/summary`, signal),
      next: (s) => (s.status === 'ready' ? (s.translation_pending ? 'poll' : 'done') : s.status === 'failed' ? 'done' : 'poll-limited'),
      intervalMs: pollMs,
      maxMs: maxPollMs,
    }),
    [conversationId, pollMs, maxPollMs],
  )
  const { state: poll, restart } = usePollJob(accountLanguage ? `summary:${conversationId}:${accountLanguage}` : null, spec)

  const state: SummaryState = poll.error !== undefined
    ? { kind: 'error', error: isApiError(poll.error) ? poll.error : undefined }
    : poll.data?.status === 'ready' ? { kind: 'ready', summary: poll.data }
    : poll.data?.status === 'failed' ? { kind: 'failed' }
    : poll.timedOut ? { kind: 'timeout' }
    : { kind: 'pending' }

  const check = useCallback(() => restart({}), [restart])

  const retry = useCallback(async () => {
    setRetrying(true)
    setRetryError(undefined)
    try {
      await api.post(`/api/conversations/${conversationId}/summary/retry`)
      wakeAiJobs()
      check()
    } catch (e) {
      setRetryError(e)
    } finally {
      setRetrying(false)
    }
  }, [conversationId, check])

  return { state, check, retry, retrying, retryError }
}
