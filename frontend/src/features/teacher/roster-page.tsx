import { LockKeyhole, Search, UserRound } from 'lucide-react'
import { useRef, useState, type ChangeEvent, type ComponentProps, type FormEvent, type ReactNode } from 'react'
import { Link } from 'react-router'
import { toast } from 'sonner'
import { EmptyBlock, ErrorBlock, LoadingBlock, Page } from '@/components/page'
import { Alert, AlertDescription } from '@/components/ui/alert'
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from '@/components/ui/alert-dialog'
import { Alert as VeduteAlert } from '@/components/vedute/alert'
import { Button as VeduteButton } from '@/components/vedute/button'
import { Field } from '@/components/vedute/field'
import { Skeleton, SkeletonRegion } from '@/components/vedute/skeleton'
import { StatusChip } from '@/components/vedute/status-chip'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { Textarea } from '@/components/ui/textarea'
import { useAuth } from '@/auth/auth-context'
import { useClassroomsBase } from '@/features/classrooms/use-base'
import { ResetPasswordDialog, type ResetTarget } from '@/features/admin/reset-password-dialog'
import { useCopyToClipboard } from '@/hooks/use-copy-to-clipboard'
import { LoadMore } from '@/components/load-more'
import { useMediaQuery } from '@/hooks/use-media-query'
import { errorText, useT } from '@/i18n'
import { api, isApiError } from '@/lib/api'
import type { Classroom, RosterImportResult, StudentPage, StudentRow } from '@/lib/types'
import { useFetch, usePagedFetch } from '@/lib/use-fetch'

/** 匯入表單：貼上文字或載入檔案內容到文字框（檔案本身不上傳）。 */
function ImportPanel({ classroomId, readOnly, classroomDetail, onImported }: {
  classroomId: string
  readOnly: boolean
  classroomDetail: boolean
  onImported: () => void
}) {
  const t = useT()
  const [text, setText] = useState('')
  const [pending, setPending] = useState(false)
  const [error, setError] = useState<string>()
  const [result, setResult] = useState<RosterImportResult>()
  const busy = useRef(false)
  const { isCopied, copyToClipboard } = useCopyToClipboard()
  const SubmitButton = classroomDetail ? VeduteButton : Button

  async function onFile(e: ChangeEvent<HTMLInputElement>) {
    const file = e.target.files?.[0]
    if (!file || readOnly) return
    try {
      setText(await file.text())
      setError(undefined)
    } catch {
      setError(t('teacher.roster.fileFailed'))
    }
  }

  async function submit(e: FormEvent) {
    e.preventDefault()
    if (busy.current || readOnly) return
    if (!text.trim()) {
      setError(t('teacher.roster.textRequired'))
      return
    }
    busy.current = true
    setPending(true)
    setError(undefined)
    setResult(undefined)
    try {
      const r = await api.post<RosterImportResult>(`/api/classrooms/${classroomId}/roster/import`, {
        text,
      })
      setResult(r)
      setText('')
      onImported()
    } catch (err) {
      setError(errorText(t, err))
    } finally {
      busy.current = false
      setPending(false)
    }
  }

  return (
    <Card>
      <CardContent className="space-y-3">
        <h2 className="text-lg font-medium">{t('teacher.roster.importHeading')}</h2>
        <p className="text-muted-foreground text-sm">{t('teacher.roster.importHelp')}</p>
        <form onSubmit={submit} noValidate className="space-y-3">
          <div className="space-y-1.5">
            <Label htmlFor="roster-text">{t('teacher.roster.textLabel')}</Label>
            <Textarea
              id="roster-text"
              disabled={readOnly}
              rows={6}
              placeholder={t('teacher.roster.textPlaceholder')}
              value={text}
              onChange={(e) => setText(e.target.value)}
              className="font-mono"
              spellCheck={false}
            />
          </div>
          <div className="space-y-1.5">
            <Label htmlFor="roster-file">{t('teacher.roster.fileLabel')}</Label>
            <Input id="roster-file" disabled={readOnly} type="file" accept=".csv,.txt,text/csv,text/plain" className={classroomDetail ? 'min-h-11' : undefined} onChange={(e) => void onFile(e)} />
          </div>
          {error ? (
            <Alert variant="destructive" role="alert">
              <AlertDescription>{error}</AlertDescription>
            </Alert>
          ) : null}
          <SubmitButton type="submit" disabled={pending || readOnly}>
            {classroomDetail && readOnly ? <LockKeyhole aria-hidden="true" /> : null}
            {pending ? t('teacher.working') : t('teacher.roster.importButton')}
          </SubmitButton>
        </form>
        {/* 常駐的 live region，內容出現時才會被朗讀 */}
        <div aria-live="polite">
          {result ? (
            <section aria-labelledby="roster-result-title" className="space-y-2 rounded-md border p-3">
              <h3 id="roster-result-title" className="font-medium">
                {t('teacher.roster.resultHeading')}
              </h3>
              <ul className="text-sm">
                <li>{t('teacher.roster.resultAdded', { count: result.added })}</li>
                <li>
                  {t('teacher.roster.resultExisting', {
                    count: result.existing,
                  })}
                </li>
                {result.invalid.length > 0 ? (
                  <li>
                    {t('teacher.roster.resultInvalid', {
                      count: result.invalid.length,
                    })}
                  </li>
                ) : null}
              </ul>
              {result.invalid.length > 0 ? (
                <ul className="text-destructive space-y-0.5 text-sm break-all">
                  {result.invalid.map((i) => (
                    <li key={`${i.line}-${i.reason}`}>
                      {t('teacher.roster.invalidLine', {
                        line: i.line,
                        value: t(`teacher.roster.reason.${i.reason}`),
                      })}
                    </li>
                  ))}
                </ul>
              ) : null}
              {result.credentials && result.credentials.length > 0 ? (
                <div className="space-y-2 border-t pt-3">
                  <h4 className="font-medium">{t('teacher.roster.credsHeading')}</h4>
                  <Alert>
                    <AlertDescription>{t('teacher.roster.credsHelp')}</AlertDescription>
                  </Alert>
                  <Table>
                    <TableHeader>
                      <TableRow>
                        <TableHead>{t('teacher.roster.credsStudentNumber')}</TableHead>
                        <TableHead>{t('teacher.roster.credsPassword')}</TableHead>
                      </TableRow>
                    </TableHeader>
                    <TableBody>
                      {result.credentials.map((c) => (
                        <TableRow key={c.student_number}>
                          <TableCell className="break-all">{c.student_number}</TableCell>
                          <TableCell className="font-mono">{c.temporary_password}</TableCell>
                        </TableRow>
                      ))}
                    </TableBody>
                  </Table>
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    onClick={() => copyToClipboard((result.credentials ?? []).map((c) => `${c.student_number},${c.temporary_password}`).join('\n'))}
                  >
                    {isCopied ? t('teacher.roster.credsCopied') : t('teacher.roster.credsCopyAll')}
                  </Button>
                </div>
              ) : null}
            </section>
          ) : null}
        </div>
      </CardContent>
    </Card>
  )
}

type AccountAction = { kind: 'remove'; email: string; id: string } | { kind: 'disable'; email: string; id: string } | { kind: 'delete'; email: string; id: string; studentNumber: string }

function statusOf(s: StudentRow): 'disabled' | 'pending' | 'active' {
  return s.disabled ? 'disabled' : s.has_account ? 'active' : 'pending'
}

/** 重設密碼的對象：有信箱用信箱；沒有信箱的學生以學號（#413，對話框顯示姓名與教室供核對）；還沒有帳號則不能重設。 */
function resetTargetOf(s: StudentRow, classroomName: string): ResetTarget | undefined {
  if (s.email) return { kind: 'email', email: s.email }
  if (s.has_account) return { kind: 'student', studentNumber: s.student_number, name: s.display_name, classroom: classroomName }
  return undefined
}

function StatusBadge({ status }: { status: 'disabled' | 'pending' | 'active' }) {
  const t = useT()
  return (
    <Badge variant={status === 'active' ? 'secondary' : status === 'disabled' ? 'destructive' : 'outline'}>
      {t(`teacher.roster.status.${status}`)}
    </Badge>
  )
}

const selectClass =
  'border-input bg-background h-9 w-full rounded-md border px-3 text-sm shadow-xs focus-visible:ring-ring/50 focus-visible:ring-[3px] focus-visible:outline-none'

/** 教師與管理者：學生帳號管理——先選教室，再看該教室的名單與帳號狀態、匯入、移出名單、刪除帳號；管理者另可重設密碼、停用與復原。 */
export function RosterPage() {
  const t = useT()
  const auth = useAuth()
  const classrooms = useFetch<Classroom[]>('/api/classrooms')
  const [selected, setSelected] = useState<string>()
  const list = classrooms.data
  const current = list?.find((c) => c.id === selected) ?? list?.[0]
  const isTeacher = auth.status === 'authed' && auth.me.roles.teacher

  return (
    <Page title={t('teacher.roster.title')}>
      {classrooms.loading && !list ? <LoadingBlock /> : null}
      {classrooms.error ? <ErrorBlock error={classrooms.error} onRetry={classrooms.reload} /> : null}
      {list && list.length === 0 ? (
        <EmptyBlock>
          <p>{isTeacher ? t('teacher.roster.noClassrooms') : t('teacher.roster.noClassroomsAdmin')}</p>
          {isTeacher ? (
            <Link to="/teacher/classrooms" className="mt-2 inline-block underline">
              {t('teacher.roster.goToClassrooms')}
            </Link>
          ) : null}
        </EmptyBlock>
      ) : null}
      {list && list.length > 0 && current ? (
        <>
          <div className="max-w-sm space-y-1.5">
            <Label htmlFor="roster-classroom">{t('teacher.roster.classroomLabel')}</Label>
            <select id="roster-classroom" className={selectClass} value={current.id} onChange={(e) => setSelected(e.target.value)}>
              {list.map((c) => (
                <option key={c.id} value={c.id}>
                  {c.year_label ? `${c.name}（${c.year_label}）` : c.name}
                </option>
              ))}
            </select>
          </div>
          {/* 以教室為 key：換教室時重設搜尋、對話框與匯入結果 */}
          <ClassroomRoster key={current.id} classroom={current} />
        </>
      ) : null}
    </Page>
  )
}

function RosterReadError({ error, onRetry }: { error: unknown; onRetry: () => void }) {
  const t = useT()
  return (
    <VeduteAlert kind="error">
      <p className="type-body-strong">{errorText(t, error)}</p>
      {isApiError(error) && error.requestId ? (
        <p className="type-note">{t('common.requestId', { id: error.requestId })}</p>
      ) : null}
      <div><VeduteButton variant="quiet" onClick={onRetry}>{t('common.retry')}</VeduteButton></div>
    </VeduteAlert>
  )
}

function RosterEmpty({ children }: { children: ReactNode }) {
  return <p className="type-note border border-dashed border-ink-faint p-6 text-center text-ink-soft">{children}</p>
}

type RosterActionButtonProps = Pick<ComponentProps<typeof Button>, 'aria-label' | 'children' | 'disabled' | 'onClick'> & {
  classroomDetail: boolean
  destructive?: boolean
}

function RosterActionButton({ classroomDetail, destructive, ...props }: RosterActionButtonProps) {
  return classroomDetail
    ? <VeduteButton variant="quiet" {...props} />
    : <Button variant={destructive ? 'destructive' : 'outline'} size="sm" {...props} />
}

/** 單一教室的學生名單與操作。 */
export function ClassroomRoster({ classroom, classroomDetail = false }: { classroom: Classroom; classroomDetail?: boolean }) {
  const t = useT()
  const base = useClassroomsBase()
  // 搜尋與人數都由後端計算：送出搜尋後從第一頁重新載入，其餘頁按「載入更多」才取
  const [input, setInput] = useState('')
  const [query, setQuery] = useState('')
  const roster = usePagedFetch<StudentRow, StudentPage>(
    `/api/classrooms/${classroom.id}/students${query ? `?q=${encodeURIComponent(query)}` : ''}`,
  )
  const auth = useAuth()
  const isAdmin = auth.status === 'authed' && auth.me.roles.admin
  const [toReset, setToReset] = useState<ResetTarget>()
  const [action, setAction] = useState<AccountAction | null>(null)
  const [reason, setReason] = useState('')
  const [confirmText, setConfirmText] = useState('')
  const [pending, setPending] = useState(false)
  const [actionError, setActionError] = useState<string>()
  const busy = useRef(false)
  // 手機用卡片、桌面用表格：只渲染其中一種，避免同一份資料在畫面上出現兩次
  const wide = useMediaQuery('(min-width: 768px)')

  const students = roster.items
  const total = roster.page?.total ?? 0
  const Empty = classroomDetail ? RosterEmpty : EmptyBlock
  const ReadError = classroomDetail ? RosterReadError : ErrorBlock
  const searchField = {
    id: 'roster-search',
    type: 'search',
    maxLength: 100,
    value: input,
    onChange: (event: ChangeEvent<HTMLInputElement>) => setInput(event.target.value),
  }

  function open(a: AccountAction) {
    if (classroom.is_archived && a.kind === 'remove') return
    setReason('')
    setConfirmText('')
    setActionError(undefined)
    setAction(a)
  }

  /** 送出一個帳號操作；成功或 404（已不存在）都重新整理。 */
  async function run(call: () => Promise<unknown>, successKey: Parameters<typeof t>[0]) {
    if (busy.current) return
    busy.current = true
    setPending(true)
    setActionError(undefined)
    try {
      await call()
      toast.success(t(successKey))
      setAction(null)
    } catch (err) {
      setActionError(errorText(t, err))
      if (isApiError(err) && err.status === 404) setAction(null)
    } finally {
      roster.reload()
      busy.current = false
      setPending(false)
    }
  }

  async function enable(id: string) {
    await run(() => api.put(`/api/admin/users/${encodeURIComponent(id)}/status`, { disabled: false }), 'teacher.roster.enabledToast')
  }

  /** 管理者的重設密碼按鈕；對象由 `resetTargetOf` 決定，沒有可重設的對象就不顯示。 */
  const resetButton = (s: StudentRow) => {
    const target = isAdmin ? resetTargetOf(s, classroom.name) : undefined
    if (!target) return null
    const label = t('admin.reset.resetConfirm')
    return (
      <RosterActionButton
        classroomDetail={classroomDetail}
        aria-label={classroomDetail
          ? `${label} ${s.email ?? s.student_number}`
          : target.kind === 'email'
            ? t('admin.reset.resetPassword', { email: target.email })
            : t('admin.reset.resetStudent', { studentNumber: target.studentNumber })}
        onClick={() => setToReset(target)}
      >
        {label}
      </RosterActionButton>
    )
  }

  /** 每位學生可做的操作：管理者另有重設密碼、停用與復原。 */
  const rowActions = (s: StudentRow) => (
    <>
      {resetButton(s)}
      {isAdmin && s.has_account ? (
        s.disabled ? (
          <RosterActionButton
            classroomDetail={classroomDetail}
            disabled={pending}
            aria-label={t('teacher.roster.enableLabel', { email: s.email ?? s.student_number })}
            onClick={() => void enable(s.id!)}
          >
            {t('teacher.roster.enable')}
          </RosterActionButton>
        ) : (
          <RosterActionButton
            classroomDetail={classroomDetail}
            aria-label={t('teacher.roster.disableLabel', { email: s.email ?? s.student_number })}
            onClick={() => open({ kind: 'disable', email: s.email ?? s.student_number, id: s.id! })}
          >
            {t('teacher.roster.disable')}
          </RosterActionButton>
        )
      ) : null}
      <RosterActionButton
        classroomDetail={classroomDetail}
        disabled={classroom.is_archived}
        aria-label={t('teacher.roster.removeLabel', { email: s.email ?? s.student_number })}
        onClick={() => open({ kind: 'remove', email: s.email ?? s.student_number, id: s.id })}
      >
        {classroomDetail && classroom.is_archived ? <LockKeyhole aria-hidden="true" /> : null}
        {t('teacher.roster.remove')}
      </RosterActionButton>
      <RosterActionButton
        classroomDetail={classroomDetail}
        destructive
        aria-label={classroomDetail
          ? `${t('teacher.roster.deleteAccount')} ${s.email ?? s.student_number}`
          : t('teacher.roster.deleteLabel', { email: s.email ?? s.student_number })}
        onClick={() => open({ kind: 'delete', email: s.email ?? s.student_number, id: s.id, studentNumber: s.student_number })}
      >
        {t('teacher.roster.deleteAccount')}
      </RosterActionButton>
    </>
  )

  /** 有帳號的學生可點進去看他的討論情形。 */
  function studentLink(s: StudentRow) {
    const label = s.email ?? s.student_number
    if (!s.has_account) return label
    const to = `${base}/${classroom.id}/students/${s.id}`
    return classroomDetail ? (
      <VeduteButton asChild variant="link" className="max-w-full whitespace-normal">
        <Link to={to}><span className="min-w-0 wrap-anywhere">{label}</span></Link>
      </VeduteButton>
    ) : <Link to={to} className="underline-offset-4 hover:underline">{label}</Link>
  }

  const target = action?.email ?? ''
  const closeDialog = (o: boolean) => {
    if (!o && !pending) setAction(null)
  }

  return (
    <div className="space-y-4">
      <h2 className={classroomDetail ? 'type-h2' : 'text-xl font-medium'}>
        {classroomDetail ? t('classrooms.students') : t('teacher.roster.heading', { name: classroom.name })}
      </h2>
      {roster.loading && !students ? (
        classroomDetail ? (
          <SkeletonRegion loadingLabel={t('common.loading')} className="space-y-3">
            <Skeleton className="h-11 w-full" />
            <Skeleton className="h-16 w-full" />
          </SkeletonRegion>
        ) : <LoadingBlock />
      ) : null}
      {roster.error ? <ReadError error={roster.error} onRetry={roster.reload} /> : null}
      {actionError && action === null ? (
        classroomDetail ? <VeduteAlert kind="error">{actionError}</VeduteAlert> : (
          <Alert variant="destructive" role="alert">
            <AlertDescription>{actionError}</AlertDescription>
          </Alert>
        )
      ) : null}
      {students && total === 0 && !query ? (
        <Empty>{t(classroom.is_archived ? 'teacher.roster.emptyArchived' : 'teacher.roster.empty')}</Empty>
      ) : null}
      {students && (total > 0 || query) ? (
        <div className="space-y-3">
          <p className={classroomDetail ? 'type-body-strong' : 'text-sm font-medium'} aria-live="polite">
            {t('teacher.roster.count', { count: total })}
          </p>
          <form
            className={classroomDetail ? 'flex items-end gap-2' : 'flex max-w-sm items-end gap-2'}
            role="search"
            onSubmit={(e) => {
              e.preventDefault()
              setQuery(input.trim())
            }}
          >
            {classroomDetail ? (
              <>
                <div className="min-w-0 flex-1">
                  <Field {...searchField} label={(
                    <span className="inline-flex items-center gap-2">
                      <Search aria-hidden="true" className="size-4 shrink-0" />
                      {t('teacher.roster.searchLabel')}
                    </span>
                  )} />
                </div>
                <VeduteButton type="submit" variant="quiet">{t('teacher.roster.searchButton')}</VeduteButton>
              </>
            ) : (
              <>
                <div className="flex-1 space-y-1.5">
                  <Label htmlFor={searchField.id}>{t('teacher.roster.searchLabel')}</Label>
                  <Input {...searchField} />
                </div>
                <Button type="submit" variant="outline">{t('teacher.roster.searchButton')}</Button>
              </>
            )}
          </form>
          {students.length === 0 ? (
            <Empty>{t('teacher.roster.noMatch')}</Empty>
          ) : (
            <>
              {classroomDetail ? (
                <ul aria-label={t('teacher.roster.title')} className="divide-y divide-ink-faint border border-ink bg-surface">
                  {students.map((s) => {
                    const status = statusOf(s)
                    const initial = Array.from(s.display_name?.trim() ?? '')[0]
                    return (
                      <li key={s.id} className="flex min-w-0 flex-col gap-2 p-4 md:flex-row md:items-center md:gap-4">
                        <div className="flex min-w-0 flex-1 items-start gap-3">
                          <span aria-hidden="true" className="type-note grid size-10 shrink-0 place-items-center rounded-full border border-ink-faint bg-paper text-ink">
                            {initial ?? <UserRound className="size-4" />}
                          </span>
                          <div className="min-w-0 flex-1 space-y-1 wrap-anywhere">
                            <div className="flex min-w-0 flex-wrap items-baseline gap-x-2 gap-y-1">
                              {s.display_name ? <p className="type-h3 min-w-0">{s.display_name}</p> : null}
                              <StatusChip tone={status === 'active' ? 'active' : status === 'pending' ? 'draft' : 'inactive'}>
                                {t(`teacher.roster.status.${status}`)}
                              </StatusChip>
                            </div>
                            <p className="type-body">{studentLink(s)}</p>
                            {s.email ? <p className="type-note text-ink-soft">{s.student_number}</p> : null}
                            <p className="type-note text-ink-soft">
                              {t('teacher.roster.completedColumn')}：{s.completed_conversations}
                            </p>
                          </div>
                        </div>
                        <div className="flex min-w-0 flex-wrap items-center gap-2 md:max-w-xs md:shrink-0 md:justify-end">
                          {rowActions(s)}
                        </div>
                      </li>
                    )
                  })}
                </ul>
              ) : !wide ? (
                /* 手機：每位學生一張卡片，操作按鈕不會被擠到畫面外 */
                <ul className="space-y-3" aria-label={t('teacher.roster.title')}>
                  {students.map((s) => {
                    const status = statusOf(s)
                    return (
                      <li key={s.email ?? s.student_number} className="space-y-3 rounded-lg border p-3">
                        <div className="space-y-1">
                          <p className="font-medium break-all">{studentLink(s)}</p>
                          {s.display_name ? <p className="text-muted-foreground text-sm">{s.display_name}</p> : null}
                          <div className="flex flex-wrap items-center gap-2 text-sm">
                            <StatusBadge status={status} />
                            <span className="text-muted-foreground">
                              {t('teacher.roster.completedColumn')}：{s.completed_conversations}
                            </span>
                          </div>
                        </div>
                        <div className="flex flex-wrap gap-2">{rowActions(s)}</div>
                      </li>
                    )
                  })}
                </ul>
              ) : (
                <div className="overflow-x-auto rounded-md border">
                  <Table>
                    <TableHeader>
                      <TableRow>
                        <TableHead>{t('teacher.roster.emailColumn')}</TableHead>
                        <TableHead>{t('teacher.roster.statusColumn')}</TableHead>
                        <TableHead className="text-right">{t('teacher.roster.completedColumn')}</TableHead>
                        <TableHead className="text-right">{t('teacher.roster.actionsColumn')}</TableHead>
                      </TableRow>
                    </TableHeader>
                    <TableBody>
                      {students.map((s) => (
                        <TableRow key={s.email ?? s.student_number}>
                          <TableCell className="break-all">
                            {studentLink(s)}
                            {s.display_name ? <span className="text-muted-foreground block text-xs">{s.display_name}</span> : null}
                          </TableCell>
                          <TableCell>
                            <StatusBadge status={statusOf(s)} />
                          </TableCell>
                          <TableCell className="text-right tabular-nums">{s.completed_conversations}</TableCell>
                          <TableCell>
                            <div className="flex flex-wrap justify-end gap-2">{rowActions(s)}</div>
                          </TableCell>
                        </TableRow>
                      ))}
                    </TableBody>
                  </Table>
                </div>
              )}
            </>
          )}
          {classroomDetail ? (
            roster.moreError ? <RosterReadError error={roster.moreError} onRetry={roster.loadMore} />
              : roster.hasMore ? (
                <VeduteButton variant="quiet" disabled={roster.loadingMore} onClick={roster.loadMore}>
                  {t(roster.loadingMore ? 'common.loadingMore' : 'common.loadMore')}
                </VeduteButton>
              ) : null
          ) : <LoadMore hasMore={roster.hasMore} loading={roster.loadingMore} error={roster.moreError} onLoadMore={roster.loadMore} />}
        </div>
      ) : null}

      <ImportPanel
        classroomId={classroom.id}
        classroomDetail={classroomDetail}
        readOnly={classroom.is_archived}
        onImported={() => {
          setActionError(undefined)
          roster.reload()
        }}
      />

      <ResetPasswordDialog target={toReset} onClose={() => setToReset(undefined)} />

      <AccountDialog
        open={!classroom.is_archived && action?.kind === 'remove'}
        onOpenChange={closeDialog}
        title={t('teacher.roster.removeTitle')}
        description={t('teacher.roster.removeBody', { email: target, classroom: classroom.name })}
        confirmLabel={t('teacher.roster.remove')}
        pending={pending}
        error={action?.kind === 'remove' ? actionError : undefined}
        onConfirm={() => {
          if (classroom.is_archived || action?.kind !== 'remove') return
          const identifier = target.includes('@') ? target : action.id
          void run(() => api.delete(`/api/classrooms/${classroom.id}/roster/${encodeURIComponent(identifier)}`), 'teacher.roster.removed')
        }}
      />

      <AccountDialog
        open={action?.kind === 'disable'}
        onOpenChange={closeDialog}
        title={t('teacher.roster.disableTitle')}
        description={t('teacher.roster.disableBody', { email: target })}
        confirmLabel={t('teacher.roster.disable')}
        pending={pending}
        error={action?.kind === 'disable' ? actionError : undefined}
        onConfirm={() =>
          void run(
            () => api.put(`/api/admin/users/${encodeURIComponent(action?.kind === 'disable' ? action.id : '')}/status`, { disabled: true, ...(reason.trim() ? { reason: reason.trim() } : {}) }),
            'teacher.roster.disabledToast',
          )
        }
      >
        <div className="space-y-1.5">
          <Label htmlFor="disable-reason">{t('teacher.roster.reasonLabel')}</Label>
          <Input id="disable-reason" value={reason} maxLength={500} onChange={(e) => setReason(e.target.value)} />
        </div>
      </AccountDialog>

      <AccountDialog
        open={action?.kind === 'delete'}
        onOpenChange={closeDialog}
        title={t('teacher.roster.deleteTitle')}
        description={t('teacher.roster.deleteBody', { email: target })}
        confirmLabel={t('teacher.roster.deleteConfirm')}
        pending={pending}
        confirmDisabled={action?.kind !== 'delete' || confirmText.trim().toUpperCase() !== action.studentNumber}
        error={action?.kind === 'delete' ? actionError : undefined}
        onConfirm={() =>
          void run(
            () => api.delete(`/api/students/${encodeURIComponent(action?.kind === 'delete' ? action.id : '')}`, { confirm_student_number: confirmText.trim() }),
            'teacher.roster.deletedToast',
          )
        }
      >
        <div className="space-y-1.5">
          <Label htmlFor="delete-confirm">{t('teacher.roster.deleteConfirmLabel', { email: action?.kind === 'delete' ? action.studentNumber : '' })}</Label>
          <Input id="delete-confirm" value={confirmText} autoComplete="off" onChange={(e) => setConfirmText(e.target.value)} />
        </div>
      </AccountDialog>
    </div>
  )
}

/** 帳號操作共用的確認對話框：標題、說明、（選填）輸入欄位、錯誤與確認按鈕。 */
function AccountDialog({
  open,
  onOpenChange,
  title,
  description,
  confirmLabel,
  pending,
  confirmDisabled = false,
  error,
  onConfirm,
  children,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
  title: string
  description: string
  confirmLabel: string
  pending: boolean
  confirmDisabled?: boolean
  error?: string
  onConfirm: () => void
  children?: ReactNode
}) {
  const t = useT()
  return (
    <AlertDialog open={open} onOpenChange={onOpenChange}>
      <AlertDialogContent>
        <AlertDialogHeader>
          <AlertDialogTitle>{title}</AlertDialogTitle>
          <AlertDialogDescription>{description}</AlertDialogDescription>
        </AlertDialogHeader>
        {children}
        {error ? (
          <Alert variant="destructive" role="alert">
            <AlertDescription>{error}</AlertDescription>
          </Alert>
        ) : null}
        <AlertDialogFooter>
          <AlertDialogCancel disabled={pending}>{t('common.cancel')}</AlertDialogCancel>
          <AlertDialogAction
            variant="destructive"
            disabled={pending || confirmDisabled}
            onClick={(e) => {
              e.preventDefault()
              onConfirm()
            }}
          >
            {confirmLabel}
          </AlertDialogAction>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  )
}
