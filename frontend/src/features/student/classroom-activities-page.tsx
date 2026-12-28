import { useRef, useState } from 'react'
import { useNavigate, useParams } from 'react-router'
import { useI18n } from '@/i18n'
import { api, isApiError } from '@/lib/api'
import type { Available, Conversation, Page } from '@/lib/types'
import { useFetch } from '@/lib/use-fetch'
import { ClassroomActivities } from './classroom-activities'

type Source = { activity_id: string; topic_id: string }

/** 自己是否有封存的對話屬於這個活動；查不到（含請求失敗）就當作沒有。 */
async function hasArchivedConversation(activityId: string): Promise<boolean> {
  try {
    const page = await api.get<Page<Conversation>>(
      `/api/conversations?archived=true&activity_id=${encodeURIComponent(activityId)}&limit=1`,
    )
    return page.items.length > 0
  } catch {
    return false
  }
}

export function ClassroomActivitiesPage() {
  const { classroomId } = useParams()
  return classroomId ? <ClassroomActivitiesRoute key={classroomId} classroomId={classroomId} /> : null
}

function ClassroomActivitiesRoute({ classroomId }: { classroomId: string }) {
  const { lang } = useI18n()
  const navigate = useNavigate()
  const catalog = useFetch<Available>(`/api/catalog?language=${lang}`)
  const [startingKey, setStartingKey] = useState<string>()
  const [startError, setStartError] = useState<unknown>()
  const busy = useRef(false)

  async function start(key: string, source: Source) {
    if (busy.current) return // 防止連點建立兩場對話
    busy.current = true
    setStartingKey(key)
    setStartError(undefined)
    try {
      const created = await api.post<Conversation>('/api/conversations', source)
      navigate(`/conversations/${created.id}`)
    } catch (e) {
      // 這個活動的對話被自己封存了：清單預設看不到它，直接帶去「已封存」檢視
      if (isApiError(e) && e.code === 'activity_already_started') {
        if (await hasArchivedConversation(source.activity_id)) {
          navigate('/conversations?archived=true')
          return
        }
      }
      setStartError(e)
      catalog.reload() // 來源可能剛被關閉，重新載入清單
    } finally {
      busy.current = false
      setStartingKey(undefined)
    }
  }

  return <ClassroomActivities classroomId={classroomId} catalog={catalog} startingKey={startingKey} startError={startError} onStart={start} />
}
