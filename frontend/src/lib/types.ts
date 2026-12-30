import type { Lang } from '@/i18n/define'

export type Roles = { admin: boolean; teacher: boolean; student: boolean }

export type EnrolledClassroom = {
  id: string
  name: string
  is_archived: boolean
}

export type Me = {
  student_number?: string | null
  id: string
  email: string | null
  display_name: string | null
  language: Lang
  is_admin: boolean
  must_change_password: boolean
  can_change_password: boolean
  roles: Roles
  classrooms: EnrolledClassroom[]
}

export type Topic = {
  id: string
  title: string
  description: string
  is_active: boolean
  title_pending?: boolean
  pending_questions?: number[]
  translations?: Record<string, Record<string, string>>
  guiding_questions?: string[]
}

export type ActivityStatus = 'draft' | 'published' | 'closed'

export type Activity = {
  id: string
  title: string
  description: string
  translations?: Topic['translations']
  topic_ids: string[]
  opens_at: string | null
  closes_at: string | null
  classroom_id: string
  status: ActivityStatus
  is_archived: boolean
  created_at: string
}

export type ListedActivity = Activity & {
  students_participating: number
  students_total: number
}

export type TopicProgress = {
  title_pending?: boolean
  topic_id: string
  title: string
  conversation_id: string | null
  conversation_status: ConversationStatus | null
  summary_ready: boolean
}

export type StudentActivity = Activity & {
  title_pending?: boolean
  description_pending?: boolean
  classroom_name: string
  publisher_name?: string | null
  topics: TopicProgress[]
  completed: boolean
}

export type StudentCatalogTopic = Topic & {
  /** 題目書單中可用的書目數。 */
  book_count: number
  /** 本人對這題的個人練習場數，含已封存。 */
  practice_count: number
}

export type Available = { activities: StudentActivity[]; topics: StudentCatalogTopic[] }

export type ConversationStatus = 'active' | 'ended'

export type Conversation = {
  title_pending?: boolean
  id: string
  /** 這位學生的第幾場對話（「ΠΙΝ.」版號），建立後不變 */
  conversation_number: number
  activity_id: string | null
  activity_title: string | null
  topic_id: string | null
  title: string
  description: string
  language: string
  status: ConversationStatus
  turn_count: number
  converge_ready: boolean
  created_at: string
  updated_at: string
  ended_at: string | null
  is_archived: boolean
  classroom_name: string | null
  classroom_archived: boolean
}

export type MessageRole = 'student' | 'ai'
export type MessageSource = 'text' | 'speech-browser' | 'speech-openai' | 'speech-cascade'

export type Message = {
  id: string
  role: MessageRole
  content: string
  source: MessageSource
  question_type: string | null
  created_at: string
}

export type ConversationDetail = Conversation & {
  messages: Message[]
  generating: boolean
  voice_realtime: boolean
  guiding_questions: string[]
  /** 請學生考慮結束：已達 AI 可收尾的條件（維度對話含六維覆蓋），或 AI 已道別但對話未結束 */
  suggest_end: boolean
}

export type SentMessage = Message & { auto_ended: boolean }

export type SummaryStatus = 'pending' | 'ready' | 'failed'

export type RecommendationSource = 'teacher_list' | 'google_books' | 'open_library'
export type RecommendationEdition = {
  book_id: string | null
  title: string
  authors: string | null
  language: string | null
  publication_year: string | null
  isbn: string | null
  source_url: string | null
  external_sources: { source: string; source_id: string }[]
}
export type RecommendationReference = {
  work_id: string | null
  source: RecommendationSource
  editions: RecommendationEdition[]
}
export type BookRecommendation = RecommendationReference & {
  teacher_recommended: boolean
  reason: string
  question: string
}
export type RecommendationView = {
  status: 'waiting_for_summary' | 'not_started' | 'unavailable' | 'pending' | 'ready' | 'no_results' | 'failed' | 'interrupted'
  recommendations: BookRecommendation[]
  teacher_reference_list: RecommendationReference[]
  error_code: string | null
  retry_at: string | null
  can_retry: boolean
}

export type SummaryView = {
  starting_point?: string | null
  key_question?: string | null
  take_away_question?: string | null
  status: SummaryStatus
  stance: string | null
  reasons: string | null
  /** 學生最終主張的一句短句（AI 寫的）；沒有時為 null；管理者看到的是固定字串 `message` */
  claim?: string | null
  completed_at: string | null
  translation?: SummaryTranslation | null
  translation_pending?: boolean
}

export type RadarStatus =
  | 'summary_not_ready'
  | 'unavailable'
  | 'dimensions_pending'
  | 'not_started'
  | 'pending'
  | 'failed'
  | 'ready'

export type LocalizedText = { zh_tw: string; en: string; es: string }

export type RadarDimension = { id: string; name: LocalizedText; description: LocalizedText }

export type ExplorationView = {
  /** null: uncapped axis evidence; absent: legacy cap 100. */
  axis_cap?: number | null
  schema_version: string
  parameter_version: string | null
  status: 'complete' | 'partial' | 'unavailable'
  experimental: boolean
  axes: { branch_id: string; label: string; score: number; debt: number; stance_summary: string; evidence_refs: string[]; status: 'active' | 'superseded' }[]
  remaining_questions: { id: string; branch_id: string; question: string; critical: boolean }[]
  termination_reason: string | null
}

export type RadarView = {
  exploration?: ExplorationView
  /** Absent only for older servers; stance allows unknown (omitted) dimension scores. */
  scale?: 'legacy' | 'stance'
  status: RadarStatus
  retryable: boolean
  scores: Record<string, number> | null
  dimensions: RadarDimension[] | null
  rules_version: string | null
  completed_at: string | null
}

export type TeacherSummary = {
  conversation_id: string
  classroom_id: string
  activity_id: string | null
  topic_id: string | null
  activity_completed: boolean
  title: string
  ended_at: string
  student_user_id: string
  student_name: string | null
  student_number?: string | null
  student_email: string
  language: Lang
  stance: string | null
  reasons: string | null
  claim?: string | null
  translation?: SummaryTranslation | null
  translation_pending?: boolean
}

/** 教師唯讀檢視的一場已結束活動對話（GET /api/summaries/{id}/messages）；管理者的 content 一律是 `message`。 */
export type Transcript = {
  conversation_id: string
  classroom_id: string
  title: string
  language: Lang
  ended_at: string
  turn_count: number
  student_user_id: string
  student_name: string | null
  messages: Message[]
}

export type SummaryTranslation = {
  language: Lang
  stance: string
  reasons: string
}

export type StudentRow = {
  id: string
  email: string | null
  student_number: string
  display_name: string | null
  has_account: boolean
  disabled: boolean
  completed_conversations: number
}

export type ClaimGroup = {
  name: string | null
  other: boolean
  /** 「未明確表態」群：這些人已算在 `students_without_position`，不可重複加總 */
  no_position: boolean
  count: number
  reasons: string[]
}

export type ActivityDistribution = {
  activity_id: string
  title: string
  completed: number
  topics: TopicDistribution[]
}

export type TopicDistribution = {
  topic_id: string
  title: string
  completed: number
  students_participating: number
  students_without_position: number
  claims: ClaimGroup[]
  ungrouped: number
}

export type PersonalDashboard = {
  total_conversations: number
  total_turns: number
  completed: number
  in_progress: number
  conversations_30d: number
  conversations_7d: number
  points_earned: number
  recent: {
    conversation_id: string
    title: string
    title_pending?: boolean
    ended_at: string | null
    turn_count: number
    stance: string | null
    claim: string | null
  }[]
}

export type TopicParticipation = Pick<TopicDistribution, 'topic_id' | 'title' | 'students_participating'>

/** 教師的論點分布。 */
export type TeacherClassDashboard = {
  masked: false
  students_total: number
  students_participating: number
  completed: number
  activities: ActivityDistribution[]
}

/** 管理者看不到分析結果（S-02.2），`masked` 為 `true`；參與人數是真實數字。 */
export type AdminClassDashboard = {
  masked: true
  students_total: number
  students_participating: number
  activities: { activity_id: string; title: string; topics: TopicParticipation[] }[]
}

export type ClassDashboard = TeacherClassDashboard | AdminClassDashboard

export type EmailList = { emails: string[] }

export type AdminList = {
  emails: string[]
  primary_email: string | null
}

export type Classroom = {
  ai_model_missing?: boolean
  student_count?: number
  active_activity_count?: number
  next_closes_at?: string | null
  is_archived: boolean
  id: string
  name: string
  year_label: string | null
  description: string | null
  created_at: string
  updated_at: string
}

/** `GET /api/classrooms` 的一列：一定帶教室統計。 */
export type ClassroomDetail = Classroom & {
  student_count: number
  joined_count: number
  never_logged_in_count: number
}

export type ClassroomListItem = Classroom &
  Required<Pick<Classroom, 'ai_model_missing' | 'student_count' | 'active_activity_count' | 'next_closes_at'>>

export type ImportErrorReason = 'missing_fields' | 'invalid_format' | 'classroom_owner'

export type RosterImportResult = {
  added: number
  existing: number
  /** 格式錯誤的總筆數；`invalid` 只列前 20 筆 */
  errors: number
  invalid: { line: number; reason: ImportErrorReason }[]
  credentials?: { student_number: string; temporary_password: string }[]
}

export type StreamDone = {
  message_id: string
  question_type: string | null
  suggest_end: boolean
  ended?: boolean
}

export type Page<T> = { items: T[]; next_cursor: string | null }

export type StudentPage = Page<StudentRow> & { total: number }

export type AiUsage = {
  used: number
  limit: number
  window_secs: number
  resets_in_secs: number | null
}

export type KeyStatus = 'ok' | 'invalid' | 'rate_limited' | 'quota_exhausted'

export type AiProvider = {
  id: string
  name: string
  /** 轉接供應商：對話會再轉給實際執行模型的其他公司 */
  gateway: boolean
}

export type ModelList = { provider: string; status: 'ok' | 'no_key' | 'unavailable'; models: string[] }

export type TeacherKey = {
  id: string
  provider: string
  mask: string
  status: KeyStatus
  status_at: string | null
  created_at: string
  updated_at: string
}

export type AdminTeacherKey = {
  id: string
  owner_email: string
  provider: string
  provider_name: string
  mask: string
  status: KeyStatus
  status_at: string | null
  created_at: string
}

export type UsageRange = 'today' | '7d' | '30d' | 'all'

export type UsageNumbers = {
  requests: number
  input_tokens: number
  output_tokens: number
  unreported_requests: number
}

export type UsageReport = {
  range: UsageRange
  totals: UsageNumbers
  items: (UsageNumbers & { provider: string; model: string })[]
}

export type ModelRef = { provider: string; model: string }

export type ClassroomAiSettings = {
  transitional: boolean
  primary: ModelRef | null
  fallbacks: ModelRef[]
  confirmed_providers: string[]
  pending_job?: string | null
}

export type StudentBook = {
  id: string
  title: string
  authors: string | null
  isbn: string | null
  source_url: string | null
  description: string | null
  recommendation_note: string | null
}

export type SystemAiKey = {
  id: string
  provider: string
  provider_name: string
  mask: string
  status: KeyStatus
  status_at: string | null
  created_at: string
  requests_30d: number
  input_tokens_30d: number
  output_tokens_30d: number
  unreported_requests_30d: number
}

export interface OffTopicModelItem {
  provider: string
  provider_name: string
  model: string
  method: 'decisions' | 'json'
}

export type SystemAiOverview = {
  source: 'database' | 'host_file'
  routing_enabled: boolean
  encryption_configured: boolean
  setting: {
    provider: string
    provider_name: string
    model: string
    fallbacks: { provider: string; provider_name: string; model: string }[]
  } | null
  host_model: string
  off_topic_enabled: boolean
  off_topic_model?: (OffTopicModelItem & { fallbacks: OffTopicModelItem[] }) | null
  keys: SystemAiKey[]
  providers: AiProvider[]
}
