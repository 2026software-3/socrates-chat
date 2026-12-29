import { http, HttpResponse } from 'msw'
import { makeConversation, makeDetail } from '@/features/chat/test-data'
import type { StudentCatalogTopic } from '@/lib/types'

const scenarioKey = 'socrates:e2e-practice'
const topicKey = 'socrates:e2e-practice-topic'
const topics: StudentCatalogTopic[] = [
  { id: 'practice-courage', title: '勇氣是一種知識嗎？', guiding_questions: ['勇氣能透過學習取得嗎？'], book_count: 2, practice_count: 1 },
  { id: 'practice-choice', title: '自由意志與選擇責任：當身邊的人做出相同選擇時，我們如何判斷自己是否真正能自由決定？', title_pending: true },
  { id: 'practice-fairness', title: '公平需要每個人得到相同的結果嗎？' },
].map((topic) => ({ description: '', is_active: true, title_pending: false, pending_questions: [], book_count: 0, practice_count: 0, ...topic }))
const practiceId = 'e2e-practice-conversation'

export const practiceHandlers = [
  http.get('/api/catalog', () => {
    const scenario = sessionStorage.getItem(scenarioKey)
    if (!scenario || !location.pathname.startsWith('/practice')) return
    if (scenario === 'error') {
      return HttpResponse.json({ error: { code: 'internal', request_id: 'e2e-practice' } }, { status: 500 })
    }
    return HttpResponse.json({ activities: [], topics: scenario === 'empty' ? [] : topics })
  }),
  http.post('/api/conversations', async ({ request }) => {
    if (!sessionStorage.getItem(scenarioKey) || !location.pathname.startsWith('/practice')) return
    const source = await request.json() as { topic_id?: string; activity_id?: string }
    const topic = topics.find((item) => item.id === source.topic_id)
    if (!topic || source.activity_id !== undefined) {
      return HttpResponse.json({ error: { code: 'invalid_conversation_source', request_id: 'e2e-practice' } }, { status: 400 })
    }
    sessionStorage.setItem(topicKey, topic.id)
    return HttpResponse.json(makeConversation({ id: practiceId, topic_id: topic.id, title: topic.title }), { status: 201 })
  }),
  http.get(`/api/conversations/${practiceId}`, () => {
    const topic = topics.find((item) => item.id === sessionStorage.getItem(topicKey))
    if (!topic) return
    return HttpResponse.json(makeDetail({ id: practiceId, topic_id: topic.id, title: topic.title }, []))
  }),
]
