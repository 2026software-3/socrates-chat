import { http, HttpResponse } from 'msw'
import type { SetupWorker } from 'msw/browser'
import type { TeacherSummary, Transcript } from '@/lib/types'
import { LONG_EMAIL, LONG_NAME, ROSTER_ROOM, ROSTER_STUDENT } from './e2e-classroom-roster-data'
import { mockClassroomRoster } from './e2e-classroom-roster'
import { TRANSCRIPT_END, TRANSCRIPT_ID, TRANSCRIPT_MESSAGES, TRANSCRIPT_TITLE } from './e2e-transcript-data'

const summary: TeacherSummary = {
  conversation_id: TRANSCRIPT_ID,
  classroom_id: ROSTER_ROOM,
  activity_id: '00000000-0000-4000-8000-000000000221',
  topic_id: '00000000-0000-4000-8000-000000000231',
  activity_completed: true,
  title: TRANSCRIPT_TITLE,
  ended_at: TRANSCRIPT_END,
  student_user_id: ROSTER_STUDENT,
  student_name: LONG_NAME,
  student_email: LONG_EMAIL,
  language: 'zh-TW',
  stance: '合成主張：先了解不同情境。',
  reasons: '合成理由：規則可能被不同方式理解。',
  translation_pending: false,
}

export function mockTranscript(worker: SetupWorker, scenario: string, admin: boolean) {
  mockClassroomRoster(worker, 'roster', admin)
  const { conversation_id, classroom_id, title, language, ended_at, student_user_id, student_name } = summary
  const messages = scenario === 'alignment'
    ? ['你同意嗎？', '我同意。', '為什麼？', '我同意。\n但理由不同。\n\nhttps://example.org/' + 'reason'.repeat(35)]
    : TRANSCRIPT_MESSAGES
  const transcript: Transcript = {
    conversation_id, classroom_id, title, language, ended_at, student_user_id, student_name,
    turn_count: scenario === 'empty' ? 0 : 1,
    messages: scenario === 'empty' ? [] : messages.map((content, index) => ({
      id: `00000000-0000-4000-8000-00000000025${index}`,
      role: index % 2 ? 'student' : 'ai',
      content: admin ? 'message' : content,
      source: index === 3 ? 'speech-browser' : 'text',
      question_type: null,
      created_at: `2026-11-01T08:0${index}:00Z`,
    })),
  }
  if (scenario.startsWith('summaries')) {
    worker.use(http.get('/api/topics', () => HttpResponse.json([
      { id: summary.topic_id, title: summary.title, description: '', is_active: true, title_pending: false, pending_questions: [] },
    ])))
  }
  worker.use(
    http.get(`/api/summaries/${TRANSCRIPT_ID}/argument-tree`, () => {
      if (admin) return new HttpResponse(null, { status: 403 })
      if (scenario === 'tree-missing') return HttpResponse.json({ status: 'missing', tree: null, prompt_version: null, completed_at: null })
      return HttpResponse.json({
        status: 'ready', prompt_version: 'main-argument-tree-v3.0.0/zh-TW', completed_at: ended_at,
        tree: {
          topic_id: 'TREE', title, node_count: 2, review_status: 'unreviewed',
          root: {
            id: 'TREE-C0', kind: 'claim', label: '公平需要考量個別差異', source_round: 2,
            evidence: TRANSCRIPT_MESSAGES[3], parent: null, relation: null, origin: 'user',
            children: [{
              id: 'TREE-P1', kind: 'premise', label: '規則未必人人都能使用', source_round: 1,
              evidence: TRANSCRIPT_MESSAGES[1], parent: 'TREE-C0', relation: 'support', origin: 'user', children: [],
            }],
          },
        },
      })
    }),
    http.get('/api/summaries', ({ request }) => {
      const { searchParams } = new URL(request.url)
      const inScope = searchParams.get('classroom_id') === ROSTER_ROOM && searchParams.get('student') === ROSTER_STUDENT
      const row = admin ? { ...summary, stance: 'message', reasons: 'message' } : summary
      if (scenario.startsWith('summaries')) {
        if (scenario === 'summaries-error' && !sessionStorage.getItem('e2e-summary-retry')) {
          return HttpResponse.json({ error: { code: 'internal', request_id: 'e2e-summaries' } }, { status: 500 })
        }
        const visible = (inScope || !searchParams.has('student'))
          && (!searchParams.has('classroom_id') || searchParams.get('classroom_id') === ROSTER_ROOM)
          && (!searchParams.has('topic') || searchParams.get('topic') === row.title)
          && (!searchParams.has('q') || [row.student_name, row.student_email, row.title].some(value => value?.includes(searchParams.get('q')!)))
        const items = visible && scenario !== 'summaries-empty'
          ? [{ ...row, student_number: '41147001', claim: admin ? 'message' : '合成最終主張' }]
          : []
        return HttpResponse.json({ items, next_cursor: null })
      }
      return HttpResponse.json({ items: inScope ? [row] : [], next_cursor: null })
    }),
    http.get(`/api/summaries/${TRANSCRIPT_ID}/insights`, () => {
      if (scenario === 'insights-retry' && !sessionStorage.getItem('e2e-insights-retry')) {
        return HttpResponse.json({ error: { code: 'internal', request_id: 'e2e-insights' } }, { status: 500 })
      }
      return HttpResponse.json({
        conversation_id, status: 'ready',
        stance: admin ? 'message' : summary.stance,
        reasons: admin ? 'message' : summary.reasons,
        claim: admin ? 'message' : scenario === 'legacy' ? null : '合成最終主張：公平需要考量個別差異。',
      })
    }),
    http.get(`/api/summaries/${TRANSCRIPT_ID}/messages`, async () => {
      if (scenario === 'retry') {
        if (!sessionStorage.getItem('e2e-transcript-read')) {
          await new Promise<void>((resolve) => window.addEventListener('e2e-transcript-release', () => resolve(), { once: true }))
        }
        if (sessionStorage.getItem('e2e-transcript-read') !== 'retry') {
          return HttpResponse.json({ error: { code: 'internal', request_id: 'e2e-transcript' } }, { status: 500 })
        }
      }
      return HttpResponse.json(transcript)
    }),
  )
}
