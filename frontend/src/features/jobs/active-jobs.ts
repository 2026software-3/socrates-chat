import { useCallback, useEffect, useMemo, useRef } from 'react'
import { api } from '@/lib/api'
import { AI_JOBS_WAKE_EVENT } from '@/lib/ai-jobs-events'
import { AI_USAGE_STALE_EVENT } from '@/lib/ai-usage-events'
import { usePollJob } from '@/lib/ai-jobs'
import type { PollSpec } from '@/lib/poll-store'

export type ActiveJob = {
  id: string
  kind: 'reply' | 'summary' | 'radar' | 'argument_tree' | 'summary_translation' | 'regroup' | 'summary_translation_view' | 'topic_dimensions' | 'achievement_translation' | 'classroom_ai_verify'
  status: 'pending' | 'ready' | 'failed'
  label_key: string
  scope: { conversation_id?: string; activity_id?: string; topic_id?: string; classroom_id?: string; achievement_id?: string }
  started_at: string
  finished_at: string | null
  retryable: boolean
}
type ActiveJobs = { jobs: ActiveJob[] }

const ACTIVE_POLL_MS = 2000
const WAKE_DELAY_MS = 300

export function jobPath(job: ActiveJob): string {
  const { classroom_id, activity_id } = job.scope
  if (job.kind === 'regroup' && classroom_id && activity_id) return `/teacher/classrooms/${classroom_id}/activities/${activity_id}`
  if (job.kind === 'summary_translation_view' && classroom_id) return `/teacher/classrooms/${classroom_id}/conversations/${job.scope.conversation_id}`
  if (job.kind === 'topic_dimensions') return '/teacher/topics'
  if (job.kind === 'classroom_ai_verify' && classroom_id) return `/teacher/classrooms/${classroom_id}/ai`
  if (job.kind === 'achievement_translation') return '/admin/achievements'
  return `/conversations/${job.scope.conversation_id}`
}

export function useActiveJobs(pathname: string) {
  const spec = useMemo<PollSpec<ActiveJobs>>(
    () => ({
      fetch: (signal) => api.get<ActiveJobs>('/api/ai-jobs/active', signal),
      next: (d) => (d.jobs.some((j) => j.status === 'pending') ? 'poll' : 'done'),
      intervalMs: ACTIVE_POLL_MS,
      maxMs: Number.POSITIVE_INFINITY,
    }),
    [],
  )
  const { state, restart } = usePollJob('active-jobs', spec)
  const refresh = useCallback(() => restart({ keep: true }), [restart])

  const lastPath = useRef(pathname)
  useEffect(() => {
    if (lastPath.current === pathname) return
    lastPath.current = pathname
    refresh()
  }, [pathname, refresh])

  useEffect(() => {
    let timer: ReturnType<typeof setTimeout> | undefined
    const wake = () => {
      clearTimeout(timer)
      timer = setTimeout(refresh, WAKE_DELAY_MS)
    }
    window.addEventListener(AI_JOBS_WAKE_EVENT, wake)
    window.addEventListener(AI_USAGE_STALE_EVENT, wake)
    return () => {
      window.removeEventListener(AI_JOBS_WAKE_EVENT, wake)
      window.removeEventListener(AI_USAGE_STALE_EVENT, wake)
      clearTimeout(timer)
    }
  }, [refresh])

  const jobs = useMemo(() => state.data?.jobs ?? [], [state.data])
  return { jobs, refresh }
}
