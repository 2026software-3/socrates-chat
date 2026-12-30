import { useInterval } from '@/lib/use-interval'
import { useEffect, useRef, useState } from 'react'
import { Link, useLocation, useNavigate } from 'react-router'
import { Skeleton } from '@/components/vedute/skeleton'
import { useToast } from '@/components/vedute/toast-context'
import { jobPath, useActiveJobs, type ActiveJob } from '@/features/jobs/active-jobs'
import { useT, type MessageKey, type TFunction } from '@/i18n'

function jobName(t: TFunction, job: ActiveJob) {
  return t(job.label_key as MessageKey)
}

function elapsedText(t: TFunction, startedAt: string, now: number) {
  const secs = Math.max(0, Math.floor((now - Date.parse(startedAt)) / 1000))
  return secs < 60 ? t('jobs.elapsed', { n: secs }) : t('jobs.elapsedMinutes', { n: Math.floor(secs / 60) })
}

function useNow(active: boolean) {
  const [now, setNow] = useState(() => Date.now())
  useInterval(() => setNow(Date.now()), active ? 1000 : null)
  return now
}

const noticePrefix = (path: string) => `job:${path}:`
/** 同一件工作重做一次也是同一個 id，舊的失敗通知才會被新的結果取代。 */
const noticeId = (job: ActiveJob) => `${noticePrefix(jobPath(job))}${job.kind}:${JSON.stringify(job.scope)}`

function useFinishedToasts(jobs: ActiveJob[], pathname: string) {
  const t = useT()
  const toast = useToast()
  const navigate = useNavigate()
  const seen = useRef<Map<string, ActiveJob['status']>>(new Map())

  useEffect(() => {
    // 已經到了那一頁，結果就在眼前
    toast.dismiss((id) => String(id).startsWith(noticePrefix(pathname)))
    for (const job of jobs) {
      const before = seen.current.get(job.id)
      seen.current.set(job.id, job.status)
      if (job.status === 'pending') {
        if (before !== 'pending') toast.dismiss(noticeId(job))
        continue
      }
      if (before !== 'pending') continue
      const path = jobPath(job)
      if (pathname === path) continue
      const name = jobName(t, job)
      const options = { id: noticeId(job), background: true, action: { label: t('jobs.open'), onClick: () => void navigate(path) } }
      if (job.status === 'ready') toast.success(t('jobs.done', { name }), options)
      else toast.error(t('jobs.failed', { name }), options)
    }
  }, [jobs, pathname, t, navigate, toast])
}

export function AiJobsIndicator() {
  const t = useT()
  const { pathname } = useLocation()
  const { jobs, interrupted, refresh } = useActiveJobs(pathname)
  useFinishedToasts(jobs, pathname)
  const pending = jobs.filter((j) => j.status === 'pending')
  const [open, setOpen] = useState(false)
  const now = useNow(!interrupted && open && pending.length > 0)

  if (interrupted && pending.length > 0) {
    return (
      <div role="status" className="type-note px-4 py-2 md:px-7 lg:px-10">
        <button type="button" className="underline" onClick={refresh}>{t('jobs.interrupted')}</button>
      </div>
    )
  }

  if (pending.length === 0) return null
  return (
    <div role="status" aria-live="polite">
      {pending.length > 0 && (
        <div className="border-b border-ink-faint bg-paper px-4 py-2 md:px-7 lg:px-10">
          <button
            type="button"
            aria-expanded={open}
            onClick={() => setOpen((v) => !v)}
            className="type-control inline-flex items-center gap-2 text-ink"
          >
            <Skeleton className="h-2 w-8" />
            {t('jobs.indicator', { n: pending.length })}
          </button>
          {open && (
            <div className="mt-2">
              <p className="type-note text-ink-soft">{t('jobs.leaveHint')}</p>
              <ul aria-label={t('jobs.panelTitle')} className="mt-1 flex flex-col gap-1">
                {pending.map((job) => (
                  <li key={job.id} className="type-note flex flex-wrap items-baseline gap-x-3">
                    <Link to={jobPath(job)} className="text-ink underline">
                      {jobName(t, job)}
                    </Link>
                    <span className="text-ink-soft">{elapsedText(t, job.started_at, now)}</span>
                  </li>
                ))}
              </ul>
            </div>
          )}
        </div>
      )}
    </div>
  )
}
