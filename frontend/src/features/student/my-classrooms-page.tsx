import { ArrowRight, BookOpen, CalendarClock, ListChecks, RotateCw } from 'lucide-react'
import { Link } from 'react-router'
import { PageHeader } from '@/components/page'
import { Alert } from '@/components/vedute/alert'
import { Button } from '@/components/vedute/button'
import { Meta } from '@/components/vedute/meta'
import { PlateCard, PlateCardSkeleton } from '@/components/vedute/plate-card'
import { errorText, useI18n, useT } from '@/i18n'
import { formatDate } from '@/lib/format'
import type { Available, StudentActivity } from '@/lib/types'
import { useFetch } from '@/lib/use-fetch'

type Classroom = {
  id: string
  name: string
  count: number
  deadline: string | null
}

function groupClassrooms(activities: StudentActivity[], lang: string) {
  const classrooms = new Map<string, Classroom>()
  for (const { classroom_id: id, classroom_name: name, closes_at: deadline } of activities) {
    const classroom = classrooms.get(id) ?? { id, name, count: 0, deadline: null }
    classroom.count += 1
    // Catalog 已依開放時間過濾；無截止或無法解析的日期不參與比較。
    if (deadline && !Number.isNaN(Date.parse(deadline))
      && (!classroom.deadline || Date.parse(deadline) < Date.parse(classroom.deadline))) {
      classroom.deadline = deadline
    }
    classrooms.set(id, classroom)
  }
  return [...classrooms.values()].sort((a, b) => a.name.localeCompare(b.name, lang) || a.id.localeCompare(b.id))
}

const cardGrid = 'grid max-w-240 grid-cols-1 gap-4 md:grid-cols-2 lg:grid-cols-3'

export function MyClassroomsPage() {
  const t = useT()
  const { lang } = useI18n()
  const { data, loading, error, reload } = useFetch<Available>(`/api/catalog?language=${lang}`)
  const classrooms = groupClassrooms(data?.activities ?? [], lang)
  const scope = t('student.classrooms.scope')

  return (
    <div className="flex flex-col gap-4">
      <PageHeader title={t('shell.area.student.classrooms')} description={scope} />
      <p className="type-body text-ink-soft md:hidden">{scope}</p>
      {error && (
        <Alert kind="error">
          <h2 className="type-h3">{t('student.classrooms.loadError')}</h2>
          <p>{errorText(t, error)}</p>
          {error.requestId && <p className="type-note">{t('common.requestId', { id: error.requestId })}</p>}
          <Button variant="quiet" onClick={reload}><RotateCw aria-hidden /> {t('common.retry')}</Button>
        </Alert>
      )}
      {loading && !data && (
        <div role="status" className={cardGrid}>
          <span className="sr-only">{t('common.loading')}</span>
          {Array.from({ length: 3 }, (_, index) => <PlateCardSkeleton key={index} metaCount={2} />)}
        </div>
      )}
      {data && classrooms.length === 0 && (
        <div className="flex max-w-240 flex-col items-start gap-3 border border-ink-faint bg-paper p-6 text-ink">
          <BookOpen className="size-5" aria-hidden />
          <h2 className="type-h3">{t('student.classrooms.empty')}</h2>
          {/* 題庫也是空的就沒有地方可以帶去，不標指引目標 */}
          <Button asChild data-guide={!error && data.topics.length > 0 ? 'practice-link' : undefined}>
            <Link to="/practice">{t('student.classrooms.goToPractice')} <ArrowRight aria-hidden /></Link>
          </Button>
        </div>
      )}
      {classrooms.length > 0 && (
        <ul role="list" aria-label={t('student.classrooms.available')} className={cardGrid}>
          {classrooms.map((classroom, index) => (
            <li key={classroom.id} data-guide={error ? undefined : 'classroom'} className="min-w-0">
              <PlateCard
                numeral={index + 1}
                title={<h2 className="wrap-anywhere">{classroom.name}</h2>}
                meta={
                  <>
                    <Meta variant="bibliographic" icon={ListChecks} value={t('student.classrooms.count', { count: classroom.count })} />
                    {classroom.deadline && (
                      <Meta
                        icon={CalendarClock}
                        label={t('student.classrooms.deadline')}
                        value={<time dateTime={classroom.deadline}>{formatDate(classroom.deadline, lang)}</time>}
                      />
                    )}
                  </>
                }
                action={
                  <Button asChild>
                    <Link to={`/classrooms/${encodeURIComponent(classroom.id)}/activities`} aria-label={t('student.classrooms.openNamed', { name: classroom.name })}>
                      {t('student.classrooms.open')} <ArrowRight aria-hidden />
                    </Link>
                  </Button>
                }
              />
            </li>
          ))}
        </ul>
      )}
    </div>
  )
}
