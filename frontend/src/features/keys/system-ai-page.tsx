import { ArrowDown, ArrowUp, FlaskConical, Plus, RefreshCw, Trash2, X } from 'lucide-react'
import { useMemo, useState, type FormEvent } from 'react'
import { nativeSelectClass } from '@/components/native-select-class'
import { ErrorBlock, LoadingBlock, Page } from '@/components/page'
import { Alert, AlertTitle } from '@/components/ui/alert'
import {
  AlertDialog,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from '@/components/ui/alert-dialog'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import { ModelFields, whereLabel } from '@/features/keys/ai-settings-page'
import { OffTopicModelForm } from '@/features/keys/off-topic-model-form'
import { StatusBadge } from '@/features/keys/keys-page'
import { UsagePanel } from '@/features/keys/usage-panel'
import { errorText, useI18n, useT } from '@/i18n'
import { api, isAbortError, isApiError } from '@/lib/api'
import { useAbortOnUnmount } from '@/lib/use-abort-on-unmount'
import type { ModelRef, SystemAiKey, SystemAiOverview } from '@/lib/types'
import { useFetch } from '@/lib/use-fetch'

const BASE = '/api/admin/system-ai'
const MAX_FALLBACKS = 3
const EMPTY: ModelRef = { provider: '', model: '' }

export function SystemAiPage() {
  const t = useT()
  const { lang } = useI18n()
  const data = useFetch<SystemAiOverview>(BASE)
  const nf = useMemo(() => new Intl.NumberFormat(lang), [lang])
  const [provider, setProvider] = useState('')
  const [secret, setSecret] = useState('')
  const [model, setModel] = useState<string>()
  const [editedFallbacks, setEditedFallbacks] = useState<ModelRef[]>()
  const [busy, setBusy] = useState<string>()
  const [error, setError] = useState<unknown>()
  const [notice, setNotice] = useState<string>()
  const [toReplace, setToReplace] = useState<SystemAiKey>()
  const [replaceSecret, setReplaceSecret] = useState('')
  const [toDelete, setToDelete] = useState<SystemAiKey>()
  const [results, setResults] = useState<Record<string, string>>({})

  const overview = data.data
  const settingModel = model ?? overview?.setting?.model ?? ''
  const settingProvider = provider || overview?.setting?.provider || ''
  const fallbacks: ModelRef[] = editedFallbacks ?? overview?.setting?.fallbacks.map((f) => ({ provider: f.provider, model: f.model })) ?? []
  const updateFallbacks = (change: (list: ModelRef[]) => ModelRef[]) => setEditedFallbacks(change(fallbacks))
  const fallbacksFilled = fallbacks.every((f) => f.provider && f.model.trim())
  const errorWhere = isApiError(error) ? whereLabel(t, error.target) : undefined

  async function run(name: string, action: () => Promise<unknown>, done?: string, close?: () => void) {
    if (busy) return
    setBusy(name)
    setError(undefined)
    setNotice(undefined)
    try {
      await action()
      if (done) setNotice(done)
      close?.()
      data.reload()
    } catch (err) {
      setError(err)
    } finally {
      setBusy(undefined)
    }
  }

  function onAdd(e: FormEvent) {
    e.preventDefault()
    void run('add', () => api.post(`${BASE}/keys`, { provider, key: secret.trim() }), t('systemAi.added'), () => setSecret(''))
  }

  function onSaveModel(e: FormEvent) {
    e.preventDefault()
    void run(
      'model',
      () =>
        api.put(`${BASE}/model`, {
          provider: settingProvider,
          model: settingModel.trim(),
          fallbacks: fallbacks.map((f) => ({ provider: f.provider, model: f.model.trim() })),
        }),
      t('systemAi.modelSaved'),
      () => {
        setModel(undefined)
        setEditedFallbacks(undefined)
      },
    )
  }

  const signalOf = useAbortOnUnmount()

  async function onTest(k: SystemAiKey) {
    const signal = signalOf()
    setResults((r) => ({ ...r, [k.id]: '…' }))
    try {
      const res = await api.post<{ result: string }>(`${BASE}/keys/${encodeURIComponent(k.id)}/test`, undefined, signal)
      setResults((r) => ({ ...r, [k.id]: res.result === 'usable' ? t('keys.test.usable') : t('keys.test.failed') }))
      data.reload()
    } catch (err) {
      if (isAbortError(err) || signal?.aborted) return
      setResults((r) => ({ ...r, [k.id]: errorText(t, err) }))
    }
  }

  return (
    <Page title={t('systemAi.title')} description={t('systemAi.intro')}>
      <div aria-live="polite" className="space-y-2">
        {notice ? (
          <p role="status" className="text-sm text-green-700 dark:text-green-400">
            {notice}
          </p>
        ) : null}
        {error && !toDelete && !toReplace ? (
          <Alert variant="destructive" role="alert">
            <AlertTitle>{errorWhere ? t('aiSettings.errorAt', { where: errorWhere, message: errorText(t, error) }) : errorText(t, error)}</AlertTitle>
          </Alert>
        ) : null}
      </div>
      {data.loading && !overview ? <LoadingBlock /> : null}
      {data.error ? <ErrorBlock error={data.error} onRetry={data.reload} /> : null}
      {overview ? (
        <>
          <p className="text-sm">
            {overview.source === 'database'
              ? t('systemAi.source.database', { provider: overview.setting?.provider_name ?? '', model: overview.setting?.model ?? '' }) +
                (overview.setting?.fallbacks.length
                  ? t('systemAi.source.fallbacks', { list: overview.setting.fallbacks.map((f) => `${f.provider_name}／${f.model}`).join('、') })
                  : '')
              : t('systemAi.source.host', { model: overview.host_model })}
          </p>
          {!overview.routing_enabled || !overview.encryption_configured ? (
            <Alert role="status">
              <AlertTitle>{t('systemAi.disabled')}</AlertTitle>
            </Alert>
          ) : null}

          <Tabs defaultValue="model" className="gap-4">
            <TabsList variant="line" aria-label={t('systemAi.tabs')}>
              <TabsTrigger value="model">{t('systemAi.tab.model')}</TabsTrigger>
              <TabsTrigger value="off-topic">{t('systemAi.tab.offTopic')}</TabsTrigger>
              <TabsTrigger value="keys">{t('systemAi.tab.keys')}</TabsTrigger>
              <TabsTrigger value="usage">{t('systemAi.tab.usage')}</TabsTrigger>
            </TabsList>
            <TabsContent value="model" className="space-y-4">
              <form onSubmit={onSaveModel} className="space-y-3" aria-label={t('systemAi.model.title')}>
                <h2 className="text-base font-medium">{t('systemAi.model.title')}</h2>
                <ModelFields
                  listPath={`${BASE}/models`}
                  idPrefix="sys"
                  value={{ provider: settingProvider, model: settingModel }}
                  providers={overview.providers}
                  disabled={busy !== undefined}
                  legend={t('aiSettings.primary')}
                  onChange={(patch) => {
                    if (patch.provider !== undefined) setProvider(patch.provider)
                    if (patch.model !== undefined) setModel(patch.model)
                  }}
                />
                <section className="space-y-3" aria-label={t('aiSettings.fallbacks')}>
                  <div>
                    <h3 className="text-base font-medium">{t('aiSettings.fallbacks')}</h3>
                    <p className="text-muted-foreground text-xs">{t('systemAi.fallbackHelp')}</p>
                  </div>
                  {fallbacks.map((f, i) => (
                    <div key={i} className="space-y-2 rounded-md border p-3">
                      <div className="flex items-center justify-between gap-2">
                        <h4 className="text-sm font-medium">{t('aiSettings.fallbackN', { n: i + 1 })}</h4>
                        <div className="flex gap-1">
                          <Button
                            type="button"
                            variant="ghost"
                            size="icon-sm"
                            aria-label={t('aiSettings.moveUp', { n: i + 1 })}
                            disabled={busy !== undefined || i === 0}
                            onClick={() =>
                              updateFallbacks((list) => {
                                const current = list[i]
                                const neighbor = list[i - 1]
                                if (!current || !neighbor) return list
                                const next = [...list]
                                next[i] = neighbor
                                next[i - 1] = current
                                return next
                              })
                            }
                          >
                            <ArrowUp aria-hidden />
                          </Button>
                          <Button
                            type="button"
                            variant="ghost"
                            size="icon-sm"
                            aria-label={t('aiSettings.moveDown', { n: i + 1 })}
                            disabled={busy !== undefined || i === fallbacks.length - 1}
                            onClick={() =>
                              updateFallbacks((list) => {
                                const current = list[i]
                                const neighbor = list[i + 1]
                                if (!current || !neighbor) return list
                                const next = [...list]
                                next[i] = neighbor
                                next[i + 1] = current
                                return next
                              })
                            }
                          >
                            <ArrowDown aria-hidden />
                          </Button>
                          <Button
                            type="button"
                            variant="ghost"
                            size="icon-sm"
                            aria-label={t('aiSettings.removeFallback', { n: i + 1 })}
                            disabled={busy !== undefined}
                            onClick={() => updateFallbacks((list) => list.filter((_, j) => j !== i))}
                          >
                            <X aria-hidden />
                          </Button>
                        </div>
                      </div>
                      <ModelFields
                        listPath={`${BASE}/models`}
                        idPrefix={`sys-fallback-${i + 1}`}
                        value={f}
                        providers={overview.providers}
                        disabled={busy !== undefined}
                        onChange={(patch) => updateFallbacks((list) => list.map((m, j) => (j === i ? { ...m, ...patch } : m)))}
                      />
                    </div>
                  ))}
                  {fallbacks.length < MAX_FALLBACKS ? (
                    <Button type="button" variant="outline" size="sm" disabled={busy !== undefined} onClick={() => updateFallbacks((list) => [...list, EMPTY])}>
                      <Plus aria-hidden />
                      {t('aiSettings.addFallback')}
                    </Button>
                  ) : null}
                </section>
                <div className="flex flex-wrap gap-2">
                  <Button type="submit" disabled={busy !== undefined || !settingProvider || !settingModel.trim() || !fallbacksFilled}>
                    {busy === 'model' ? t('systemAi.model.saving') : t('systemAi.model.save')}
                  </Button>
                  {overview.setting ? (
                    <Button type="button" variant="outline" disabled={busy !== undefined} onClick={() => void run('clear', () => api.delete(`${BASE}/model`), t('systemAi.modelCleared'))}>
                      {t('systemAi.model.clear')}
                    </Button>
                  ) : null}
                </div>
                <p className="text-muted-foreground text-xs">{t('systemAi.model.note')}</p>
              </form>
            </TabsContent>
            <TabsContent value="off-topic" className="space-y-4">
              <OffTopicModelForm
                overview={overview}
                listPath={`${BASE}/models`}
                busy={busy !== undefined}
                saving={busy === 'off-topic'}
                onSave={(value, saved) => void run('off-topic', () => api.put(`${BASE}/off-topic-model`, value), t('systemAi.offTopic.saved'), saved)}
                onClear={(cleared) => void run('off-topic-clear', () => api.delete(`${BASE}/off-topic-model`), t('systemAi.offTopic.cleared'), cleared)}
              />
            </TabsContent>
            <TabsContent value="keys" className="space-y-6">
              <section className="space-y-2">
                <h2 className="text-base font-medium">{t('systemAi.keys.title')}</h2>
                {overview.keys.length === 0 ? (
                  <p className="text-muted-foreground text-sm">{t('systemAi.keys.empty')}</p>
                ) : (
                  <ul aria-label={t('systemAi.keys.title')} className="divide-y rounded-md border">
                    {overview.keys.map((k) => (
                      <li key={k.id} className="flex flex-wrap items-center justify-between gap-2 px-3 py-2">
                        <div className="flex min-w-0 flex-wrap items-center gap-x-3 gap-y-1">
                          <span className="font-medium">{k.provider_name}</span>
                          <code className="text-muted-foreground text-sm">{k.mask}</code>
                          <StatusBadge status={k.status} />
                          <span className="text-muted-foreground text-xs">
                            {t('systemAi.usage', { requests: nf.format(k.requests_30d), input: nf.format(k.input_tokens_30d), output: nf.format(k.output_tokens_30d) })}
                          </span>
                          {results[k.id] ? <span className="text-xs">{results[k.id]}</span> : null}
                        </div>
                        <div className="flex gap-1">
                          <Button variant="ghost" size="icon" aria-label={t('keys.test.label', { provider: k.provider_name, mask: k.mask })} onClick={() => void onTest(k)}>
                            <FlaskConical aria-hidden />
                          </Button>
                          <Button
                            variant="ghost"
                            size="icon"
                            aria-label={t('keys.replace.label', { provider: k.provider_name, mask: k.mask })}
                            onClick={() => {
                              setError(undefined)
                              setReplaceSecret('')
                              setToReplace(k)
                            }}
                          >
                            <RefreshCw aria-hidden />
                          </Button>
                          <Button
                            variant="ghost"
                            size="icon"
                            aria-label={t('keys.delete.label', { provider: k.provider_name, mask: k.mask })}
                            onClick={() => {
                              setError(undefined)
                              setToDelete(k)
                            }}
                          >
                            <Trash2 aria-hidden />
                          </Button>
                        </div>
                      </li>
                    ))}
                  </ul>
                )}
              </section>
              <form onSubmit={onAdd} className="space-y-3" aria-label={t('keys.add.title')}>
                <h2 className="text-base font-medium">{t('keys.add.title')}</h2>
                <div className="grid gap-3 sm:grid-cols-2">
                  <div className="space-y-1.5">
                    <Label htmlFor="sys-add-provider">{t('keys.add.provider')}</Label>
                    <select id="sys-add-provider" className={nativeSelectClass} value={provider} onChange={(e) => setProvider(e.target.value)}>
                      <option value="">{t('keys.add.providerPlaceholder')}</option>
                      {overview.providers.map((p) => (
                        <option key={p.id} value={p.id}>
                          {p.name}
                        </option>
                      ))}
                    </select>
                  </div>
                  <div className="space-y-1.5">
                    <Label htmlFor="sys-add-key">{t('keys.add.key')}</Label>
                    <Input id="sys-add-key" type="password" autoComplete="off" spellCheck={false} maxLength={512} value={secret} onChange={(e) => setSecret(e.target.value)} />
                  </div>
                </div>
                <Button type="submit" disabled={busy !== undefined || !provider || !secret.trim()}>
                  {busy === 'add' ? t('keys.add.submitting') : t('keys.add.submit')}
                </Button>
              </form>
            </TabsContent>
            <TabsContent value="usage" className="space-y-4">
              <section className="space-y-2" aria-label={t('systemAi.usage.title')}>
                <h2 className="text-base font-medium">{t('systemAi.usage.title')}</h2>
                <UsagePanel idPrefix="system" path={`${BASE}/usage`} providers={overview.providers} />
              </section>
            </TabsContent>
          </Tabs>
        </>
      ) : null}

      <Dialog open={toReplace !== undefined} onOpenChange={(o) => !o && busy === undefined && setToReplace(undefined)}>
        <DialogContent>
          <form
            onSubmit={(e) => {
              e.preventDefault()
              if (!toReplace) return
              void run('replace', () => api.put(`${BASE}/keys/${encodeURIComponent(toReplace.id)}`, { key: replaceSecret.trim() }), t('keys.replace.done', { provider: toReplace.provider_name }), () => setToReplace(undefined))
            }}
          >
            <DialogHeader>
              <DialogTitle>{t('keys.replace.title', { provider: toReplace?.provider_name ?? '' })}</DialogTitle>
              <DialogDescription>{t('keys.replace.providerFixed')}</DialogDescription>
            </DialogHeader>
            <div className="space-y-1.5 py-3">
              <Label htmlFor="sys-replace-key">{t('keys.add.key')}</Label>
              <Input id="sys-replace-key" type="password" autoComplete="off" spellCheck={false} maxLength={512} value={replaceSecret} onChange={(e) => setReplaceSecret(e.target.value)} />
            </div>
            {error && toReplace ? (
              <Alert variant="destructive" role="alert">
                <AlertTitle>{errorText(t, error)}</AlertTitle>
              </Alert>
            ) : null}
            <DialogFooter>
              <Button type="submit" disabled={busy !== undefined || !replaceSecret.trim()}>
                {busy === 'replace' ? t('keys.replace.submitting') : t('keys.replace.submit')}
              </Button>
            </DialogFooter>
          </form>
        </DialogContent>
      </Dialog>

      <AlertDialog open={toDelete !== undefined} onOpenChange={(o) => !o && busy === undefined && setToDelete(undefined)}>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>{t('keys.delete.title')}</AlertDialogTitle>
            <AlertDialogDescription>{t('systemAi.delete.body')}</AlertDialogDescription>
          </AlertDialogHeader>
          {error && toDelete ? (
            <Alert variant="destructive" role="alert">
              <AlertTitle>{errorText(t, error)}</AlertTitle>
            </Alert>
          ) : null}
          <AlertDialogFooter>
            <AlertDialogCancel disabled={busy !== undefined}>{t('common.cancel')}</AlertDialogCancel>
            <Button
              variant="destructive"
              disabled={busy !== undefined}
              onClick={() => toDelete && void run('delete', () => api.delete(`${BASE}/keys/${encodeURIComponent(toDelete.id)}`), t('systemAi.deleted'), () => setToDelete(undefined))}
            >
              {busy === 'delete' ? t('keys.delete.deleting') : t('keys.delete.confirm')}
            </Button>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </Page>
  )
}
