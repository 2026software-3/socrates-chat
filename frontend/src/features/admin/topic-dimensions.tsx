import { useState, type FormEvent } from 'react'
import { useWatchedJob } from '@/features/jobs/use-watched-job'
import { wakeAiJobs } from '@/lib/ai-jobs-events'
import { ErrorBlock, LoadingBlock } from '@/components/page'
import { Alert, AlertTitle } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Textarea } from '@/components/ui/textarea'
import { errorText, useI18n, useT } from '@/i18n'
import { api, isApiError } from '@/lib/api'
import type { Topic } from '@/lib/types'
import { useFetch } from '@/lib/use-fetch'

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
  const [actionError, setActionError] = useState<unknown>()
  const view = latest ?? data

  const { running: generating, watch } = useWatchedJob(
    'topic_dimensions',
    (scope) => scope.topic_id === topic.id,
    (outcome) => {
      if (!outcome.ok) return setActionError(outcome.error)
      api.get<Dimensions>(path).then(setLatest, setActionError)
    },
  )

  async function retry() {
    setPending(true)
    setActionError(undefined)
    try {
      const accepted = await api.post<{ job_id: string }>(`${path}/retry`)
      watch(accepted.job_id)
      wakeAiJobs()
    } catch (err) {
      setActionError(err)
    } finally {
      setPending(false)
    }
  }

  return (
    <Dialog open onOpenChange={(open) => !open && !pending && close()}>
      <DialogContent className="max-h-[85vh] overflow-y-auto sm:max-w-2xl" showCloseButton={!pending}>
        <DialogHeader>
          <DialogTitle>{t('admin.dimensions.title', { title: topic.title })}</DialogTitle>
          <DialogDescription>{t('admin.dimensions.intro')}</DialogDescription>
        </DialogHeader>
        {loading && !view ? <LoadingBlock /> : null}
        {error ? <ErrorBlock error={error} onRetry={reload} /> : null}
        {view && !view.dimensions ? (
          <div className="space-y-3">
            <p role="status">{t('admin.dimensions.pending')}</p>
            <Button type="button" disabled={pending || generating} onClick={() => void retry()}>
              {t(pending || generating ? 'admin.dimensions.generating' : 'admin.dimensions.retry')}
            </Button>
          </div>
        ) : null}
        {view?.dimensions ? (
          <>
            <div className="flex items-center gap-2">
              <Label htmlFor="dimension-language">{t('admin.dimensions.language')}</Label>
              <select
                id="dimension-language"
                className="border-input bg-background rounded-lg border px-2 py-1"
                value={language}
                disabled={pending}
                onChange={(event) => setLanguage(event.target.value as Language)}
              >
                {languages.map((choice) => <option key={choice} value={choice}>{labels[choice]}</option>)}
              </select>
            </div>
            {view.locked ? <p className="text-sm">{t('admin.dimensions.locked')}</p> : null}
            {view.pending_languages.includes(language) ? (
              <div className="flex flex-wrap items-center gap-2">
                <p className="text-sm">{t('admin.dimensions.translationPending')}</p>
                {/* 產生時翻譯失敗的語言要能補翻；重試同一個端點，後端只補待完成語言的名稱與說明 */}
                <Button type="button" size="sm" variant="outline" disabled={pending || generating} onClick={() => void retry()}>
                  {t(pending || generating ? 'admin.dimensions.translating' : 'admin.dimensions.retryTranslation')}
                </Button>
              </div>
            ) : null}
            <DimensionsEditor
              key={language}
              language={language}
              scoreStart={view.scale === "stance" ? -2 : 1}
              dimensions={view.dimensions}
              rubricEditable={!view.locked && view.rubric_language === language}
              pending={pending}
              onSave={async (dimensions) => {
                setPending(true)
                setActionError(undefined)
                try {
                  setLatest(await api.patch<Dimensions>(path, { language, dimensions }))
                  return true
                } catch (err) {
                  setActionError(err)
                  if (isApiError(err) && err.code === 'dimensions_locked') {
                    // 不清空目前內容，編輯區才不會卸載而丟掉還沒存的名稱與說明
                    api.get<Dimensions>(path).then(setLatest, setActionError)
                  }
                  return false
                } finally {
                  setPending(false)
                }
              }}
            />
          </>
        ) : null}
        {actionError ? (
          <Alert role="alert" variant="destructive"><AlertTitle>{errorText(t, actionError)}</AlertTitle></Alert>
        ) : null}
      </DialogContent>
    </Dialog>
  )
}

type Draft = { id: string; name: string; description: string; rubric: string[] }
type Edit = { id: string; name: string; description: string; rubric?: string[] }

function DimensionsEditor({ language, dimensions, scoreStart, rubricEditable, pending, onSave }: {
  language: Language
  dimensions: Dimension[]
  scoreStart: number
  rubricEditable: boolean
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
  const [saved, setSaved] = useState(false)
  const valid = drafts.every((draft) => draft.name.trim() && draft.description.trim() &&
    (!rubricEditable || draft.rubric.every((value) => value.trim())))

  function change(id: string, patch: Partial<Draft>) {
    setSaved(false)
    setEdits((current) => ({ ...current, [id]: { ...current[id], ...patch } }))
  }

  async function submit(event: FormEvent) {
    event.preventDefault()
    if (pending || !valid) return
    const body = drafts.map(({ id, name, description, rubric }) => ({
      id, name, description, ...(rubricEditable ? { rubric } : {}),
    }))
    const ok = await onSave(body)
    if (ok) setEdits({})
    setSaved(ok)
  }

  return (
    <form className="space-y-4" onSubmit={(event) => void submit(event)}>
      {drafts.map((draft) => (
        <fieldset key={draft.id} className="space-y-2 rounded-md border p-3" disabled={pending}>
          <legend className="px-1 font-medium">{draft.id}</legend>
          <Label htmlFor={`dimension-name-${draft.id}`}>{t('admin.dimensions.name')}</Label>
          <Input id={`dimension-name-${draft.id}`} required maxLength={100} value={draft.name}
            onChange={(event) => change(draft.id, { name: event.target.value })} />
          <Label htmlFor={`dimension-description-${draft.id}`}>{t('admin.dimensions.description')}</Label>
          <Textarea id={`dimension-description-${draft.id}`} required maxLength={500} value={draft.description}
            onChange={(event) => change(draft.id, { description: event.target.value })} />
          <details className="space-y-2">
            <summary className="cursor-pointer text-sm">{t('admin.dimensions.rubric')}</summary>
            {rubricEditable ? null : <p className="text-sm">{t('admin.dimensions.rubricSourceOnly')}</p>}
            {draft.rubric.map((text, index) => {
              const id = `dimension-rubric-${draft.id}-${index}`
              return (
                <div key={id} className="space-y-1">
                  <Label htmlFor={id}>{t('admin.dimensions.score', { score: index + scoreStart })}</Label>
                  <Textarea id={id} readOnly={!rubricEditable} maxLength={500} rows={2} value={text}
                    onChange={(event) => change(draft.id, { rubric: draft.rubric.map((value, i) =>
                      i === index ? event.target.value : value) })} />
                </div>
              )
            })}
          </details>
        </fieldset>
      ))}
      <Button type="submit" disabled={!valid || pending}>{t(pending ? 'admin.topics.saving' : 'common.save')}</Button>
      {saved ? <p role="status">{t('admin.dimensions.saved')}</p> : null}
    </form>
  )
}
