import { ArrowDown, ArrowUp, Plus, X } from 'lucide-react'
import { useMemo, useState, type FormEvent } from 'react'
import { Link, useParams } from 'react-router'
import { nativeSelectClass } from '@/components/native-select-class'
import { ErrorBlock, LoadingBlock, Page } from '@/components/page'
import { Alert, AlertDescription, AlertTitle } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { InfoHint } from '@/components/vedute/info-hint'
import { UsagePanel } from '@/features/keys/usage-panel'
import { errorText, useT } from '@/i18n'
import { api, isApiError } from '@/lib/api'
import { useWatchedJob } from '@/features/jobs/use-watched-job'
import { wakeAiJobs } from '@/lib/ai-jobs-events'
import type { AiProvider, Classroom, ClassroomAiSettings, ModelList, ModelRef, TeacherKey } from '@/lib/types'
import { useFetch } from '@/lib/use-fetch'

const MAX_FALLBACKS = 3
const EMPTY: ModelRef = { provider: '', model: '' }

export function ClassroomAiSettingsPage() {
  const t = useT()
  const { classroomId = '' } = useParams()
  const id = encodeURIComponent(classroomId)
  const classrooms = useFetch<Classroom[]>('/api/classrooms')
  const settings = useFetch<ClassroomAiSettings>(`/api/classrooms/${id}/ai-settings`)
  const providers = useFetch<AiProvider[]>('/api/teacher/ai-providers')
  const keys = useFetch<TeacherKey[]>('/api/teacher/keys')
  const classroom = classrooms.data?.find((c) => c.id === classroomId)
  const back = `/teacher/classrooms/${id}`
  const title = t('aiSettings.title')

  const failed = settings.error ?? providers.error ?? keys.error ?? classrooms.error
  const [settingsData, providersData, keysData] = [settings.data, providers.data, keys.data]
  const ready = settingsData && providersData && keysData && classrooms.data
  return (
    <Page title={title} description={classroom?.name} hint={t('aiSettings.intro')} crumbs={[{ label: t('aiSettings.back'), to: back }, { label: title }]}>
      {failed ? (
        <ErrorBlock
          error={failed}
          onRetry={() => {
            settings.reload()
            providers.reload()
            keys.reload()
            classrooms.reload()
          }}
        />
      ) : !ready ? (
        <LoadingBlock />
      ) : (
        <>
          <SettingsForm
            key={classroomId}
            reloading={settings.loading}
            classroomId={classroomId}
            settings={settingsData}
            providers={providersData}
            keys={keysData}
            archived={classroom?.is_archived ?? false}
            onSaved={settings.reload}
          />
          <section className="space-y-2" aria-label={t('aiSettings.usageTitle')}>
            <h2 className="text-base font-medium">{t('aiSettings.usageTitle')}</h2>
            <UsagePanel idPrefix="classroom" path={`/api/classrooms/${id}/ai-usage`} providers={providersData} />
          </section>
        </>
      )}
    </Page>
  )
}

export function whereLabel(t: ReturnType<typeof useT>, target: string | undefined): string | undefined {
  if (target === 'primary') return t('aiSettings.primary')
  const number = /^fallback_(\d)$/.exec(target ?? '')?.[1]
  return number === undefined ? undefined : t('aiSettings.fallbackN', { n: number })
}

function SettingsForm({
  classroomId,
  settings,
  providers,
  keys,
  archived,
  reloading,
  onSaved,
}: {
  classroomId: string
  settings: ClassroomAiSettings
  providers: AiProvider[]
  keys: TeacherKey[]
  archived: boolean
  reloading: boolean
  onSaved: () => void
}) {
  const t = useT()
  const [draft, setDraft] = useState<{ primary: ModelRef; fallbacks: ModelRef[] }>()
  const primary = draft?.primary ?? settings.primary ?? EMPTY
  const fallbacks = draft?.fallbacks ?? settings.fallbacks
  function editModels(next: ModelRef, backups: ModelRef[]) {
    setDraft({ primary: next, fallbacks: backups })
    setSubmitted(undefined)
  }
  const [confirmed, setConfirmed] = useState(false)
  const [submitting, setSubmitting] = useState(false)
  const [error, setError] = useState<unknown>()
  const [submitted, setSubmitted] = useState<ModelRef[]>()
  const [verified, setVerified] = useState(false)
  const { running: verifying, watch } = useWatchedJob(
    'classroom_ai_verify',
    (scope) => scope.classroom_id === classroomId,
    (outcome) => {
      if (!outcome.ok) return setError(outcome.error)
      setVerified(true)
      setConfirmed(false)
      onSaved()
    },
  )
  const saving = submitting || verifying || reloading
  // S-20 can return another tab's pending job. Only the settings read back after
  // verification establish which ordered model list actually took effect.
  const effective = [settings.primary, ...settings.fallbacks]
  const checked = verified && !saving && submitted
  const matches = checked && checked.length === effective.length && checked.every((model, i) =>
    model.provider === effective[i]?.provider && model.model === effective[i]?.model,
  )
  // After leaving and returning, the form has no submission or draft of its own and
  // already shows the settings that took effect.
  const resumed = verified && !saving && !submitted && !draft

  const names = useMemo(() => new Map(providers.map((p) => [p.id, p.name])), [providers])
  const nameOf = (id: string) => names.get(id) ?? id
  const haveKey = useMemo(() => new Set(keys.map((k) => k.provider)), [keys])

  const chosen = [primary, ...fallbacks]
  const filled = chosen.every((m) => m.provider && m.model.trim())
  const missingKey = [...new Set(chosen.map((m) => m.provider).filter((p) => p && !haveKey.has(p)))]
  const needConfirm = [...new Set(chosen.map((m) => m.provider).filter((p) => p && !settings.confirmed_providers.includes(p)))]
  const gatewayText = (ids: string[]) => {
    const gateways = providers.filter((p) => p.gateway && ids.includes(p.id))
    return gateways.length > 0 ? ` ${t('aiSettings.confirmGateway', { providers: gateways.map((p) => p.name).join('、') })}` : ''
  }
  const canSave = !archived && !saving && filled && missingKey.length === 0 && (needConfirm.length === 0 || confirmed)

  async function onSubmit(e: FormEvent) {
    e.preventDefault()
    if (!canSave) return
    const models = chosen.map((m) => ({ provider: m.provider, model: m.model.trim() }))
    setDraft({ primary, fallbacks })
    setSubmitted(models)
    setSubmitting(true)
    setError(undefined)
    setVerified(false)
    try {
      const result = await api.put<{ job_id?: string }>(`/api/classrooms/${encodeURIComponent(classroomId)}/ai-settings`, {
        ...models[0],
        fallbacks: models.slice(1),
        data_flow_confirmed: needConfirm.length === 0 || confirmed,
      })
      if (result?.job_id) {
        watch(result.job_id)
        wakeAiJobs()
      } else {
        setVerified(true)
        setConfirmed(false)
        onSaved()
      }
    } catch (err) {
      setError(err)
    } finally {
      setSubmitting(false)
    }
  }

  const errorWhere = isApiError(error) ? whereLabel(t, error.target) : undefined

  return (
    <form onSubmit={onSubmit} className="space-y-5" noValidate>
      {settings.transitional ? (
        <Alert role="status">
          <AlertDescription className="text-foreground">{t('aiSettings.transitional')}</AlertDescription>
        </Alert>
      ) : null}
      {!settings.transitional && !settings.primary && !archived ? (
        <Alert variant="destructive" role="alert">
          <AlertTitle>{t('aiSettings.noModel.title')}</AlertTitle>
          <AlertDescription>{t('aiSettings.noModel.body')}</AlertDescription>
        </Alert>
      ) : null}
      {archived ? (
        <Alert role="status">
          <AlertDescription className="text-foreground">{t('aiSettings.archived')}</AlertDescription>
        </Alert>
      ) : null}

      <ModelFields
        legend={t('aiSettings.primary')}
        idPrefix="primary"
        value={primary}
        providers={providers}
        disabled={archived || saving}
        onChange={(patch) => editModels({ ...primary, ...patch }, fallbacks)}
      />

      <FallbackFields
        help={t('aiSettings.fallbackHelp')}
        value={fallbacks}
        providers={providers}
        disabled={archived || saving}
        onChange={(value) => editModels(primary, value)}
      />

      <p className="text-muted-foreground text-xs">{t('aiSettings.disclaimer')}</p>

      {missingKey.map((p) => (
        <Alert key={p} role="alert" variant="destructive">
          <AlertTitle>{t('aiSettings.noKey', { provider: nameOf(p) })}</AlertTitle>
          <AlertDescription>
            <Link to="/teacher/keys" className="underline">
              {t('aiSettings.goToKeys')}
            </Link>
          </AlertDescription>
        </Alert>
      ))}

      {needConfirm.length > 0 ? (
        <label className="flex items-start gap-2 text-sm">
          <input type="checkbox" className="mt-1" checked={confirmed} disabled={archived || saving} onChange={(e) => setConfirmed(e.target.checked)} />
          <span>
            {t('aiSettings.confirm', { providers: needConfirm.map(nameOf).join('、') })}
            {gatewayText(needConfirm)}
          </span>
        </label>
      ) : settings.confirmed_providers.length > 0 ? (
        <p className="text-muted-foreground text-xs">
          {t('aiSettings.confirmed', { providers: settings.confirmed_providers.map(nameOf).join('、') })}
          {gatewayText(settings.confirmed_providers)}
        </p>
      ) : null}

      <p className="text-muted-foreground text-xs">{t('aiSettings.verifyNotice')}</p>
      <div aria-live="polite" className="space-y-2">
        {error ? (
          <Alert variant="destructive" role="alert">
            <AlertTitle>
              {errorWhere ? t('aiSettings.errorAt', { where: errorWhere, message: errorText(t, error) }) : errorText(t, error)}
            </AlertTitle>
          </Alert>
        ) : null}
        {checked && !matches ? (
          <Alert variant="destructive" role="alert">
            <AlertTitle>{t('aiSettings.mismatch')}</AlertTitle>
          </Alert>
        ) : null}
        {matches || resumed ? (
          <p role="status" className="text-sm text-green-700 dark:text-green-400">
            {t('aiSettings.saved')}
          </p>
        ) : null}
      </div>
      {verifying ? (
        <p role="status" className="text-muted-foreground text-sm">{t('aiSettings.verifyHint')}</p>
      ) : null}
      <Button type="submit" disabled={!canSave}>
        {saving ? t('aiSettings.saving') : t('aiSettings.save')}
      </Button>
    </form>
  )
}

/** 有順序的備援模型清單：新增、移除、調整順序。教室設定、系統 AI 與離題檢查共用。 */
export function FallbackFields({
  listPath,
  help,
  idPrefix = 'fallback',
  level = 2,
  value,
  providers,
  disabled,
  onChange,
}: {
  listPath?: string
  help: string
  idPrefix?: string
  /** 區段標題的層級；每個備援的標題再低一層 */
  level?: 2 | 3
  value: ModelRef[]
  providers: AiProvider[]
  disabled: boolean
  onChange: (value: ModelRef[]) => void
}) {
  const t = useT()
  const Title = level === 2 ? 'h2' : 'h3'
  const ItemTitle = level === 2 ? 'h3' : 'h4'
  const swap = (i: number, j: number) => {
    const next = [...value]
    const [a, b] = [next[i], next[j]]
    if (!a || !b) return
    next[i] = b
    next[j] = a
    onChange(next)
  }
  return (
    <section className="space-y-3" aria-label={t('aiSettings.fallbacks')}>
      <div className="flex items-center gap-2">
        <Title className="text-base font-medium">{t('aiSettings.fallbacks')}</Title>
        <InfoHint label={t('common.hint.about', { topic: t('aiSettings.fallbacks') })}>{help}</InfoHint>
      </div>
      {value.map((m, i) => (
        <div key={i} className="space-y-2 rounded-md border p-3">
          <div className="flex items-center justify-between gap-2">
            <ItemTitle className="text-sm font-medium">{t('aiSettings.fallbackN', { n: i + 1 })}</ItemTitle>
            <div className="flex gap-1">
              <Button type="button" variant="ghost" size="icon-sm" aria-label={t('aiSettings.moveUp', { n: i + 1 })} disabled={disabled || i === 0} onClick={() => swap(i, i - 1)}>
                <ArrowUp aria-hidden />
              </Button>
              <Button
                type="button"
                variant="ghost"
                size="icon-sm"
                aria-label={t('aiSettings.moveDown', { n: i + 1 })}
                disabled={disabled || i === value.length - 1}
                onClick={() => swap(i, i + 1)}
              >
                <ArrowDown aria-hidden />
              </Button>
              <Button
                type="button"
                variant="ghost"
                size="icon-sm"
                aria-label={t('aiSettings.removeFallback', { n: i + 1 })}
                disabled={disabled}
                onClick={() => onChange(value.filter((_, j) => j !== i))}
              >
                <X aria-hidden />
              </Button>
            </div>
          </div>
          <ModelFields
            listPath={listPath}
            idPrefix={`${idPrefix}-${i + 1}`}
            value={m}
            providers={providers}
            disabled={disabled}
            onChange={(patch) => onChange(value.map((old, j) => (j === i ? { ...old, ...patch } : old)))}
          />
        </div>
      ))}
      {value.length < MAX_FALLBACKS ? (
        <Button type="button" variant="outline" size="sm" disabled={disabled} onClick={() => onChange([...value, EMPTY])}>
          <Plus aria-hidden />
          {t('aiSettings.addFallback')}
        </Button>
      ) : null}
    </section>
  )
}

export function ModelFields({
  listPath = '/api/teacher/keys/models',
  legend,
  idPrefix,
  value,
  providers,
  disabled,
  onChange,
}: {
  listPath?: string
  legend?: string
  idPrefix: string
  value: ModelRef
  providers: AiProvider[]
  disabled: boolean
  onChange: (patch: Partial<ModelRef>) => void
}) {
  const t = useT()
  const list = useFetch<ModelList>(
    value.provider ? `${listPath}?provider=${encodeURIComponent(value.provider)}` : null,
  )
  const suggestions = value.provider && list.data?.provider === value.provider && list.data.status === 'ok' ? list.data.models : []
  const listUnavailable = Boolean(value.provider) && list.data?.provider === value.provider && list.data.status === 'unavailable'
  const listId = `${idPrefix}-model-list`
  const noteId = `${idPrefix}-model-note`
  const gateway = providers.find((p) => p.id === value.provider && p.gateway)
  const gatewayId = `${idPrefix}-gateway-note`
  return (
    <fieldset className="space-y-3" disabled={disabled}>
      {legend ? <legend className="text-base font-medium">{legend}</legend> : null}
      <div className="grid gap-3 sm:grid-cols-2">
        <div className="space-y-1.5">
          <Label htmlFor={`${idPrefix}-provider`}>{t('aiSettings.provider')}</Label>
          <select id={`${idPrefix}-provider`} className={nativeSelectClass} value={value.provider} aria-describedby={gateway ? gatewayId : undefined} onChange={(e) => onChange({ provider: e.target.value })}>
            <option value="">{t('aiSettings.providerPlaceholder')}</option>
            {providers.map((p) => (
              <option key={p.id} value={p.id}>
                {p.name}
              </option>
            ))}
          </select>
          {gateway ? (
            <p id={gatewayId} className="text-muted-foreground text-xs">
              {t('aiSettings.gatewayNote', { provider: gateway.name })}
            </p>
          ) : null}
        </div>
        <div className="space-y-1.5">
          <div className="flex items-center gap-2">
            <Label htmlFor={`${idPrefix}-model`}>{t('aiSettings.model')}</Label>
            {suggestions.length > 0 ? (
              <InfoHint label={t('common.hint.about', { topic: t('aiSettings.model') })}>{t('aiSettings.modelListHint')}</InfoHint>
            ) : null}
          </div>
          <Input
            id={`${idPrefix}-model`}
            autoComplete="off"
            spellCheck={false}
            maxLength={200}
            value={value.model}
            placeholder={t('aiSettings.modelPlaceholder')}
            list={suggestions.length > 0 ? listId : undefined}
            aria-describedby={listUnavailable ? noteId : undefined}
            onChange={(e) => onChange({ model: e.target.value })}
          />
          {suggestions.length > 0 ? (
            <datalist id={listId}>
              {suggestions.map((m) => (
                <option key={m} value={m} />
              ))}
            </datalist>
          ) : null}
          {listUnavailable ? (
            <p id={noteId} className="text-muted-foreground text-xs">
              {t('aiSettings.modelListUnavailable')}
            </p>
          ) : null}
        </div>
      </div>
    </fieldset>
  )
}

