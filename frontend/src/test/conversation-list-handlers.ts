import { http, HttpResponse } from 'msw'
import { makeConversation } from '@/features/chat/test-data'

const fixture = [
  makeConversation({ id: '00000000-0000-4000-8000-000000000041', conversation_number: 14, title: '勇氣是一種知識嗎？', stage: 2, turn_count: 8 }),
  makeConversation({ id: '00000000-0000-4000-8000-000000000042', conversation_number: 3, title: '什麼是公平？', status: 'ended', stage: 3, turn_count: 15 }),
]

const scenarioKey = 'socrates:e2e-conversation-list'
const deletedKey = 'socrates:e2e-conversation-deleted'
const archivedKey = 'socrates:e2e-conversation-archived'

export const conversationListHandlers = [
  http.get('/api/conversations', ({ request }) => {
    const scenario = sessionStorage.getItem(scenarioKey)
    if (!scenario) return
    if (scenario === 'retry') {
      return HttpResponse.json({ error: { code: 'internal', request_id: 'e2e' } }, { status: 500 })
    }
    const archivedOnly = new URL(request.url).searchParams.get('archived') === 'true'
    const items = scenario === 'empty' ? [] : fixture
      .filter((c) => c.id !== sessionStorage.getItem(deletedKey))
      .map((c) => ({ ...c, is_archived: c.id === sessionStorage.getItem(archivedKey) }))
      .filter((c) => c.is_archived === archivedOnly)
    return HttpResponse.json({ items, next_cursor: null })
  }),
  http.post('/api/conversations/:id/:action', ({ params }) => {
    if (!sessionStorage.getItem(scenarioKey) || !fixture.some((c) => c.id === params.id)) return
    if (params.action === 'archive') sessionStorage.setItem(archivedKey, String(params.id))
    else if (params.action === 'unarchive') sessionStorage.removeItem(archivedKey)
    else return
    return new HttpResponse(null, { status: 204 })
  }),
  http.delete('/api/conversations/:id', ({ params }) => {
    if (!sessionStorage.getItem(scenarioKey) || !fixture.some((c) => c.id === params.id)) return
    sessionStorage.setItem(deletedKey, String(params.id))
    return new HttpResponse(null, { status: 204 })
  }),
]
