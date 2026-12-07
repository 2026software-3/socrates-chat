import { useEffect, useMemo, useRef, useState } from 'react'
import { Button } from '@/components/ui/button'
import { ConfirmDialog } from '@/components/vedute/confirm-dialog'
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
export function ClaimGroups({ topic, onChanged, canRegroup, activityId }: { topic: TopicDistribution; activityId: string; onChanged: () => void; canRegroup: boolean }) {
  const t = useT()
  const { lang } = useI18n()
  const pct = useMemo(() => new Intl.NumberFormat(lang, { style: 'percent', maximumFractionDigits: 0 }), [lang])
  const [pending, setPending] = useState(false)
  const [confirming, setConfirming] = useState(false)
  const [error, setError] = useState<unknown>()
  const total = topic.claims.reduce((n, g) => n + g.count, 0)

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
    <section className="space-y-3">
      <h4 className="text-sm font-medium">{t('dashboard.claims')}</h4>
      {topic.claims.length === 0 ? (
        <p className="text-muted-foreground rounded-md border border-dashed p-4 text-center text-sm">{t('dashboard.claims.empty')}</p>
      ) : (
        <ul aria-label={t('dashboard.claims')} className="space-y-2">
          {topic.claims.map((g) => {
            const share = total > 0 ? g.count / total : 0
            const name = g.other ? t('dashboard.claims.other') : (g.name ?? '')
            return (
              <li key={g.other ? '__other__' : g.name} data-testid="claim-group" className="rounded-md border">
                <details className="group">
                  <summary className="grid cursor-pointer list-none grid-cols-[minmax(5rem,9rem)_1fr_4.75rem] items-center gap-x-3 p-2.5 text-sm">
                    <span className="font-medium break-words">{name}</span>
                    <span className="bg-muted h-3 overflow-hidden rounded-full" aria-hidden>
                      <span className="bg-primary block h-full rounded-full" style={{ width: `${share * 100}%` }} />
                    </span>
                    <span className="text-right tabular-nums">
                      {g.count}
                      <span className="text-muted-foreground ml-1">({pct.format(share)})</span>
                    </span>
                  </summary>
                  <div className="space-y-4 border-t p-3">
                    {g.reasons.length > 0 ? (
                      <div className="space-y-1">
                        <p className="text-muted-foreground text-xs font-medium">{t('dashboard.claims.reasons')}</p>
                        <ul className="list-disc space-y-1 pl-5 text-sm">
                          {g.reasons.map((r) => (
                            <li key={r} className="break-words">
                              {r}
                            </li>
                          ))}
                        </ul>
                      </div>
                    ) : null}
                  </div>
                </details>
              </li>
            )
          })}
        </ul>
      )}
      {topic.ungrouped > 0 ? (
        <p role="status" className="text-muted-foreground text-xs">
          {t('dashboard.claims.ungrouped', { count: topic.ungrouped })}
        </p>
      ) : null}
      {canRegroup && (topic.claims.length > 0 || topic.ungrouped > 0) ? (
        <div className="space-y-2">
          <p className="text-muted-foreground text-xs">{t('dashboard.claims.regroupHelp')}</p>
          <Button variant="outline" size="sm" disabled={pending || running} onClick={() => { setError(undefined); setConfirming(true) }}>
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
            <span className="text-muted-foreground">{t('dashboard.claims.regroupNote')}</span>
          </ConfirmDialog>
        </div>
      ) : null}
    </section>
  )
}
