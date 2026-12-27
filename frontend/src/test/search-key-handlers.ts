import { http, HttpResponse } from 'msw'
import type { TeacherKey } from '@/lib/types'

const demo = () => new URLSearchParams(location.search).has('search-key-test')
const key: TeacherKey = {
  id: '00000000-0000-4000-8000-000000000001', provider: 'google_books', mask: '…1234', status: 'ok', status_at: null,
  created_at: '2026-12-01T00:00:00Z', updated_at: '2026-12-01T00:00:00Z',
}
let added = false
export const searchKeyHandlers = [
  http.get('/api/admin/system-ai', () => {
    if (!demo()) return
    return HttpResponse.json({
      source: 'host_file', routing_enabled: true, encryption_configured: true,
      setting: null, host_model: 'synthetic', off_topic_enabled: false, off_topic_model: null,
      providers: [{ id: 'openai', name: 'OpenAI', gateway: false }],
      keys: [{
        ...key, provider: 'brave_search', provider_name: 'Brave Search',
        requests_30d: 0, input_tokens_30d: 0, output_tokens_30d: 0, unreported_requests_30d: 0,
      }],
    })
  }),
  http.get('/api/teacher/ai-providers', () => {
    if (demo()) return HttpResponse.json([{ id: 'openai', name: 'OpenAI', gateway: false }])
  }),
  http.get('/api/teacher/keys', () => {
    if (demo()) return HttpResponse.json(added ? [key] : [])
  }),
  http.post('/api/teacher/keys', async ({ request }) => {
    if (!demo()) return
    const body = await request.json() as {provider: string}
    if (body.provider !== key.provider) return new HttpResponse(null, { status: 400 })
    added = true
    return HttpResponse.json(key, { status: 201 })
  }),
  http.post('/api/teacher/keys/:id/test', () => {
    if (demo()) return HttpResponse.json({result: 'connection_failed'})
  }),
]
