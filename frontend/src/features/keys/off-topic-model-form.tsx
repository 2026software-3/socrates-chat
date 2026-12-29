import { useState, type FormEvent } from 'react'
import { Button } from '@/components/vedute/button'
import { InfoHint } from '@/components/vedute/info-hint'
import { FallbackFields, ModelFields } from '@/features/keys/ai-settings-page'
import { useT } from '@/i18n'
import type { ModelRef, OffTopicModelItem, SystemAiOverview } from '@/lib/types'

export type OffTopicModelBody = ModelRef & { fallbacks: ModelRef[] }

const refOf = ({ provider, model }: ModelRef): ModelRef => ({ provider, model })
const trimmed = ({ provider, model }: ModelRef): ModelRef => ({ provider, model: model.trim() })

/** 管理者選離題檢查用的主模型與備援；驗證由後端在儲存時進行。 */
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
  onSave: (body: OffTopicModelBody, saved: () => void) => void
  onClear: (cleared: () => void) => void
}) {
  const t = useT()
  const [edited, setEdited] = useState<OffTopicModelBody>()
  const current = overview.off_topic_model
  const value = edited ?? {
    ...(current ? refOf(current) : { provider: '', model: '' }),
    fallbacks: current?.fallbacks.map(refOf) ?? [],
  }
  const filled = [value, ...value.fallbacks].every((m) => m.provider && m.model.trim())
  const reset = () => setEdited(undefined)
  const using = (m: OffTopicModelItem) =>
    t(m.method === 'decisions' ? 'systemAi.offTopic.decisions' : 'systemAi.offTopic.json', { provider: m.provider_name, model: m.model })

  function onSubmit(e: FormEvent) {
    e.preventDefault()
    onSave({ ...trimmed(value), fallbacks: value.fallbacks.map(trimmed) }, reset)
  }

  return (
    <form onSubmit={onSubmit} className="space-y-3" aria-label={t('systemAi.offTopic.title')}>
      <div className="flex items-center gap-2">
        <h2 className="type-h3 text-ink">{t('systemAi.offTopic.title')}</h2>
        <InfoHint label={t('common.hint.about', { topic: t('systemAi.offTopic.title') })}>{t('systemAi.offTopic.help')}</InfoHint>
      </div>
      {overview.off_topic_enabled ? null : <p className="type-body text-ink">{t('systemAi.offTopic.disabled')}</p>}
      <p className="type-body text-ink">
        {current
          ? t('systemAi.offTopic.using', { model: using(current) }) +
            (current.fallbacks.length ? t('systemAi.source.fallbacks', { list: current.fallbacks.map(using).join('、') }) : '')
          : t('systemAi.offTopic.usingDefault')}
      </p>
      <ModelFields
        listPath={listPath}
        legend={t('aiSettings.primary')}
        idPrefix="off-topic"
        value={value}
        providers={overview.providers}
        disabled={busy}
        onChange={(patch) => setEdited({ ...value, ...patch })}
      />
      <FallbackFields
        listPath={listPath}
        help={t('systemAi.offTopic.fallbackHelp')}
        idPrefix="off-topic-fallback"
        level={3}
        value={value.fallbacks}
        providers={overview.providers}
        disabled={busy}
        onChange={(fallbacks) => setEdited({ ...value, fallbacks })}
      />
      <div className="flex flex-wrap gap-2">
        <Button type="submit" disabled={busy || !filled}>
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
