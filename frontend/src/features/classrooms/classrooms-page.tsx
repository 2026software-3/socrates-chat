import { Archive, ArrowRight, CalendarClock, ListChecks, Pencil, Plus, RotateCcw, Trash2, Users } from 'lucide-react'
import { useState, type FormEvent } from 'react'
import { Link } from 'react-router'
import { useAuth } from '@/auth/auth-context'
import { useClassroomsBase } from '@/features/classrooms/use-base'
import { ConfirmDialog } from '@/components/vedute/confirm-dialog'
import { NameConfirmDialog } from '@/components/name-confirm-dialog'
import { Page } from '@/components/page'
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Alert } from '@/components/vedute/alert'
import { Button } from '@/components/vedute/button'
import { Field } from '@/components/vedute/field'
import { Meta } from '@/components/vedute/meta'
import { MoreMenu } from '@/components/vedute/more-menu'
import { PlateCard, PlateCardSkeleton } from '@/components/vedute/plate-card'
import { SkeletonRegion } from '@/components/vedute/skeleton'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/vedute/tabs'
import { Textarea } from '@/components/vedute/textarea'
import { useI18n, useT, errorText } from '@/i18n'
import { api, isApiError } from '@/lib/api'
import { formatShortDate } from '@/lib/format'
import { LIMITS, overLimit } from '@/lib/limits'
import type { Classroom, ClassroomListItem } from '@/lib/types'
import { useFetch } from '@/lib/use-fetch'

type ClassroomValues = { name: string; year_label: string; description: string }

function classroomValues(classroom?: Classroom): ClassroomValues {
  return {
    name: classroom?.name ?? '',
    year_label: classroom?.year_label ?? '',
    description: classroom?.description ?? '',
  }
}

function ClassroomForm({
  idPrefix,
  initial,
  submitLabel,
  pendingLabel,
  onSubmit,
  onCancel,
  nameOnly = false,
  placeholder,
}: {
  idPrefix: string
  initial: ClassroomValues
  submitLabel: string
  pendingLabel: string
  onSubmit: (values: ClassroomValues) => Promise<void>
  onCancel?: () => void
  nameOnly?: boolean
  placeholder?: string
}) {
  const t = useT()
  const [values, setValues] = useState(initial)
  const [pending, setPending] = useState(false)
  const [error, setError] = useState<unknown>()

  async function submit(event: FormEvent) {
    event.preventDefault()
    if (pending) return
    if (!values.name.trim()) {
      setError(new Error(t('classrooms.required')))
      return
    }
    if (overLimit(values.name, LIMITS.title, initial.name) ||
        overLimit(values.year_label, LIMITS.yearLabel, initial.year_label) ||
        overLimit(values.description, LIMITS.description, initial.description)) return
    setError(undefined)
    setPending(true)
    try {
      await onSubmit({
        name: values.name.trim(),
        year_label: values.year_label.trim(),
        description: values.description.trim(),
      })
    } catch (caught) {
      setError(caught)
    } finally {
      setPending(false)
    }
  }

  return (
    <form onSubmit={(event) => void submit(event)} className="space-y-3" noValidate>
      <Field
        id={`${idPrefix}-name`}
        label={t('classrooms.name')}
        required
        limit={LIMITS.title}
        savedValue={initial.name}
        autoComplete="off"
        placeholder={placeholder}
        value={values.name}
        aria-invalid={error ? true : undefined}
        onChange={(event) => setValues({ ...values, name: event.target.value })}
      />
      {nameOnly ? null : (
        <>
          <Field
            id={`${idPrefix}-year`}
            label={t('classrooms.year')}
            limit={LIMITS.yearLabel}
            savedValue={initial.year_label}
            value={values.year_label}
            onChange={(event) => setValues({ ...values, year_label: event.target.value })}
          />
          <Textarea
            id={`${idPrefix}-description`}
            label={t('classrooms.description')}
            limit={LIMITS.description}
            savedValue={initial.description}
            value={values.description}
            onChange={(event) => setValues({ ...values, description: event.target.value })}
          />
        </>
      )}
      {error ? (
        <Alert kind="error">
          <p>{error instanceof Error && error.name !== 'ApiError' ? error.message : errorText(t, error)}</p>
        </Alert>
      ) : null}
      <div className="flex justify-end gap-2">
        {onCancel ? (
          <Button type="button" variant="quiet" disabled={pending} onClick={onCancel}>
            {t('common.cancel')}
          </Button>
        ) : null}
        <Button type="submit" variant={nameOnly ? 'quiet' : 'primary'} disabled={pending || !values.name.trim()}>
          {pending ? pendingLabel : submitLabel}
        </Button>
      </div>
    </form>
  )
}

const views = [
  { value: 'active', archived: false, label: 'archiveView.active' },
  { value: 'archived', archived: true, label: 'archiveView.archived' },
] as const

const classroomGrid = 'grid grid-cols-1 gap-4 md:grid-cols-2 lg:grid-cols-3'

function ClassroomError({ error, onRetry }: { error: unknown; onRetry?: () => void }) {
  const t = useT()
  return (
    <Alert kind="error">
      <p className="type-body-strong">{errorText(t, error)}</p>
      {isApiError(error) && error.requestId ? (
        <p className="type-note">{t('common.requestId', { id: error.requestId })}</p>
      ) : null}
      {onRetry ? (
        <div><Button variant="quiet" onClick={onRetry}>{t('common.retry')}</Button></div>
      ) : null}
    </Alert>
  )
}

export function ClassroomsPage() {
  const { t, lang } = useI18n()
  const base = useClassroomsBase()
  const auth = useAuth()
  const canCreate = auth.status === 'authed' && auth.me.roles.teacher
  const { data, error, loading, reload } = useFetch<ClassroomListItem[]>('/api/classrooms')
  const [editing, setEditing] = useState<Classroom>()
  const [deleting, setDeleting] = useState<Classroom>()
  const [archiving, setArchiving] = useState<string>()
  const [archiveError, setArchiveError] = useState<unknown>()
  const [notice, setNotice] = useState('')
  const [creating, setCreating] = useState(false)
  const [confirmArchive, setConfirmArchive] = useState<Classroom>()

  function openCreate() {
    setNotice('')
    setCreating(true)
  }

  async function create(values: ClassroomValues) {
    setNotice('')
    await api.post<Classroom>('/api/classrooms', {
      name: values.name,
      year_label: values.year_label || null,
      description: values.description || null,
    })
    setCreating(false)
    setNotice(t('classrooms.created'))
    reload()
  }

  async function update(values: ClassroomValues) {
    if (!editing) return
    await api.patch<Classroom>(`/api/classrooms/${editing.id}`, {
      name: values.name,
      year_label: values.year_label || null,
      description: values.description || null,
    })
    setEditing(undefined)
    setNotice(t('classrooms.saved'))
    reload()
  }

  async function toggleArchive(room: Classroom) {
    if (archiving) return
    setArchiving(room.id)
    setArchiveError(undefined)
    try {
      await api.patch<Classroom>(`/api/classrooms/${room.id}`, { is_archived: !room.is_archived })
      setConfirmArchive(undefined)
      reload()
    } catch (err) { setArchiveError(err) }
    finally { setArchiving(undefined) }
  }

  async function remove(room: Classroom) {
    await api.delete(`/api/classrooms/${room.id}`, { confirm_name: room.name })
    setDeleting(undefined)
    setNotice(t('classrooms.deleted'))
    reload()
  }

  const classroomViews = views.map((view) => ({
    ...view,
    rooms: data?.filter((room) => room.is_archived === view.archived),
  }))
  const missingModel = data?.filter((room) => room.ai_model_missing).length ?? 0
  const title = canCreate ? t('classrooms.title.teacher') : t('classrooms.title.admin')

  return (
    <Page title={title}>
      {archiveError ? <ClassroomError error={archiveError} /> : null}
      {canCreate && missingModel > 0 ? (
        <Alert kind="error">
          <p>{t('classrooms.noModel.banner', { count: missingModel })}</p>
        </Alert>
      ) : null}
      {notice ? <p role="status" className="type-note text-aerugo">{notice}</p> : null}
      <Tabs defaultValue="active" activationMode="manual" className="max-w-5xl">
        <div className="flex flex-col gap-4 md:flex-row md:items-center md:justify-between">
          <TabsList aria-label={t('archiveView.label')}>
            {classroomViews.map(({ value, label, rooms }) => (
              <TabsTrigger key={value} value={value}>
                {t(label)}{rooms ? `・${rooms.length}` : null}
              </TabsTrigger>
            ))}
          </TabsList>
          {canCreate ? (
            <Button onClick={openCreate}>{t('classrooms.new')}</Button>
          ) : null}
        </div>
        {classroomViews.map(({ value, archived, rooms }) => (
          <TabsContent key={value} value={value} className="space-y-4">
            {loading && !data ? (
              <SkeletonRegion loadingLabel={t('common.loading')} className={classroomGrid}>
                <PlateCardSkeleton />
              </SkeletonRegion>
            ) : null}
            {error ? <ClassroomError error={error} onRetry={reload} /> : null}
            {rooms?.length === 0 ? (
              <p className="type-note border border-dashed border-ink-faint p-6 text-center text-ink-soft">
                {t(archived ? 'classrooms.emptyArchived' : canCreate ? 'classrooms.empty' : 'classrooms.empty.admin')}
              </p>
            ) : null}
            {rooms && rooms.length > 0 ? (
              <div className={classroomGrid}>
                {rooms.map((classroom, index) => (
                  <PlateCard
                    key={classroom.id}
                    numeral={index + 1}
                    title={<h2 className="break-words">{classroom.name}</h2>}
                    archived={archived}
                    meta={
                      <>
                        {classroom.year_label || classroom.description ? (
                          <p className="type-note w-full text-ink-soft break-words">
                            {[classroom.year_label, classroom.description].filter(Boolean).join(' · ')}
                          </p>
                        ) : null}
                        <Meta
                          variant="bibliographic"
                          icon={Users}
                          value={t('classrooms.card.students', { count: classroom.student_count })}
                        />
                        <Meta
                          variant="bibliographic"
                          icon={ListChecks}
                          value={t('classrooms.card.activeActivities', { count: classroom.active_activity_count })}
                        />
                        {classroom.next_closes_at ? (
                          <Meta
                            variant="bibliographic"
                            icon={CalendarClock}
                            value={t('classrooms.card.nextDeadline', { date: formatShortDate(classroom.next_closes_at, lang) })}
                          />
                        ) : null}
                        {archived ? <Meta variant="bibliographic" icon={Archive} value={t('classrooms.archived')} /> : null}
                        {canCreate && classroom.ai_model_missing ? (
                          <Button asChild variant="link">
                            <Link to={`${base}/${classroom.id}/ai`}>{t('classrooms.noModel.row')}</Link>
                          </Button>
                        ) : null}
                      </>
                    }
                    headerAction={
                      <MoreMenu
                        label={t('common.moreActions', { name: classroom.name })}
                        disabled={!!archiving}
                        items={[
                          !archived && {
                            label: t('classrooms.editAction'),
                            icon: Pencil,
                            onSelect: () => {
                              setNotice('')
                              setEditing(classroom)
                            },
                          },
                          {
                            label: t(archived ? 'classrooms.restore' : 'classrooms.archive'),
                            icon: archived ? RotateCcw : Archive,
                            onSelect: () => (archived ? void toggleArchive(classroom) : setConfirmArchive(classroom)),
                          },
                          { label: t('classrooms.delete'), icon: Trash2, destructive: true, onSelect: () => setDeleting(classroom) },
                        ]}
                      />
                    }
                    action={
                      <Button asChild variant={archived ? 'quiet' : 'primary'}>
                        <Link to={`${base}/${classroom.id}`}>
                          {t(archived ? 'classrooms.view' : 'classrooms.open')}
                          <ArrowRight aria-hidden="true" />
                        </Link>
                      </Button>
                    }
                  />
                ))}
                {canCreate && !archived ? (
                  <div className="hidden min-h-60 border border-dashed border-ink-faint md:grid">
                    <Button variant="ghost" className="flex-col" onClick={openCreate}>
                      <Plus aria-hidden="true" />
                      <span className="type-note">{t('classrooms.create')}</span>
                    </Button>
                  </div>
                ) : null}
              </div>
            ) : null}
          </TabsContent>
        ))}
      </Tabs>

      {deleting ? (
        <NameConfirmDialog
          title={t('classrooms.deleteTitle')}
          description={t('classrooms.deleteBody')}
          name={deleting.name}
          onConfirm={() => remove(deleting)}
          onCancel={() => setDeleting(undefined)}
        />
      ) : null}

      <Dialog open={creating} onOpenChange={setCreating}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>{t('classrooms.createTitle')}</DialogTitle>
            <DialogDescription>{t('classrooms.createBody')}</DialogDescription>
          </DialogHeader>
          <ClassroomForm
            idPrefix="create-classroom"
            initial={classroomValues()}
            nameOnly
            placeholder={t('classrooms.namePlaceholder')}
            submitLabel={t('classrooms.create')}
            pendingLabel={t('classrooms.creating')}
            onSubmit={create}
            onCancel={() => setCreating(false)}
          />
        </DialogContent>
      </Dialog>

      <ConfirmDialog
        open={confirmArchive !== undefined}
        onOpenChange={(open) => !open && setConfirmArchive(undefined)}
        title={t('classrooms.archiveTitle', { name: confirmArchive?.name ?? '' })}
        description={t('classrooms.archiveBody')}
        confirmLabel={t('classrooms.archiveConfirm')}
        pending={!!archiving}
        onConfirm={() => confirmArchive && void toggleArchive(confirmArchive)}
      />

      <Dialog open={editing !== undefined} onOpenChange={(open) => !open && setEditing(undefined)}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>{t('classrooms.editTitle')}</DialogTitle>
            <DialogDescription>{editing?.name}</DialogDescription>
          </DialogHeader>
          {editing ? (
            <ClassroomForm
              idPrefix={`edit-classroom-${editing.id}`}
              key={editing.id}
              initial={classroomValues(editing)}
              submitLabel={t('classrooms.save')}
              pendingLabel={t('classrooms.saving')}
              onSubmit={update}
              onCancel={() => setEditing(undefined)}
            />
          ) : null}
        </DialogContent>
      </Dialog>
    </Page>
  )
}
