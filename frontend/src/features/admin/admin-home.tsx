import { useState } from 'react'
import { Link } from 'react-router'
import {
  Activity,
  ArrowRight,
  BookMarked,
  BookOpen,
  GraduationCap,
  School,
  SlidersHorizontal,
  type LucideIcon,
} from 'lucide-react'
import { PageHeader } from '@/components/page'
import { Alert } from '@/components/vedute/alert'
import { Button } from '@/components/vedute/button'
import { Meta } from '@/components/vedute/meta'
import { Skeleton, SkeletonRegion } from '@/components/vedute/skeleton'
import { AdminCard } from '@/features/admin/admin-ui'
import type { Period, SystemStatus } from '@/features/admin/diagnostics-model'
import { SystemOverview } from '@/features/admin/system-overview'
import { useT, type MessageKey } from '@/i18n'
import type { Classroom, EmailList, Topic } from '@/lib/types'
import { useFetch } from '@/lib/use-fetch'

type BookWorkSummary = {
  id: string
}

type SystemAiSummary = {
  keys?: unknown[]
}

type OpsCardProps = {
  icon: LucideIcon
  numeral: string
  to: string
  title: MessageKey
  desc: MessageKey
  metric: string
  count: number | undefined
  loading: boolean
}

function OpsCard({ icon: Icon, numeral, to, title, desc, metric, count, loading }: OpsCardProps) {
  const t = useT()
  return (
    <AdminCard className="flex h-full flex-col justify-between p-5">
      <div className="space-y-3">
        <div className="flex items-center justify-between gap-2">
          <div className="flex min-w-0 items-center gap-2.5">
            <span className="inline-flex size-9 shrink-0 items-center justify-center border border-ink-faint bg-paper text-ink">
              <Icon className="size-4" strokeWidth={1.5} aria-hidden="true" />
            </span>
            <span className="type-body-strong text-ink">{t(title)}</span>
          </div>
          <span aria-hidden="true" className="type-greek-label shrink-0 text-ink-soft">
            {numeral}
          </span>
        </div>
        <p className="type-note text-ink-soft">{t(desc)}</p>
        <div className="pt-0.5">
          {loading ? (
            <SkeletonRegion loadingLabel={t('common.loading')}>
              <Skeleton className="h-5 w-24" />
            </SkeletonRegion>
          ) : (
            <Meta
              variant="bibliographic"
              icon={Icon}
              label={metric}
              value={<span className="type-body-strong tabular-nums text-ink">{count === undefined ? '–' : String(count)}</span>}
            />
          )}
        </div>
      </div>
      <div className="mt-4 border-t border-ink-faint pt-3">
        <Button asChild variant="quiet" className="w-full justify-between">
          <Link to={to} aria-label={t('admin.home.goTo', { title: t(title) })}>
            <span>{t('admin.home.go')}</span>
            <ArrowRight className="size-4" strokeWidth={1.5} aria-hidden="true" />
          </Link>
        </Button>
      </div>
    </AdminCard>
  )
}

export function AdminHome() {
  const t = useT()
  const [period, setPeriod] = useState<Period>('24h')
  const status = useFetch<SystemStatus>(`/api/admin/status?period=${period}`)
  const classrooms = useFetch<Classroom[]>('/api/classrooms')
  const teachers = useFetch<EmailList>('/api/admin/teachers')
  const books = useFetch<BookWorkSummary[]>('/api/book-works')
  const topics = useFetch<Topic[]>('/api/topics')
  const systemAi = useFetch<SystemAiSummary>('/api/admin/system-ai')

  const cards: OpsCardProps[] = [
    {
      icon: School,
      numeral: 'Β',
      to: '/admin/classrooms',
      title: 'admin.home.classrooms',
      desc: 'admin.home.classroomsDesc',
      metric: t('admin.home.classroomsMetric'),
      count: classrooms.data?.length,
      loading: classrooms.loading && classrooms.data === undefined && classrooms.error === undefined,
    },
    {
      icon: GraduationCap,
      numeral: 'Γ',
      to: '/admin/teachers',
      title: 'admin.home.teachers',
      desc: 'admin.home.teachersDesc',
      metric: t('admin.home.teachersMetric'),
      count: teachers.data?.emails.length,
      loading: teachers.loading && teachers.data === undefined && teachers.error === undefined,
    },
    {
      icon: BookOpen,
      numeral: 'Δ',
      to: '/admin/books',
      title: 'admin.home.books',
      desc: 'admin.home.booksDesc',
      metric: t('admin.home.booksMetric'),
      count: books.data?.length,
      loading: books.loading && books.data === undefined && books.error === undefined,
    },
    {
      icon: BookMarked,
      numeral: 'Ε',
      to: '/admin/topics',
      title: 'admin.home.topics',
      desc: 'admin.home.topicsDesc',
      metric: t('admin.home.topicsMetric'),
      count: topics.data?.filter((x) => x.is_active).length,
      loading: topics.loading && topics.data === undefined && topics.error === undefined,
    },
    {
      icon: SlidersHorizontal,
      numeral: 'ΣΤ',
      to: '/admin/system-ai',
      title: 'admin.home.settings',
      desc: 'admin.home.settingsDesc',
      metric: t('admin.home.settingsMetric'),
      count: systemAi.data?.keys?.length,
      loading: systemAi.loading && systemAi.data === undefined && systemAi.error === undefined,
    },
    {
      icon: Activity,
      numeral: 'Ζ',
      to: '/admin/diagnostics',
      title: 'admin.home.logs',
      desc: 'admin.home.logsDesc',
      metric: t('admin.home.logsMetric', { period: t(`admin.overview.period.${period}`) }),
      count: status.data?.statistics?.ai_failures,
      loading: status.loading && status.data === undefined && status.error === undefined,
    },
  ]

  return (
    <div className="space-y-8">
      <PageHeader title={t('admin.home.title')} description={t('admin.home.tagline')} />
      <SystemOverview shared={{ period, setPeriod, status }} />
      <section aria-label={t('admin.home.areasHeading')}>
        <div className="grid auto-rows-fr gap-4 sm:grid-cols-2 lg:grid-cols-3">
          {cards.map((item) => (
            <OpsCard key={item.numeral} {...item} />
          ))}
        </div>
      </section>
      <Alert kind="info">{t('admin.home.note')}</Alert>
    </div>
  )
}
