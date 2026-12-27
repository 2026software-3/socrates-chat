import { useContext, useId, useRef, useState, type ReactNode } from 'react'
import { PageHeader } from '@/components/page'
import { Alert } from '@/components/vedute/alert'
import { Button } from '@/components/vedute/button'
import { StudentPointsContext } from '@/components/vedute/shell/shell-context'
import { PointsBalance } from '@/components/vedute/points-balance'
import { Skeleton, SkeletonRegion } from '@/components/vedute/skeleton'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/vedute/tabs'
import { TaskCard, TaskCardSkeleton, TaskProgress } from '@/components/vedute/task-card'
import { Toast, type ToastNotification } from '@/components/vedute/toast'
import { useMediaQuery } from '@/hooks/use-media-query'
import { errorText, useI18n } from '@/i18n'
import { api, isApiError } from '@/lib/api'
import { openScreens } from '@/lib/open-screens'
import { useFetch } from '@/lib/use-fetch'
import { ClaimEffect } from './claim-effect'
import { planClaimFlight, type ClaimFlight } from './claim-flight'
import { PointsHistory } from './points-history'
import { taskIcon } from './task-icon'
import { taskNameKey } from './task-name'
import { AchievementsPreview } from './task-previews'

type TaskCondition = 'conversations' | 'practices' | 'active_days' | 'topics' | 'daily_task_claims'
export type Task = { id: string; period: 'daily' | 'weekly'; condition: TaskCondition; goal: number; reward: number }
type TaskView = Task & { period_start: string; progress: number; claimed: boolean }

const periods = ['daily', 'weekly'] as const
const hasTabs = openScreens.achievements || openScreens.pointsHistory
const taskList = 'grid gap-3'
const taskGrid = 'grid grid-cols-2 gap-3 md:grid-cols-3 lg:grid-cols-5 lg:border lg:border-ink-faint lg:bg-paper lg:p-4'

function TasksSkeleton({ label }: { label: string }) {
  return (
    <SkeletonRegion loadingLabel={label} className="space-y-6">
      {periods.map((period) => (
        <div key={period} className="space-y-3">
          <div className="flex flex-col gap-3 lg:flex-row lg:items-center">
            <Skeleton className="h-7 w-24" />
            <Skeleton className="h-2 w-3/4 max-w-md" />
          </div>
          <div className={taskGrid}>
            {Array.from({ length: period === 'daily' ? 3 : 5 }, (_, index) => <TaskCardSkeleton key={index} />)}
          </div>
        </div>
      ))}
    </SkeletonRegion>
  )
}

function TasksPanel({ className, children }: { className: string; children: ReactNode }) {
  return hasTabs
    ? <TabsContent value="tasks" className={className}>{children}</TabsContent>
    : <div className={className}>{children}</div>
}

function TaskGroup({ period, tasks, busy, claimDisabled, stampedId, celebrate, onClaim }: {
  period: Task['period']
  tasks: TaskView[]
  busy: string | undefined
  claimDisabled: boolean
  stampedId: string | undefined
  celebrate: boolean
  onClaim: (task: TaskView, button: HTMLButtonElement) => void
}) {
  const { t, lang } = useI18n()
  const titleId = useId()
  const title = t(period === 'daily' ? 'tasks.dailyGroup' : 'tasks.weeklyGroup')
  const numbers = new Intl.NumberFormat(lang)
  // One or two tasks would leave most of the five-column grid empty.
  const asRows = tasks.length < 3
  // The group meter counts tasks that have reached their goal, whether or not the reward was claimed.
  const completed = tasks.filter((task) => task.progress >= task.goal).length

  return (
    <section aria-labelledby={titleId} className="space-y-3 lg:border-t lg:border-ink-faint lg:pt-3 lg:first:border-t-0 lg:first:pt-0">
      <div className="flex flex-col gap-2 lg:flex-row lg:items-center lg:gap-8">
        <h2 id={titleId} className="type-h2">{title}</h2>
        <div className="flex flex-1 items-center gap-6">
          <span className="type-note shrink-0 text-ink-soft lg:type-body-strong">{t('tasks.groupProgress')}</span>
          <TaskProgress label={t('tasks.groupProgressLabel', { period: title })} value={completed} total={tasks.length} />
        </div>
      </div>
      <div className={asRows ? taskList : taskGrid}>
        {tasks.map((task, index) => (
          <TaskCard key={task.id}
            row={asRows}
            icon={taskIcon(task.id)}
            title={t(taskNameKey(task))}
            progress={t(`tasks.progress.${task.condition}`, { current: numbers.format(Math.min(task.progress, task.goal)), goal: numbers.format(task.goal) })}
            reward={t('tasks.reward', { points: numbers.format(task.reward) })}
            state={task.claimed ? 'claimed' : task.progress < task.goal ? 'incomplete' : 'ready'}
            statusLabel={t(task.claimed ? 'tasks.claimed' : 'tasks.incomplete')}
            actionLabel={t(busy === task.id ? 'tasks.claiming' : 'tasks.claim')}
            disabled={claimDisabled}
            stamped={stampedId === task.id}
            celebrateStep={celebrate ? index : undefined}
            onClaim={(button) => onClaim(task, button)}
          />
        ))}
      </div>
    </section>
  )
}

export function TasksPage() {
  const { t, lang } = useI18n()
  const { data, loading, error, reload } = useFetch<TaskView[]>('/api/tasks')
  const balance = useContext(StudentPointsContext)
  const [busy, setBusy] = useState<string>()
  const [activeTab, setActiveTab] = useState('tasks')
  const [notification, setNotification] = useState<ToastNotification | null>(null)
  const [effect, setEffect] = useState<{ id: number; taskId: string; celebrate: boolean; flight: ClaimFlight }>()
  const still = useMediaQuery('(prefers-reduced-motion: reduce)')
  const inFlight = useRef(false)
  const nextNotificationId = useRef(0)
  const claimDisabled = busy !== undefined || loading || error !== undefined
  const numbers = new Intl.NumberFormat(lang)
  const title = t('shell.area.student.tasks')

  async function claim(task: TaskView, button: HTMLButtonElement) {
    if (inFlight.current || claimDisabled || task.claimed || task.progress < task.goal) return
    inFlight.current = true
    setBusy(task.id)
    try {
      const claimed = await api.post<TaskView>(`/api/tasks/${encodeURIComponent(task.id)}/claim`, { period_start: task.period_start })
      const daily = data?.filter((other) => other.period === 'daily') ?? []
      const dayDone = task.period === 'daily' && daily.length > 1
        && daily.every((other) => other.claimed || other.id === task.id)
      const id = ++nextNotificationId.current
      if (!still && button.isConnected) setEffect({ id, taskId: task.id, celebrate: dayDone, flight: planClaimFlight(button) })
      setNotification({
        id,
        kind: 'success',
        message: t(dayDone ? 'tasks.claimAllDaily' : 'tasks.claimSuccess', { points: numbers.format(claimed.reward) }),
      })
    } catch (err) {
      const message = errorText(t, err)
      const requestId = isApiError(err) && err.requestId
      setNotification({
        id: ++nextNotificationId.current,
        kind: 'error',
        message: requestId ? `${message} ${t('common.requestId', { id: requestId })}` : message,
      })
    } finally {
      // A lost response or conflict can also leave both resources out of date.
      reload()
      balance?.reload()
      inFlight.current = false
      setBusy(undefined)
    }
  }

  return (
    <>
      <PageHeader title={title} description={t('tasks.description')} />
      <Tabs value={activeTab} onValueChange={setActiveTab} className="max-w-5xl gap-5 md:-mx-1 lg:-mx-2 lg:-mt-3 lg:gap-3">
        <div className="flex flex-wrap items-center justify-between gap-x-3">
          {hasTabs && (
            <TabsList aria-label={title}>
              <TabsTrigger value="tasks">{t('tasks.nav')}</TabsTrigger>
              {openScreens.achievements && <TabsTrigger value="achievements">{t('tasks.achievementsTab')}</TabsTrigger>}
              {openScreens.pointsHistory && <TabsTrigger value="history">{t('tasks.historyTab')}</TabsTrigger>}
            </TabsList>
          )}
          {activeTab === 'tasks' && balance?.loading && !balance.data ? (
            <div className="md:hidden">
              <SkeletonRegion loadingLabel={t('common.loading')}><Skeleton className="h-5 w-24" /></SkeletonRegion>
            </div>
          ) : null}
          {activeTab === 'tasks' && balance?.data && !balance.error && (
            <p className="type-body-strong text-ochra md:hidden" aria-live="polite">
              <PointsBalance value={balance.data.balance} format={(points) => t('tasks.balance', { points: numbers.format(points) })} />
            </p>
          )}
        </div>
        <TasksPanel className="space-y-4">
          {balance?.error && (
            <Alert kind="error">
              <span>{t('tasks.balanceError')}</span>
              <Button variant="link" onClick={balance.reload} disabled={balance.loading}>{t('common.retry')}</Button>
            </Alert>
          )}
          {loading && !data && <TasksSkeleton label={t('common.loading')} />}
          {error && (
            <Alert kind="error">
              <span>{errorText(t, error)}</span>
              {error.requestId && <span>{t('common.requestId', { id: error.requestId })}</span>}
              <Button variant="link" onClick={reload} disabled={loading}>{t('common.retry')}</Button>
            </Alert>
          )}
          {!error && data?.length === 0 && (
            <p className="type-body border-y border-ink-faint py-6 text-center text-ink-soft">{t('tasks.empty')}</p>
          )}
          {periods.map((period) => {
            const tasks = data?.filter((task) => task.period === period) ?? []
            return tasks.length > 0 && (
              <TaskGroup key={period} period={period} tasks={tasks} busy={busy} claimDisabled={claimDisabled}
                stampedId={effect?.taskId} celebrate={period === 'daily' && effect?.celebrate === true}
                onClaim={(task, button) => void claim(task, button)} />
            )
          })}
        </TasksPanel>
        {openScreens.achievements && <TabsContent value="achievements"><AchievementsPreview /></TabsContent>}
        {openScreens.pointsHistory && <TabsContent value="history"><PointsHistory balance={balance} /></TabsContent>}
      </Tabs>
      {effect && <ClaimEffect key={effect.id} flight={effect.flight} celebrate={effect.celebrate} onDone={() => setEffect(undefined)} />}
      <Toast notification={notification} dismissLabel={t('tasks.dismissToast')} onDismiss={(id) => {
        setNotification((current) => current?.id === id ? null : current)
      }} />
    </>
  )
}
