import { useEffect, useMemo, useRef, useState } from 'react'
import { api, ApiError } from '@/lib/api'
import { usePollJob, usePollState } from '@/lib/ai-jobs'
import type { PollSpec } from '@/lib/poll-store'
import type { ActiveJob } from './active-jobs'

type JobDetail = { status: string; error_code?: string; error_target?: string | null }
export type JobOutcome = { ok: true } | { ok: false; error: unknown }

export function useWatchedJob(
  kind: ActiveJob['kind'],
  matches: (scope: ActiveJob['scope']) => boolean,
  onSettled: (outcome: JobOutcome) => void,
) {
  const [jobId, setJobId] = useState<string | null>(null)
  const handled = useRef(new Set<string>())
  const settled = useRef(onSettled)
  settled.current = onSettled
  const matchRef = useRef(matches)
  matchRef.current = matches

  const active = usePollState<{ jobs: ActiveJob[] }>('active-jobs')
  const activeJob = (active.data?.jobs ?? []).find((j) => j.kind === kind && j.status === 'pending' && matchRef.current(j.scope))
  useEffect(() => {
    if (jobId === null && activeJob && !handled.current.has(activeJob.id)) setJobId(activeJob.id)
  }, [jobId, activeJob])

  const spec = useMemo<PollSpec<JobDetail>>(
    () => ({
      fetch: (signal) => api.get<JobDetail>(`/api/ai-jobs/${jobId}`, signal),
      next: (d) => (d.status === 'pending' ? 'poll-limited' : 'done'),
      retryTransient: true,
      intervalMs: 2000,
      maxMs: 600_000,
    }),
    [jobId],
  )
  const { state: job } = usePollJob(jobId ? `job:${jobId}` : null, spec)

  useEffect(() => {
    if (jobId === null || job.polling) return
    const finish = (outcome: JobOutcome) => {
      handled.current.add(jobId)
      setJobId(null)
      settled.current(outcome)
    }
    if (job.timedOut) finish({ ok: false, error: new ApiError(408, 'request_timeout', '') })
    else if (job.error !== undefined) finish({ ok: false, error: job.error })
    else if (job.data?.status === 'failed') finish({ ok: false, error: new ApiError(502, job.data.error_code ?? 'ai_unavailable', '', job.data.error_target ?? undefined) })
    else if (job.data?.status === 'ready') finish({ ok: true })
  }, [jobId, job])

  return { running: jobId !== null, watch: setJobId }
}
