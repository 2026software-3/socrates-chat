import { Users } from 'lucide-react'
import { Meta } from '@/components/vedute/meta'
import { StackBar } from '@/components/vedute/stack-bar'
import { useT } from '@/i18n'
import type { ListedActivity } from '@/lib/types'

/** Figma E31：人數圖示＋96×8 長條＋「22／28」。 */
export function Participation({ activity }: { activity: ListedActivity }) {
  const t = useT()
  const { students_participating: count, students_total: total } = activity
  return (
    <Meta
      variant="bibliographic"
      icon={Users}
      value={(
        <span className="inline-flex items-center gap-1.5">
          <StackBar
            size="sm"
            showLegend={false}
            ariaLabel={t('teacher.activities.participation', { count, total })}
            segments={[
              { label: 'participating', value: count, tone: 'caeruleum' },
              { label: 'remaining', value: total - count, tone: 'track' },
            ]}
            className="w-24 shrink-0"
          />
          <span aria-hidden="true">{t('teacher.activities.participationRatio', { count, total })}</span>
        </span>
      )}
    />
  )
}
