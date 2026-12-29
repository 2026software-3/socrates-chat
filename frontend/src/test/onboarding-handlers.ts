import { http, HttpResponse } from 'msw'
import { makeConversation, makeDetail } from '@/features/chat/test-data'
import { isLang } from '@/i18n/define'
import type { Available, Me, StudentActivity, StudentCatalogTopic } from '@/lib/types'

/** e2e 用：設了這個 sessionStorage 鍵，合成學生才是「首次使用」；沒設時一律當作已有對話，不觸發指引。 */
const SCENARIO = 'socrates:e2e-onboarding'
const STARTED = 'socrates:e2e-onboarding-started'
const LANGUAGE = 'socrates:e2e-onboarding-language'
const CONVERSATION_ID = 'e2e-onboarding-conversation'

function topic(id: string, title: string): StudentCatalogTopic {
  return {
    id, title, description: '', is_active: true, title_pending: false, pending_questions: [], book_count: 0, practice_count: 0,
    guiding_questions: ['你最近一次說謊是什麼時候？那時候你為什麼覺得可以那樣說？'],
  }
}

const TOPICS = [
  topic('guide-lying', '說謊有時候是對的嗎？'),
  topic('guide-courage', '勇氣是一種知識嗎？'),
  topic('guide-fairness', '公平需要每個人得到相同的結果嗎？'),
]

function activity(id: string, room: [string, string], source: StudentCatalogTopic, over: Partial<StudentActivity> = {}): StudentActivity {
  return {
    id, classroom_id: room[0], classroom_name: room[1], title: source.title, title_pending: false,
    description: '從一次善意的謊言出發，想想誠實是不是永遠最重要。', description_pending: false,
    topic_ids: [source.id], opens_at: null, closes_at: '2026-11-06T00:00:00Z', status: 'published', is_archived: false,
    created_at: '2026-09-01T00:00:00Z', completed: false,
    topics: [{ topic_id: source.id, title: source.title, title_pending: false, conversation_id: null, conversation_status: null, summary_ready: false }],
    ...over,
  }
}

const ROOM_A: [string, string] = ['guide-room-a', '哲學入門 A 班']
const ROOM_B: [string, string] = ['guide-room-b', '哲學入門 B 班']

function catalog(scenario: string): Available {
  if (scenario === 'bare') return { activities: [], topics: [] }
  if (scenario === 'no-classroom') return { activities: [], topics: TOPICS }
  if (scenario === 'closed') {
    return { topics: TOPICS, activities: [activity('guide-upcoming', ROOM_A, TOPICS[0]!, { opens_at: '2026-11-15T00:00:00Z', closes_at: null })] }
  }
  return {
    topics: TOPICS,
    activities: [
      activity('guide-a1', ROOM_A, TOPICS[0]!),
      activity('guide-a2', ROOM_A, TOPICS[2]!, { closes_at: '2026-11-13T00:00:00Z' }),
      activity('guide-b1', ROOM_B, TOPICS[1]!, { closes_at: null }),
    ],
  }
}

/** 條件不符就當作沒有命中。命中卻不回應的 handler 會被 MSW 放行到真的網路，不會報「未處理的請求」。 */
const matches = (method: string, pathname: string, when: (query: URLSearchParams) => boolean) => ({ request }: { request: Request }) => {
  const url = new URL(request.url)
  return request.method === method && url.pathname === pathname && when(url.searchParams)
}
const inScenario = () => sessionStorage.getItem(SCENARIO) !== null
const startedTopic = () => TOPICS.find((item) => item.id === sessionStorage.getItem(STARTED))

export const onboardingHandlers = [
  http.get(matches('GET', '/api/me', () => isLang(sessionStorage.getItem(LANGUAGE))), () => {
    const language = sessionStorage.getItem(LANGUAGE)
    return HttpResponse.json({
      id: '00000000-0000-4000-8000-000000000001', email: 'student@example.com', display_name: '合成學生', language: isLang(language) ? language : 'zh-TW',
      is_admin: false, must_change_password: false, can_change_password: true,
      roles: { student: true, teacher: false, admin: false }, classrooms: [],
    } satisfies Me)
  }),
  http.get(matches('GET', '/api/conversations', (query) => query.get('limit') === '1' && !query.has('activity_id')), () => {
    const first = inScenario() && sessionStorage.getItem(STARTED) === null
    return HttpResponse.json({ items: first ? [] : [makeConversation()], next_cursor: null })
  }),
  http.get(matches('GET', '/api/catalog', inScenario), () => {
    const scenario = sessionStorage.getItem(SCENARIO) ?? ''
    if (scenario === 'error') return HttpResponse.json({ error: { code: 'internal', request_id: 'e2e' } }, { status: 500 })
    return HttpResponse.json(catalog(scenario))
  }),
  http.post(matches('POST', '/api/conversations', inScenario), async ({ request }) => {
    const source = await request.json() as { topic_id?: string }
    sessionStorage.setItem(STARTED, source.topic_id ?? '')
    const found = TOPICS.find((item) => item.id === source.topic_id)
    return HttpResponse.json(makeConversation({ id: CONVERSATION_ID, topic_id: found?.id, title: found?.title, turn_count: 0 }), { status: 201 })
  }),
  http.get(matches('GET', `/api/conversations/${CONVERSATION_ID}`, () => startedTopic() !== undefined), () => {
    const found = startedTopic()
    return HttpResponse.json(makeDetail({
      id: CONVERSATION_ID, topic_id: found?.id, title: found?.title, turn_count: 0, guiding_questions: found?.guiding_questions,
    }, []))
  }),
]
