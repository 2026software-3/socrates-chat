import { TopicBooksDialog } from '@/features/books/book-list'
import { Ban, BookOpen, ChartNoAxesCombined, CircleCheck, Pencil } from 'lucide-react'
import { useMemo, useRef, useState, type FormEvent } from 'react'
import { Page } from '@/components/page'
import { Alert as VeduteAlert } from '@/components/vedute/alert'
import { BookDialog, BookDialogActions } from '@/components/vedute/book-dialog'
import { Button as VeduteButton } from '@/components/vedute/button'
import { DirectoryRow, DirectoryRowSkeleton } from '@/components/vedute/directory-row'
import { Field } from '@/components/vedute/field'
import { FormSection } from '@/components/vedute/form-section'
import { InfoHint } from '@/components/vedute/info-hint'
import { MoreMenu } from '@/components/vedute/more-menu'
import { Pagination } from '@/components/vedute/pagination'
import { Select } from '@/components/vedute/select'
import { SkeletonRegion } from '@/components/vedute/skeleton'
import { Stamp } from '@/components/vedute/stamp'
import { StatusChip } from '@/components/vedute/status-chip'
import { Textarea } from '@/components/vedute/textarea'
import { Toast, type ToastNotification } from '@/components/vedute/toast'
import { ConfirmDialog, ConfirmFact } from '@/components/vedute/confirm-dialog'
import { errorText, useI18n, useT } from '@/i18n'
import { translateInBrowser } from '@/lib/browser-translator'
import { api, isApiError } from '@/lib/api'
import { LIMITS, overLimit, translationLimit } from '@/lib/limits'
import type { Topic } from '@/lib/types'
import { useFetch } from '@/lib/use-fetch'
import { GuidingQuestionsField } from './guiding-questions-field'
import { operationErrorText } from './operation-error'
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

const TRANSLATED = [{ language: 'en', name: 'English' }, { language: 'es', name: 'Español' }] as const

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
  onCancel: () => void
}) {
  const t = useT()
  const [v, setV] = useState(initial)
  const [pending, setPending] = useState(false)
  const [failure, setFailure] = useState<ToastNotification | null>(null)
  const failures = useRef(0)

  const fields = [
    { key: 'title', source: v.title.trim(), changed: v.title.trim() !== initial.title },
    ...cleanQuestions(v.questions).map((source) => ({ key: `q:${source}`, source, changed: !initial.questions.includes(source) })),
  ].filter((field) => field.source)

  // 只有這裡算出來的修改會送出：空白的譯文與沒改過的譯文都不送
  const editedTranslation = (language: 'en' | 'es', key: string) => {
    const value = v.translations?.[language]?.[key]?.trim()
    return value && value !== initial.translations?.[language]?.[key] ? value : undefined
  }
  const questions = cleanQuestions(v.questions)
  const dirty = v.title.trim() !== initial.title ||
    questions.length !== initial.questions.length ||
    questions.some((question, i) => question !== initial.questions[i]) ||
    fields.some((field) => !field.changed && TRANSLATED.some(({ language }) => editedTranslation(language, field.key)))

  const tooLong = overLimit(v.title, LIMITS.title, initial.title) ||
    v.questions.some((question) => overLimit(question, LIMITS.guidingQuestion)) ||
    fields.some((field) => !field.changed && (['en', 'es'] as const).some((language) => overLimit(
      v.translations?.[language]?.[field.key] ?? '', translationLimit(field.key, field.source),
      initial.translations?.[language]?.[field.key],
    )))

  async function submit(e: FormEvent) {
    e.preventDefault()
    if (pending || !v.title.trim() || !dirty || tooLong) return
    setPending(true)
    setFailure(null)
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
          const edited = editedTranslation(language, field.key)
          if (edited) values[field.key] = edited
        }
        if (Object.keys(values).length) translations[language] = values
      }))
      await onSubmit({ ...v, translations: Object.keys(translations).length ? translations : undefined })
      setV(initial)
    } catch (err) {
      setFailure({ id: ++failures.current, kind: 'error', message: operationErrorText(t, err) })
    } finally {
      setPending(false)
    }
  }

  return (
    <form onSubmit={submit} className="grid min-w-0 gap-4" noValidate>
      <FormSection numeral={1} title={t('admin.topics.sectionTopic')}>
        <Field
          id={`${idPrefix}-title`}
          label={t('admin.topics.titleLabel')}
          value={v.title}
          required
          limit={LIMITS.title}
          savedValue={initial.title}
          onChange={(e) => setV({ ...v, title: e.target.value })}
        />
      </FormSection>
      <GuidingQuestionsField numeral={2} idPrefix={idPrefix} value={v.questions} onChange={(questions) => setV({ ...v, questions })} />
      {initial.title ? (
        <FormSection
          numeral={3}
          title={t('admin.topics.translations')}
          hint={
            <InfoHint kind="ai" label={t('common.hint.about', { topic: t('admin.topics.translations') })}>
              {t('admin.topics.translationsHint')}
            </InfoHint>
          }
        >
          {fields.some((field) => field.changed) ? (
            <p role="status" className="type-note text-ochra">{t('admin.topics.overwriteTranslations')}</p>
          ) : null}
          {fields.filter((field) => !field.changed).map((field, index) => (
            <div key={index} className="grid min-w-0 gap-2">
              <p className="type-body-strong">{field.source}</p>
              <div className="grid min-w-0 gap-x-4 gap-y-2 md:grid-cols-2">
                {TRANSLATED.map(({ language, name }) => {
                  const props = {
                    label: name,
                    'aria-label': `${name} — ${field.source}`,
                    placeholder: t('admin.topics.pendingTranslation'),
                    value: v.translations?.[language]?.[field.key] ?? '',
                    limit: translationLimit(field.key, field.source),
                    savedValue: initial.translations?.[language]?.[field.key],
                    onChange: (e: { target: { value: string } }) => setV({ ...v, translations: { ...v.translations,
                      [language]: { ...v.translations?.[language], [field.key]: e.target.value },
                    } }),
                  }
                  return field.key === 'title' ? <Field key={language} {...props} /> : <Textarea key={language} autoGrow {...props} />
                })}
              </div>
            </div>
          ))}
        </FormSection>
      ) : null}
      <BookDialogActions toast={{ notification: failure, dismissLabel: t('admin.topics.dismissToast'), onDismiss: () => setFailure(null) }}>
        <VeduteButton variant="quiet" className="flex-1 md:flex-none" disabled={pending} onClick={onCancel}>{t('common.cancel')}</VeduteButton>
        <VeduteButton type="submit" className="flex-1 md:flex-none" disabled={pending || !v.title.trim() || !dirty}>{pending ? pendingLabel : submitLabel}</VeduteButton>
      </BookDialogActions>
    </form>
  )
}

const TOPICS_PER_PAGE = 10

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
  // 新增、儲存成功與切換失敗都是操作造成、一次性的結果，照 DESIGN.md「怎麼選」用 Toast。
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
      notify('success', t('admin.topics.updated', { title: v.title.trim() }))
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
      notify('error', operationErrorText(t, err))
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
      hint={t('admin.topics.intro')}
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

      {creating ? (
        <BookDialog title={t('admin.topics.create')} close={() => setCreating(false)}>
          <TopicForm
            idPrefix="create"
            initial={{ title: '', questions: [] }}
            submitLabel={t('admin.topics.create')}
            pendingLabel={t('admin.topics.creating')}
            onSubmit={create}
            onCancel={() => setCreating(false)}
          />
        </BookDialog>
      ) : null}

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

      {editing ? (
        <BookDialog key={editing.id} title={t('admin.topics.editTitle')} close={() => setEditing(undefined)}>
          <TopicForm
            idPrefix="edit"
            initial={{ title: editing.title, questions: editing.guiding_questions ?? [], translations: editing.translations }}
            submitLabel={t('common.save')}
            pendingLabel={t('admin.topics.saving')}
            onSubmit={(v) => edit(editing, v)}
            onCancel={() => setEditing(undefined)}
          />
        </BookDialog>
      ) : null}
      <Toast notification={notification} dismissLabel={t('admin.topics.dismissToast')} onDismiss={(id) => {
        setNotification((current) => current?.id === id ? null : current)
      }} />
    </Page>
  )
}
