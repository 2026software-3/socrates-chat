import { useT } from '@/i18n'
import { useFetch } from '@/lib/use-fetch'

export function ClassroomProviderNote({ classroomId }: { classroomId: string }) {
  const t = useT()
  const { data } = useFetch<{ provider: { id: string; name: string } | null }>(`/api/classrooms/${encodeURIComponent(classroomId)}/ai-provider`)
  if (!data?.provider) return null
  return <p className="text-muted-foreground text-xs">{t('classroomAi.provider', { provider: data.provider.name })}</p>
}
