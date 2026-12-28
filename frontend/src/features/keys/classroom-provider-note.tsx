import { useT } from '@/i18n'
import type { AiProvider } from '@/lib/types'
import { useFetch } from '@/lib/use-fetch'

export function ClassroomProviderNote({ classroomId }: { classroomId: string }) {
  const t = useT()
  const { data } = useFetch<{ provider: AiProvider | null }>(`/api/classrooms/${encodeURIComponent(classroomId)}/ai-provider`)
  if (!data?.provider) return null
  return <p className="text-muted-foreground text-xs">{t(data.provider.gateway ? 'classroomAi.gateway' : 'classroomAi.provider', { provider: data.provider.name })}</p>
}
