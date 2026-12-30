import { mockStudentAccounts } from '@/test/e2e-student-accounts'
import { ACCOUNTS_SCENARIO } from '@/test/e2e-student-accounts-data'
import { DISTRIBUTION_SCENARIO } from '@/test/e2e-classroom-distribution-data'
import { mockClassroomDistribution } from '@/test/e2e-classroom-distribution'
import { mockClassroomActivities } from '@/test/e2e-classroom-activities'
import { http, HttpResponse, type RequestHandler } from 'msw'
import { setupWorker } from 'msw/browser'
import { E2E_ACCOUNT_BLOCK_KEY, E2E_ACCOUNTS, E2E_EMAIL_WITHOUT_DISPLAY_NAME_KEY, E2E_PASSWORD, E2E_SESSION_KEY, E2E_TEMP_PASSWORD_KEY, type E2eAccountBlock, type E2eRole } from '@/test/e2e-accounts'
import { mockClassrooms } from '@/test/e2e-classrooms'
import { mockClassroomRoster } from '@/test/e2e-classroom-roster'
import { TRANSCRIPT_SCENARIO } from '@/test/e2e-transcript-data'
import { mockTopicBank } from '@/test/e2e-topic-bank'
import { TOPIC_BANK_SCENARIO } from '@/test/e2e-topic-bank-data'
import { mockTranscript } from '@/test/e2e-transcript'
import { defaultHandlers } from '@/test/handlers'
import { recommendationReady } from '@/test/recommendations-data'
import { makeConversation, makeDetail, makeRadar } from '@/features/chat/test-data'
import type { Available, ClassroomListItem, Me, Roles, StudentActivity, TopicProgress } from '@/lib/types'

const ROLES: Record<E2eRole, Roles> = {
  student: { student: true, teacher: false, admin: false },
  teacher: { student: false, teacher: true, admin: false },
  admin: { student: false, teacher: false, admin: true },
}

const NAMES: Record<E2eRole, string> = { student: '合成學生', teacher: '合成教師', admin: '合成管理者' }

function currentRole(): E2eRole | null {
  const v = localStorage.getItem(E2E_SESSION_KEY)
  return v === 'student' || v === 'teacher' || v === 'admin' ? v : null
}

const NO_ROLES: Roles = { student: false, teacher: false, admin: false }

const accountBlock = () => localStorage.getItem(E2E_ACCOUNT_BLOCK_KEY) as E2eAccountBlock | null

function me(role: E2eRole): Me {
  const pending = accountBlock() === 'pending'
  const emailWithoutDisplayName = sessionStorage.getItem(E2E_EMAIL_WITHOUT_DISPLAY_NAME_KEY)
  const previewLocale = role === 'teacher' && (location.pathname === '/teacher/summaries' ||
    (location.pathname.startsWith('/teacher/classrooms/') && (location.pathname.includes('/conversations/') ||
      sessionStorage.getItem(TRANSCRIPT_SCENARIO)?.startsWith('summaries'))))
    ? sessionStorage.getItem('e2e-transcript-locale')
    : role === 'admin' ? sessionStorage.getItem('e2e-admin-overview-locale') : /^\/conversations\/(?:dialogue|explore)-(en|es)$/.exec(location.pathname)?.[1]
  return {
    id: `00000000-0000-4000-8000-00000000000${role === 'student' ? 1 : role === 'teacher' ? 2 : 3}`,
    email: emailWithoutDisplayName ?? E2E_ACCOUNTS[role],
    student_number: role === 'student' ? '12345678A' : null,
    display_name: emailWithoutDisplayName === null ? NAMES[role] : null,
    language: previewLocale === 'en' || previewLocale === 'es' ? previewLocale : 'zh-TW',
    is_admin: role === 'admin',
    must_change_password: localStorage.getItem(E2E_TEMP_PASSWORD_KEY) !== null,
    can_change_password: true,
    roles: pending ? NO_ROLES : ROLES[role],
    classrooms: role === 'student' && !pending ? [{ id: 'room-a', name: '合成 A 班', is_archived: false }] : [],
  }
}

const apiError = (status: number, code: string) => HttpResponse.json({ error: { code, request_id: 'e2e' } }, { status })

const E2E_FAIL_ONCE_KEY = 'socrates:e2e-fail-once'
const E2E_TRACEPARENT = '00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01'
const E2E_TRACE_ID = '4bf92f3577b34da6a3ce929d0e0e4736'

function consumeFailOnce(pathname: string) {
  if (localStorage.getItem(E2E_FAIL_ONCE_KEY) !== pathname) return null
  localStorage.removeItem(E2E_FAIL_ONCE_KEY)
  return HttpResponse.json(
    { error: { code: 'internal', request_id: 'e2e-err-id' } },
    { status: 500, headers: { 'x-request-id': 'e2e-err-id', traceparent: E2E_TRACEPARENT } },
  )
}

const CREATED = '2026-09-01T00:00:00Z'

const CLASSROOMS: ClassroomListItem[] = [
  { id: 'room-a', name: '合成 A 班', year_label: '115', description: '週二上午', is_archived: false, created_at: CREATED, updated_at: CREATED, ai_model_missing: false, student_count: 32, active_activity_count: 1, next_closes_at: null },
]

const CATALOG: Available & { activities: [StudentActivity & { topics: [TopicProgress, TopicProgress] }] } = {
  activities: [
    {
      id: 'act-1',
      title: '什麼是正義？',
      description: '從城邦的例子出發，討論正義是否只是強者的利益。',
      topic_ids: ['topic-justice', 'topic-courage'],
      opens_at: null,
      closes_at: null,
      classroom_id: 'room-a',
      publisher_name: '蘇格拉底教師',
      classroom_name: '合成 A 班',
      status: 'published',
      is_archived: false,
      created_at: CREATED,
      completed: false,
      title_pending: false,
      description_pending: false,
      topics: [
        { topic_id: 'topic-justice', title: '正義是強者的利益嗎？', title_pending: false, conversation_id: null, conversation_status: null, summary_ready: false },
        { topic_id: 'topic-courage', title: '勇氣是一種知識嗎？', title_pending: false, conversation_id: null, conversation_status: null, summary_ready: false },
      ],
    },
  ],
  topics: [
    {
      id: 'topic-justice',
      title: '正義是強者的利益嗎？',
      description: '從《理想國》第一卷色拉敘馬霍斯的論點出發，探討正義的本質。',
      guiding_questions: ['如果統治者制定對自己有利的法律，服從這些法律就是正義嗎？', '強者有沒有可能看錯自己的真正利益？'],
      is_active: true,
      title_pending: false,
      pending_questions: [],
      book_count: 0,
      practice_count: 0,
    },
    { id: 'topic-virtue', title: '美德可以教嗎？', description: '美諾篇的老問題：美德能不能像算術一樣被教會。', is_active: true, title_pending: false, pending_questions: [], book_count: 0, practice_count: 0 },
  ],
}

function classroomActivityDate(days: number) {
  const midnight = Date.parse(`${new Date().toISOString().slice(0, 10)}T00:00:00Z`)
  return new Date(midnight + days * 86_400_000).toISOString()
}

const S02_SCENARIO = 'socrates:e2e-classroom-activities'
const S02_STARTED = 'socrates:e2e-classroom-conversation-started'
const S02_NEXT_TITLE = '公平與選擇：資源有限時，我們應當如何在不同需要之間做出合理的取捨？'
const S02_CONVERSATION = { id: 'e2e-classroom-conversation', activity_id: 'next-activity', topic_id: 'topic-courage',
  title: S02_NEXT_TITLE, activity_title: S02_NEXT_TITLE, classroom_name: '合成 A 班', turn_count: 0 }

const e2eHandlers = [
  http.get('/api/me', () => {
    const block = accountBlock()
    if (block === 'maintenance') return apiError(503, 'maintenance')
    const role = currentRole()
    if (!role) return apiError(401, 'unauthorized')
    if (block === 'disabled') return apiError(403, 'account_disabled')
    return consumeFailOnce('/api/me') ?? HttpResponse.json(me(role))
  }),
  http.get('/api/announcements', () => {
    const maintenance = accountBlock() === 'maintenance'
    return HttpResponse.json({
      maintenance,
      announcements: maintenance ? [{ id: 'e2e-downtime', kind: 'downtime', text: '合成公告：預計上午 10 點恢復。' }] : [],
    })
  }),
  // 個人檔案就地編輯顯示名稱：回傳改名後的帳號，不寫回（重新整理後恢復原名）。
  http.patch('/api/me', async ({ request }) => {
    const role = currentRole()
    if (!role) return apiError(401, 'unauthorized')
    const body = (await request.json()) as { display_name?: string | null; language?: Me['language'] }
    return HttpResponse.json({ ...me(role), display_name: body.display_name ?? me(role).display_name, language: body.language ?? me(role).language })
  }),
  http.post('/api/auth/login', async ({ request }) => {
    const body = (await request.json()) as { account?: string; password?: string }
    const role = (Object.keys(E2E_ACCOUNTS) as E2eRole[]).find((r) => E2E_ACCOUNTS[r] === body.account)
    if (!role || body.password !== E2E_PASSWORD) return apiError(401, 'invalid_credentials')
    localStorage.setItem(E2E_SESSION_KEY, role)
    return HttpResponse.json({ must_change_password: false })
  }),
  http.post('/api/auth/change-password', async ({ request }) => {
    const body = (await request.json()) as { current_password: string; new_password: string }
    if (body.current_password !== (localStorage.getItem(E2E_TEMP_PASSWORD_KEY) ?? E2E_PASSWORD)) return apiError(400, 'invalid_current_password')
    if (body.new_password === body.current_password) return apiError(400, 'password_unchanged')
    localStorage.removeItem(E2E_TEMP_PASSWORD_KEY)
    return new HttpResponse(null, { status: 204 })
  }),
  http.post('/api/auth/logout', () => {
    const failure = consumeFailOnce('/api/auth/logout')
    if (failure) return failure
    localStorage.removeItem(E2E_SESSION_KEY)
    return new HttpResponse(null, { status: 204 })
  }),
  http.get('/api/catalog', () => {
    const activityView = sessionStorage.getItem(S02_SCENARIO)
    const fromClassroom = location.pathname.startsWith('/classrooms/')
      || (location.pathname.startsWith('/topics/') && new URLSearchParams(location.search).has('activity'))
    if (activityView && fromClassroom) {
      if (activityView === 'error') return apiError(500, 'internal')
      if (activityView === 'empty') return HttpResponse.json({ ...CATALOG, activities: [] })
      const activity = CATALOG.activities[0]
      const topic = activity.topics[0]
      const nextTopic = { ...activity.topics[1], title: S02_NEXT_TITLE }
      if (sessionStorage.getItem(S02_STARTED)) {
        nextTopic.conversation_id = S02_CONVERSATION.id
        nextTopic.conversation_status = 'active'
      }
      return HttpResponse.json({
        ...CATALOG,
        topics: [...CATALOG.topics,
          { id: nextTopic.topic_id, title: nextTopic.title, description: '', is_active: true, title_pending: false, pending_questions: [], guiding_questions: [], book_count: 0, practice_count: 0 },
        ],
        activities: [
          { ...activity, closes_at: classroomActivityDate(13), topic_ids: [topic.topic_id],
            topics: [{ ...topic, conversation_id: 'e2e-conv-1', conversation_status: 'active' }] },
          { ...activity, id: S02_CONVERSATION.activity_id, title: S02_NEXT_TITLE,
            closes_at: classroomActivityDate(4), topic_ids: [nextTopic.topic_id], topics: [nextTopic] },
          { ...activity, id: 'future-activity', title: '自由的界線', opens_at: classroomActivityDate(29),
            description: '', topic_ids: [topic.topic_id], topics: [topic] },
          { ...activity, id: 'ended-activity', title: '已截止的合成活動', status: 'closed',
            description: '', topic_ids: [topic.topic_id], topics: [topic] },
        ],
      })
    }
    const scenario = sessionStorage.getItem('socrates:e2e-my-classrooms')
    if (scenario === 'error') return apiError(500, 'internal')
    if (scenario === 'empty') return HttpResponse.json({ ...CATALOG, activities: [] })
    if (scenario !== 'list') return HttpResponse.json(CATALOG)
    const activity = CATALOG.activities[0]
    return HttpResponse.json({
      ...CATALOG,
      activities: [
        { ...activity, closes_at: '2026-11-20T00:00:00Z' },
        {
          ...activity, id: 'act-2', title: '合成活動：知識如何形成？', closes_at: '2026-11-15T00:00:00Z',
          topic_ids: ['topic-knowledge'],
          topics: [{ ...activity.topics[0], topic_id: 'topic-knowledge', title: '什麼算是知識？' }],
        },
        { ...activity, id: 'act-3', title: '合成活動：自由是什麼？', classroom_id: 'room-b',
          classroom_name: '合成 B 班：哲學入門與跨領域思辨討論、閱讀及寫作長名稱測試教室' },
        { ...activity, id: 'act-4', title: '合成活動：公平如何判斷？', classroom_id: 'room-c', classroom_name: '合成 C 班' },
      ],
    })
  }),
  // 封面來自外部網站：一律回 404，截圖固定顯示預設書封，也不連外網
  http.get('https://covers.openlibrary.org/*', () => new HttpResponse(null, { status: 404 })),
  http.get('/api/catalog/activities/:id/topics/:topicId/books', ({ params }) => {
    if (params.id === 'act-1' && params.topicId === 'topic-justice') {
      return HttpResponse.json([
        {
          id: 'book-republic',
          title: '理想國',
          authors: '柏拉圖',
          isbn: '9789570841527',
          source_url: 'https://example.test/republic',
          description: '探討正義與城邦制度的經典對話錄。',
          recommendation_note: '建議先讀第一卷角色對正義的辯論。',
          created_at: CREATED,
        },
      ])
    }
    return HttpResponse.json([])
  }),
  http.get('/api/points', () => HttpResponse.json({ balance: 128 })),
  http.get('/api/tasks', () => HttpResponse.json([])),
  http.get('/api/ai-jobs/active', () => {
    const jobs = sessionStorage.getItem('e2e-ai-jobs')
    if (jobs) return HttpResponse.json({ jobs: JSON.parse(jobs) as unknown })
  }),
  http.get('/api/conversations', () => {
    const items = sessionStorage.getItem(S02_SCENARIO) === 'list' && location.pathname.startsWith('/classrooms/')
      ? [makeConversation({ id: 'e2e-conv-1', activity_id: 'act-1', topic_id: 'topic-justice' })] : []
    if (items.length && sessionStorage.getItem(S02_STARTED)) items.unshift(makeConversation(S02_CONVERSATION))
    return HttpResponse.json({ items, next_cursor: null })
  }),
  http.post('/api/conversations', async ({ request }) => {
    if (sessionStorage.getItem(S02_SCENARIO) !== 'list' || !location.pathname.startsWith('/classrooms/')) return
    const source = await request.json() as { activity_id?: string; topic_id?: string }
    if (source.activity_id !== S02_CONVERSATION.activity_id || source.topic_id !== S02_CONVERSATION.topic_id) {
      return apiError(400, 'invalid_conversation_source')
    }
    if (sessionStorage.getItem(S02_STARTED)) return apiError(409, 'activity_already_started')
    sessionStorage.setItem(S02_STARTED, 'true')
    return HttpResponse.json(makeConversation(S02_CONVERSATION), { status: 201 })
  }),
  http.get(`/api/conversations/${S02_CONVERSATION.id}`, () => sessionStorage.getItem(S02_STARTED)
    ? HttpResponse.json(makeDetail(S02_CONVERSATION, [])) : apiError(404, 'not_found')),
  http.get('/api/conversations/e2e-conv-1', () =>
    HttpResponse.json({
      id: 'e2e-conv-1',
      conversation_number: 1,
      activity_id: 'act-1',
      activity_title: '什麼是正義？',
      topic_id: 'topic-justice',
      title: '正義是強者的利益嗎？',
      title_pending: false,
      description: '',
      language: 'zh-TW',
      status: 'active',
      turn_count: 1,
      converge_ready: false,
      created_at: CREATED,
      updated_at: CREATED,
      ended_at: null,
      is_archived: false,
      classroom_name: '合成 A 班',
      classroom_archived: false,
      messages: [
        {
          id: 'e2e-m1',
          role: 'student',
          content: '我認為正義不只是強者的利益。',
          source: 'text',
          question_type: null,
          created_at: CREATED,
        },
        {
          id: 'e2e-m2',
          role: 'ai',
          content: '那你認為判斷一件事是否正義的標準是什麼？',
          source: 'text',
          question_type: 'clarify',
          created_at: CREATED,
        },
      ],
      generating: false,
      voice_realtime: false,
      guiding_questions: [],
      suggest_end: false,
    }),
  ),
  http.get('/api/classrooms/:id', ({ params }) => {
    const room = CLASSROOMS.find((item) => item.id === params.id)
    if (!room) return new HttpResponse(null, { status: 404 })
    return HttpResponse.json({ ...room, student_count: 28, joined_count: 20, never_logged_in_count: 8 })
  }),
  http.get('/api/classrooms', () => HttpResponse.json(CLASSROOMS)),
  http.get('/api/admin/teachers', () => HttpResponse.json({ emails: [E2E_ACCOUNTS.teacher] })),
  http.get('/api/dashboard/class', () =>
    HttpResponse.json({
      students_total: 1, students_participating: 0, activities: [],
      ...(currentRole() === 'admin' ? { masked: true } : { masked: false, completed: 0 }),
    }),
  ),
  http.get('/api/topics', () => HttpResponse.json(CATALOG.topics)),
  http.get('/api/topics/:id', ({ params }) =>
    HttpResponse.json({
      id: String(params.id),
      title: '正義是強者的利益嗎？',
      description: '從《理想國》第一卷色拉敘馬霍斯的論點出發，探討正義的本質。',
      guiding_questions: ['如果統治者制定對自己有利的法律，服從這些法律就是正義嗎？', '強者有沒有可能看錯自己的真正利益？'],
      is_active: true,
      title_pending: false,
      pending_questions: [],
    }),
  ),
  http.get('/api/dashboard/me', () =>
    HttpResponse.json({
      total_conversations: 4,
      completed: 1,
      total_turns: 12,
      in_progress: 1,
      conversations_30d: 3,
      conversations_7d: 2,
      points_earned: 150,
      recent: [
        {
          conversation_id: 'e2e-conv-1',
          title: '正義是強者的利益嗎？',
          title_pending: false,
          turn_count: 6,
          claim: '正義不只是強者的利益，而應顧及城邦全體的福祉。',
          stance: '反對色拉敘馬霍斯',
          ended_at: CREATED,
        },
      ],
    }),
  ),
  http.get('/api/admin/status', ({ request }) =>
    HttpResponse.json({
      service: 'ok',
      database: 'ok',
      period: new URL(request.url).searchParams.get('period') ?? '24h',
      diagnostics_available: true,
      statistics: { ai_status: 'ok', ai_calls: 0, ai_failures: 0, ai_invalid_outputs: 0, login_failures: 0, account_locks: 0 },
      recent_errors: [],
    }),
  ),
  http.get('/api/admin/diagnostics', ({ request }) => {
    const failed = consumeFailOnce('/api/admin/diagnostics')
    if (failed) return failed
    const params = new URL(request.url).searchParams
    const kind = params.get('kind')
    const failureClass = params.get('failure_class')
    const requestId = params.get('request_id')
    const all = [
      {
        occurred_at: '2026-11-02T00:45:00Z',
        request_id: '11111111-1111-4111-8111-111111111111',
        kind: 'ai',
        failure_class: 'rate_limited',
        function: 'chat_reply',
        route: '/api/conversations/{id}/messages',
        status: 200,
        error_code: 'ai_unavailable',
        user_id: '22222222-2222-4222-8222-222222222222',
        classroom_id: '33333333-3333-4333-8333-333333333333',
        duration_ms: 420,
        retry_count: 1,
        model: 'synthetic-model',
      },
      {
        occurred_at: '2026-11-02T00:30:00Z',
        request_id: '44444444-4444-4444-8444-444444444444',
        kind: 'login',
        failure_class: 'invalid_credentials',
        function: 'password_login',
        route: '/api/auth/login',
        status: 401,
        error_code: 'invalid_credentials',
        user_id: null,
        classroom_id: null,
        duration_ms: null,
        retry_count: null,
        model: null,
      },
    ]
    const items = all.filter(
      (item) =>
        (!kind || item.kind === kind) &&
        (!failureClass || item.failure_class === failureClass) &&
        (!requestId || item.request_id === requestId),
    )
    return HttpResponse.json({ items, next_cursor: null })
  }),
  http.get('/api/admin/traces', ({ request }) => {
    const params = new URL(request.url).searchParams
    const route = params.get('route')
    const status = params.get('status')
    const min = Number(params.get('min_duration_ms') ?? 0)
    const all = [
      {
        trace_id: E2E_TRACE_ID,
        started_at: '2026-12-03T03:00:00Z',
        route: '/api/conversations/{id}/messages',
        http_status: 500,
        duration_ms: 3200,
        status: 'error',
        span_count: 4,
        truncated: false,
      },
      {
        trace_id: '0af7651916cd43dd8448eb211c80319c',
        started_at: '2026-12-03T02:00:00Z',
        route: '/api/catalog',
        http_status: 200,
        duration_ms: 2100,
        status: 'ok',
        span_count: 2,
        truncated: false,
      },
    ]
    const items = all.filter(
      (t) => (!route || t.route === route) && (!status || t.status === status) && t.duration_ms >= min,
    )
    return HttpResponse.json({ items, next_cursor: null })
  }),
  http.get('/api/admin/traces/:traceId', ({ params }) => {
    if (params.traceId !== E2E_TRACE_ID) {
      return HttpResponse.json({ error: { code: 'not_found', request_id: 'e2e-req' } }, { status: 404 })
    }
    const at = (ms: number) => new Date(Date.parse('2026-12-03T03:00:00Z') + ms).toISOString()
    const span = (id: string, parent: string | null, start: number, duration: number, extra: object = {}) => ({
      span_id: id,
      parent_span_id: parent,
      kind: parent === null ? 'request' : 'component',
      name: id,
      component: null,
      operation: null,
      target: null,
      route: null,
      http_status: null,
      status: 'ok',
      failure_class: null,
      started_at: at(start),
      duration_ms: duration,
      truncated: false,
      ...extra,
    })
    return HttpResponse.json({
      trace_id: E2E_TRACE_ID,
      spans: [
        span('a000000000000001', null, 0, 3200, {
          name: 'POST /api/conversations/{id}/messages',
          route: '/api/conversations/{id}/messages',
          http_status: 500,
          status: 'error',
        }),
        span('a000000000000002', 'a000000000000001', 100, 1500, { name: 'ai.chat', component: 'ai', operation: 'chat' }),
        span('a000000000000003', 'a000000000000001', 400, 1200, {
          name: 'ai.moderation',
          component: 'ai',
          operation: 'moderate',
          status: 'error',
          failure_class: 'timeout',
        }),
        span('a000000000000004', 'a000000000000001', 2900, 200, { name: 'db.save', component: 'database' }),
      ],
    })
  }),
  http.get('/api/admin/error-fingerprints', ({ request }) => {
    const period = new URL(request.url).searchParams.get('period') ?? '24h'
    return HttpResponse.json({
      period,
      bucket: period === '30d' ? 'day' : 'hour',
      items: [
        {
          fingerprint: '0123456789abcdef',
          level: 'ERROR',
          target: 'socrates_chat_backend::ai',
          location: 'src/ai.rs:412',
          class: 'timeout',
          error_code: 'ai_unavailable',
          first_seen: '2026-12-01T00:00:00Z',
          last_seen: '2026-12-03T02:00:00Z',
          total: 12,
          last_trace_id: E2E_TRACE_ID,
          trend: [
            { bucket: '2026-12-03T00:00:00Z', count: 5 },
            { bucket: '2026-12-03T01:00:00Z', count: 0 },
            { bucket: '2026-12-03T02:00:00Z', count: 7 },
          ],
        },
        {
          fingerprint: 'fedcba9876543210',
          level: 'WARN',
          target: 'socrates_chat_backend::mail',
          location: 'src/mail.rs:88',
          class: null,
          error_code: null,
          first_seen: '2026-12-02T00:00:00Z',
          last_seen: '2026-12-02T05:00:00Z',
          total: 3,
          last_trace_id: null,
          trend: [{ bucket: '2026-12-02T05:00:00Z', count: 3 }],
        },
      ],
    })
  }),
  http.get('/api/admin/services', ({ request }) => {
    const days = Number(new URL(request.url).searchParams.get('period_days') ?? '1')
    return HttpResponse.json({
      period_days: Number.isFinite(days) ? days : 1,
      history_available: true,
      services: [
        {
          name: 'database',
          label: 'PostgreSQL',
          impact: { 'zh-TW': '全站', en: 'Entire system' },
          target: null,
          status: 'healthy',
          failure: null,
          response_time_ms: 3,
          checked_at: '2026-11-02T00:59:30Z',
          last_healthy_at: '2026-11-02T00:59:30Z',
          status_since: '2026-11-01T01:00:00Z',
          availability: 1,
          recent_events: [{ status: 'healthy', occurred_at: '2026-11-01T01:00:00Z', failure: null }],
        },
        {
          name: 'tts',
          label: { 'zh-TW': '語音合成', en: 'Speech synthesis' },
          impact: { 'zh-TW': '語音回覆', en: 'Voice reply' },
          target: 'cascade-tts:8100/health',
          status: 'unhealthy',
          failure: 'timeout',
          response_time_ms: null,
          checked_at: '2026-11-02T00:59:30Z',
          last_healthy_at: '2026-11-02T00:30:00Z',
          status_since: '2026-11-02T00:45:00Z',
          availability: 0.96,
          recent_events: [
            { status: 'unhealthy', occurred_at: '2026-11-02T00:45:00Z', failure: 'timeout' },
            { status: 'healthy', occurred_at: '2026-11-01T01:00:00Z', failure: null },
          ],
        },
      ],
      voice_nodes: [],
      voice_service_nodes: [],
    })
  }),
  http.post('/api/admin/services/check', async ({ request }) => {
    const body = (await request.json()) as { name?: string }
    return HttpResponse.json({
      name: body.name ?? 'tts',
      label: body.name === 'database' ? 'PostgreSQL' : { 'zh-TW': '語音合成', en: 'Speech synthesis' },
      impact: body.name === 'database' ? { 'zh-TW': '全站' } : { 'zh-TW': '語音回覆' },
      target: body.name === 'database' ? null : 'cascade-tts:8100/health',
      status: 'healthy',
      failure: null,
      response_time_ms: 14,
      checked_at: '2026-11-02T01:00:00Z',
      last_healthy_at: '2026-11-02T01:00:00Z',
      status_since: '2026-11-02T01:00:00Z',
      availability: null,
      recent_events: [],
    })
  }),
  http.get('/api/admin/metrics', () =>
    consumeFailOnce('/api/admin/metrics') ??
    new HttpResponse(
      [
        '# TYPE socrates_build_info gauge',
        'socrates_build_info{version="e2e-build"} 1',
        '# TYPE socrates_process_uptime_seconds gauge',
        'socrates_process_uptime_seconds 3600',
        '# TYPE socrates_maintenance_mode gauge',
        'socrates_maintenance_mode 0',
        '# TYPE socrates_db_pool_connections gauge',
        'socrates_db_pool_connections{state="active"} 2',
        'socrates_db_pool_connections{state="idle"} 8',
        'socrates_db_pool_connections{state="max"} 10',
        'socrates_db_pool_connections{state="size"} 10',
        '# TYPE socrates_http_requests_in_flight gauge',
        'socrates_http_requests_in_flight 2',
        '# TYPE socrates_live_replies_active gauge',
        'socrates_live_replies_active 1',
        '# TYPE socrates_voice_sessions_active gauge',
        'socrates_voice_sessions_active 0',
        '# TYPE socrates_service_up gauge',
        'socrates_service_up{service="database"} 1',
        'socrates_service_up{service="tts"} 0',
        '# TYPE socrates_http_requests_total counter',
        'socrates_http_requests_total{method="GET",route="/api/catalog",status_class="2xx"} 84',
        'socrates_http_requests_total{method="POST",route="/api/conversations/{id}/messages",status_class="2xx"} 16',
        '# TYPE socrates_http_request_duration_seconds histogram',
        'socrates_http_request_duration_seconds_bucket{method="GET",route="/api/catalog",le="0.1"} 84',
        'socrates_http_request_duration_seconds_bucket{method="GET",route="/api/catalog",le="+Inf"} 84',
        'socrates_http_request_duration_seconds_sum{method="GET",route="/api/catalog"} 4.2',
        'socrates_http_request_duration_seconds_count{method="GET",route="/api/catalog"} 84',
        '# TYPE socrates_ai_requests_total counter',
        'socrates_ai_requests_total{function="chat_reply",outcome="ok"} 16',
        '# TYPE socrates_background_jobs_total counter',
        'socrates_background_jobs_total{job="summary",outcome="ok"} 5',
        '# TYPE socrates_voice_service_requests_total counter',
        'socrates_voice_service_requests_total{kind="asr",outcome="ok"} 12',
        'socrates_voice_service_requests_total{kind="tts",outcome="ok"} 34',
        '# TYPE socrates_voice_turn_failures_total counter',
        'socrates_voice_turn_failures_total{reason="asr_failed"} 2',
      ].join('\n'),
      { status: 200, headers: { 'content-type': 'text/plain; version=0.0.4; charset=utf-8' } },
    ),
  ),
]

// 每個 src/test/*-handlers.ts 匯出的 `xxxHandlers` 陣列都會自動註冊，新增情境不必改這個檔案。
// 這些 handler 都以情境或專用 id 為條件、不符合就放行，所以彼此的先後不影響結果；
// 只有 e2eHandlers 與 defaultHandlers 這兩組通用 handler 必須排在最後。
const scenarioModules = import.meta.glob<Record<string, unknown>>('./*-handlers.ts', { eager: true })
const scenarioHandlers = Object.keys(scenarioModules)
  .sort()
  .flatMap((path) => Object.entries(scenarioModules[path] ?? {}))
  .filter(([name, value]) => name.endsWith('Handlers') && Array.isArray(value))
  .flatMap(([, value]) => value as RequestHandler[])

export const worker = setupWorker(...scenarioHandlers, ...e2eHandlers, ...defaultHandlers)

export function startWorker() {
  const accountsScenario = sessionStorage.getItem(ACCOUNTS_SCENARIO)
  if (accountsScenario) mockStudentAccounts(worker, accountsScenario)
  const topicBankScenario = sessionStorage.getItem(TOPIC_BANK_SCENARIO)
  if (topicBankScenario) mockTopicBank(worker, topicBankScenario)
  const transcriptScenario = sessionStorage.getItem(TRANSCRIPT_SCENARIO)
  if (transcriptScenario) mockTranscript(worker, transcriptScenario, currentRole() === 'admin')
  const distributionScenario = sessionStorage.getItem(DISTRIBUTION_SCENARIO)
  if (distributionScenario) mockClassroomDistribution(worker, distributionScenario, currentRole() === 'admin')
  const activitiesScenario = sessionStorage.getItem('e2e-activities-scenario')
  if (activitiesScenario) mockClassroomActivities(worker, activitiesScenario)
  const classroomScenario = sessionStorage.getItem('e2e-classrooms-scenario')
  if (classroomScenario === 'management' || classroomScenario === 'long-text' || classroomScenario === 'error-then-empty') {
    mockClassrooms(worker, classroomScenario)
  }
  const rosterScenario = sessionStorage.getItem('e2e-classroom-roster-scenario')
  if (rosterScenario === 'roster' || rosterScenario === 'error-then-empty') {
    mockClassroomRoster(worker, rosterScenario, currentRole() === 'admin')
  }
  const summaryScenario = sessionStorage.getItem('e2e-summary-scenario')
  if (summaryScenario) {
    const books = sessionStorage.getItem('e2e-recommendations')
    if (books) {
      const path = '/api/conversations/e2e-summary-conv/recommendations'
      const book = recommendationReady.recommendations[0]!
      const edition = { ...book.editions[0]!, isbn: null, external_sources: [] }
      const ready = {
        ...recommendationReady,
        recommendations: [
          { ...book, editions: [edition] },
          {
            ...book, teacher_recommended: true, source: 'teacher_list',
            editions: [{ ...edition, title: '合成書目：公平的界線', authors: null, source_url: null }],
            reason: '從另一種觀點思考規則如何影響每個人的選擇。',
            question: '如果不知道自己的位置，你會選擇怎樣的規則？',
          },
        ],
      }
      const empty = { ...recommendationReady, recommendations: [] }
      let requested = false
      let readFailed = false
      let retried = false
      worker.use(
        http.get('/api/conversations/e2e-summary-conv/radar', () => HttpResponse.json(makeRadar())),
        http.get(path, () => {
          if (books === 'on-demand' && !requested) {
            return HttpResponse.json({
              ...empty, status: 'not_started',
              teacher_reference_list: [{ work_id: '00000000-0000-4000-8000-000000000001', source: 'teacher_list', editions: [edition] }],
            })
          }
          if (books === 'error' && !readFailed) {
            readFailed = true
            return apiError(500, 'internal')
          }
          if (books === 'loading') return HttpResponse.json({ ...empty, status: 'pending' })
          if (books === 'empty') return HttpResponse.json({ ...empty, status: 'no_results' })
          if (books === 'retry' && !retried) {
            return HttpResponse.json({ ...empty, status: 'failed', error_code: 'recommendation_ai_failed', can_retry: true })
          }
          return HttpResponse.json(ready)
        }),
        http.post(path, () => {
          requested = true
          return HttpResponse.json({ ...empty, status: 'pending' }, { status: 202 })
        }),
        http.post(`${path}/retry`, () => {
          retried = true
          return HttpResponse.json(ready, { status: 202 })
        }),
      )
    }
    worker.use(
      http.get('/api/conversations/e2e-summary-conv', () =>
        HttpResponse.json({
          id: 'e2e-summary-conv',
          conversation_number: summaryScenario.startsWith('number-') ? Number(summaryScenario.slice(7)) : 3,
          activity_id: 'act-1',
          activity_title: '什麼是正義？',
          topic_id: 'topic-justice',
          title: '正義是強者的利益嗎？',
          title_pending: false,
          description: '',
          language: 'zh-TW',
          status: 'ended',
          turn_count: 6,
          converge_ready: true,
          created_at: CREATED,
          updated_at: CREATED,
          ended_at: '2026-03-05T09:00:00Z',
          is_archived: false,
          classroom_name: '合成 A 班',
          classroom_archived: false,
          messages: [
            {
              id: 'e2e-sum-m1',
              role: 'student',
              content: '正義不只是強者的利益，而應該保障每個公民的基本權利。',
              source: 'text',
              question_type: null,
              created_at: CREATED,
            },
          ],
          generating: false,
          voice_realtime: false,
          guiding_questions: [],
          suggest_end: false,
        }),
      ),
      http.get('/api/conversations/e2e-summary-conv/summary', () => {
        if (summaryScenario === 'pending') {
          return HttpResponse.json({
            status: 'pending',
            claim: null,
            stance: null,
            reasons: null,
            completed_at: null,
            translation_pending: false,
          })
        }
        if (summaryScenario === 'failed') {
          return HttpResponse.json({
            status: 'failed',
            claim: null,
            stance: null,
            reasons: null,
            completed_at: null,
            translation_pending: false,
          })
        }
        return HttpResponse.json({
          status: 'ready',
          claim: '合成主張：正義應兼顧社群全體福祉，而非僅服務掌權者',
          stance: '合成立場：反對色拉敘馬霍斯的強權即正義論',
          reasons: '1. 統治者也可能誤判自身利益\n2. 法律的正當性來自對全體成員的公平保障',
          completed_at: '2026-03-05T09:00:00Z',
          translation_pending: false,
        })
      }),
    )
  }
  return worker.start({
    quiet: true,
    onUnhandledRequest(request, print) {
      if (new URL(request.url).pathname.startsWith('/api/')) print.error()
    },
  })
}
