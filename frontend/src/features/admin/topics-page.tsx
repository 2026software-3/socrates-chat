import { TopicBooksDialog } from '@/features/books/book-list'
import { Ban, BookOpen, ChartNoAxesCombined, CircleCheck, Pencil } from 'lucide-react'
import { useMemo, useRef, useState, type FormEvent } from 'react'
import { Page } from '@/components/page'
import { Alert, AlertTitle } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Alert as VeduteAlert } from '@/components/vedute/alert'
import { Button as VeduteButton } from '@/components/vedute/button'
import { DirectoryRow, DirectoryRowSkeleton } from '@/components/vedute/directory-row'
import { Field } from '@/components/vedute/field'
import { LengthNote } from '@/components/vedute/length-note'
import { MoreMenu } from '@/components/vedute/more-menu'
import { Pagination } from '@/components/vedute/pagination'
import { Select } from '@/components/vedute/select'
import { SkeletonRegion } from '@/components/vedute/skeleton'
import { Stamp } from '@/components/vedute/stamp'
import { StatusChip } from '@/components/vedute/status-chip'
import { Toast, type ToastNotification } from '@/components/vedute/toast'
import { ConfirmDialog, ConfirmFact } from '@/components/vedute/confirm-dialog'
import { errorText, useI18n, useT } from '@/i18n'
import { translateInBrowser } from '@/lib/browser-translator'
import { api, isApiError } from '@/lib/api'
import { LIMITS, overLimit, translationLimit } from '@/lib/limits'
import type { Topic } from '@/lib/types'
import { useFetch } from '@/lib/use-fetch'
import { GuidingQuestionsField } from './guiding-questions-field'
import { TopicDimensionsDialog } from './topic-dimensions'

type TopicInput = { title: string; questions: string[]; translations?: Topic['translations'] }

async function translateTopicFields(language: 'en' | 'es', sources: string[]) {
  let timer: ReturnType<typeof setTimeout> | undefined
  try {
    return await Promise.race([
      translateInBrowser('zh-TW', language, sources),
      new Promise<null>((resolve) => { timer = setTimeout(() => resolve(null), 5000) }),
    ])
  } finally {
    clearTimeout(timer)
  }
}

const cleanQuestions = (qs: string[]) => qs.map((q) => q.trim()).filter(Boolean)

function TopicForm({
  idPrefix,
  initial,
  submitLabel,
  pendingLabel,
  onSubmit,
  onCancel,
}: {
  idPrefix: string
  initial: TopicInput
  submitLabel: string
  pendingLabel: string
  onSubmit: (v: TopicInput) => Promise<void>
  onCancel?: () => void
}) {
  const t = useT()
  const [v, setV] = useState(initial)
  const [pending, setPending] = useState(false)
  const [error, setError] = useState<unknown>()

  const fields = [
    { key: 'title', source: v.title.trim(), changed: v.title.trim() !== initial.title },
    ...cleanQuestions(v.questions).map((source) => ({ key: `q:${source}`, source, changed: !initial.questions.includes(source) })),
  ].filter((field) => field.source)

  const tooLong = overLimit(v.title, LIMITS.title, initial.title) ||
    v.questions.some((question) => overLimit(question, LIMITS.guidingQuestion)) ||
    fields.some((field) => !field.changed && (['en', 'es'] as const).some((language) => overLimit(
      v.translations?.[language]?.[field.key] ?? '', translationLimit(field.key, field.source),
      initial.translations?.[language]?.[field.key],
    )))

  async function submit(e: FormEvent) {
    e.preventDefault()
    if (pending || !v.title.trim() || tooLong) return
    setPending(true)
    setError(undefined)
    try {
      const translations: NonNullable<Topic['translations']> = {}
      const changed = fields.filter((field) => field.changed)
      await Promise.all((['en', 'es'] as const).map(async (language) => {
        const values: Record<string, string> = {}
        const generated = changed.length ? await translateTopicFields(language, changed.map((f) => f.source)) : null
        changed.forEach((field, index) => {
          const value = generated?.[index]
          // 瀏覽器譯文過長時不送，改由後端翻譯；否則整份題目會存不進去
          if (value && !overLimit(value, translationLimit(field.key, field.source))) values[field.key] = value
        })
        for (const field of fields.filter((f) => !f.changed)) {
          const edited = v.translations?.[language]?.[field.key]?.trim()
          if (edited && edited !== initial.translations?.[language]?.[field.key]) values[field.key] = edited
        }
        if (Object.keys(values).length) translations[language] = values
      }))
      await onSubmit({ ...v, translations: Object.keys(translations).length ? translations : undefined })
      setV(initial)
    } catch (err) {
      setError(err)
    } finally {
      setPending(false)
    }
  }

  return (
    <form onSubmit={submit} className="min-w-0 space-y-3" noValidate>
      <div className="space-y-1.5">
        <Label htmlFor={`${idPrefix}-title`}>{t('admin.topics.titleLabel')}</Label>
        <Input
          id={`${idPrefix}-title`}
          value={v.title}
          required
          aria-invalid={error ? true : undefined}
          onChange={(e) => setV({ ...v, title: e.target.value })}
        />
        <LengthNote value={v.title} limit={LIMITS.title} saved={initial.title} />
      </div>
      <GuidingQuestionsField idPrefix={idPrefix} value={v.questions} onChange={(questions) => setV({ ...v, questions })} />
      {initial.title && fields.some((field) => field.changed) && <p role="status">{t('admin.topics.overwriteTranslations')}</p>}
      {initial.title && (['en', 'es'] as const).map((language) => (
        <fieldset key={language} className="min-w-0 space-y-2 wrap-anywhere">
          <legend>{language === 'en' ? 'English' : 'Español'}</legend>
          {fields.filter((field) => !field.changed).map((field, index) => (
            <label key={index} className="block">
              {field.source}
              <Input aria-label={`${language} — ${field.source}`}
                placeholder={t('admin.topics.pendingTranslation')}
                value={v.translations?.[language]?.[field.key] ?? ''}
                onChange={(e) => setV({ ...v, translations: { ...v.translations,
                  [language]: { ...v.translations?.[language], [field.key]: e.target.value },
                } })} />
              <LengthNote value={v.translations?.[language]?.[field.key] ?? ''} limit={translationLimit(field.key, field.source)}
                saved={initial.translations?.[language]?.[field.key]} />
            </label>
          ))}
        </fieldset>
      ))}
      <div aria-live="polite">
        {error ? (
          <Alert variant="destructive" role="alert">
            <AlertTitle>{errorText(t, error)}</AlertTitle>
          </Alert>
        ) : null}
      </div>
      <div className="flex gap-2">
        <Button type="submit" disabled={pending || !v.title.trim()}>
          {pending ? pendingLabel : submitLabel}
        </Button>
        {onCancel ? (
          <Button type="button" variant="outline" disabled={pending} onClick={onCancel}>
            {t('common.cancel')}
          </Button>
        ) : null}
      </div>
    </form>
  )
}

const TOPICS_PER_PAGE = 10
const topicDialogLayout = 'max-h-dvh min-w-0 overflow-y-auto bg-surface sm:max-w-lg sm:p-6 lg:max-w-2xl'

export function TopicsPage() {
  const t = useT()
  const { lang } = useI18n()
  const { data, error, loading, reload } = useFetch<Topic[]>('/api/topics')

  const [patchState, setPatchState] = useState<{ base: Topic[] | undefined; map: Record<string, Partial<Topic>> }>({
    base: undefined,
    map: {},
  })
  const patched = useMemo(() => (patchState.base === data ? patchState.map : {}), [patchState, data])
  const [toggling, setToggling] = useState<ReadonlySet<string>>(new Set())
  // 新增成功與切換失敗都是操作造成、一次性的結果，照 DESIGN.md「怎麼選」用 Toast。
  const [notification, setNotification] = useState<ToastNotification | null>(null)
  const results = useRef(0)
  const list = useRef<HTMLUListElement>(null)
  const filter = useRef<HTMLDivElement>(null)
  // 確認後題目可能因篩選從清單消失；記住它在本頁的位置，關閉視窗時把焦點交給下一筆。
  const confirmedAt = useRef<{ id: string; index: number }>(undefined)
  const notify = (kind: ToastNotification['kind'], message: string) => setNotification({ id: ++results.current, kind, message })
  const [bookTopic, setBookTopic] = useState<Topic>()
  const [editing, setEditing] = useState<Topic>()
  const [reviewing, setReviewing] = useState<Topic>()
  const [creating, setCreating] = useState(false)
  const [confirming, setConfirming] = useState<{ topic: Topic; next: boolean }>()
  const [query, setQuery] = useState('')
  const [status, setStatus] = useState('all')
  const [page, setPage] = useState(1)

  const topics = useMemo(() => (data ?? []).map((x) => ({ ...x, ...patched[x.id] })), [data, patched])
  const displayTitle = (topic: Topic) => topic.translations?.[lang]?.title ?? topic.title
  // 題號依整個題目庫的順序，搜尋、篩選或換頁後同一題的題號不變。
  const numerals = useMemo(() => new Map(topics.map((x, i) => [x.id, i + 1])), [topics])
  const q = query.trim().toLowerCase()
  const shown = topics.filter(
    (x) =>
      (status === 'all' || x.is_active === (status === 'active')) &&
      (!q || [displayTitle(x), x.title, ...(x.guiding_questions ?? [])].some((s) => s.toLowerCase().includes(q))),
  )
  const num = useMemo(() => new Intl.NumberFormat(lang), [lang])
  const filtered = q !== '' || status !== 'all'
  const pageCount = Math.ceil(shown.length / TOPICS_PER_PAGE)
  const currentPage = Math.min(page, Math.max(1, pageCount))
  const start = (currentPage - 1) * TOPICS_PER_PAGE
  const end = Math.min(start + TOPICS_PER_PAGE, shown.length)

  function patch(id: string, p: Partial<Topic>) {
    setPatchState((prev) => {
      const map = prev.base === data ? prev.map : {}
      return { base: data, map: { ...map, [id]: { ...map[id], ...p } } }
    })
  }

  async function create(v: TopicInput) {
    const body: Pick<Topic, 'title' | 'guiding_questions' | 'translations'> = { title: v.title.trim(), translations: v.translations }
    const questions = cleanQuestions(v.questions)
    if (questions.length > 0) body.guiding_questions = questions
    await api.post('/api/topics', body)
    setCreating(false)
    notify('success', t('admin.topics.created', { title: body.title }))
    reload()
  }

  async function edit(topic: Topic, v: TopicInput) {
    const body: Partial<Pick<Topic, 'title' | 'guiding_questions' | 'translations'>> = {}
    if (v.title.trim() !== topic.title) body.title = v.title.trim()
    const questions = cleanQuestions(v.questions)
    const before = topic.guiding_questions ?? []
    if (questions.length !== before.length || questions.some((q, i) => q !== before[i])) body.guiding_questions = questions
    if (v.translations) body.translations = v.translations
    if (Object.keys(body).length > 0) {
      const updated = await api.patch<Topic>(`/api/topics/${encodeURIComponent(topic.id)}`, body)
      patch(topic.id, updated ?? body)
    }
    setEditing(undefined)
  }

  async function toggle(topic: Topic, next: boolean) {
    if (toggling.has(topic.id)) return
    setToggling((s) => new Set(s).add(topic.id))
    patch(topic.id, { is_active: next })
    try {
      await api.patch(`/api/topics/${encodeURIComponent(topic.id)}`, { is_active: next })
      if (status !== 'all') {
        const remainingPages = Math.ceil((shown.length - 1) / TOPICS_PER_PAGE)
        setPage((selected) => Math.min(selected, Math.max(1, remainingPages)))
      }
    } catch (err) {
      patch(topic.id, { is_active: !next })
      // 伺服器或網路問題才附錯誤代碼，方便回報；預期中的 4xx 不顯示。
      const code = isApiError(err) && err.status >= 500 && err.requestId ? ` ${t('common.requestId', { id: err.requestId })}` : ''
      notify('error', `${errorText(t, err)}${code}`)
    } finally {
      setToggling((s) => {
        const copy = new Set(s)
        copy.delete(topic.id)
        return copy
      })
      setConfirming(undefined)
    }
  }

  return (
    <Page
      title={t('admin.topics.title')}
      description={<span className="hidden md:inline">{t('admin.topics.intro')}</span>}
    >
      <div className="max-w-5xl space-y-6">
        <div className="grid items-center gap-4 md:grid-cols-2">
          <VeduteButton className="md:col-start-2 md:row-start-1 md:justify-self-end" onClick={() => setCreating(true)}>
            {t('admin.topics.new')}
          </VeduteButton>

          {data ? (
            <>
              <div className="grid gap-3 md:col-span-2 md:flex md:items-end">
                <div className="min-w-0 md:flex-1">
                  <Field
                    hideLabel
                    label={t('admin.topics.searchLabel')}
                    placeholder={t('admin.topics.searchLabel')}
                    type="search"
                    value={query}
                    onChange={(event) => {
                      setQuery(event.target.value)
                      setPage(1)
                    }}
                  />
                </div>
                <div ref={filter} className="md:w-32 md:shrink-0">
                  <Select
                    inset
                    label={<span className="sr-only">{t('admin.topics.statusFilter')}</span>}
                    options={[
                      { value: 'all', label: t('admin.topics.statusAll') },
                      { value: 'active', label: t('admin.topics.statusActive') },
                      { value: 'inactive', label: t('admin.topics.inactive') },
                    ]}
                    value={status}
                    onValueChange={(value) => {
                      setStatus(value)
                      setPage(1)
                    }}
                  />
                </div>
              </div>
              <div className="type-note flex flex-wrap gap-x-3 text-ink-soft md:col-start-1 md:row-start-1" aria-live="polite">
                <span>
                  {filtered
                    ? t('admin.topics.countFiltered', { shown: num.format(shown.length), count: num.format(topics.length) })
                    : t('admin.topics.count', { count: num.format(topics.length) })}
                </span>
                {pageCount > 1 ? (
                  <span>{t('admin.topics.range', { start: num.format(start + 1), end: num.format(end) })}</span>
                ) : null}
              </div>
            </>
          ) : null}
        </div>

        {error ? (
          <VeduteAlert kind="error">
            <p>{errorText(t, error)}</p>
            {isApiError(error) && error.requestId ? <p>{t('common.requestId', { id: error.requestId })}</p> : null}
            <VeduteButton variant="quiet" className="mt-2" onClick={reload}>{t('common.retry')}</VeduteButton>
          </VeduteAlert>
        ) : null}

        {loading && !data ? (
          <SkeletonRegion loadingLabel={t('common.loading')} className="space-y-3">
            {[1, 2, 3].map((row) => <DirectoryRowSkeleton key={row} variant="topic" />)}
          </SkeletonRegion>
        ) : null}

        {data ? (
          <div className="space-y-3">
            {shown.length === 0 ? (
              <p className="type-note border border-dashed border-ink-faint p-6 text-center text-ink-soft">
                {t(topics.length === 0 ? 'admin.topics.empty' : 'admin.topics.noMatch')}
              </p>
            ) : (
              <ul ref={list} tabIndex={-1} aria-label={t('admin.topics.list')} className="scroll-mt-24 space-y-3 outline-none">
                {shown.slice(start, end).map((topic, index) => {
                  const title = displayTitle(topic)
                  const editLabel = t('admin.topics.edit', { title })
                  const toggleLabel = t(topic.is_active ? 'admin.topics.deactivateAria' : 'admin.topics.activateAria', { title })
                  const moreLabel = t('admin.topics.more', { title })
                  const ToggleIcon = topic.is_active ? Ban : CircleCheck
                  return (
                    <li key={topic.id} data-topic-id={topic.id}>
                      <DirectoryRow
                        variant="topic"
                        tone={topic.is_active ? 'topic' : 'inactive'}
                        stamp={<Stamp prefix="ΖΗΤ." numeral={numerals.get(topic.id) ?? 0} tone="caeruleum" />}
                        title={title}
                        status={<StatusChip tone={topic.is_active ? 'active' : 'inactive'}>{t(topic.is_active ? 'admin.topics.active' : 'admin.topics.inactive')}</StatusChip>}
                        actions={
                          <>
                            <VeduteButton variant="icon" aria-label={editLabel} onClick={() => setEditing(topic)}>
                              <Pencil aria-hidden="true" />
                            </VeduteButton>
                            <VeduteButton variant="icon" aria-label={toggleLabel}
                              disabled={toggling.has(topic.id)} onClick={() => {
                                confirmedAt.current = { id: topic.id, index }
                                setConfirming({ topic, next: !topic.is_active })
                              }}>
                              <ToggleIcon aria-hidden="true" />
                            </VeduteButton>
                            <MoreMenu label={moreLabel} items={[
                              { label: t('books.topicList'), icon: BookOpen, onSelect: () => setBookTopic(topic) },
                              { label: t('admin.dimensions.open'), icon: ChartNoAxesCombined, onSelect: () => setReviewing({ ...topic, title }) },
                            ]} />
                          </>
                        }
                      />
                    </li>
                  )
                })}
              </ul>
            )}
            <Pagination page={currentPage} pageCount={pageCount} onPageChange={(next) => {
              setPage(next)
              // 分頁鈕在清單底部；換頁後把焦點與視窗一起帶到新一頁的清單開頭，Tab 接著就是第一筆的操作。
              requestAnimationFrame(() => {
                list.current?.focus({ preventScroll: true })
                list.current?.scrollIntoView({ block: 'start' })
              })
            }} labels={{
              navigation: t('admin.topics.pagination'),
              previous: t('admin.topics.previousPage'),
              next: t('admin.topics.nextPage'),
              page: (value) => t('admin.topics.pageNumber', { page: num.format(value) }),
            }} />
          </div>
        ) : null}
      </div>

      <Dialog open={creating} onOpenChange={setCreating}>
        <DialogContent className={topicDialogLayout} showCloseButton={false}>
          <DialogHeader>
            <DialogTitle>{t('admin.topics.create')}</DialogTitle>
            <DialogDescription>{t('admin.topics.createDesc')}</DialogDescription>
          </DialogHeader>
          <TopicForm
            idPrefix="create"
            initial={{ title: '', questions: [] }}
            submitLabel={t('admin.topics.create')}
            pendingLabel={t('admin.topics.creating')}
            onSubmit={create}
            onCancel={() => setCreating(false)}
          />
        </DialogContent>
      </Dialog>

      {confirming ? (
        <ConfirmDialog
          open
          onOpenChange={(open) => !open && setConfirming(undefined)}
          title={t(confirming.next ? 'admin.topics.activateTitle' : 'admin.topics.deactivateTitle')}
          description={t(confirming.next ? 'admin.topics.activateBody' : 'admin.topics.deactivateBody')}
          confirmLabel={t(confirming.next ? 'admin.topics.activateConfirm' : 'admin.topics.deactivateConfirm')}
          destructive={!confirming.next}
          pending={toggling.has(confirming.topic.id)}
          onConfirm={() => void toggle(confirming.topic, confirming.next)}
          onCloseAutoFocus={(event) => {
            const at = confirmedAt.current
            const rows = list.current?.querySelectorAll('li') ?? []
            if (!at || [...rows].some((row) => row.dataset.topicId === at.id)) return
            event.preventDefault()
            const next = rows[Math.min(at.index, rows.length - 1)]?.querySelector('button')
            ;(next ?? filter.current?.querySelector<HTMLElement>('button, [role="combobox"]'))?.focus()
          }}
        >
          <ConfirmFact label={t('admin.topics.fact.topic')}>{displayTitle(confirming.topic)}</ConfirmFact>
        </ConfirmDialog>
      ) : null}

      {bookTopic ? <TopicBooksDialog key={bookTopic.id} topic={bookTopic} close={() => setBookTopic(undefined)} /> : null}

      {reviewing ? <TopicDimensionsDialog key={reviewing.id} topic={reviewing} close={() => setReviewing(undefined)} /> : null}

      <Dialog open={editing !== undefined} onOpenChange={(o) => !o && setEditing(undefined)}>
        <DialogContent className={topicDialogLayout} showCloseButton={false}>
          <DialogHeader>
            <DialogTitle>{t('admin.topics.editTitle')}</DialogTitle>
            <DialogDescription>{t('admin.topics.editDesc')}</DialogDescription>
          </DialogHeader>
          {editing ? (
            <TopicForm
              key={editing.id}
              idPrefix="edit"
              initial={{ title: editing.title, questions: editing.guiding_questions ?? [], translations: editing.translations }}
              submitLabel={t('common.save')}
              pendingLabel={t('admin.topics.saving')}
              onSubmit={(v) => edit(editing, v)}
              onCancel={() => setEditing(undefined)}
            />
          ) : null}
        </DialogContent>
      </Dialog>
      <Toast notification={notification} dismissLabel={t('admin.topics.dismissToast')} onDismiss={(id) => {
        setNotification((current) => current?.id === id ? null : current)
      }} />
    </Page>
  )
}
