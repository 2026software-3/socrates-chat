import { useId, useMemo, useState } from 'react'
import { ChevronDown, Users } from 'lucide-react'
import { Alert } from '@/components/vedute/alert'
import { Button } from '@/components/vedute/button'
import { StackBar } from '@/components/vedute/stack-bar'
import { ConfirmDialog, ConfirmFact } from '@/components/vedute/confirm-dialog'
import { Expand } from '@/components/vedute/expand'
import { InfoHint } from '@/components/vedute/info-hint'
import { type ClaimTone, claimSegments, statedClaims } from '@/lib/claim-segments'
import { errorText, useI18n, useT } from '@/i18n'
import { useWatchedJob } from '@/lib/use-watched-job'
import { useMediaQuery } from '@/hooks/use-media-query'
import { api } from '@/lib/api'
import { wakeAiJobs } from '@/lib/ai-jobs-events'
import type { TopicDistribution } from '@/lib/types'

/** 主張欄頭的 2px 底線與理由卡的 3px 左線：顏色與長條相同，長條是斜線紋的用虛線，讓圖例與欄位對得起來。 */
const CLAIM_RULE: Record<ClaimTone, string> = {
  caeruleum: 'border-caeruleum',
  ochra: 'border-ochra-graphic',
  aerugo: 'border-aerugo',
  'caeruleum-hatch': 'border-dashed border-caeruleum',
  'ochra-hatch': 'border-dashed border-ochra-graphic',
  'aerugo-hatch': 'border-dashed border-aerugo',
  'ink-hatch': 'border-dashed border-ink-soft',
}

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
  const claims = statedClaims(t, topic)
  const segments = claimSegments(t, topic)
  // 比例的分母和長條相同：實質主張加未表態
  const total = segments.reduce((n, segment) => n + segment.value, 0)
  const groups = claims.map((group) => ({
    ...group,
    percentage: pct.format(total > 0 ? group.count / total : 0),
  }))

  const [jobError, setJobError] = useState<unknown>()
  const { running, watch } = useWatchedJob(
    'regroup',
    (scope) => scope.activity_id === activityId && scope.topic_id === topic.topic_id,
    (outcome) => {
      setJobError(outcome.ok ? undefined : outcome.error)
      if (outcome.ok) onChanged()
    },
  )

  async function regroup() {
    setPending(true)
    setJobError(undefined)
    setError(undefined)
    try {
      const accepted = await api.post<{ job_id: string } | undefined>('/api/dashboard/class/regroup', { activity_id: activityId, topic_id: topic.topic_id })
      setConfirming(false)
      if (accepted) watch(accepted.job_id)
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
      {segments.length === 0 ? (
        <p className="type-note border border-dashed border-ink-faint p-4 text-center text-ink-soft">{t('dashboard.claims.empty')}</p>
      ) : (
        <>
          <StackBar
            className="min-w-0"
            ariaLabel={t('dashboard.claims')}
            segments={segments}
          />
          {/* DESIGN.md E12：各主張一欄（桌機三欄、平板兩欄），欄頭是主張名＋人數＋2px 主張色底線，下面是理由卡；
              手機改成可收合段落，預設展開第一段。 */}
          {/* 平板以上每欄用 subgrid 共用「欄頭／理由」兩列：主張名換行較長時，同一排其他欄的底線與第一張理由卡仍對齊 */}
          {groups.length > 0 ? (
            <ul aria-label={t('dashboard.claims')} className="grid items-start gap-x-4 gap-y-5 md:grid-cols-2 md:items-stretch md:gap-y-3 xl:grid-cols-3">
              {groups.map(({ label, other, name, count, percentage, reasons, tone }, index) => (
                <ClaimColumn
                  key={other ? '__other__' : name}
                  label={label}
                  count={count}
                  percentage={percentage}
                  reasons={reasons}
                  rule={CLAIM_RULE[tone]}
                  defaultOpen={index === 0}
                />
              ))}
            </ul>
          ) : null}
        </>
      )}
      {topic.ungrouped > 0 ? (
        <p role="status" className="type-note text-ink-soft">
          {t('dashboard.claims.ungrouped', { count: topic.ungrouped })}
        </p>
      ) : null}
      {canRegroup && (topic.claims.length > 0 || topic.ungrouped > 0) ? (
        <div>
          <div className="flex items-center gap-3">
            <Button variant="quiet" className="focus-visible:outline-solid" disabled={pending || running} onClick={() => { setError(undefined); setConfirming(true) }}>
              <Users aria-hidden="true" />
              {pending || running ? t('dashboard.claims.regrouping') : t('dashboard.claims.regroup')}
            </Button>
            <InfoHint kind="ai" label={t('common.hint.about', { topic: t('dashboard.claims.regroup') })}>{t('dashboard.claims.regroupHelp')}</InfoHint>
          </div>
          {jobError && !running ? <Alert kind="error">{errorText(t, jobError)}</Alert> : null}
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

function ClaimColumn({ label, count, percentage, reasons, rule, defaultOpen }: {
  label: string
  count: number
  percentage: string
  reasons: readonly string[]
  rule: string
  defaultOpen: boolean
}) {
  const t = useT()
  const [open, setOpen] = useState(defaultOpen)
  const id = useId()
  const header = (
    <>
      <span className="type-h3 min-w-0 flex-1 wrap-anywhere text-ink">{label}</span>
      <span className="type-note whitespace-nowrap text-ink-soft">
        {count}<span className="ml-1">({percentage})</span>
      </span>
    </>
  )
  const headerLayout = `flex min-h-11 w-full flex-wrap items-center gap-x-2 gap-y-1 border-b-2 py-2 md:items-end ${rule}`
  // 桌機與平板各欄一律展開；手機才是可收合段落
  const wide = useMediaQuery('(min-width: 768px)')
  const collapsible = !wide && reasons.length > 0
  const expanded = !collapsible || open
  return (
    <li data-testid="claim-group" className="min-w-0 space-y-3 md:row-span-2 md:grid md:grid-rows-subgrid md:space-y-0">
      {collapsible ? (
        <button
          type="button"
          aria-expanded={open}
          aria-controls={open ? id : undefined}
          onClick={() => setOpen((v) => !v)}
          className={`${headerLayout} cursor-pointer text-left focus-visible:outline-2 focus-visible:outline-solid -outline-offset-2 focus-visible:outline-chalk`}
        >
          {header}
          <ChevronDown className={`size-4 shrink-0 ${open ? 'rotate-180' : ''}`} aria-hidden="true" />
        </button>
      ) : <div className={headerLayout}>{header}</div>}
      {reasons.length > 0 ? (
        <Expand open={expanded} id={id}>
          <p className="sr-only">{t('dashboard.claims.reasons')}</p>
          <ol className="space-y-3">
            {reasons.map((reason, rank) => (
              <li key={reason} className={`flex gap-2 border-l-3 bg-surface py-2 pr-2 pl-3 ${rule}`}>
                <span aria-hidden="true" className="type-note shrink-0 text-ink-soft">{rank + 1}.</span>
                <span className="type-body-strong min-w-0 wrap-anywhere text-ink">{reason}</span>
              </li>
            ))}
          </ol>
        </Expand>
      ) : null}
    </li>
  )
}
