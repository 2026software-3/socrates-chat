import { useEffect, useMemo, useRef, useState } from 'react'
import { ChevronDown, Users } from 'lucide-react'
import { Button } from '@/components/vedute/button'
import { StackBar } from '@/components/vedute/stack-bar'
import { ConfirmDialog, ConfirmFact } from '@/features/chat/confirm-dialog'
import { useI18n, useT } from '@/i18n'
import type { ActiveJob } from '@/features/jobs/active-jobs'
import { api } from '@/lib/api'
import { wakeAiJobs } from '@/lib/ai-jobs-events'
import { usePollState } from '@/lib/ai-jobs'
import type { TopicDistribution } from '@/lib/types'

/**
 * 活動內一個題目的「主張分布」：每列是一種主張（AI 把意思相近的歸成一群並命名），
 * 顯示人數與比例；展開可看這群人的核心理由（AI 總結的文字，沒有姓名與原文）。
 * 分組由 AI 完成，可能不夠穩定，所以教師可以按「重新分組」。
 */
export function ClaimGroups({ topic, onChanged, canRegroup, activityId, activityTitle }: { activityTitle: string; topic: TopicDistribution; activityId: string; onChanged: () => void; canRegroup: boolean }) {
  const t = useT()
  const { lang } = useI18n()
  const pct = useMemo(() => new Intl.NumberFormat(lang, { style: 'percent', maximumFractionDigits: 0 }), [lang])
  const [pending, setPending] = useState(false)
  const [confirming, setConfirming] = useState(false)
  const [error, setError] = useState<unknown>()
  const total = topic.claims.reduce((n, group) => n + group.count, 0)
  const groups = topic.claims.map((group) => ({
    ...group,
    label: group.other ? t('dashboard.claims.other') : (group.name ?? ''),
    percentage: pct.format(total > 0 ? group.count / total : 0),
  }))

  // 重新分組是背景工作（S-20）：切頁也照跑，進度由全域追蹤器顯示。這裡只看這個題目有沒有進行中的重新分組，
  // 它結束（成功或失敗）時重新載入儀表板；失敗另由全域通知說明。
  const active = usePollState<{ jobs: ActiveJob[] }>('active-jobs')
  const running = (active.data?.jobs ?? []).some(
    (j: ActiveJob) => j.kind === 'regroup' && j.status === 'pending' && j.scope.activity_id === activityId && j.scope.topic_id === topic.topic_id,
  )
  const wasRunning = useRef(false)
  useEffect(() => {
    if (wasRunning.current && !running) onChanged()
    wasRunning.current = running
  }, [running, onChanged])

  async function regroup() {
    setPending(true)
    setError(undefined)
    try {
      await api.post('/api/dashboard/class/regroup', { activity_id: activityId, topic_id: topic.topic_id })
      setConfirming(false)
      // 202：背景工作已登記，叫全域追蹤器馬上查；舊版 204 代表已經同步完成
      wakeAiJobs()
      onChanged()
    } catch (e) {
      setError(e)
    } finally {
      setPending(false)
    }
  }

  return (
    <div className="space-y-3">
      {groups.length === 0 ? (
        <p className="type-note border border-dashed border-ink-faint p-4 text-center text-ink-soft">{t('dashboard.claims.empty')}</p>
      ) : (
        <>
          <StackBar
            className="min-w-0 wrap-anywhere [&_li]:min-w-0 [&_li]:items-baseline [&_li>span:last-child]:shrink-0"
            ariaLabel={t('dashboard.claims')}
            segments={groups.map(({ label, count }) => ({ label, value: count }))}
          />
          <ul aria-label={t('dashboard.claims')} className="grid items-start gap-3 md:grid-cols-2 xl:grid-cols-3">
            {groups.map(({ label, other, name, count, percentage, reasons }) => {
              const header = (
                <>
                  <span className="min-w-0 flex-1 wrap-anywhere">{label}</span>
                  <span className="type-note whitespace-nowrap text-ink-soft">
                    {count}<span className="ml-1">({percentage})</span>
                  </span>
                </>
              )
              const layout = 'type-body-strong flex min-h-11 flex-wrap items-center gap-x-2 gap-y-1 p-2'
              return (
                <li key={other ? '__other__' : name} data-testid="claim-group" className="min-w-0 border border-ink-faint">
                  {reasons.length === 0 ? (
                    <div className={layout}>{header}</div>
                  ) : (
                    <details className="group">
                      <summary className={`${layout} cursor-pointer list-none focus-visible:outline-2 focus-visible:outline-solid -outline-offset-2 focus-visible:outline-chalk`}>
                        {header}
                        <ChevronDown className="size-4 shrink-0 group-open:rotate-180" aria-hidden="true" />
                      </summary>
                      <div className="space-y-1 border-t border-ink-faint p-3">
                        <p className="type-note text-ink-soft">{t('dashboard.claims.reasons')}</p>
                        <ul className="type-note list-disc space-y-1 pl-5 text-ink">
                          {reasons.map((reason) => <li key={reason} className="wrap-anywhere">{reason}</li>)}
                        </ul>
                      </div>
                    </details>
                  )}
                </li>
              )
            })}
          </ul>
        </>
      )}
      {topic.ungrouped > 0 ? (
        <p role="status" className="type-note text-ink-soft">
          {t('dashboard.claims.ungrouped', { count: topic.ungrouped })}
        </p>
      ) : null}
      {canRegroup && (topic.claims.length > 0 || topic.ungrouped > 0) ? (
        <div className="space-y-2">
          <p className="type-note text-ink-soft">{t('dashboard.claims.regroupHelp')}</p>
          <Button variant="quiet" className="focus-visible:outline-solid" disabled={pending || running} onClick={() => { setError(undefined); setConfirming(true) }}>
            <Users aria-hidden="true" />
            {pending || running ? t('dashboard.claims.regrouping') : t('dashboard.claims.regroup')}
          </Button>
          <ConfirmDialog
            open={confirming}
            onOpenChange={setConfirming}
            title={t('dashboard.claims.regroupTitle')}
            description={t('dashboard.claims.regroupBody', { title: topic.title })}
            confirmLabel={t('dashboard.claims.regroup')}
            pending={pending}
            error={error}
            onConfirm={() => void regroup()}
          >
            <ConfirmFact label={t('teacher.activities.fact.title')}>{activityTitle}</ConfirmFact>
            <span className="type-note text-ink-soft">{t('dashboard.claims.regroupNote')}</span>
          </ConfirmDialog>
        </div>
      ) : null}
    </div>
  )
}
