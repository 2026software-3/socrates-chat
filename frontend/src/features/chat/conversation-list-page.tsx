import { Archive, ArchiveRestore, ArrowRight, Check, Clock, Eye, Lock, MessageSquare, Pencil, School, Trash2 } from 'lucide-react'
import { useRef, useState } from 'react'
import { Link, useSearchParams } from 'react-router'
import { toast } from 'sonner'
import { PageHeader } from '@/components/page'
import { Alert } from '@/components/vedute/alert'
import { Button } from '@/components/vedute/button'
import { DirectoryRow, DirectoryRowSkeleton } from '@/components/vedute/directory-row'
import { InfoHint } from '@/components/vedute/info-hint'
import { Meta } from '@/components/vedute/meta'
import { StageScale } from '@/components/vedute/stage-scale'
import { Stamp } from '@/components/vedute/stamp'
import { StatusChip } from '@/components/vedute/status-chip'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/vedute/tabs'
import { ConfirmDialog } from '@/components/vedute/confirm-dialog'
import { formatRelativeDay } from '@/lib/format'
import { errorText, useI18n, useT } from '@/i18n'
import { api, isApiError, isInvalidCursor } from '@/lib/api'
import type { Conversation, Page as PageResult } from '@/lib/types'
import { useFetch } from '@/lib/use-fetch'

export function ConversationListPage() {
  const [params, setParams] = useSearchParams()
  const archived = params.get('archived') === 'true'
  // 每一頁記下游標與前面已列出的筆數，版號才能跨頁連續編下去
  const [pages, setPages] = useState<{ cursor: string | null; offset: number }[]>([{ cursor: null, offset: 0 }])
  const { cursor, offset } = pages[pages.length - 1]!
  return (
    <ConversationList
      key={`${archived}:${cursor ?? ''}`}
      archived={archived}
      cursor={cursor}
      offset={offset}
      onViewChange={(next) => {
        setParams(next ? { archived: 'true' } : {})
        setPages([{ cursor: null, offset: 0 }])
      }}
      onNext={(next, count) => setPages((previous) => [...previous, { cursor: next, offset: offset + count }])}
      onPrevious={pages.length > 1 ? () => setPages((previous) => previous.slice(0, -1)) : undefined}
      onRestart={() => setPages([{ cursor: null, offset: 0 }])}
    />
  )
}

type ConversationListProps = {
  archived: boolean
  cursor: string | null
  offset: number
  onViewChange: (archived: boolean) => void
  onNext: (cursor: string, count: number) => void
  onPrevious?: () => void
  onRestart: () => void
}

function ConversationList({ archived, cursor, offset, onViewChange, onNext, onPrevious, onRestart }: ConversationListProps) {
  const t = useT()
  const { lang } = useI18n()
  const query = new URLSearchParams({ language: lang })
  if (archived) query.set('archived', 'true')
  if (cursor) query.set('cursor', cursor)
  const { data, error, loading, reload } = useFetch<PageResult<Conversation>>(`/api/conversations?${query}`)
  const [removed, setRemoved] = useState<ReadonlySet<string>>(new Set())
  const [target, setTarget] = useState<Conversation>()
  const [pending, setPending] = useState(false)
  const [deleteError, setDeleteError] = useState<unknown>()

  const [editing, setEditing] = useState(false)
  const editButton = useRef<HTMLButtonElement>(null)
  const deleteButton = useRef<HTMLButtonElement | null>(null)
  const view = archived ? 'archived' : 'active'
  const items = data?.items.filter((c) => !removed.has(c.id))
  const nextCursor = data?.next_cursor

  async function toggleArchive(c: Conversation) {
    try {
      await api.post(`/api/conversations/${c.id}/${c.is_archived ? 'unarchive' : 'archive'}`)
      setRemoved((s) => new Set(s).add(c.id))
      toast.success(t(c.is_archived ? 'chat.list.restoredToast' : 'chat.list.archivedToast'))
    } catch (e) {
      toast.error(errorText(t, e))
    }
  }

  async function confirmDelete() {
    if (!target || pending) return
    setPending(true)
    setDeleteError(undefined)
    try {
      await api.delete(`/api/conversations/${target.id}`)
      setRemoved((s) => new Set(s).add(target.id))
      setTarget(undefined)
      toast.success(t('chat.list.deleted'))
    } catch (e) {
      if (isApiError(e) && e.code === 'not_found') {
        setRemoved((s) => new Set(s).add(target.id))
        setTarget(undefined)
      } else {
        setDeleteError(e)
      }
    } finally {
      setPending(false)
    }
  }

  return (
    <div className="flex flex-col gap-4">
      <PageHeader title={t('chat.list.title')} description={t('chat.list.subtitle')} />
      <Tabs value={view} onValueChange={(next) => onViewChange(next === 'archived')}>
        <div className="flex flex-wrap items-center justify-between gap-2">
          <TabsList aria-label={t('archiveView.label')}>
            <TabsTrigger value="active">{t('archiveView.active')}</TabsTrigger>
            <TabsTrigger value="archived">{t('archiveView.archived')}</TabsTrigger>
          </TabsList>
          {items?.length || editing ? (
            <Button ref={editButton} variant="quiet" onClick={() => setEditing(!editing)}>
              {editing ? <Check aria-hidden /> : <Pencil aria-hidden />}
              {t(editing ? 'chat.list.doneEditing' : 'chat.list.edit')}
            </Button>
          ) : null}
        </div>
        <TabsContent value={view} className="flex flex-col gap-4 pt-2">
          {loading && !data ? (
            <div role="status" className="flex flex-col gap-3">
              <span className="sr-only">{t('common.loading')}</span>
              {Array.from({ length: 3 }, (_, index) => <DirectoryRowSkeleton key={index} showStage />)}
            </div>
          ) : null}
          {error && !data ? (
            <Alert kind="error">
              <p>{errorText(t, error)}</p>
              {error.requestId && <p className="type-note">{t('common.requestId', { id: error.requestId })}</p>}
              <Button variant="quiet" onClick={isInvalidCursor(error) && cursor ? onRestart : reload}>{t('common.retry')}</Button>
            </Alert>
          ) : null}
          {items?.length === 0 ? (
            <div className="flex flex-col items-start gap-2 border border-ink-faint p-6">
              <p className="type-body">{t(archived ? 'chat.list.emptyArchived' : 'chat.list.empty')}</p>
              <Button asChild variant="link"><Link to="/">{t('chat.list.browse')}</Link></Button>
            </div>
          ) : null}
          {items?.length ? (
            <ul role="list" aria-label={t('chat.list.title')} className="flex flex-col gap-3">
              {items.map((c) => (
                <li key={c.id}>
                  <ConversationRow
                    conversation={c}
                    numeral={offset + data!.items.indexOf(c) + 1}
                    editing={editing}
                    onArchive={() => void toggleArchive(c)}
                    onDelete={(button) => {
                      deleteButton.current = button
                      setDeleteError(undefined)
                      setTarget(c)
                    }}
                  />
                </li>
              ))}
            </ul>
          ) : null}
          {onPrevious || nextCursor ? (
            <nav aria-label={t('chat.list.pagination')} className="flex gap-2">
              {onPrevious ? <Button variant="quiet" onClick={onPrevious}>{t('chat.list.previous')}</Button> : null}
              {nextCursor ? <Button variant="quiet" disabled={loading} onClick={() => onNext(nextCursor, data?.items.length ?? 0)}>{t('chat.list.next')}</Button> : null}
            </nav>
          ) : null}
        </TabsContent>
      </Tabs>
      <ConfirmDialog
        onCloseAutoFocus={(event) => {
          event.preventDefault()
          const trigger = deleteButton.current
          if (trigger?.isConnected) trigger.focus()
          else editButton.current?.focus()
        }}
        open={target !== undefined}
        onOpenChange={(o) => {
          if (!o) setTarget(undefined)
        }}
        title={t('chat.list.deleteTitle')}
        description={t('chat.list.deleteBody')}
        confirmLabel={t('chat.list.deleteConfirm')}
        pending={pending}
        error={deleteError}
        onConfirm={confirmDelete}
        destructive
      />
    </div>
  )
}

function sourceLabel(t: ReturnType<typeof useT>, c: Conversation): string {
  if (c.classroom_name) {
    const classroom = c.classroom_archived ? t('chat.list.source.archived', { name: c.classroom_name }) : c.classroom_name
    return c.activity_title ? t('chat.list.source.classroomActivity', { classroom, activity: c.activity_title }) : classroom
  }
  if (c.activity_id && c.activity_title) return t('chat.list.source.activityNamed', { activity: c.activity_title })
  return t(c.activity_id ? 'chat.list.source.activity' : 'chat.list.source.personal')
}

function ConversationRow({
  conversation: c,
  numeral,
  editing,
  onArchive,
  onDelete,
}: {
  conversation: Conversation
  numeral: number
  editing: boolean
  onArchive: () => void
  onDelete: (button: HTMLButtonElement) => void
}) {
  const t = useT()
  const { lang } = useI18n()
  const ended = c.status === 'ended'
  const date = formatRelativeDay(c.updated_at, lang)
  const rounds = t('chat.list.rounds', { count: c.turn_count })
  const action = t(ended ? 'chat.list.review' : 'chat.list.resume')

  return (
    <DirectoryRow
      tone={ended ? 'ended' : 'active'}
      stamp={<Stamp prefix="TAV." numeral={numeral} tone={ended ? 'paper' : 'aerugo'} />}
      title={<h2>{editing ? c.title : <ConversationTitleLink conversation={c} />}{c.title_pending && <> <InfoHint kind="warn" label={t('common.hint.warn')}>{t('admin.dimensions.translationPending')}</InfoHint></>}</h2>}
      status={<StatusChip tone={ended ? 'inactive' : 'active'}>{t(`chat.status.${c.status}`)}</StatusChip>}
      meta={
        <>
          <Meta variant="bibliographic" icon={c.activity_id || c.classroom_name ? School : Lock} value={sourceLabel(t, c)} />
          {date && <Meta variant="bibliographic" icon={Clock} value={<time dateTime={c.updated_at}>{date}</time>} />}
          <Meta variant="bibliographic" icon={MessageSquare} value={rounds} />
        </>
      }
      trailing={
        <StageScale
          stage={c.stage}
          labels={[t('chat.stage.1'), t('chat.stage.2'), t('chat.stage.3')]}
          ariaLabel={t('chat.stage.label')}
        />
      }
      actions={
        editing ? (
          <div className="flex flex-wrap justify-end gap-1">
            <Button variant="quiet" aria-label={t(c.is_archived ? 'chat.list.restoreAria' : 'chat.list.archiveAria', { title: c.title })} onClick={onArchive}>
              {c.is_archived ? <ArchiveRestore aria-hidden /> : <Archive aria-hidden />}
              {t(c.is_archived ? 'chat.list.restore' : 'chat.list.archive')}
            </Button>
            <Button variant="destructive" aria-label={t('chat.list.delete', { title: c.title })} onClick={(event) => onDelete(event.currentTarget)}>
              <Trash2 aria-hidden />{t('chat.list.deleteAction')}
            </Button>
          </div>
        ) : (
          <Button asChild variant={ended ? 'quiet' : 'primary'}>
            <Link to={`/conversations/${c.id}`} aria-label={t('chat.list.open', { action, title: c.title })}>
              {ended && <Eye aria-hidden />}
              {action}
              {!ended && <ArrowRight aria-hidden />}
            </Link>
          </Button>
        )
      }
    />
  )
}

/** 和列上的按鈕去同一處：只給滑鼠與觸控，鍵盤與螢幕閱讀器用按鈕，不重複停留。 */
function ConversationTitleLink({ conversation }: { conversation: Conversation }) {
  return (
    <>
      <span className="sr-only">{conversation.title}</span>
      <Link to={`/conversations/${conversation.id}`} className="vedute-title-link" tabIndex={-1} aria-hidden>
        {conversation.title}
      </Link>
    </>
  )
}
