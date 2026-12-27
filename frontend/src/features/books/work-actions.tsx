import { Network, Pencil, Search, ToggleLeft, Trash2 } from 'lucide-react'
import { MoreMenu, type MoreMenuItem } from '@/components/vedute/more-menu'
import { Select } from '@/components/vedute/select'
import { useState } from 'react'
import { useMe } from '@/auth/auth-context'
import { ErrorBlock, LoadingBlock } from './book-states'
import { Button } from '@/components/vedute/button'
import { ConfirmDialog, ConfirmFact } from '@/components/vedute/confirm-dialog'
import { useT } from '@/i18n'
import { api } from '@/lib/api'
import { useFetch } from '@/lib/use-fetch'
import { RenameWork } from './rename-work'
import type { Book, BookWork, WorkImpact } from './types'

type Action = 'merge' | 'move' | 'delete' | 'status'
function WorkActionDialog({
  work,
  book,
  works,
  action,
  close,
  changed,
}: {
  work?: BookWork
  book?: Book
  works: BookWork[]
  action: Action
  close: () => void
  changed: () => void
}) {
  const t = useT()
  const title = book?.title ?? work!.title
  const [target, setTarget] = useState('')
  const [pending, setPending] = useState(false)
  const [error, setError] = useState<unknown>()
  const impact = useFetch<WorkImpact>(
    action === 'status'
      ? null
      : book
        ? `/api/books/${encodeURIComponent(book.id)}/work-impact`
        : `/api/book-works/${encodeURIComponent(work!.id)}/impact`,
  )
  const choosing = action === 'merge' || action === 'move'
  async function confirm() {
    if (pending || (action !== 'status' && !impact.data) || (choosing && !target)) return
    setPending(true)
    setError(undefined)
    try {
      if (action === 'move')
        await api.put(`/api/books/${encodeURIComponent(book!.id)}/work`, { work_id: target, confirm_title: title })
      else if (action === 'merge')
        await api.post(`/api/book-works/${encodeURIComponent(work!.id)}/merge`, {
          target_work_id: target,
          confirm_title: title,
        })
      else if (action === 'delete')
        await api.delete(`/api/book-works/${encodeURIComponent(work!.id)}`, { confirm_title: title })
      else
        await api.patch(`/api/book-works/${encodeURIComponent(work!.id)}/status`, { is_active: !work!.is_active })
      changed()
      close()
    } catch (err) {
      setError(err)
    } finally {
      setPending(false)
    }
  }
  return (
    <ConfirmDialog
      open
      onOpenChange={(open) => !open && close()}
      title={t(`books.workAction.${action}`)}
      description={t(`books.workHint.${action}`)}
      confirmLabel={t('books.confirmWorkAction')}
      destructive={action === 'delete'}
      pending={pending}
      confirmDisabled={impact.loading || (action !== 'status' && !impact.data) || (choosing && !target)}
      error={error}
      onConfirm={() => void confirm()}
    >
      <ConfirmFact label="">{title}</ConfirmFact>
      {action === 'status' ? (
        <p>
          {t(work!.is_active ? 'books.active' : 'books.inactive')} →{' '}
          {t(work!.is_active ? 'books.deactivate' : 'books.activate')}
        </p>
      ) : null}
      {target ? (
        <p>
          {t('books.targetWork')}: {works.find((item) => item.id === target)?.title} ·{' '}
          {t(works.find((item) => item.id === target)?.is_active ? 'books.active' : 'books.inactive')}
        </p>
      ) : null}
      {impact.loading ? <LoadingBlock /> : null}
      {impact.error ? <ErrorBlock error={impact.error} onRetry={impact.reload} /> : null}
      {impact.data ? (
        <>
          <p>{t('books.editionCount', { count: impact.data.edition_count })}</p>
          <p>
            {t('books.impact', { topics: impact.data.topic_count, activities: impact.data.activity_topic_count })}
          </p>
          {book && impact.data.edition_count === 1 ? <p>{t('books.moveLastEdition')}</p> : null}
        </>
      ) : null}
      {choosing && (
        <Select
          label={t('books.targetWork')}
          placeholder={t('books.chooseWork')}
          value={target}
          disabled={pending}
          onValueChange={setTarget}
          options={works
            .filter((candidate) => candidate.id !== (book?.work_id ?? work!.id))
            .map((candidate) => ({
              value: candidate.id,
              label: `${candidate.title} (${candidate.editions.length}) · ${t(candidate.is_active ? 'books.active' : 'books.inactive')}`,
            }))}
        />
      )}
    </ConfirmDialog>
  )
}
export function WorkActions({
  work,
  works,
  changed,
  search,
}: {
  work: BookWork
  works: BookWork[]
  changed: () => void
  search?: () => void
}) {
  const t = useT()
  const me = useMe()
  const [action, setAction] = useState<Action>()
  const [renaming, setRenaming] = useState(false)
  const merge = () => setAction('merge')
  return (
    <>
      {search && (
        <Button
          className="hidden md:inline-flex"
          variant="icon"
          aria-label={t('books.relatedSearch')}
          onClick={search}
        >
          <Search />
        </Button>
      )}
      <Button
        className="hidden md:inline-flex"
        variant="icon"
        aria-label={t('books.workAction.merge')}
        onClick={merge}
      >
        <Network />
      </Button>
      <MoreMenu
        label={t('books.more', { title: work.title })}
        items={[
          search && { icon: Search, label: t('books.relatedSearch'), onSelect: search },
          { icon: Network, label: t('books.workAction.merge'), onSelect: merge },
          { icon: Pencil, label: t('books.renameWork'), onSelect: () => setRenaming(true) },
          me.roles.admin && {
            icon: ToggleLeft,
            label: t('books.workAction.status'),
            onSelect: () => setAction('status'),
          },
          me.roles.admin && {
            icon: Trash2,
            label: t('books.workAction.delete'),
            destructive: true,
            onSelect: () => setAction('delete'),
          },
        ]}
      />
      {renaming && <RenameWork work={work} close={() => setRenaming(false)} changed={changed} />}
      {action && (
        <WorkActionDialog
          work={work}
          works={works}
          action={action}
          close={() => setAction(undefined)}
          changed={changed}
        />
      )}
    </>
  )
}
export function EditionMenu({
  book,
  works,
  changed,
  items = [],
}: {
  book: Book
  works: BookWork[]
  changed: () => void
  items?: (MoreMenuItem | false)[]
}) {
  const t = useT()
  const [open, setOpen] = useState(false)
  return (
    <>
      <MoreMenu
        label={t('books.editionMore', { title: book.title })}
        items={[{ icon: Network, label: t('books.workAction.move'), onSelect: () => setOpen(true) }, ...items]}
      />
      {open ? (
        <WorkActionDialog book={book} works={works} action="move" close={() => setOpen(false)} changed={changed} />
      ) : null}
    </>
  )
}
