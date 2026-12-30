import { Ban, CircleCheck, CloudUpload, IdCard, KeyRound, ListChecks, LockKeyhole, Mail, Plus, School, Trash2, UserMinus, UserRound, X } from 'lucide-react'
import { useRef, useState, type ChangeEvent, type FormEvent, type ReactNode } from 'react'
import { Link } from 'react-router'
import { Page } from '@/components/page'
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
import { ConfirmDialog } from '@/components/vedute/confirm-dialog'
import { Field } from '@/components/vedute/field'
import { Textarea as VeduteTextarea } from '@/components/vedute/textarea'
import { Meta } from '@/components/vedute/meta'
import { MoreMenu } from '@/components/vedute/more-menu'
import { Skeleton, SkeletonRegion } from '@/components/vedute/skeleton'
import { Select } from '@/components/vedute/select'
import { StatusChip } from '@/components/vedute/status-chip'
import { useToast } from '@/components/vedute/toast-context'
import { Dialog, DialogClose, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { useAuth } from '@/auth/auth-context'
import { useClassroomsBase } from '@/features/classrooms/use-base'
import { ResetPasswordDialog, type ResetTarget } from '@/features/admin/reset-password-dialog'
import { CorrectStudentNumberDialog } from './correct-student-number-dialog'
import { GrantPointsDialog } from './grant-points-dialog'
import { useCopyToClipboard } from '@/hooks/use-copy-to-clipboard'
import { errorText, useT } from '@/i18n'
import { api, isApiError } from '@/lib/api'
import { LIMITS } from '@/lib/limits'
import type { Classroom, RosterImportResult, StudentPage, StudentRow } from '@/lib/types'
import { useFetch, usePagedFetch } from '@/lib/use-fetch'

/** 檔案不是 UTF-8（例如 Excel 存的 Big5）時，讀不懂的字會變成這個字元。 */
const GARBLED = '\uFFFD'

/** 匯入表單：貼上文字或載入檔案內容到文字框（檔案本身不上傳）。Figma E04：放在彈出視窗，標題與說明由視窗提供。 */
function ImportPanel({ classroomId, readOnly, onImported, onPendingChange, onCredentials }: {
  classroomId: string
  readOnly: boolean
  onImported: () => void
  onPendingChange: (pending: boolean) => void
  /** 出現只顯示這一次的臨時密碼時呼叫。 */
  onCredentials: () => void
}) {
  const t = useT()
  const [text, setText] = useState('')
  const [pending, setPending] = useState(false)
  const [error, setError] = useState<string>()
  const [result, setResult] = useState<RosterImportResult>()
  // 臨時密碼只回傳一次：同一視窗內連續匯入時逐批累積，不隨下一次匯入清掉
  const [credentials, setCredentials] = useState<NonNullable<RosterImportResult['credentials']>>([])
  const busy = useRef(false)
  const { isCopied, copyToClipboard } = useCopyToClipboard()

  // 複製後又匯入新的一批時，剪貼簿不含新密碼，不能再顯示「已複製」
  const [copiedCount, setCopiedCount] = useState(0)

  function copyCredentials() {
    return copyToClipboard(credentials.map((c) => `${c.student_number},${c.temporary_password}`).join('\n'), () => setCopiedCount(credentials.length))
  }

  const copyLabel = t(isCopied && copiedCount === credentials.length ? 'teacher.roster.credsCopied' : 'teacher.roster.credsCopyAll')

  async function onFile(e: ChangeEvent<HTMLInputElement>) {
    const input = e.target
    const file = input.files?.[0]
    if (!file || readOnly) return
    try {
      const content = await file.text()
      if (content.includes(GARBLED)) {
        setError(t('teacher.roster.notUtf8'))
        return
      }
      setText(content)
      setError(undefined)
    } catch {
      setError(t('teacher.roster.fileFailed'))
    } finally {
      // 同一個檔案改存編碼後再選一次，要能再觸發 change
      input.value = ''
    }
  }

  async function submit(e: FormEvent) {
    e.preventDefault()
    if (busy.current || readOnly) return
    if (!text.trim()) {
      setError(t('teacher.roster.textRequired'))
      return
    }
    if (text.includes(GARBLED)) {
      setError(t('teacher.roster.notUtf8'))
      return
    }
    if (text.split('\n').filter((line) => line.trim()).length > LIMITS.importStudents) {
      setError(t('error.roster_too_large'))
      return
    }
    busy.current = true
    setPending(true)
    onPendingChange(true)
    setError(undefined)
    setResult(undefined)
    try {
      const r = await api.post<RosterImportResult>(`/api/classrooms/${classroomId}/roster/import`, {
        text,
      })
      setResult(r)
      const created = r.credentials ?? []
      if (created.length > 0) {
        setCredentials((previous) => [...previous, ...created])
        onCredentials()
      }
      setText('')
      onImported()
    } catch (err) {
      setError(errorText(t, err))
    } finally {
      busy.current = false
      setPending(false)
      onPendingChange(false)
    }
  }

  const fileInput = useRef<HTMLInputElement>(null)
  const [fileName, setFileName] = useState<string>()
  // Figma E04：彈出視窗內用 Vedute 欄位，「瀏覽檔案」按鈕代替原生檔案欄，「匯入」靠右
  const dialogFields = (
    <>
      <VeduteTextarea
        id="roster-text"
        label={t('teacher.roster.textLabel')}
        disabled={readOnly}
        rows={6}
        placeholder={t('teacher.roster.textPlaceholder')}
        value={text}
        onChange={(e) => setText(e.target.value)}
        spellCheck={false}
      />
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
        <input
          ref={fileInput}
          id="roster-file"
          type="file"
          tabIndex={-1}
          className="sr-only"
          aria-label={t('teacher.roster.fileLabel')}
          disabled={readOnly}
          accept=".csv,.txt,text/csv,text/plain"
          onChange={(e) => { setFileName(e.target.files?.[0]?.name); void onFile(e) }}
        />
        <VeduteButton variant="quiet" disabled={readOnly} aria-describedby="roster-file-name" onClick={() => fileInput.current?.click()}>
          <CloudUpload aria-hidden="true" />
          {t('teacher.roster.browseFile')}
        </VeduteButton>
        <span id="roster-file-name" className="type-note min-w-0 wrap-anywhere text-ink-soft">{fileName ?? t('teacher.roster.noFile')}</span>
      </div>
    </>
  )
  const body = (
    <>
        <form onSubmit={submit} noValidate className="space-y-3">
          {dialogFields}
          {error ? <VeduteAlert kind="error">{error}</VeduteAlert> : null}
          <div className="flex justify-end">
            <VeduteButton type="submit" disabled={pending || readOnly}>
              {readOnly ? <LockKeyhole aria-hidden="true" /> : null}
              {pending ? t('teacher.working') : t('teacher.roster.importButton')}
              <CloudUpload aria-hidden="true" />
            </VeduteButton>
          </div>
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
                {result.errors > 0 ? (
                  <li>
                    {t('teacher.roster.resultInvalid', {
                      count: result.errors,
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
                  {result.errors > result.invalid.length ? (
                    <li>{t('teacher.roster.moreInvalid', { count: result.errors - result.invalid.length })}</li>
                  ) : null}
                </ul>
              ) : null}
            </section>
          ) : null}
          {credentials.length > 0 ? (
            <section aria-labelledby="roster-creds-title" className="mt-3 space-y-2 rounded-md border p-3">
              <h3 id="roster-creds-title" className="font-medium">{t('teacher.roster.credsHeading')}</h3>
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
                  {credentials.map((c) => (
                    <TableRow key={`${c.student_number}-${c.temporary_password}`}>
                      <TableCell className="break-all">{c.student_number}</TableCell>
                      <TableCell className="font-mono">{c.temporary_password}</TableCell>
                    </TableRow>
                  ))}
                </TableBody>
              </Table>
              <VeduteButton variant="quiet" onClick={copyCredentials}>{copyLabel}</VeduteButton>
            </section>
          ) : null}
        </div>
    </>
  )
  return <div className="space-y-3">{body}</div>
}

type AccountAction = { kind: 'remove'; email: string; id: string } | { kind: 'disable'; email: string; id: string } | { kind: 'delete'; email: string; id: string; studentNumber: string }

function statusOf(s: StudentRow): 'disabled' | 'pending' | 'active' {
  return s.disabled ? 'disabled' : s.has_account ? 'active' : 'pending'
}

function resetTargetOf(s: StudentRow, classroomName: string): ResetTarget | undefined {
  if (s.email) return { kind: 'email', email: s.email, linkedStudent: s.has_account }
  if (s.has_account) return { kind: 'student', studentNumber: s.student_number, name: s.display_name, classroom: classroomName }
  return undefined
}

export function RosterPage() {
  const t = useT()
  const auth = useAuth()
  const classrooms = useFetch<Classroom[]>('/api/classrooms')
  const [selected, setSelected] = useState<string>()
  const list = classrooms.data
  const current = list?.find((c) => c.id === selected) ?? list?.[0]
  const isTeacher = auth.status === 'authed' && auth.me.roles.teacher

  return (
    <Page
      title={t('teacher.roster.title')}
    >
      {classrooms.loading && !list ? <RosterSkeleton /> : null}
      {classrooms.error ? <RosterReadError error={classrooms.error} onRetry={classrooms.reload} /> : null}
      {list && list.length === 0 ? (
        <RosterEmpty>
          <span className="block">{isTeacher ? t('teacher.roster.noClassrooms') : t('teacher.roster.noClassroomsAdmin')}</span>
          {isTeacher ? (
            <VeduteButton variant="link" asChild className="mt-2">
              <Link to="/teacher/classrooms">{t('teacher.roster.goToClassrooms')}</Link>
            </VeduteButton>
          ) : null}
        </RosterEmpty>
      ) : null}
      {list && list.length > 0 && current ? (
        <ClassroomRoster
          classroom={current}
          classroomPicker={
            <Select
              label={<span className="sr-only">{t('teacher.roster.classroomLabel')}</span>}
              inset
              value={current.id}
              onValueChange={setSelected}
              options={list.map((c) => ({
                value: c.id,
                label: c.year_label ? `${c.name}（${c.year_label}）` : c.name,
              }))}
            />
          }
        />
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

function RosterSkeleton() {
  const t = useT()
  return (
    <SkeletonRegion loadingLabel={t('common.loading')} className="space-y-3">
      <Skeleton className="h-11 w-full" />
      <Skeleton className="h-16 w-full" />
    </SkeletonRegion>
  )
}

export function ClassroomRoster({ classroom, classroomDetail = false, onMembershipChange, classroomPicker }: {
  classroom: Classroom
  classroomDetail?: boolean
  onMembershipChange?: () => void
  classroomPicker?: ReactNode
}) {
  const t = useT()
  const base = useClassroomsBase()
  const [input, setInput] = useState('')
  const [query, setQuery] = useState('')
  const roster = usePagedFetch<StudentRow, StudentPage>(
    `/api/classrooms/${classroom.id}/students${query ? `?q=${encodeURIComponent(query)}` : ''}`,
  )
  const auth = useAuth()
  const isAdmin = auth.status === 'authed' && auth.me.roles.admin
  const [toReset, setToReset] = useState<ResetTarget>()
  const [toCorrect, setToCorrect] = useState<StudentRow>()
  const [toGrant, setToGrant] = useState<StudentRow>()
  const [action, setAction] = useState<AccountAction | null>(null)
  const [reason, setReason] = useState('')
  const [confirmText, setConfirmText] = useState('')
  const [pending, setPending] = useState(false)
  const [actionError, setActionError] = useState<string>()
  // 換教室時清掉上一間的搜尋與錯誤。
  const [shownId, setShownId] = useState(classroom.id)
  if (shownId !== classroom.id) {
    setShownId(classroom.id)
    setInput('')
    setQuery('')
    setActionError(undefined)
  }
  const toast = useToast()
  const busy = useRef(false)
  const importTrigger = useRef<HTMLButtonElement>(null)
  const accountTrigger = useRef<HTMLElement | null>(null)

  const students = roster.items
  const total = roster.page?.total ?? 0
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

  async function run(call: () => Promise<unknown>, successKey: Parameters<typeof t>[0]) {
    if (busy.current) return
    busy.current = true
    setPending(true)
    setActionError(undefined)
    try {
      await call()
      onMembershipChange?.()
      if (!classroomDetail && (action?.kind === 'remove' || action?.kind === 'delete')) {
        accountTrigger.current = document.getElementById(searchField.id)
      }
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

  function openNumberCorrection(student: StudentRow) {
    if (student.id && student.has_account && !classroom.is_archived) setToCorrect(student)
  }

  function accountShortcuts(s: StudentRow) {
    const target = isAdmin ? resetTargetOf(s, classroom.name) : undefined
    const who = s.email ?? s.student_number
    const resetLabel = target?.kind === 'email'
      ? t('admin.reset.resetPassword', { email: target.email })
      : t('admin.reset.resetStudent', { studentNumber: s.student_number })
    const removeLabel = t('teacher.roster.removeLabel', { email: who })
    const correctLabel = t('teacher.roster.correctLabel', { number: s.student_number })
    return (
      <div className="hidden items-center md:flex">
        {s.id && s.has_account ? (
          <VeduteButton variant="icon" className="hidden lg:inline-flex" aria-label={correctLabel}
            disabled={classroom.is_archived} onClick={() => openNumberCorrection(s)}>
            <IdCard aria-hidden="true" />
          </VeduteButton>
        ) : null}
        {target ? (
          <VeduteButton variant="icon" aria-label={resetLabel} onClick={() => setToReset(target)}>
            <KeyRound aria-hidden="true" />
          </VeduteButton>
        ) : null}
        <VeduteButton variant="icon" aria-label={removeLabel}
          disabled={classroom.is_archived} onClick={() => open({ kind: 'remove', email: who, id: s.id })}>
          <UserMinus aria-hidden="true" />
        </VeduteButton>
      </div>
    )
  }

  const rowMenu = (s: StudentRow) => {
    const who = s.email ?? s.student_number
    const reset = isAdmin ? resetTargetOf(s, classroom.name) : undefined
    return (
      <MoreMenu
        label={t('common.moreActions', { name: s.display_name ?? who })}
        items={[
          reset && { label: t('admin.reset.resetConfirm'), icon: KeyRound, onSelect: () => setToReset(reset) },
          isAdmin && s.has_account && !!s.id && { label: t('teacher.points.title'), icon: Plus, onSelect: () => setToGrant(s) },
          isAdmin && s.has_account && (s.disabled
            ? { label: t('teacher.roster.enable'), icon: CircleCheck, disabled: pending, onSelect: () => void enable(s.id!) }
            : { label: t('teacher.roster.disable'), icon: Ban, onSelect: () => open({ kind: 'disable', email: who, id: s.id! }) }),
          {
            label: t('teacher.roster.remove'),
            icon: UserMinus,
            disabled: classroom.is_archived,
            onSelect: () => open({ kind: 'remove', email: who, id: s.id }),
          },
          !!s.id && s.has_account && {
            label: t('teacher.roster.correctNumber'),
            icon: IdCard,
            disabled: classroom.is_archived,
            onSelect: () => openNumberCorrection(s),
          },
          {
            label: t('teacher.roster.deleteAccount'),
            icon: Trash2,
            destructive: true,
            onSelect: () => open({ kind: 'delete', email: who, id: s.id, studentNumber: s.student_number }),
          },
        ]}
      />
    )
  }

  /** 有帳號的學生可點進去看他的討論情形。 */
  function studentLink(s: StudentRow, text?: string) {
    const label = text ?? s.email ?? s.student_number
    if (!s.has_account) return label
    const to = `${base}/${classroom.id}/students/${s.id}`
    return <Link to={to} className="vedute-title-link wrap-anywhere">{label}</Link>
  }

  const [importing, setImporting] = useState(false)
  const [importPending, setImportPending] = useState(false)
  const [credentialsShown, setCredentialsShown] = useState(false)
  const [confirmingClose, setConfirmingClose] = useState(false)
  // 臨時密碼只顯示這一次，關掉就拿不回來，所以先確認再關。
  function closeImport() {
    if (importPending) return
    if (credentialsShown) setConfirmingClose(true)
    else setImporting(false)
  }
  function discardCredentials() {
    setConfirmingClose(false)
    setCredentialsShown(false)
    setImporting(false)
  }
  const onImported = () => {
    onMembershipChange?.()
    setActionError(undefined)
    roster.reload()
  }
  // 封存的教室唯讀：不提供匯入
  const importButton = !classroom.is_archived ? (
    <VeduteButton ref={importTrigger} className="shrink-0" onClick={() => setImporting(true)}>
      <Plus aria-hidden="true" />{t(classroomDetail ? 'teacher.roster.importAction' : 'teacher.roster.addStudent')}
    </VeduteButton>
  ) : null

  const target = action?.email ?? ''
  const selectedStudent = students?.find((student) => student.id === action?.id)
  const accountFacts = !classroomDetail && selectedStudent ? (
    <div className="space-y-1 rounded-sm border border-ink-faint bg-paper p-3">
      {selectedStudent.display_name ? <Meta variant="bibliographic" icon={UserRound} value={selectedStudent.display_name} /> : null}
      <Meta variant="bibliographic" icon={IdCard} value={selectedStudent.student_number} />
      <Meta variant="bibliographic" icon={Mail} value={selectedStudent.email ?? t('teacher.roster.noEmail')} />
      {action?.kind === 'remove' ? <Meta variant="bibliographic" icon={School} value={classroom.name} /> : null}
    </div>
  ) : undefined
  const closeDialog = (o: boolean) => {
    if (!o && !pending) setAction(null)
  }

  function restoreAccountFocus(event?: Event) {
    if (classroomDetail) return
    event?.preventDefault()
    const trigger = accountTrigger.current
    if (trigger?.isConnected) trigger.focus()
    else document.getElementById(searchField.id)?.focus()
  }

  function rememberAccountTrigger(event: { target: EventTarget; currentTarget: HTMLDivElement }) {
    if (!(event.target instanceof Element)) return
    const button = event.target.closest<HTMLButtonElement>('button')
    if (button && event.currentTarget.contains(button)) accountTrigger.current = button
  }

  function submitSearch(event: FormEvent) {
    event.preventDefault()
    setQuery(input.trim())
  }

  const searchInput = (
    <div className="w-full min-w-0 sm:flex-1">
      <Field
        {...searchField}
        hideLabel
        placeholder={t('teacher.roster.searchPlaceholder')}
        label={t('teacher.roster.searchLabel')}
      />
    </div>
  )

  const searchForm = (
    <form
      className="flex min-w-0 flex-col gap-2 md:flex-row md:items-end"
      role="search"
      onSubmit={submitSearch}
    >
      {searchInput}
      <div className="flex items-end gap-2 md:contents">
        <div className="min-w-0 flex-1 md:w-64 md:flex-none">{classroomPicker}</div>
        <VeduteButton type="submit" variant="quiet">{t('teacher.roster.searchButton')}</VeduteButton>
      </div>
    </form>
  )

  return (
    <div className={classroomDetail ? 'space-y-4' : 'max-w-5xl space-y-4'}>
      {classroomDetail ? null : (
        <>
          <h2 className="sr-only">{t('teacher.roster.heading', { name: classroom.name })}</h2>
          <div className="flex flex-wrap items-center gap-3">
            {roster.page ? <p className="type-note text-ink-soft" aria-live="polite">{t('teacher.roster.count', { count: total })}</p> : null}
            <div className="ml-auto">{importButton}</div>
          </div>
          {searchForm}
        </>
      )}
      {roster.loading && !students ? <RosterSkeleton /> : null}
      {roster.error ? <RosterReadError error={roster.error} onRetry={roster.reload} /> : null}
      {actionError && action === null ? <VeduteAlert kind="error">{actionError}</VeduteAlert> : null}
      {students && total === 0 && !query ? (
        <>
          <RosterEmpty>{t(classroom.is_archived ? 'teacher.roster.emptyArchived' : classroomDetail ? 'teacher.roster.empty' : 'teacher.roster.accountsEmpty')}</RosterEmpty>
          {classroomDetail ? importButton : null}
        </>
      ) : null}
      {students && (total > 0 || query) ? (
        <div className="space-y-3">
          {classroomDetail ? (
            <>
              <form className="flex flex-col gap-2 sm:flex-row sm:items-center" role="search" onSubmit={submitSearch}>
                {searchInput}
                {importButton}
              </form>
              <p className={query ? 'type-note text-ink-soft' : 'sr-only'} aria-live="polite">
                {t('teacher.roster.count', { count: total })}
              </p>
            </>
          ) : null}
          {students.length === 0 ? <RosterEmpty>{t(classroomDetail ? 'teacher.roster.noMatch' : 'teacher.roster.accountsNoMatch')}</RosterEmpty> : (
            <ul aria-label={t('teacher.roster.title')} className="divide-y divide-ink-faint border border-ink bg-surface">
              {students.map((s) => {
                const status = statusOf(s)
                const initial = Array.from(s.display_name?.trim() ?? '')[0]
                return (
                  <li key={s.id} className="flex min-w-0 items-start gap-2 py-3 pr-2 pl-4 md:items-center md:gap-4">
                    <div className="flex min-w-0 flex-1 items-center gap-3">
                      <span aria-hidden="true" className="type-note grid size-10 shrink-0 place-items-center rounded-full border border-ink-faint bg-paper text-ink">
                        {initial ?? <UserRound className="size-4" />}
                      </span>
                      <div className="min-w-0 flex-1 space-y-1 wrap-anywhere">
                        <div className="flex min-w-0 flex-wrap items-center gap-x-2.5 gap-y-1">
                          <p className="type-h3 min-w-0">{s.display_name ? studentLink(s, s.display_name) : studentLink(s)}</p>
                          <StatusChip tone={status === 'active' ? 'active' : status === 'pending' ? 'draft' : 'inactive'}>
                            {t(`teacher.roster.status.${status}`)}
                          </StatusChip>
                        </div>
                        <div className="flex flex-wrap items-center gap-x-4 gap-y-1">
                          {s.student_number && (classroomDetail || s.display_name || s.email) ? <Meta variant="bibliographic" icon={IdCard} value={s.student_number} /> : null}
                          {s.email && s.display_name ? <Meta variant="bibliographic" icon={Mail} value={s.email} /> : null}
                          {!s.email && !classroomDetail ? <Meta variant="bibliographic" icon={Mail} value={t('teacher.roster.noEmail')} /> : null}
                          {!classroomDetail ? <Meta variant="bibliographic" icon={School} value={classroom.name} /> : null}
                          <Meta variant="bibliographic" icon={ListChecks} value={t('teacher.roster.completedMeta', { count: s.completed_conversations })} />
                        </div>
                      </div>
                    </div>
                    <div className="flex shrink-0 items-center justify-end"
                      onFocusCapture={classroomDetail ? undefined : rememberAccountTrigger}
                      onPointerDownCapture={classroomDetail ? undefined : rememberAccountTrigger}
                    >
                      {classroomDetail ? null : accountShortcuts(s)}
                      {rowMenu(s)}
                    </div>
                  </li>
                )
              })}
            </ul>
          )}
          {roster.moreError ? <RosterReadError error={roster.moreError} onRetry={roster.loadMore} />
            : roster.hasMore ? (
              <VeduteButton variant="quiet" disabled={roster.loadingMore} onClick={roster.loadMore}>
                {t(roster.loadingMore ? 'common.loadingMore' : 'common.loadMore')}
              </VeduteButton>
            ) : null}
        </div>
      ) : null}

      <Dialog open={importing && !classroom.is_archived} onOpenChange={(open) => { if (!open) closeImport() }}>
        <DialogContent
          className="max-h-dvh overflow-y-auto"
          showCloseButton={classroomDetail}
          onCloseAutoFocus={classroomDetail ? undefined : (event) => {
            event.preventDefault()
            importTrigger.current?.focus()
          }}
        >
          {classroomDetail ? null : (
            <div className="absolute top-2 right-2">
              <DialogClose asChild>
                <VeduteButton variant="icon" aria-label={t('teacher.roster.closeImport')} disabled={importPending}>
                  <X aria-hidden="true" />
                </VeduteButton>
              </DialogClose>
            </div>
          )}
          <DialogHeader className={classroomDetail ? undefined : 'pr-11'}>
            <DialogTitle>{t('teacher.roster.importAction')}</DialogTitle>
            <DialogDescription>{t('teacher.roster.importDialogHelp', { name: classroom.name })}</DialogDescription>
          </DialogHeader>
          <ImportPanel classroomId={classroom.id} readOnly={classroom.is_archived} onImported={onImported} onPendingChange={setImportPending} onCredentials={() => setCredentialsShown(true)} />
        </DialogContent>
      </Dialog>
      <ConfirmDialog
        open={confirmingClose}
        onOpenChange={setConfirmingClose}
        title={t('teacher.roster.credsCloseTitle')}
        description={t('teacher.roster.credsCloseBody')}
        confirmLabel={t('teacher.roster.credsCloseConfirm')}
        onConfirm={discardCredentials}
      />
      {toGrant ? <GrantPointsDialog key={toGrant.id} student={toGrant} onClose={() => {
        setToGrant(undefined)
        if (!classroomDetail) window.requestAnimationFrame(() => restoreAccountFocus())
      }} /> : null}
      <ResetPasswordDialog target={toReset} onClose={() => {
        setToReset(undefined)
        if (!classroomDetail) window.requestAnimationFrame(() => restoreAccountFocus())
      }} />
      {toCorrect ? (
        <CorrectStudentNumberDialog
          student={toCorrect}
          onClose={() => {
            setToCorrect(undefined)
            if (!classroomDetail) window.requestAnimationFrame(() => restoreAccountFocus())
          }}
          onCorrected={roster.reload}
        />
      ) : null}

      <AccountDialog
        open={!classroom.is_archived && action?.kind === 'remove'}
        facts={accountFacts}
        onCloseAutoFocus={classroomDetail ? undefined : restoreAccountFocus}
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
        facts={accountFacts}
        onCloseAutoFocus={classroomDetail ? undefined : restoreAccountFocus}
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
        <Field id="disable-reason" label={t('teacher.roster.reasonLabel')} value={reason} maxLength={500} onChange={(e) => setReason(e.target.value)} />
      </AccountDialog>

      <AccountDialog
        open={action?.kind === 'delete'}
        facts={accountFacts}
        onCloseAutoFocus={classroomDetail ? undefined : restoreAccountFocus}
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
        <Field id="delete-confirm" label={t('teacher.roster.deleteConfirmLabel', { email: action?.kind === 'delete' ? action.studentNumber : '' })} value={confirmText} autoComplete="off" onChange={(e) => setConfirmText(e.target.value)} />
      </AccountDialog>
    </div>
  )
}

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
  facts,
  onCloseAutoFocus,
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
  facts?: ReactNode
  onCloseAutoFocus?: (event: Event) => void
  children?: ReactNode
}) {
  const t = useT()
  return (
    <AlertDialog open={open} onOpenChange={onOpenChange}>
      <AlertDialogContent onCloseAutoFocus={onCloseAutoFocus}>
        <AlertDialogHeader>
          <AlertDialogTitle className={facts ? 'type-h3' : undefined}>{title}</AlertDialogTitle>
          <AlertDialogDescription className={facts ? 'type-note wrap-anywhere text-ink-soft' : undefined}>{description}</AlertDialogDescription>
        </AlertDialogHeader>
        {facts}
        {children}
        {error ? (
          <Alert variant="destructive" role="alert">
            <AlertDescription>{error}</AlertDescription>
          </Alert>
        ) : null}
        <AlertDialogFooter>
          <AlertDialogCancel className={facts ? 'min-h-11' : undefined} disabled={pending}>{t('common.cancel')}</AlertDialogCancel>
          <AlertDialogAction
            variant="destructive"
            className={facts ? 'min-h-11' : undefined}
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
