import { useRef, useState } from 'react'
import { useNavigate } from 'react-router'
import { api } from '@/lib/api'
import type { Conversation } from '@/lib/types'

export function useTopicStart(onFailure?: () => void) {
  const navigate = useNavigate()
  const busy = useRef(false)
  const [startingId, setStartingId] = useState<string>()
  const [error, setError] = useState<unknown>()

  async function start(topicId: string, activityId?: string | null) {
    if (busy.current) return
    busy.current = true
    setStartingId(topicId)
    setError(undefined)
    try {
      const source = activityId ? { activity_id: activityId, topic_id: topicId } : { topic_id: topicId }
      const created = await api.post<Conversation>('/api/conversations', source)
      navigate(`/conversations/${created.id}`)
    } catch (failure) {
      busy.current = false
      setStartingId(undefined)
      setError(failure)
      onFailure?.()
    }
  }

  return { startingId, error, start }
}
