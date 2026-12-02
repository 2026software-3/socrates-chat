import { useEffect, useMemo, useRef, useState, type FormEvent } from 'react'
import { Archive, CalendarClock, Eye, ListChecks, Pencil, RotateCcw, Send, Square, Trash2 } from 'lucide-react'
import { Link } from 'react-router'
import { toast } from 'sonner'
import { NameConfirmDialog } from '@/components/name-confirm-dialog'
import { Dialog, DialogClose, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Alert } from '@/components/vedute/alert'
import { Button } from '@/components/vedute/button'
import { DirectoryRow, DirectoryRowSkeleton } from '@/components/vedute/directory-row'
import { Field } from '@/components/vedute/field'
import { Meta } from '@/components/vedute/meta'
import { MoreMenu } from '@/components/vedute/more-menu'
import { Select } from '@/components/vedute/select'
import { SkeletonRegion } from '@/components/vedute/skeleton'
import { Stamp } from '@/components/vedute/stamp'
import { StatusChip } from '@/components/vedute/status-chip'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/vedute/tabs'
import { Textarea } from '@/components/vedute/textarea'
import { ConfirmDialog, ConfirmFact } from '@/features/chat/confirm-dialog'
import { errorText, useI18n, useT } from '@/i18n'
import { api, isApiError } from '@/lib/api'
import type { Activity, ActivityStatus, Classroom, Topic } from '@/lib/types'
import { useFetch, usePagedFetch } from '@/lib/use-fetch'
import { TopicListField } from './topic-list-field'

const STATUS_TONE = {
  draft: 'draft',
  published: 'active',
  closed: 'inactive',
} as const satisfies Record<ActivityStatus, 'draft' | 'active' | 'inactive'>

function ActivityError({ error, onRetry }: { error: unknown; onRetry: () => void }) {
  const t = useT()
  return (
    <Alert kind="error">
      <p>{errorText(t, error)}</p>
      {isApiError(error) && error.requestId ? <p>{t('common.requestId', { id: error.requestId })}</p> : null}
      <Button variant="quiet" className="mt-2" onClick={onRetry}>{t('common.retry')}</Button>
    </Alert>
  )
}

const LIFECYCLE_ACTION = { draft: 'publish', published: 'close', closed: 'reopen' } as const

const activityDialogLayout = 'max-h-dvh min-w-0 overflow-y-auto bg-surface sm:max-w-lg sm:p-6 lg:max-w-xl'

type Values = { title: string; description: string; topicIds: string[]; opensAt: string; closesAt: string }

/** datetime-local uses the browser's time zone; schedules are minute-precision, so seconds and milliseconds are dropped. */
function localTime(iso: string | null): string {
  if (!iso) return ''
  const d = new Date(iso)
  return new Date(d.getTime() - d.getTimezoneOffset() * 60000).toISOString().slice(0, 16)
}

/** 目前時間（到分鐘）；新選的開放時間不可早於它，沿用 datetime-local 的格式當 min。 */
function nowLocal(): string {
  return localTime(new Date().toISOString())
}

function utcTime(local: string): string | null {
  return local ? new Date(local).toISOString() : null
}

/** 建立與編輯共用的表單。 */
function ActivityForm({
  idPrefix,
  initial,
  topicById,
  topicsFailed,
  submitLabel,
  publishLabel,
  onSubmit,
}: {
  idPrefix: string
  initial: Values
  topicById: ReadonlyMap<string, Topic>
  topicsFailed: boolean
  submitLabel: string
  /** 有值時多一顆「儲存並發布」按鈕（建立表單用）。 */
  publishLabel?: string
  /** 失敗時 throw。 */
  onSubmit: (v: Values, publish: boolean) => Promise<void>
}) {
  const t = useT()
  const [values, setValues] = useState<Values>(initial)
  const [pending, setPending] = useState(false)
  const [titleError, setTitleError] = useState(false)
  const [topicError, setTopicError] = useState(false)
  const [serverError, setServerError] = useState<string>()
  // 後端回 409 activity_topic_locked 後，已儲存的題目固定在最前面，只能在其後新增
  const [locked, setLocked] = useState(false)
  const busy = useRef(false)

  async function submit(e: FormEvent | undefined, publish = false) {
    e?.preventDefault()
    if (busy.current) return
    // 活動至少要有一個題庫題目（S-04.7）；標題與題目都缺時一起提示
    const titleMissing = !values.title.trim()
    const topicMissing = values.topicIds.length === 0
    setTitleError(titleMissing)
    setTopicError(topicMissing)
    if (titleMissing || topicMissing) return
    // 只擋「這次改動」的欄位：既有的過去時間（例如已結束的活動）不改就仍可儲存
    const now = nowLocal()
    if ((values.opensAt !== initial.opensAt && values.opensAt && values.opensAt < now) ||
        (values.closesAt !== initial.closesAt && values.closesAt && values.closesAt < now)) {
      setServerError(t('teacher.activities.schedulePast'))
      return
    }
    if ((values.opensAt && !Number.isFinite(new Date(values.opensAt).getTime())) ||
        (values.closesAt && !Number.isFinite(new Date(values.closesAt).getTime())) ||
        (values.opensAt && values.closesAt && new Date(values.closesAt) <= new Date(values.opensAt))) {
      setServerError(t('error.invalid_schedule'))
      return
    }
    setServerError(undefined)
    busy.current = true
    setPending(true)
    try {
      await onSubmit({ ...values, title: values.title.trim() }, publish)
    } catch (err) {
      if (isApiError(err) && err.code === 'activity_topic_locked') {
        // 已有學生開始對話：題目清單還原成已儲存的內容並鎖住它們，教師只能在後面新增
        setValues((v) => ({ ...v, topicIds: initial.topicIds }))
        setLocked(true)
      }
      // 前端自己丟的一般 Error（例如尚無可用教室）直接顯示其訊息
      setServerError(err instanceof Error && err.name !== 'ApiError' ? err.message : errorText(t, err))
    } finally {
      busy.current = false
      setPending(false)
    }
  }

  return (
    <form onSubmit={submit} noValidate className="space-y-3">
      <div className="space-y-1.5">
        <Field
          label={t('teacher.activities.titleLabel')}
          id={`${idPrefix}-title`}
          value={values.title}
          aria-invalid={titleError}
          aria-describedby={titleError ? `${idPrefix}-title-error` : undefined}
          onChange={(e) => setValues({ ...values, title: e.target.value })}
        />
        {titleError ? (
          <p id={`${idPrefix}-title-error`} role="alert" className="type-note text-error">
            {t('teacher.activities.titleRequired')}
          </p>
        ) : null}
      </div>
      <Textarea
        id={`${idPrefix}-desc`}
        rows={2}
        label={t('teacher.activities.descriptionLabel')}
        value={values.description}
        onChange={(e) => setValues({ ...values, description: e.target.value })}
      />
      <TopicListField
        idPrefix={idPrefix}
        topicIds={values.topicIds}
        topicById={topicById}
        lockedCount={locked ? initial.topicIds.length : 0}
        invalid={topicError}
        failed={topicsFailed}
        onChange={(topicIds) => {
          setValues({ ...values, topicIds })
          setTopicError(false)
        }}
      />
      <div className="grid gap-3 lg:grid-cols-2">
        {(['opensAt', 'closesAt'] as const).map((field) => {
          // 已存在且未改動的過去時間要能顯示，所以 min 取「現在」與原值中較早者
          const floor = [nowLocal(), initial[field]].filter(Boolean).sort()[0]
          const min = field === 'closesAt' && values.opensAt > floor ? values.opensAt : floor
          return (
            <Field
              key={field}
              id={`${idPrefix}-${field}`}
              label={t(field === 'opensAt' ? 'teacher.activities.opensAt' : 'teacher.activities.closesAt')}
              type="datetime-local"
              step="60"
              min={min}
              value={values[field]}
              onChange={(e) => setValues({ ...values, [field]: e.target.value })}
            />
          )
        })}
      </div>
      {serverError ? <Alert kind="error">{serverError}</Alert> : null}
      <div className="grid grid-cols-2 gap-2 sm:flex sm:flex-wrap lg:justify-end">
        <DialogClose asChild><Button variant="quiet">{t('common.cancel')}</Button></DialogClose>
        <Button type="submit" variant={publishLabel ? 'quiet' : 'primary'} disabled={pending}>
          {pending ? t('teacher.working') : submitLabel}
        </Button>
        {publishLabel ? (
          <Button type="button" className="col-span-2" disabled={pending} onClick={() => void submit(undefined, true)}>
            {publishLabel}
          </Button>
        ) : null}
      </div>
      {publishLabel ? <p className="type-note text-ink-soft">{t('teacher.activities.publishHint')}</p> : null}
    </form>
  )
}

const ACTIVITY_VIEWS = ['all', 'published', 'draft', 'closed', 'archived'] as const
type ActivityView = (typeof ACTIVITY_VIEWS)[number]

function ActivityRow({
  activity,
  numeral,
  topicById,
  busy,
  error,
  archived,
  onEdit,
  onToggle,
  onArchive,
  onDelete,
  href,
}: {
  href?: string
  activity: Activity
  numeral: number
  topicById: ReadonlyMap<string, Topic>
  busy: boolean
  archived: boolean
  error: string | undefined
  onEdit: () => void
  onToggle: () => void
  onArchive: () => void
  onDelete: () => void
}) {
  const t = useT()
  const { lang } = useI18n()
  const title = activity.translations?.[lang]?.title ?? activity.title
  const description = activity.translations?.[lang]?.description ?? activity.description
  const [now, setNow] = useState(Date.now)
  useEffect(() => {
    // Refresh on the exact next boundary, then schedule the following one.
    const next = [activity.opens_at, activity.closes_at].filter((v): v is string => !!v)
      .map((v) => new Date(v).getTime()).filter((v) => v > now).sort((a, b) => a - b)[0]
    if (next === undefined) return
    const timer = window.setTimeout(() => setNow(Date.now()), Math.min(next - now, 2147483647))
    return () => window.clearTimeout(timer)
  }, [activity.opens_at, activity.closes_at, now])
  const isOpen = !archived && !activity.is_archived && activity.status === 'published' &&
    (!activity.opens_at || now >= new Date(activity.opens_at).getTime()) &&
    (!activity.closes_at || now < new Date(activity.closes_at).getTime())
  const dateTime = (iso: string) => new Intl.DateTimeFormat(lang, { dateStyle: 'medium', timeStyle: 'short' }).format(new Date(iso))
  const isArchived = archived || activity.is_archived
  const tone = isArchived ? 'inactive' : isOpen ? 'active' : activity.status === 'closed' ? 'ended' : activity.status === 'draft' ? 'draft' : 'inactive'
  // Figma E31：一行 Data/Meta 寫截止日（草稿寫尚未發布、排程中寫開放日、已結束寫結束日）
  const schedule = activity.status === 'draft'
    ? t('teacher.activities.notPublished')
    : activity.status === 'closed'
      ? activity.closes_at ? t('teacher.activities.endedOn', { date: dateTime(activity.closes_at) }) : null
      : activity.opens_at && !isOpen && now < new Date(activity.opens_at).getTime()
        ? t('teacher.activities.opensOn', { date: dateTime(activity.opens_at) })
        : activity.closes_at ? t('teacher.activities.deadline', { date: dateTime(activity.closes_at) }) : t('teacher.activities.noDeadline')
  const canLifecycle = !activity.is_archived
  return (
    <DirectoryRow
      tone={tone}
      stamp={<Stamp prefix="ACTVM" numeral={numeral} tone={tone === 'active' ? 'aerugo' : tone === 'draft' ? 'ochra' : 'paper'} />}
      title={href ? (
        <Link to={href} className="-my-2 inline-flex min-h-11 max-w-full items-center underline decoration-chalk decoration-1 underline-offset-4 focus-visible:outline-2 -outline-offset-2 focus-visible:outline-chalk">
          <span className="min-w-0 wrap-anywhere">{title}</span>
        </Link>
      ) : <span className="wrap-anywhere">{title}</span>}
      status={(
        <div className="flex flex-wrap gap-1">
          <StatusChip tone={isArchived ? 'inactive' : STATUS_TONE[activity.status]}>{t(isOpen ? 'teacher.activities.status.open' : `teacher.activities.status.${activity.status}`)}</StatusChip>
          {activity.is_archived ? <StatusChip tone="inactive">{t('archiveView.archived')}</StatusChip> : null}
        </div>
      )}
      meta={(
        <>
          {schedule ? <Meta variant="bibliographic" icon={CalendarClock} value={schedule} /> : null}
          {/* Figma 的列只有截止與參與；題目與說明是既有功能（F-29.1），收成一行 Data/Meta 與一行小字保留 */}
          {activity.topic_ids.length > 0 ? (
            <Meta
              variant="bibliographic"
              icon={ListChecks}
              value={(
                <ol aria-label={t('teacher.activities.topicsOf', { title })} className="inline-flex flex-wrap gap-x-3 gap-y-0.5">
                  {activity.topic_ids.map((id, i) => (
                    <li key={id}><span aria-hidden="true">{i + 1}. </span>{topicById.get(id)?.title ?? t('teacher.activities.topicUnavailable')}</li>
                  ))}
                </ol>
              )}
            />
          ) : null}
          {description ? <p className="type-note basis-full line-clamp-2 wrap-anywhere text-ink-soft">{description}</p> : null}
          {error ? <div className="basis-full"><Alert kind="error">{error}</Alert></div> : null}
        </>
      )}
      actions={(
        <>
          {canLifecycle && activity.status === 'draft' ? (
            <Button onClick={onToggle} disabled={busy}>
              {t('teacher.activities.publish')}
              <Send aria-hidden="true" />
            </Button>
          ) : null}
          {href && activity.status !== 'draft' ? (
            <Button asChild variant="icon" aria-label={t('teacher.activities.viewResultsOf', { title })}>
              <Link to={href}><Eye aria-hidden="true" /></Link>
            </Button>
          ) : null}
          {canLifecycle && activity.status === 'closed' ? (
            <Button variant="icon" aria-label={t('teacher.activities.reopen')} onClick={onToggle} disabled={busy}>
              <RotateCcw aria-hidden="true" />
            </Button>
          ) : null}
          <MoreMenu
            label={t('common.moreActions', { name: title })}
            items={[
              { label: t('teacher.activities.edit'), icon: Pencil, onSelect: onEdit, disabled: busy },
              canLifecycle && activity.status === 'published' && { label: t('teacher.activities.close'), icon: Square, onSelect: onToggle, disabled: busy },
              {
                label: t(activity.is_archived ? 'teacher.activities.restore' : 'teacher.activities.archive'),
                icon: activity.is_archived ? RotateCcw : Archive,
                onSelect: onArchive,
                disabled: busy,
              },
              { label: t('teacher.activities.delete'), icon: Trash2, onSelect: onDelete, destructive: true },
            ]}
          />
        </>
      )}
    />
  )
}

/**
 * 教師／管理者：建立、編輯、發布、停止開放討論活動。
 * 帶 `classroomId` 時只管理該教室（教室頁內嵌），活動標題連到 `${detailBase}/${活動 id}` 的論點分布。
 */
export function ActivitiesPanel({ classroomId, detailBase }: { classroomId?: string; detailBase?: string }) {
  const t = useT()
  const { lang } = useI18n()
  const classrooms = useFetch<Classroom[]>('/api/classrooms')
  const [roomId, setRoomId] = useState(classroomId ?? '')
  const writableRooms = useMemo(() => (classrooms.data ?? []).filter((r) => !r.is_archived), [classrooms.data])
  // 只有確定載入且未封存的教室才可編輯；載入中或失敗時視為不可用
  const writableRoomIds = useMemo(() => new Set(writableRooms.map((r) => r.id)), [writableRooms])
  const selectedRoom = classroomId
    ? writableRoomIds.has(classroomId)
      ? classroomId
      : undefined
    : writableRooms.some((r) => r.id === roomId)
      ? roomId
      : writableRooms[0]?.id
  // Figma E31：全部／進行中／草稿／已結束 四個頁籤（API 沒有狀態篩選，就地篩已載入的活動），已封存另取一份清單
  const [view, setView] = useState<ActivityView>('all')
  const showArchived = view === 'archived'
  const [deleting, setDeleting] = useState<Activity>()
  const [creating, setCreating] = useState(false)
  const [confirming, setConfirming] = useState<{ activity: Activity; kind: 'publish' | 'close' | 'reopen' | 'archive' }>()
  const listParams = new URLSearchParams()
  if (classroomId) listParams.set('classroom_id', classroomId)
  if (showArchived) listParams.set('archived', 'true')
  const list = usePagedFetch<Activity>(`/api/activities${listParams.size ? `?${listParams}` : ''}`)
  const shown = view === 'all' || view === 'archived' ? list.items : list.items?.filter((a) => a.status === view)
  // /api/topics 列出全部題目；只提供啟用中的題目，與學生端目錄一致
  const available = useFetch<Topic[]>('/api/topics')
  const topics = useMemo(() => (available.data ?? []).filter((tp) => tp.is_active), [available.data])
  const topicById = useMemo(() => new Map(topics.map((topic) => [
    topic.id, { ...topic, title: topic.translations?.[lang]?.title ?? topic.title },
  ])), [topics, lang])
  const [topicConfirmation, setTopicConfirmation] = useState<{ resolve: (confirmed: boolean) => void }>()
  const [editing, setEditing] = useState<Activity | null>(null)
  const [busyIds, setBusyIds] = useState<ReadonlySet<string>>(new Set())
  const busyRef = useRef(new Set<string>())
  // 以活動 id 記錄列內錯誤，顯示在失敗的那一列
  const [rowError, setRowError] = useState<{ id: string; message: string }>()

  async function create(v: Values, publish: boolean) {
    if (!selectedRoom) throw new Error(t('teacher.activities.roomRequired'))
    const created = await api.post<Activity>('/api/activities', {
      title: v.title,
      ...(v.description.trim() ? { description: v.description.trim() } : {}),
      topic_ids: v.topicIds,
      classroom_id: selectedRoom,
      ...(v.opensAt ? { opens_at: utcTime(v.opensAt) } : {}),
      ...(v.closesAt ? { closes_at: utcTime(v.closesAt) } : {}),
    })
    if (publish) {
      try {
        await api.post<Activity>(`/api/activities/${created.id}/publish`)
      } catch (err) {
        // 草稿已建立，只是沒發布成功：關掉表單，讓教師從列表重試發布
        setCreating(false)
        list.reload()
        setRowError({ id: created.id, message: errorText(t, err) })
        return
      }
    }
    toast.success(t(publish ? 'teacher.activities.published' : 'teacher.activities.created'))
    setCreating(false)
    setRowError(undefined)
    list.reload()
  }

  async function update(a: Activity, v: Values) {
    if (a.topic_ids.some((id) => !v.topicIds.includes(id))) {
      const accepted = await new Promise<boolean>((resolve) => setTopicConfirmation({ resolve }))
      if (!accepted) return
    }
    // 只在題目清單有變動時才送 topic_ids：已有學生開始的活動不能動既有題目（409 activity_topic_locked），沒改就不該碰到它
    const topicChanged = v.topicIds.length !== a.topic_ids.length || v.topicIds.some((id, i) => id !== a.topic_ids[i])
    await api.patch<Activity>(`/api/activities/${a.id}`, {
      title: v.title,
      description: v.description.trim(),
      ...(topicChanged ? { topic_ids: v.topicIds } : {}),
      ...(v.opensAt !== localTime(a.opens_at) ? { opens_at: utcTime(v.opensAt) } : {}),
      ...(v.closesAt !== localTime(a.closes_at) ? { closes_at: utcTime(v.closesAt) } : {}),
    })
    toast.success(t('teacher.activities.updated'))
    setEditing(null)
    setRowError(undefined)
    list.reload()
  }

  async function toggle(a: Activity) {
    if (busyRef.current.has(a.id)) return
    busyRef.current.add(a.id)
    setBusyIds(new Set(busyRef.current))
    setRowError(undefined)
    const action = a.status === 'published' ? 'close' : 'publish'
    try {
      await api.post<Activity>(`/api/activities/${a.id}/${action}`)
      toast.success(t(action === 'close' ? 'teacher.activities.closedToast' : 'teacher.activities.published'))
      list.reload()
    } catch (err) {
      setRowError({ id: a.id, message: errorText(t, err) })
    } finally {
      busyRef.current.delete(a.id)
      setBusyIds(new Set(busyRef.current))
    }
  }

  async function archive(a: Activity) {
    if (busyRef.current.has(a.id)) return
    busyRef.current.add(a.id)
    setBusyIds(new Set(busyRef.current))
    setRowError(undefined)
    try {
      await api.post<Activity>(`/api/activities/${a.id}/${a.is_archived ? 'unarchive' : 'archive'}`)
      toast.success(t(a.is_archived ? 'teacher.activities.restoredToast' : 'teacher.activities.archivedToast'))
      list.reload()
    } catch (err) {
      setRowError({ id: a.id, message: errorText(t, err) })
    } finally {
      busyRef.current.delete(a.id)
      setBusyIds(new Set(busyRef.current))
    }
  }

  async function remove(a: Activity) {
    await api.delete(`/api/activities/${a.id}`, { confirm_title: a.title })
    setDeleting(undefined)
    toast.success(t('teacher.activities.deleted'))
    list.reload()
  }

  return (
    <div className="space-y-6">
      {/* DESIGN.md：狀態切換一律用頁籤（Nav/Tab Item，間距 28），桌機左側頁籤、右側建立活動 */}
      <Tabs value={view} onValueChange={(v) => setView(v as ActivityView)} activationMode="manual" className="space-y-4">
        <div className="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between">
          <TabsList aria-label={t('archiveView.label')} className="max-w-full overflow-x-auto">
            {ACTIVITY_VIEWS.map((v) => (
              <TabsTrigger key={v} value={v}>{t(v === 'archived' ? 'archiveView.archived' : `teacher.activities.filter.${v}`)}</TabsTrigger>
            ))}
          </TabsList>
          <Button className="focus-visible:outline-solid" onClick={() => setCreating(true)}>{t('teacher.activities.new')}</Button>
        </div>
        {ACTIVITY_VIEWS.map((v) => (
          <TabsContent key={v} value={v} className="space-y-3">
            {list.loading && !list.items ? (
              <SkeletonRegion loadingLabel={t('common.loading')} className="space-y-3">
                <DirectoryRowSkeleton />
                <DirectoryRowSkeleton />
              </SkeletonRegion>
            ) : null}
            {list.error ? <ActivityError error={list.error} onRetry={list.reload} /> : null}
            {shown?.length === 0 ? (
              <p className="type-note border border-dashed border-ink-faint p-6 text-center text-ink-soft">
                {t(showArchived ? 'teacher.activities.emptyArchived' : list.items?.length ? 'teacher.activities.emptyFilter' : 'teacher.activities.empty')}
              </p>
            ) : null}
            {shown && shown.length > 0 ? (
              <ul aria-label={t('teacher.activities.listHeading')} className="space-y-3">
                {shown.map((a, index) => (
                  <li key={a.id}>
                    <ActivityRow
                      activity={a}
                      numeral={index + 1}
                      href={detailBase ? `${detailBase}/${a.id}` : undefined}
                      topicById={topicById}
                      archived={!writableRoomIds.has(a.classroom_id)}
                      busy={busyIds.has(a.id) || !writableRoomIds.has(a.classroom_id)}
                      error={rowError?.id === a.id ? rowError.message : undefined}
                      onEdit={() => setEditing(a)}
                      onToggle={() => setConfirming({ activity: a, kind: LIFECYCLE_ACTION[a.status] })}
                      onArchive={() => (a.is_archived ? void archive(a) : setConfirming({ activity: a, kind: 'archive' }))}
                      onDelete={() => setDeleting(a)}
                    />
                  </li>
                ))}
              </ul>
            ) : null}
            {list.moreError ? <ActivityError error={list.moreError} onRetry={list.loadMore} /> : null}
            {list.hasMore && !list.moreError ? (
              <Button variant="quiet" disabled={list.loadingMore} onClick={list.loadMore}>
                {t(list.loadingMore ? 'common.loadingMore' : 'common.loadMore')}
              </Button>
            ) : null}
          </TabsContent>
        ))}
      </Tabs>

      {confirming ? (
        <ConfirmDialog
          open
          onOpenChange={(o) => !o && setConfirming(undefined)}
          title={
            confirming.kind === 'archive'
              ? t('teacher.activities.confirm.archive.title', { title: confirming.activity.translations?.[lang]?.title ?? confirming.activity.title })
              : t(`teacher.activities.confirm.${confirming.kind}.title`)
          }
          description={t(`teacher.activities.confirm.${confirming.kind}.body`)}
          confirmLabel={t(`teacher.activities.confirm.${confirming.kind}.action`)}
          destructive={confirming.kind === 'archive'}
          onConfirm={() => {
            const { activity, kind } = confirming
            setConfirming(undefined)
            void (kind === 'archive' ? archive(activity) : toggle(activity))
          }}
        >
          {confirming.kind !== 'archive' ? (
            <>
              <ConfirmFact label={t('teacher.activities.fact.title')}>{confirming.activity.translations?.[lang]?.title ?? confirming.activity.title}</ConfirmFact>
              <ConfirmFact label={t('teacher.activities.fact.classroom')}>
                {classrooms.data?.find((r) => r.id === confirming.activity.classroom_id)?.name ?? '—'}
              </ConfirmFact>
              {confirming.kind !== 'publish' ? (
                <ConfirmFact label={t('teacher.activities.fact.state')}>{t(`teacher.activities.status.${confirming.activity.status}`)}</ConfirmFact>
              ) : null}
            </>
          ) : null}
        </ConfirmDialog>
      ) : null}

      {deleting ? (
        <NameConfirmDialog
          title={t('teacher.activities.deleteTitle')}
          description={t('teacher.activities.deleteBody')}
          name={deleting.title}
          onConfirm={() => remove(deleting)}
          onCancel={() => setDeleting(undefined)}
        />
      ) : null}

      <Dialog open={creating} onOpenChange={setCreating}>
        <DialogContent className={activityDialogLayout} showCloseButton={false}>
          <DialogHeader>
            <DialogTitle className="type-h2 font-bold text-ink">{t('teacher.activities.createHeading')}</DialogTitle>
            <DialogDescription className="type-note text-ink-soft">{t('teacher.activities.createDescription')}</DialogDescription>
          </DialogHeader>
          {classroomId ? null : (
            <Select
              id="activity-classroom"
              label={t('teacher.activities.classroom')}
              value={selectedRoom ?? ''}
              options={writableRooms.map((room) => ({ value: room.id, label: room.name }))}
              onValueChange={setRoomId}
            />
          )}
          {classrooms.error ? <ActivityError error={classrooms.error} onRetry={classrooms.reload} /> : null}
          <ActivityForm
            idPrefix="create"
            initial={{ title: '', description: '', topicIds: [], opensAt: '', closesAt: '' }}
            topicById={topicById}
            topicsFailed={!!available.error}
            submitLabel={t('teacher.activities.saveDraft')}
            publishLabel={t('teacher.activities.publishNow')}
            onSubmit={create}
          />
        </DialogContent>
      </Dialog>

      <ConfirmDialog
        open={!!topicConfirmation}
        title={t('books.replaceTopicTitle')}
        description={t('books.replaceTopicWarning')}
        confirmLabel={t('common.save')}
        onOpenChange={(open) => { if (!open) { topicConfirmation?.resolve(false); setTopicConfirmation(undefined) } }}
        onConfirm={() => { topicConfirmation?.resolve(true); setTopicConfirmation(undefined) }}
      />
      <Dialog open={editing !== null} onOpenChange={(o) => !o && setEditing(null)}>
        <DialogContent className={activityDialogLayout} showCloseButton={false}>
          <DialogHeader>
            <DialogTitle className="type-h2 font-bold text-ink">{t('teacher.activities.editHeading')}</DialogTitle>
            <DialogDescription className="type-note text-ink-soft">{t('teacher.activities.editDescription')}</DialogDescription>
          </DialogHeader>
          {editing ? (
            <ActivityForm
              idPrefix="edit"
              initial={{
                title: editing.title,
                description: editing.description,
                topicIds: editing.topic_ids,
                opensAt: localTime(editing.opens_at),
                closesAt: localTime(editing.closes_at),
              }}
              topicById={topicById}
              topicsFailed={!!available.error}
              submitLabel={t('common.save')}
              onSubmit={(v) => update(editing, v)}
            />
          ) : null}
        </DialogContent>
      </Dialog>
    </div>
  )
}
