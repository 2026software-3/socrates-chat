import { ChevronRight, Lock } from 'lucide-react'
import { useRef, useState, type ComponentProps, type FormEvent, type ReactNode } from 'react'
import { useWatchedJob } from '@/features/jobs/use-watched-job'
import { wakeAiJobs } from '@/lib/ai-jobs-events'
import { Alert } from '@/components/vedute/alert'
import { BookDialog, BookDialogActions } from '@/components/vedute/book-dialog'
import { Button } from '@/components/vedute/button'
import { Field } from '@/components/vedute/field'
import { FormSection } from '@/components/vedute/form-section'
import { InfoHint } from '@/components/vedute/info-hint'
import { Select } from '@/components/vedute/select'
import { Skeleton, SkeletonRegion } from '@/components/vedute/skeleton'
import { Textarea } from '@/components/vedute/textarea'
import type { ToastNotification } from '@/components/vedute/toast'
import { errorText, useI18n, useT } from '@/i18n'
import { api, isApiError } from '@/lib/api'
import type { Topic } from '@/lib/types'
import { useFetch } from '@/lib/use-fetch'
import { operationErrorText } from './operation-error'

const languages = ['zh-TW', 'en', 'es'] as const
type Language = (typeof languages)[number]
type Localized = { zh_tw: string; en: string; es: string }
type Dimension = { id: string; name: Localized; description: Localized; rubric: string[] }
type Dimensions = {
  scale?: "legacy" | "stance"
  dimensions: Dimension[] | null
  locked: boolean
  prompt_version: string | null
  rubric_language: Language | null
  pending_languages: Language[]
}
const keys = { 'zh-TW': 'zh_tw', en: 'en', es: 'es' } as const
const labels = { 'zh-TW': '繁體中文', en: 'English', es: 'Español' }

export function TopicDimensionsDialog({ topic, close }: { topic: Topic; close: () => void }) {
  const t = useT()
  const { lang } = useI18n()
  const path = `/api/topics/${encodeURIComponent(topic.id)}/dimensions`
  const { data, loading, error, reload } = useFetch<Dimensions>(path)
  const [language, setLanguage] = useState<Language>(lang)
  const [latest, setLatest] = useState<Dimensions>()
  const [pending, setPending] = useState(false)
  const [notification, setNotification] = useState<ToastNotification | null>(null)
  const results = useRef(0)
  const notify = (kind: ToastNotification['kind'], message: string) => setNotification({ id: ++results.current, kind, message })
  const fail = (err: unknown) => notify('error', operationErrorText(t, err))
  const view = latest ?? data

  const { running: generating, watch } = useWatchedJob(
    'topic_dimensions',
    (scope) => scope.topic_id === topic.id,
    (outcome) => {
      if (!outcome.ok) return fail(outcome.error)
      api.get<Dimensions>(path).then(setLatest, fail)
    },
  )

  async function retry() {
    setPending(true)
    setNotification(null)
    try {
      const accepted = await api.post<{ job_id: string }>(`${path}/retry`)
      watch(accepted.job_id)
      wakeAiJobs()
    } catch (err) {
      fail(err)
    } finally {
      setPending(false)
    }
  }

  const toast = { notification, dismissLabel: t('admin.topics.dismissToast'), onDismiss: () => setNotification(null) }
  const closeButton = (
    <Button variant="quiet" className="flex-1 md:flex-none" disabled={pending} onClick={close}>{t('admin.dimensions.close')}</Button>
  )
  const busy = pending || generating

  return (
    <BookDialog title={t('admin.dimensions.title', { title: topic.title })} close={() => { if (!pending) close() }}>
      {loading && !view ? (
        <SkeletonRegion loadingLabel={t('common.loading')} className="space-y-4">
          {[1, 2, 3].map((row) => <Skeleton key={row} className="h-40 w-full" />)}
        </SkeletonRegion>
      ) : null}
      {error ? (
        <Alert kind="error">
          <p>{errorText(t, error)}</p>
          <Button variant="quiet" className="mt-2" onClick={reload}>{t('common.retry')}</Button>
        </Alert>
      ) : null}
      {view?.dimensions ? (
        <>
          <div className="flex flex-wrap items-end gap-x-2 gap-y-3">
            <div className="w-40">
              <Select
                label={t('admin.dimensions.language')}
                options={languages.map((choice) => ({ value: choice, label: labels[choice] }))}
                value={language}
                disabled={pending}
                onValueChange={(value) => {
                  setLanguage(value as Language)
                  setNotification(null)
                }}
              />
            </div>
            <InfoHint standalone kind="ai" label={t('common.hint.about', { topic: t('admin.dimensions.open') })}>
              {t('admin.dimensions.aiHint')}
            </InfoHint>
          </div>
          {view.locked ? (
            <p className="type-note flex items-center gap-2 text-ink-soft">
              <Lock aria-hidden="true" className="size-4 shrink-0" />
              <span>{t('admin.dimensions.locked')}</span>
            </p>
          ) : null}
          {view.pending_languages.includes(language) ? (
            <Alert kind="info">
              <p>{t('admin.dimensions.translationPending')}</p>
              {/* 產生時翻譯失敗的語言要能補翻；重試同一個端點，後端只補待完成語言的名稱與說明 */}
              <Button variant="quiet" className="mt-2" disabled={busy} onClick={() => void retry()}>
                {t(busy ? 'admin.dimensions.translating' : 'admin.dimensions.retryTranslation')}
              </Button>
            </Alert>
          ) : null}
          <DimensionsEditor
            key={language}
            language={language}
            scoreStart={view.scale === "stance" ? -2 : 1}
            dimensions={view.dimensions}
            rubricEditable={!view.locked && view.rubric_language === language}
            locked={view.locked}
            pending={pending}
            toast={toast}
            closeButton={closeButton}
            onSave={async (dimensions) => {
              setPending(true)
              setNotification(null)
              try {
                setLatest(await api.patch<Dimensions>(path, { language, dimensions }))
                notify('success', t('admin.dimensions.saved'))
                return true
              } catch (err) {
                fail(err)
                if (isApiError(err) && err.code === 'dimensions_locked') {
                  // 不清空目前內容，編輯區才不會卸載而丟掉還沒存的名稱與說明
                  api.get<Dimensions>(path).then(setLatest, fail)
                }
                return false
              } finally {
                setPending(false)
              }
            }}
          />
        </>
      ) : (
        <>
          {view ? <p role="status" className="type-body">{t('admin.dimensions.pending')}</p> : null}
          <BookDialogActions toast={toast}>
            {closeButton}
            {view ? (
              <Button className="flex-1 md:flex-none" disabled={busy} onClick={() => void retry()}>
                {t(busy ? 'admin.dimensions.generating' : 'admin.dimensions.retry')}
              </Button>
            ) : null}
          </BookDialogActions>
        </>
      )}
    </BookDialog>
  )
}

type Draft = { id: string; name: string; description: string; rubric: string[] }
type Edit = { id: string; name: string; description: string; rubric?: string[] }

function DimensionsEditor({ language, dimensions, scoreStart, rubricEditable, locked, pending, toast, closeButton, onSave }: {
  language: Language
  dimensions: Dimension[]
  scoreStart: number
  rubricEditable: boolean
  locked: boolean
  toast: ComponentProps<typeof BookDialogActions>['toast']
  closeButton: ReactNode
  pending: boolean
  onSave: (dimensions: Edit[]) => Promise<boolean>
}) {
  const t = useT()
  // 只記下改過的欄位，其餘一律顯示伺服器的值；補好的翻譯與鎖定狀態才會更新，又不蓋掉還沒存的修改。
  const [edits, setEdits] = useState<Record<string, Partial<Draft>>>({})
  const drafts = dimensions.map((dimension): Draft => {
    const edit = edits[dimension.id]
    return {
      id: dimension.id,
      name: edit?.name ?? dimension.name[keys[language]],
      description: edit?.description ?? dimension.description[keys[language]],
      rubric: (rubricEditable ? edit?.rubric : undefined) ?? dimension.rubric,
    }
  })
  const valid = drafts.every((draft) => draft.name.trim() && draft.description.trim() &&
    (!rubricEditable || draft.rubric.every((value) => value.trim())))

  const dirty = drafts.some((draft, i) => {
    const stored = dimensions[i]
    return !stored || draft.name.trim() !== stored.name[keys[language]] ||
      draft.description.trim() !== stored.description[keys[language]] ||
      draft.rubric.some((value, score) => value.trim() !== stored.rubric[score])
  })

  function change(id: string, patch: Partial<Draft>) {
    setEdits((current) => ({ ...current, [id]: { ...current[id], ...patch } }))
  }

  async function submit(event: FormEvent) {
    event.preventDefault()
    if (pending || !valid || !dirty) return
    const body = drafts.map(({ id, name, description, rubric }) => ({
      id, name, description, ...(rubricEditable ? { rubric } : {}),
    }))
    if (await onSave(body)) setEdits({})
  }

  return (
    <form className="grid min-w-0 gap-4" onSubmit={(event) => void submit(event)}>
      {drafts.map((draft, position) => (
        <FormSection key={draft.id} title={t('admin.dimensions.item', { n: position + 1 })} disabled={pending}>
          <Field id={`dimension-name-${draft.id}`} label={t('admin.dimensions.name')} required maxLength={100} value={draft.name}
            onChange={(event) => change(draft.id, { name: event.target.value })} />
          <Textarea id={`dimension-description-${draft.id}`} label={t('admin.dimensions.description')} required maxLength={500} autoGrow
            value={draft.description} onChange={(event) => change(draft.id, { description: event.target.value })} />
          <details className="group">
            <summary className="type-body flex min-h-11 cursor-pointer list-none items-center gap-1 outline-offset-2 focus-visible:outline-2 focus-visible:outline-chalk">
              <ChevronRight aria-hidden="true" className="size-4 shrink-0 group-open:rotate-90" />
              {t('admin.dimensions.rubric')}
            </summary>
            <div className="grid gap-3 pt-2">
              {rubricEditable || locked ? null : <p className="type-note text-ink-soft">{t('admin.dimensions.rubricSourceOnly')}</p>}
              {draft.rubric.map((text, index) => (
                <Textarea key={index} id={`dimension-rubric-${draft.id}-${index}`} label={t('admin.dimensions.score', { score: index + scoreStart })}
                  readOnly={!rubricEditable} maxLength={500} autoGrow value={text}
                  onChange={(event) => change(draft.id, { rubric: draft.rubric.map((value, i) =>
                    i === index ? event.target.value : value) })} />
              ))}
            </div>
          </details>
        </FormSection>
      ))}
      <BookDialogActions toast={toast}>
        {closeButton}
        <Button type="submit" className="flex-1 md:flex-none" disabled={!valid || !dirty || pending}>{t(pending ? 'admin.topics.saving' : 'common.save')}</Button>
      </BookDialogActions>
    </form>
  )
}
