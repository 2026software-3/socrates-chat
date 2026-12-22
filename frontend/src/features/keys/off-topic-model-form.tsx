import { useState, type FormEvent } from 'react'
import { Button } from '@/components/vedute/button'
import { ModelFields } from '@/features/keys/ai-settings-page'
import { useT } from '@/i18n'
import type { ModelRef, SystemAiOverview } from '@/lib/types'

/** 管理者選離題檢查用的供應商與模型；驗證由後端在儲存時進行。 */
export function OffTopicModelForm({
  overview,
  listPath,
  busy,
  saving,
  onSave,
  onClear,
}: {
  overview: SystemAiOverview
  listPath: string
  busy: boolean
  saving: boolean
  onSave: (model: ModelRef, saved: () => void) => void
  onClear: (cleared: () => void) => void
}) {
  const t = useT()
  const [edited, setEdited] = useState<ModelRef>()
  const current = overview.off_topic_model
  const value = edited ?? { provider: current?.provider ?? '', model: current?.model ?? '' }
  const reset = () => setEdited(undefined)

  function onSubmit(e: FormEvent) {
    e.preventDefault()
    onSave({ provider: value.provider, model: value.model.trim() }, reset)
  }

  return (
    <form onSubmit={onSubmit} className="space-y-3" aria-label={t('systemAi.offTopic.title')}>
      <h2 className="type-h3 text-ink">{t('systemAi.offTopic.title')}</h2>
      {overview.off_topic_enabled ? null : <p className="type-body text-ink">{t('systemAi.offTopic.disabled')}</p>}
      <p className="type-body text-ink">
        {current
          ? t(current.method === 'decisions' ? 'systemAi.offTopic.usingDecisions' : 'systemAi.offTopic.usingJson', { provider: current.provider_name, model: current.model })
          : t('systemAi.offTopic.usingDefault')}
      </p>
      <ModelFields listPath={listPath} idPrefix="off-topic" value={value} providers={overview.providers} disabled={busy} onChange={(patch) => setEdited({ ...value, ...patch })} />
      <div className="flex flex-wrap gap-2">
        <Button type="submit" disabled={busy || !value.provider || !value.model.trim()}>
          {saving ? t('systemAi.model.saving') : t('systemAi.model.save')}
        </Button>
        {current ? (
          <Button type="button" variant="quiet" disabled={busy} onClick={() => onClear(reset)}>
            {t('systemAi.offTopic.clear')}
          </Button>
        ) : null}
      </div>
      <p className="type-note text-ink-soft">{t('systemAi.offTopic.note')}</p>
    </form>
  )
}
