import { Trophy } from 'lucide-react'
import { Alert } from '@/components/vedute/alert'
import { useI18n } from '@/i18n'

export function AchievementsPreview() {
  const { t } = useI18n()
  return (
    <section className="space-y-4">
      <h2 className="type-h2">{t('tasks.achievementsTitle')}</h2>
      <div aria-hidden="true" className="flex items-center gap-3">
        <span className="type-note text-ink-soft">{t('tasks.achievementsMeter')}</span>
        <span className="h-2 w-1/2 max-w-106 rounded-full bg-ink-faint" />
      </div>
      <Alert>{t('tasks.achievementsUnavailable')}</Alert>
      <div aria-hidden="true" className="grid grid-cols-2 gap-3 md:grid-cols-3 lg:grid-cols-4">
        {Array.from({ length: 6 }, (_, index) => (
          <div key={index} className="flex min-h-42 flex-col gap-3 border border-ink-faint bg-paper p-4">
            <Trophy className="size-5 text-ochra" />
            <span className="h-4 w-3/4 bg-paper-deep" />
            <span className="h-3 w-1/2 bg-paper-deep" />
            <span className="mt-auto h-3 w-1/3 self-end bg-paper-deep" />
          </div>
        ))}
      </div>
    </section>
  )
}
